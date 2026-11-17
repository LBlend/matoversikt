//! Statistics endpoints. All numbers are for the requesting user; months are in the configured time zone.

use sqlx::AssertSqlSafe;
use std::collections::{BTreeSet, HashMap};

use axum::{
    Json,
    extract::{Path, Query, State},
};
use chrono::{DateTime, Datelike, Months, NaiveDate, Utc};
use rust_decimal::{Decimal, prelude::ToPrimitive};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::{router::OpenApiRouter, routes};
use uuid::Uuid;

use crate::{
    AppState,
    auth::AuthUser,
    error::{AppError, AppResult},
    ssb, stats,
};

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(summary))
        .routes(routes!(spending))
        .routes(routes!(categories))
        .routes(routes!(product_prices))
        .routes(routes!(inflation))
        .routes(routes!(inflation_by_category))
        .routes(routes!(compare_chains))
}

#[derive(Deserialize, IntoParams)]
pub struct Period {
    /// First day included (YYYY-MM-DD). Default depends on the endpoint.
    from: Option<NaiveDate>,
    /// First day NOT included (YYYY-MM-DD). Default: tomorrow.
    to: Option<NaiveDate>,
}

impl Period {
    fn resolve(&self, default_months_back: u32) -> (NaiveDate, NaiveDate) {
        let today = Utc::now().date_naive();
        let to = self.to.unwrap_or(today + chrono::Days::new(1));
        // Default: start of the month `default_months_back` months ago.
        let from = self
            .from
            .unwrap_or_else(|| (today - Months::new(default_months_back)).with_day(1).unwrap_or(today));
        (from, to)
    }
}


fn f(d: Option<Decimal>) -> f64 {
    d.and_then(|d| d.to_f64()).unwrap_or(0.0)
}

/// SQL fragment restricting receipts `r` to user $1 and period [$2, $3) in time zone $4.
const PERIOD_FILTER: &str = "r.user_id = $1 AND r.status IN ('done', 'needs_review')
    AND r.purchased_at >= ($2::date)::timestamp AT TIME ZONE $4
    AND r.purchased_at <  ($3::date)::timestamp AT TIME ZONE $4";

// ------------------------------------------------------------------ summary

#[derive(Serialize, ToSchema)]
pub struct Summary {
    from: NaiveDate,
    to: NaiveDate,
    total_spent: f64,
    receipt_count: i64,
    average_receipt: f64,
    item_count: i64,
    /// Sum of discounts on receipts.
    total_saved: f64,
    deposit_total: f64,
    /// Lines + receipts waiting for the user.
    open_reviews: i64,
}

#[utoipa::path(get, path = "/stats/summary", tag = "stats", security(("bearer" = [])), params(Period),
    responses((status = 200, body = Summary)))]
async fn summary(State(state): State<AppState>, user: AuthUser, Query(p): Query<Period>) -> AppResult<Json<Summary>> {
    let (from, to) = p.resolve(0);
    let tz = state.cfg.timezone.name();
    let (total, count): (Option<Decimal>, i64) = sqlx::query_as(AssertSqlSafe(format!(
        "SELECT sum(coalesce(r.total, (SELECT sum(total_price) FROM receipt_lines l WHERE l.receipt_id = r.id))), count(*)
         FROM receipts r WHERE {PERIOD_FILTER}"
    )))
    .bind(user.id).bind(from).bind(to).bind(tz)
    .fetch_one(&state.db)
    .await?;
    let (items, saved, deposit): (i64, Option<Decimal>, Option<Decimal>) = sqlx::query_as(AssertSqlSafe(format!(
        "SELECT count(*) FILTER (WHERE NOT l.is_deposit), sum(l.discount), sum(l.total_price) FILTER (WHERE l.is_deposit)
         FROM receipt_lines l JOIN receipts r ON r.id = l.receipt_id WHERE {PERIOD_FILTER}"
    )))
    .bind(user.id).bind(from).bind(to).bind(tz)
    .fetch_one(&state.db)
    .await?;
    let open_reviews: i64 = sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM receipt_lines l JOIN receipts r ON r.id = l.receipt_id
                 WHERE r.user_id = $1 AND l.needs_review AND r.status IN ('needs_review', 'done'))
              + (SELECT count(*) FROM receipts r WHERE r.user_id = $1 AND (cardinality(r.review_notes) > 0 OR r.status = 'failed'))",
    )
    .bind(user.id)
    .fetch_one(&state.db)
    .await?;
    let total_spent = f(total);
    Ok(Json(Summary {
        from,
        to,
        total_spent,
        receipt_count: count,
        average_receipt: if count > 0 { total_spent / count as f64 } else { 0.0 },
        item_count: items,
        total_saved: f(saved),
        deposit_total: f(deposit),
        open_reviews,
    }))
}

