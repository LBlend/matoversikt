//! Review queue: lines the pipeline wasn't sure about, and receipts with problems.

use sqlx::AssertSqlSafe;
use axum::{
    Json,
    extract::{Path, State},
};
use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use sqlx::types::Json as SqlJson;
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};
use uuid::Uuid;

use super::receipts::{LINE_SELECT, ReceiptLine, line_receipt};
use crate::{
    AppState,
    auth::AuthUser,
    catalog::{self, UnitKind},
    error::{AppError, AppResult},
    pipeline,
};

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new().routes(routes!(review_queue)).routes(routes!(resolve_line))
}

#[derive(Serialize, Deserialize, ToSchema, Clone)]
pub struct VariantBrief {
    id: Uuid,
    label: String,
    size_value: Option<Decimal>,
}

#[derive(Serialize, ToSchema, sqlx::FromRow)]
pub struct ProductCandidate {
    id: Uuid,
    name: String,
    brand: Option<String>,
    unit_kind: String,
    #[schema(value_type = Vec<VariantBrief>)]
    variants: SqlJson<Vec<VariantBrief>>,
}

#[derive(Serialize, ToSchema)]
pub struct ReviewLine {
    #[serde(flatten)]
    line: ReceiptLine,
    receipt_id: Uuid,
    purchased_at: Option<DateTime<Utc>>,
    store_name: Option<String>,
    chain_name: Option<String>,
    /// Existing products that look similar, for one-click linking.
    candidates: Vec<ProductCandidate>,
}

#[derive(Serialize, ToSchema, sqlx::FromRow)]
pub struct ReviewReceipt {
    id: Uuid,
    status: String,
    purchased_at: Option<DateTime<Utc>>,
    total: Option<Decimal>,
    line_sum: Option<Decimal>,
    store_name: Option<String>,
    /// sum_mismatch | missing_date | missing_store | missing_total | no_lines
    review_notes: Vec<String>,
    error: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct ReviewQueue {
    lines: Vec<ReviewLine>,
    receipts: Vec<ReviewReceipt>,
}

pub async fn candidates_for(db: &sqlx::PgPool, text: &str, limit: i64) -> sqlx::Result<Vec<ProductCandidate>> {
    sqlx::query_as(
        "SELECT p.id, p.name, p.brand, p.unit_kind,
                coalesce((SELECT json_agg(json_build_object('id', v.id, 'label', v.label, 'size_value', v.size_value)
                                          ORDER BY v.size_value NULLS FIRST)
                          FROM product_variants v WHERE v.product_id = p.id), '[]'::json) AS variants
         FROM products p
         WHERE word_similarity(lower($1), lower(coalesce(p.brand || ' ', '') || p.name)) > 0.25
            OR word_similarity(lower(p.name), lower($1)) > 0.3
         ORDER BY greatest(word_similarity(lower($1), lower(coalesce(p.brand || ' ', '') || p.name)),
                           word_similarity(lower(p.name), lower($1))) DESC
         LIMIT $2",
    )
    .bind(text)
    .bind(limit)
    .fetch_all(db)
    .await
}

#[utoipa::path(get, path = "/review", tag = "review", security(("bearer" = [])),
    responses((status = 200, body = ReviewQueue)))]