// ------------------------------------------------------------------ spending per month

#[derive(Deserialize, IntoParams)]
pub struct SpendingParams {
    /// none | chain | group | store | category
    group_by: Option<String>,
    from: Option<NaiveDate>,
    to: Option<NaiveDate>,
}

#[derive(Serialize, ToSchema)]
pub struct Series {
    /// Chain/store/tag id. Null for "unknown"/"uncategorized"/total.
    id: Option<Uuid>,
    /// Display name (for tags: Norwegian; see name_en).
    name: String,
    name_en: Option<String>,
    /// One value per entry in `months`.
    values: Vec<f64>,
    total: f64,
}

#[derive(Serialize, ToSchema)]
pub struct MonthlySpending {
    /// "YYYY-MM", ascending, without gaps.
    months: Vec<String>,
    /// Sorted by total, largest first.
    series: Vec<Series>,
}

fn month_range(from: NaiveDate, to: NaiveDate) -> Vec<String> {
    let mut out = Vec::new();
    let mut m = from.with_day(1).unwrap();
    while m < to {
        out.push(m.format("%Y-%m").to_string());
        m = m + Months::new(1);
    }
    out
}

/// CTE: for each non-deposit line of the user's receipts in the period, the category tags it falls
/// under at the level below `parent` (`$5`, NULL = top level), with the line amount split evenly
/// if a product sits in several categories. Columns: line_id, month, target, amount.
fn category_split_cte() -> &'static str {
    "WITH RECURSIVE closure AS (
         SELECT id AS ancestor, id AS descendant FROM tags WHERE NOT is_attribute
         UNION ALL
         SELECT c.ancestor, t.id FROM closure c JOIN tags t ON t.parent_id = c.descendant WHERE NOT t.is_attribute
     ),
     targets AS (SELECT id FROM tags WHERE NOT is_attribute AND parent_id IS NOT DISTINCT FROM $5::uuid),
     lines AS (
         SELECT l.id, l.product_id, l.total_price,
                to_char(r.purchased_at AT TIME ZONE $4, 'YYYY-MM') AS month
         FROM receipt_lines l JOIN receipts r ON r.id = l.receipt_id
         WHERE {PERIOD} AND NOT l.is_deposit
     ),
     scoped AS (
         SELECT * FROM lines li
         WHERE $5::uuid IS NULL OR EXISTS (
             SELECT 1 FROM product_tags pt JOIN closure c ON c.descendant = pt.tag_id
             WHERE pt.product_id = li.product_id AND c.ancestor = $5::uuid)
     ),
     hits AS (
         SELECT DISTINCT li.id AS line_id, li.month, li.total_price, tg.id AS target
         FROM scoped li
         JOIN product_tags pt ON pt.product_id = li.product_id
         JOIN closure c ON c.descendant = pt.tag_id
         JOIN targets tg ON tg.id = c.ancestor
     ),
     split AS (
         SELECT line_id, month, target, total_price / count(*) OVER (PARTITION BY line_id) AS amount FROM hits
     )"
}

#[utoipa::path(get, path = "/stats/spending", tag = "stats", security(("bearer" = [])), params(SpendingParams),
    responses((status = 200, body = MonthlySpending)))]
async fn spending(State(state): State<AppState>, user: AuthUser, Query(p): Query<SpendingParams>) -> AppResult<Json<MonthlySpending>> {
    let (from, to) = Period { from: p.from, to: p.to }.resolve(11);
    let tz = state.cfg.timezone.name();
    let months = month_range(from, to);
    let group_by = p.group_by.as_deref().unwrap_or("none");

    #[derive(sqlx::FromRow)]
    struct Row {
        month: String,
        id: Option<Uuid>,
        name: Option<String>,
        name_en: Option<String>,
        amount: Option<Decimal>,
    }

    let receipt_amount = "coalesce(r.total, (SELECT sum(total_price) FROM receipt_lines l WHERE l.receipt_id = r.id))";
    let month_expr = "to_char(r.purchased_at AT TIME ZONE $4, 'YYYY-MM')";
    let sql = match group_by {
        "none" => format!(
            "SELECT {month_expr} AS month, NULL::uuid AS id, NULL AS name, NULL AS name_en, sum({receipt_amount}) AS amount
             FROM receipts r WHERE {PERIOD_FILTER} GROUP BY 1"
        ),
        "chain" => format!(
            "SELECT {month_expr} AS month, c.id, c.name, NULL AS name_en, sum({receipt_amount}) AS amount
             FROM receipts r LEFT JOIN stores s ON s.id = r.store_id LEFT JOIN chains c ON c.id = s.chain_id
             WHERE {PERIOD_FILTER} GROUP BY 1, 2, 3"
        ),
        "group" => format!(
            "SELECT {month_expr} AS month, NULL::uuid AS id, c.group_name AS name, NULL AS name_en, sum({receipt_amount}) AS amount
             FROM receipts r LEFT JOIN stores s ON s.id = r.store_id LEFT JOIN chains c ON c.id = s.chain_id
             WHERE {PERIOD_FILTER} GROUP BY 1, 3"
        ),
        "store" => format!(
            "SELECT {month_expr} AS month, s.id, s.name, NULL AS name_en, sum({receipt_amount}) AS amount
             FROM receipts r LEFT JOIN stores s ON s.id = r.store_id
             WHERE {PERIOD_FILTER} GROUP BY 1, 2, 3"
        ),
        "category" => format!(
            "{}
             SELECT s.month, t.id, t.name_nb AS name, t.name_en, sum(s.amount) AS amount
             FROM split s JOIN tags t ON t.id = s.target GROUP BY 1, 2, 3, 4
             UNION ALL
             SELECT li.month, NULL, NULL, NULL, sum(li.total_price)
             FROM lines li WHERE NOT EXISTS (SELECT 1 FROM hits h WHERE h.line_id = li.id) GROUP BY 1",
            category_split_cte().replace("{PERIOD}", PERIOD_FILTER)
        ),
        _ => return Err(AppError::bad_request("invalid_group_by", "group_by must be none, chain, group, store or category")),
    };
    let mut query = sqlx::query_as::<_, Row>(AssertSqlSafe(sql)).bind(user.id).bind(from).bind(to).bind(tz);
    if group_by == "category" {
        query = query.bind(None::<Uuid>); // $5 = top level
    }
    let rows = query.fetch_all(&state.db).await?;

    let index: HashMap<&str, usize> = months.iter().enumerate().map(|(i, m)| (m.as_str(), i)).collect();
    let mut series: Vec<Series> = Vec::new();
    for row in rows {
        let Some(&i) = index.get(row.month.as_str()) else { continue };
        let pos = series.iter().position(|s| s.id == row.id && s.name == row.name.clone().unwrap_or_default());
        let s = match pos {
            Some(pos) => &mut series[pos],
            None => {
                series.push(Series {
                    id: row.id,
                    name: row.name.clone().unwrap_or_default(),
                    name_en: row.name_en.clone(),
                    values: vec![0.0; months.len()],
                    total: 0.0,
                });
                series.last_mut().unwrap()
            }
        };
        let v = f(row.amount);
        s.values[i] += v;
        s.total += v;
    }
    series.sort_by(|a, b| b.total.total_cmp(&a.total));
    Ok(Json(MonthlySpending { months, series }))
}

// ------------------------------------------------------------------ categories

#[derive(Deserialize, IntoParams)]
pub struct CategoryParams {
    /// Break down this category into its children. Omit for top level.
    parent_id: Option<Uuid>,
    from: Option<NaiveDate>,
    to: Option<NaiveDate>,
}

#[derive(Serialize, ToSchema, sqlx::FromRow)]
pub struct CategoryShare {
    tag_id: Uuid,
    slug: String,
    name_nb: String,
    name_en: String,
    #[sqlx(try_from = "Decimal")]
    #[schema(value_type = f64)]
    total: DecimalF64,
    has_children: bool,
}

/// f64 wrapper so sqlx can read NUMERIC sums straight into floats.
#[derive(Serialize, Clone, Copy)]
#[serde(transparent)]
pub struct DecimalF64(f64);

impl From<Decimal> for DecimalF64 {
    fn from(d: Decimal) -> Self {
        DecimalF64(d.to_f64().unwrap_or(0.0))
    }
}

#[derive(Serialize, ToSchema)]
pub struct CategoryBreakdown {
    parent_id: Option<Uuid>,
    categories: Vec<CategoryShare>,
    /// Spend not in any of the categories above (no product/tags yet, or only in the parent itself).
    other: f64,
    total: f64,
}