async fn review_queue(State(state): State<AppState>, user: AuthUser) -> AppResult<Json<ReviewQueue>> {
    let db = &state.db;
    #[derive(sqlx::FromRow)]
    struct Ctx {
        id: Uuid,
        receipt_id: Uuid,
        purchased_at: Option<DateTime<Utc>>,
        store_name: Option<String>,
        chain_name: Option<String>,
    }
    let ctx: Vec<Ctx> = sqlx::query_as(
        "SELECT l.id, r.id AS receipt_id, r.purchased_at, s.name AS store_name, c.name AS chain_name
         FROM receipt_lines l JOIN receipts r ON r.id = l.receipt_id
         LEFT JOIN stores s ON s.id = r.store_id LEFT JOIN chains c ON c.id = s.chain_id
         WHERE r.user_id = $1 AND l.needs_review AND r.status IN ('needs_review', 'done')
         ORDER BY r.purchased_at DESC NULLS LAST, l.line_no
         LIMIT 200",
    )
    .bind(user.id)
    .fetch_all(db)
    .await?;

    let mut lines = Vec::with_capacity(ctx.len());
    for c in ctx {
        let line: ReceiptLine = sqlx::query_as(AssertSqlSafe(format!("{LINE_SELECT} WHERE l.id = $1"))).bind(c.id).fetch_one(db).await?;
        let search = line
            .suggestion
            .as_ref()
            .and_then(|s| s.get("product_name"))
            .and_then(|v| v.as_str())
            .map(|n| format!("{n} {}", line.raw_text))
            .unwrap_or_else(|| line.raw_text.clone());
        let candidates = candidates_for(db, &search, 5).await?;
        lines.push(ReviewLine {
            line,
            receipt_id: c.receipt_id,
            purchased_at: c.purchased_at,
            store_name: c.store_name,
            chain_name: c.chain_name,
            candidates,
        });
    }

    let receipts: Vec<ReviewReceipt> = sqlx::query_as(
        "SELECT r.id, r.status, r.purchased_at, r.total,
                (SELECT sum(total_price) FROM receipt_lines l WHERE l.receipt_id = r.id) AS line_sum,
                s.name AS store_name, r.review_notes, r.error
         FROM receipts r LEFT JOIN stores s ON s.id = r.store_id
         WHERE r.user_id = $1 AND (cardinality(r.review_notes) > 0 OR r.status = 'failed')
         ORDER BY r.created_at DESC LIMIT 100",
    )
    .bind(user.id)
    .fetch_all(db)
    .await?;

    Ok(Json(ReviewQueue { lines, receipts }))
}

#[derive(Deserialize, ToSchema)]
pub struct NewProduct {
    name: String,
    brand: Option<String>,
    unit_kind: UnitKind,
    #[serde(default)]
    tag_ids: Vec<Uuid>,
}

#[derive(Deserialize, ToSchema)]
pub struct ResolveLine {
    /// Link to this existing product...
    product_id: Option<Uuid>,
    /// ...or create a new one.
    new_product: Option<NewProduct>,
    /// Package size, e.g. 700 + "g". Leave empty if sold loose or unknown.
    pack_size: Option<f64>,
    /// g | kg | ml | cl | dl | l | pcs
    pack_unit: Option<String>,
    /// Weighed at checkout / sold loose.
    #[serde(default)]
    sold_loose: bool,
    /// Not a product (fee, rounding, ...): just clear the review flag.
    #[serde(default)]
    not_a_product: bool,
    /// Remember this answer for the same text at the same chain. Default true.
    #[serde(default = "yes")]
    remember: bool,
    /// Also resolve other open lines with the same text at the same chain. Default true.
    #[serde(default = "yes")]
    apply_to_similar: bool,
}

fn yes() -> bool {
    true
}

#[derive(Serialize, ToSchema)]
pub struct ResolveResult {
    line: ReceiptLine,
    /// Number of other lines resolved with the same answer.
    also_resolved: i64,
}

/// Answer a review question for a line: which product it is and what size.
#[utoipa::path(post, path = "/lines/{id}/resolve", tag = "review", security(("bearer" = [])),
    params(("id" = Uuid, Path)), request_body = ResolveLine, responses((status = 200, body = ResolveResult)))]