#[utoipa::path(get, path = "/stats/categories", tag = "stats", security(("bearer" = [])), params(CategoryParams),
    responses((status = 200, body = CategoryBreakdown)))]
async fn categories(State(state): State<AppState>, user: AuthUser, Query(p): Query<CategoryParams>) -> AppResult<Json<CategoryBreakdown>> {
    let (from, to) = Period { from: p.from, to: p.to }.resolve(11);
    let tz = state.cfg.timezone.name();
    let cte = category_split_cte().replace("{PERIOD}", PERIOD_FILTER);
    let categories: Vec<CategoryShare> = sqlx::query_as(AssertSqlSafe(format!(
        "{cte}
         SELECT t.id AS tag_id, t.slug, t.name_nb, t.name_en, sum(s.amount) AS total,
                EXISTS (SELECT 1 FROM tags c WHERE c.parent_id = t.id AND NOT c.is_attribute) AS has_children
         FROM split s JOIN tags t ON t.id = s.target GROUP BY t.id ORDER BY total DESC"
    )))
    .bind(user.id).bind(from).bind(to).bind(tz).bind(p.parent_id)
    .fetch_all(&state.db)
    .await?;
    let total: Option<Decimal> = sqlx::query_scalar(AssertSqlSafe(format!("{cte} SELECT sum(total_price) FROM scoped")))
        .bind(user.id).bind(from).bind(to).bind(tz).bind(p.parent_id)
        .fetch_one(&state.db)
        .await?;
    let total = f(total);
    let categorized: f64 = categories.iter().map(|c| c.total.0).sum();
    Ok(Json(CategoryBreakdown { parent_id: p.parent_id, categories, other: (total - categorized).max(0.0), total }))
}

// ------------------------------------------------------------------ product price history

#[derive(Serialize, ToSchema, sqlx::FromRow)]
pub struct PricePoint {
    receipt_id: Uuid,
    purchased_at: DateTime<Utc>,
    chain_id: Option<Uuid>,
    chain_name: Option<String>,
    store_name: Option<String>,
    variant_id: Option<Uuid>,
    variant_label: Option<String>,
    quantity: Decimal,
    quantity_unit: String,
    total_price: Decimal,
    discount: Decimal,
    price_per_unit: Option<Decimal>,
}

#[derive(Serialize, ToSchema)]
pub struct ProductPrices {
    product_id: Uuid,
    name: String,
    /// weight (NOK/kg) | volume (NOK/l) | piece (NOK/pcs)
    unit_kind: String,
    points: Vec<PricePoint>,
}

#[utoipa::path(get, path = "/stats/products/{id}/prices", tag = "stats", security(("bearer" = [])),
    params(("id" = Uuid, Path)), responses((status = 200, body = ProductPrices)))]
async fn product_prices(State(state): State<AppState>, user: AuthUser, Path(id): Path<Uuid>) -> AppResult<Json<ProductPrices>> {
    let (name, unit_kind): (String, String) = sqlx::query_as("SELECT name, unit_kind FROM products WHERE id = $1")
        .bind(id)
        .fetch_optional(&state.db)
        .await?
        .ok_or(AppError::NotFound)?;
    let points = sqlx::query_as(
        "SELECT r.id AS receipt_id, r.purchased_at, c.id AS chain_id, c.name AS chain_name, s.name AS store_name,
                l.variant_id, v.label AS variant_label, l.quantity, l.quantity_unit, l.total_price, l.discount, l.price_per_unit
         FROM receipt_lines l JOIN receipts r ON r.id = l.receipt_id
         LEFT JOIN stores s ON s.id = r.store_id LEFT JOIN chains c ON c.id = s.chain_id
         LEFT JOIN product_variants v ON v.id = l.variant_id
         WHERE l.product_id = $1 AND r.user_id = $2 AND r.purchased_at IS NOT NULL
         ORDER BY r.purchased_at",
    )
    .bind(id)
    .bind(user.id)
    .fetch_all(&state.db)
    .await?;
    Ok(Json(ProductPrices { product_id: id, name, unit_kind, points }))
}

// ------------------------------------------------------------------ inflation

#[derive(Deserialize, IntoParams)]
pub struct InflationParams {
    /// Only products in this category.
    tag_id: Option<Uuid>,
    from: Option<NaiveDate>,
    to: Option<NaiveDate>,
}

#[derive(Serialize, ToSchema)]
pub struct IndexPoint {
    month: String,
    index: f64,
    observations: usize,
}

#[derive(Serialize, ToSchema)]
pub struct PriceMover {
    product_id: Uuid,
    variant_id: Option<Uuid>,
    name: String,
    variant_label: Option<String>,
    unit_kind: String,
    first_month: String,
    first_price: f64,
    last_month: String,
    last_price: f64,
    change_pct: f64,
}

#[derive(Serialize, ToSchema)]
pub struct Inflation {
    /// Personal price index, 100 = first month.
    index: Vec<IndexPoint>,
    /// Change from first to last month in percent, if there is enough data.
    change_pct: Option<f64>,
    /// Items bought at least twice in different months, biggest increase first.
    movers: Vec<PriceMover>,
    /// Official consumer price index (SSB) for comparison; `None` if not downloaded or no counterpart.
    official: Option<OfficialComparison>,
}

#[derive(Serialize, ToSchema)]
pub struct OfficialPoint {
    month: String,
    /// Official index rebased to the personal index's scale (equal in the first shared month).
    index: Option<f64>,
}

#[derive(Serialize, ToSchema)]
pub struct PeriodChange {
    from_month: String,
    to_month: String,
    personal_pct: f64,
    official_pct: f64,
}

impl From<stats::PeriodChange> for PeriodChange {
    fn from(c: stats::PeriodChange) -> Self {
        PeriodChange { from_month: c.from_month, to_month: c.to_month, personal_pct: c.personal_pct, official_pct: c.official_pct }
    }
}

/// The official consumer price index from Statistics Norway (SSB) for the same products.
#[derive(Serialize, ToSchema)]
pub struct OfficialComparison {
    /// SSB consumption group (COICOP), e.g. "01" (food and non-alcoholic beverages) or "01.1.4.5" (cheese).
    code: String,
    label_nb: String,
    label_en: String,
    /// One point per month of the personal index.
    points: Vec<OfficialPoint>,
    /// Personal vs official change over the months both cover. `None` if there is too little data.
    change: Option<PeriodChange>,
    /// Latest month SSB has published.
    latest_month: Option<String>,
}

/// One row as loaded for the price index: an item's average price per unit in one month.
#[derive(sqlx::FromRow)]
struct PriceRow {
    month: String,
    product_id: Uuid,
    variant_id: Option<Uuid>,
    name: String,
    variant_label: Option<String>,
    unit_kind: String,
    price: Decimal,
    spend: Decimal,
}

impl PriceRow {
    /// Compare like with like: the same variant (pack size) where known, otherwise the product.
    fn key(&self) -> Uuid {
        self.variant_id.unwrap_or(self.product_id)
    }
    fn monthly(&self) -> stats::MonthlyPrice {
        stats::MonthlyPrice { month: self.month.clone(), key: self.key(), price: f(Some(self.price)), spend: f(Some(self.spend)) }
    }
}

async fn price_rows(state: &AppState, user_id: Uuid, from: NaiveDate, to: NaiveDate, tag_id: Option<Uuid>) -> AppResult<Vec<PriceRow>> {
    Ok(sqlx::query_as(AssertSqlSafe(format!(
        "WITH RECURSIVE sub AS (SELECT id FROM tags WHERE id = $5
                                UNION ALL SELECT t.id FROM tags t JOIN sub ON t.parent_id = sub.id)
         SELECT to_char(r.purchased_at AT TIME ZONE $4, 'YYYY-MM') AS month, l.product_id, l.variant_id,
                p.name, v.label AS variant_label, p.unit_kind,
                sum(l.total_price) / sum(l.normalized_amount) AS price, sum(l.total_price) AS spend
         FROM receipt_lines l JOIN receipts r ON r.id = l.receipt_id
         JOIN products p ON p.id = l.product_id LEFT JOIN product_variants v ON v.id = l.variant_id
         WHERE {PERIOD_FILTER} AND l.price_per_unit IS NOT NULL AND l.normalized_amount > 0
           AND ($5::uuid IS NULL OR EXISTS (SELECT 1 FROM product_tags pt WHERE pt.product_id = l.product_id
                                             AND pt.tag_id IN (SELECT id FROM sub)))
         GROUP BY 1, 2, 3, 4, 5, 6
         ORDER BY 1"
    )))
    .bind(user_id).bind(from).bind(to).bind(state.cfg.timezone.name()).bind(tag_id)
    .fetch_all(&state.db)
    .await?)
}