async fn resolve_line(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Json(b): Json<ResolveLine>,
) -> AppResult<Json<ResolveResult>> {
    let db = &state.db;
    let receipt_id = line_receipt(db, id, user.id).await?;

    if b.not_a_product {
        sqlx::query(
            "UPDATE receipt_lines SET needs_review = FALSE, review_reason = NULL, product_id = NULL, variant_id = NULL,
                 price_per_unit = NULL, normalized_amount = NULL, match_source = 'user' WHERE id = $1",
        )
        .bind(id)
        .execute(db)
        .await?;
        pipeline::refresh_status(db, receipt_id).await?;
        let line = sqlx::query_as(AssertSqlSafe(format!("{LINE_SELECT} WHERE l.id = $1"))).bind(id).fetch_one(db).await?;
        return Ok(Json(ResolveResult { line, also_resolved: 0 }));
    }

    let (raw_text, quantity_unit, chain_id): (String, String, Option<Uuid>) = sqlx::query_as(
        "SELECT l.raw_text, l.quantity_unit, s.chain_id FROM receipt_lines l JOIN receipts r ON r.id = l.receipt_id
         LEFT JOIN stores s ON s.id = r.store_id WHERE l.id = $1",
    )
    .bind(id)
    .fetch_one(db)
    .await?;

    let mut tx = db.begin().await?;
    let product_id = match (b.product_id, &b.new_product) {
        (Some(pid), _) => pid,
        (None, Some(np)) => {
            let name = np.name.trim();
            if name.is_empty() {
                return Err(AppError::bad_request("invalid_name", "product name is required"));
            }
            let brand = np.brand.as_deref().map(str::trim).filter(|s| !s.is_empty());
            let pid = catalog::find_or_create_product(&mut tx, name, brand, np.unit_kind, &[]).await?;
            sqlx::query("INSERT INTO product_tags (product_id, tag_id) SELECT $1, unnest($2::uuid[]) ON CONFLICT DO NOTHING")
                .bind(pid)
                .bind(&np.tag_ids)
                .execute(&mut *tx)
                .await?;
            pid
        }
        (None, None) => return Err(AppError::bad_request("missing_product", "choose or create a product")),
    };
    let kind: String = sqlx::query_scalar("SELECT unit_kind FROM products WHERE id = $1")
        .bind(product_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(AppError::NotFound)?;
    let kind = UnitKind::parse(&kind).unwrap_or(UnitKind::Piece);

    let size: Option<Option<Decimal>> = if b.sold_loose || quantity_unit != "pcs" {
        Some(None)
    } else if let (Some(v), Some(u)) = (b.pack_size, b.pack_unit.as_deref()) {
        let (size, k) = catalog::to_base_size(v, u)
            .ok_or_else(|| AppError::bad_request("invalid_size", "invalid package size"))?;
        if k != kind {
            return Err(AppError::bad_request(
                "size_unit_mismatch",
                format!("product is compared per {}, size given in {u}", kind.base_unit()),
            ));
        }
        Some(Some(size))
    } else if kind == UnitKind::Piece {
        Some(Some(Decimal::ONE))
    } else {
        None
    };
    let variant_id = match size {
        Some(s) => Some(catalog::find_or_create_variant(&mut tx, product_id, s).await?),
        None => None,
    };

    catalog::link_line(&mut tx, id, product_id, variant_id, "user", 1.0).await?;
    if b.remember
        && let Some(v) = variant_id
    {
        catalog::remember_mapping(&mut tx, chain_id, &raw_text, v, true).await?;
    }

    let mut also_resolved = 0;
    let mut touched = vec![receipt_id];
    if b.apply_to_similar {
        let others: Vec<(Uuid, Uuid)> = sqlx::query_as(
            "SELECT l.id, r.id FROM receipt_lines l JOIN receipts r ON r.id = l.receipt_id
             LEFT JOIN stores s ON s.id = r.store_id
             WHERE r.user_id = $1 AND l.needs_review AND l.id <> $2
               AND lower(regexp_replace(trim(l.raw_text), '\\s+', ' ', 'g')) = $3
               AND s.chain_id IS NOT DISTINCT FROM $4 AND l.quantity_unit = $5",
        )
        .bind(user.id)
        .bind(id)
        .bind(catalog::normalize_key(&raw_text))
        .bind(chain_id)
        .bind(&quantity_unit)
        .fetch_all(&mut *tx)
        .await?;
        for (line_id, rid) in others {
            catalog::link_line(&mut tx, line_id, product_id, variant_id, "user", 1.0).await?;
            touched.push(rid);
            also_resolved += 1;
        }
    }
    tx.commit().await?;

    touched.sort();
    touched.dedup();
    for rid in touched {
        pipeline::refresh_status(db, rid).await?;
    }
    let line = sqlx::query_as(AssertSqlSafe(format!("{LINE_SELECT} WHERE l.id = $1"))).bind(id).fetch_one(db).await?;
    Ok(Json(ResolveResult { line, also_resolved }))
}