#[utoipa::path(get, path = "/stats/inflation", tag = "stats", security(("bearer" = [])), params(InflationParams),
    responses((status = 200, body = Inflation)))]
async fn inflation(State(state): State<AppState>, user: AuthUser, Query(p): Query<InflationParams>) -> AppResult<Json<Inflation>> {
    let (from, to) = Period { from: p.from, to: p.to }.resolve(23);
    let rows = price_rows(&state, user.id, from, to, p.tag_id).await?;

    let monthly: Vec<stats::MonthlyPrice> = rows.iter().map(PriceRow::monthly).collect();
    let raw_index = stats::price_index(&monthly);
    let official = official_comparison(&state, p.tag_id, &raw_index, from, to).await?;
    let index: Vec<IndexPoint> = raw_index
        .into_iter()
        .map(|p| IndexPoint { month: p.month, index: p.index, observations: p.observations })
        .collect();
    let compared: usize = index.iter().map(|p| p.observations).sum();
    let change_pct = match (index.first(), index.last()) {
        (Some(a), Some(b)) if compared > 0 && index.len() > 1 => Some((b.index / a.index - 1.0) * 100.0),
        _ => None,
    };

    // First and last month per item.
    let mut first_last: HashMap<Uuid, (&PriceRow, &PriceRow)> = HashMap::new();
    for r in &rows {
        first_last.entry(r.key()).and_modify(|e| e.1 = r).or_insert((r, r));
    }
    let mut movers: Vec<PriceMover> = first_last
        .into_values()
        .filter(|(a, b)| a.month != b.month)
        .map(|(a, b)| {
            let (fp, lp) = (f(Some(a.price)), f(Some(b.price)));
            PriceMover {
                product_id: a.product_id,
                variant_id: a.variant_id,
                name: a.name.clone(),
                variant_label: a.variant_label.clone(),
                unit_kind: a.unit_kind.clone(),
                first_month: a.month.clone(),
                first_price: fp,
                last_month: b.month.clone(),
                last_price: lp,
                change_pct: if fp > 0.0 { (lp / fp - 1.0) * 100.0 } else { 0.0 },
            }
        })
        .collect();
    movers.sort_by(|a, b| b.change_pct.total_cmp(&a.change_pct));
    Ok(Json(Inflation { index, change_pct, movers, official }))
}

async fn official_comparison(
    state: &AppState,
    tag_id: Option<Uuid>,
    index: &[stats::IndexPoint],
    from: NaiveDate,
    to: NaiveDate,
) -> AppResult<Option<OfficialComparison>> {
    if index.is_empty() {
        return Ok(None);
    }
    let Some(group) = ssb::group_for_tag(&state.db, tag_id).await? else { return Ok(None) };
    let values = ssb::values(&state.db, std::slice::from_ref(&group.code), from, to).await?;
    let Some(series) = values.get(&group.code) else { return Ok(None) };
    // Rebase so both lines start together in the first month they share.
    let scale = index
        .iter()
        .find_map(|p| series.get(&p.month).map(|o| p.index / o))
        .unwrap_or(1.0);
    let points = index
        .iter()
        .map(|p| OfficialPoint { month: p.month.clone(), index: series.get(&p.month).map(|o| o * scale) })
        .collect();
    Ok(Some(OfficialComparison {
        code: group.code,
        label_nb: group.label_nb,
        label_en: group.label_en,
        points,
        change: stats::period_change(index, series).map(Into::into),
        latest_month: ssb::latest_month(&state.db).await?,
    }))
}

#[derive(Serialize, ToSchema)]
pub struct CategoryInflation {
    tag_id: Uuid,
    slug: String,
    name_nb: String,
    name_en: String,
    ssb_code: String,
    ssb_label_nb: String,
    ssb_label_en: String,
    change: PeriodChange,
    /// Purchases compared with an earlier purchase of the same item, within the compared months.
    /// Few observations = unreliable.
    observations: usize,
    spend: f64,
}

#[derive(Serialize, ToSchema)]
pub struct InflationByCategory {
    /// Latest month SSB has published; `None` if no official data has been downloaded.
    latest_official_month: Option<String>,
    /// Categories with an SSB counterpart and enough data, most spent on first.
    categories: Vec<CategoryInflation>,
}

#[utoipa::path(get, path = "/stats/inflation/categories", tag = "stats", security(("bearer" = [])), params(Period),
    responses((status = 200, body = InflationByCategory)))]
async fn inflation_by_category(State(state): State<AppState>, user: AuthUser, Query(p): Query<Period>) -> AppResult<Json<InflationByCategory>> {
    let (from, to) = p.resolve(23);
    let latest_official_month = ssb::latest_month(&state.db).await?;
    if latest_official_month.is_none() {
        return Ok(Json(InflationByCategory { latest_official_month, categories: vec![] }));
    }
    let rows = price_rows(&state, user.id, from, to, None).await?;

    // Every tag with an SSB code that applies to each product (its own tags and their ancestors).
    let product_tags: Vec<(Uuid, Uuid)> = sqlx::query_as(
        "WITH RECURSIVE up AS (
             SELECT pt.product_id, t.id, t.parent_id, t.ssb_code FROM product_tags pt JOIN tags t ON t.id = pt.tag_id
             UNION
             SELECT up.product_id, t.id, t.parent_id, t.ssb_code FROM up JOIN tags t ON t.id = up.parent_id)
         SELECT DISTINCT product_id, id FROM up WHERE ssb_code IS NOT NULL",
    )
    .fetch_all(&state.db)
    .await?;
    let mut by_tag: HashMap<Uuid, BTreeSet<Uuid>> = HashMap::new();
    for (product, tag) in product_tags {
        by_tag.entry(tag).or_default().insert(product);
    }

    #[derive(sqlx::FromRow)]
    struct TagRow {
        id: Uuid,
        slug: String,
        name_nb: String,
        name_en: String,
        ssb_code: String,
        label_nb: String,
        label_en: String,
    }
    let tags: Vec<TagRow> = sqlx::query_as(
        "SELECT t.id, t.slug, t.name_nb, t.name_en, t.ssb_code, g.label_nb, g.label_en
         FROM tags t JOIN official_cpi_groups g ON g.code = t.ssb_code",
    )
    .fetch_all(&state.db)
    .await?;
    let codes: Vec<String> = tags.iter().map(|t| t.ssb_code.clone()).collect();
    let official = ssb::values(&state.db, &codes, from, to).await?;

    let mut categories = Vec::new();
    for tag in tags {
        let (Some(products), Some(series)) = (by_tag.get(&tag.id), official.get(&tag.ssb_code)) else { continue };
        let rows: Vec<&PriceRow> = rows.iter().filter(|r| products.contains(&r.product_id)).collect();
        let monthly: Vec<stats::MonthlyPrice> = rows.iter().map(|r| r.monthly()).collect();
        let index = stats::price_index(&monthly);
        let Some(change) = stats::period_change(&index, series) else { continue };
        let observations = index
            .iter()
            .filter(|p| p.month > change.from_month && p.month <= change.to_month)
            .map(|p| p.observations)
            .sum();
        let spend = rows.iter().map(|r| f(Some(r.spend))).sum();
        categories.push(CategoryInflation {
            tag_id: tag.id,
            slug: tag.slug,
            name_nb: tag.name_nb,
            name_en: tag.name_en,
            ssb_code: tag.ssb_code,
            ssb_label_nb: tag.label_nb,
            ssb_label_en: tag.label_en,
            change: change.into(),
            observations,
            spend,
        });
    }
    categories.sort_by(|a, b| b.spend.total_cmp(&a.spend));
    Ok(Json(InflationByCategory { latest_official_month, categories }))
}

// ------------------------------------------------------------------ chain comparison

#[derive(Deserialize, IntoParams)]
pub struct CompareParams {
    chain_a: Uuid,
    chain_b: Uuid,
    /// Default: last 6 months. Prices drift, so a short window compares like with like.
    from: Option<NaiveDate>,
    to: Option<NaiveDate>,
}

#[derive(Serialize, ToSchema)]
pub struct ComparedItem {
    product_id: Uuid,
    variant_id: Option<Uuid>,
    name: String,
    variant_label: Option<String>,
    unit_kind: String,
    /// Median price per kg / l / piece at chain A.
    price_a: f64,
    price_b: f64,
    purchases_a: i64,
    purchases_b: i64,
    /// Positive = more expensive at B.
    diff_pct: f64,
}

#[derive(Serialize, ToSchema)]
pub struct ChainComparison {
    chain_a: String,
    chain_b: String,
    from: NaiveDate,
    to: NaiveDate,
    /// Typical price difference for a basket of the compared items (geometric mean). Positive = B is more expensive.
    basket_diff_pct: Option<f64>,
    items: Vec<ComparedItem>,
    /// Products bought at only one of the chains in the period (not comparable).
    only_a: i64,
    only_b: i64,
}

#[utoipa::path(get, path = "/stats/compare", tag = "stats", security(("bearer" = [])), params(CompareParams),
    responses((status = 200, body = ChainComparison)))]
async fn compare_chains(State(state): State<AppState>, user: AuthUser, Query(p): Query<CompareParams>) -> AppResult<Json<ChainComparison>> {
    let (from, to) = Period { from: p.from, to: p.to }.resolve(5);
    let tz = state.cfg.timezone.name();
    let names: Vec<(Uuid, String)> = sqlx::query_as("SELECT id, name FROM chains WHERE id = ANY($1)")
        .bind([p.chain_a, p.chain_b])
        .fetch_all(&state.db)
        .await?;
    let name_of = |id: Uuid| names.iter().find(|(i, _)| *i == id).map(|(_, n)| n.clone()).ok_or(AppError::NotFound);
    let (chain_a, chain_b) = (name_of(p.chain_a)?, name_of(p.chain_b)?);

    #[derive(sqlx::FromRow)]
    struct Row {
        product_id: Uuid,
        variant_id: Option<Uuid>,
        name: String,
        variant_label: Option<String>,
        unit_kind: String,
        chain_id: Uuid,
        median: f64,
        n: i64,
    }
    let rows: Vec<Row> = sqlx::query_as(AssertSqlSafe(format!(
        "SELECT l.product_id, l.variant_id, p.name, v.label AS variant_label, p.unit_kind, s.chain_id,
                percentile_cont(0.5) WITHIN GROUP (ORDER BY l.price_per_unit::float8) AS median, count(*) AS n
         FROM receipt_lines l JOIN receipts r ON r.id = l.receipt_id JOIN stores s ON s.id = r.store_id
         JOIN products p ON p.id = l.product_id LEFT JOIN product_variants v ON v.id = l.variant_id
         WHERE {PERIOD_FILTER} AND s.chain_id = ANY($5) AND l.price_per_unit IS NOT NULL
         GROUP BY 1, 2, 3, 4, 5, 6"
    )))
    .bind(user.id).bind(from).bind(to).bind(tz).bind([p.chain_a, p.chain_b])
    .fetch_all(&state.db)
    .await?;

    let key = |r: &Row| (r.product_id, r.variant_id);
    let a: HashMap<_, &Row> = rows.iter().filter(|r| r.chain_id == p.chain_a).map(|r| (key(r), r)).collect();
    let b: HashMap<_, &Row> = rows.iter().filter(|r| r.chain_id == p.chain_b).map(|r| (key(r), r)).collect();
    let keys_a: BTreeSet<_> = a.keys().copied().collect();
    let keys_b: BTreeSet<_> = b.keys().copied().collect();

    let mut items: Vec<ComparedItem> = keys_a
        .intersection(&keys_b)
        .map(|k| {
            let (ra, rb) = (a[k], b[k]);
            ComparedItem {
                product_id: ra.product_id,
                variant_id: ra.variant_id,
                name: ra.name.clone(),
                variant_label: ra.variant_label.clone(),
                unit_kind: ra.unit_kind.clone(),
                price_a: ra.median,
                price_b: rb.median,
                purchases_a: ra.n,
                purchases_b: rb.n,
                diff_pct: if ra.median > 0.0 { (rb.median / ra.median - 1.0) * 100.0 } else { 0.0 },
            }
        })
        .collect();
    items.sort_by(|x, y| y.diff_pct.abs().total_cmp(&x.diff_pct.abs()));
    let basket_diff_pct = stats::basket_difference_pct(&items.iter().map(|i| (i.price_a, i.price_b)).collect::<Vec<_>>());

    Ok(Json(ChainComparison {
        chain_a,
        chain_b,
        from,
        to,
        basket_diff_pct,
        only_a: keys_a.difference(&keys_b).count() as i64,
        only_b: keys_b.difference(&keys_a).count() as i64,
        items,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn months_without_gaps() {
        let m = month_range(NaiveDate::from_ymd_opt(2025, 11, 15).unwrap(), NaiveDate::from_ymd_opt(2026, 2, 1).unwrap());
        assert_eq!(m, vec!["2025-11", "2025-12", "2026-01"]);
    }
}
