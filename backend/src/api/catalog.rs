//! Products, tags, chains and stores. The catalogue is shared between users; purchase numbers
//! shown here are for the requesting user only.

use sqlx::AssertSqlSafe;
use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
};
use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use sqlx::types::Json as SqlJson;
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::{router::OpenApiRouter, routes};
use uuid::Uuid;

use crate::{
    AppState,
    auth::AuthUser,
    catalog::{self, UnitKind},
    error::{AppError, AppResult},
};

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_products, create_product))
        .routes(routes!(get_product, update_product, delete_product))
        .routes(routes!(merge_product))
        .routes(routes!(add_variant))
        .routes(routes!(list_tags, create_tag))
        .routes(routes!(update_tag, delete_tag))
        .routes(routes!(list_chains, create_chain))
        .routes(routes!(update_chain))
        .routes(routes!(list_stores))
        .routes(routes!(update_store))
}

/// SQL fragment: all tag ids under (and including) the tag `$n`.
fn tag_subtree(param: &str) -> String {
    format!(
        "WITH RECURSIVE sub AS (SELECT id FROM tags WHERE id = {param}
                                UNION ALL SELECT t.id FROM tags t JOIN sub ON t.parent_id = sub.id)
         SELECT id FROM sub"
    )
}

// ------------------------------------------------------------------ products

#[derive(Serialize, Deserialize, ToSchema, Clone)]
pub struct TagRef {
    id: Uuid,
    slug: String,
    name_nb: String,
    name_en: String,
}

#[derive(Serialize, ToSchema, sqlx::FromRow)]
pub struct ProductSummary {
    id: Uuid,
    name: String,
    brand: Option<String>,
    /// weight | volume | piece
    unit_kind: String,
    #[schema(value_type = Vec<TagRef>)]
    tags: SqlJson<Vec<TagRef>>,
    variant_count: i64,
    /// Number of receipt lines (this user).
    purchase_count: i64,
    last_purchased_at: Option<DateTime<Utc>>,
    /// Most recent price per kg / l / piece.
    last_price_per_unit: Option<Decimal>,
}

#[derive(Serialize, ToSchema)]
pub struct ProductPage {
    items: Vec<ProductSummary>,
    total: i64,
}

#[derive(Deserialize, IntoParams)]
pub struct ProductQuery {
    /// Free text: matches product name, brand and tag names (nb + en), e.g. "ost" or "cheese".
    q: Option<String>,
    /// Only products with this tag or any tag below it.
    tag_id: Option<Uuid>,
    /// Only products this user has bought.
    #[serde(default)]
    purchased_only: bool,
    limit: Option<i64>,
    offset: Option<i64>,
}

const PRODUCT_SUMMARY_SELECT: &str = "
    SELECT p.id, p.name, p.brand, p.unit_kind,
           coalesce((SELECT json_agg(json_build_object('id', t.id, 'slug', t.slug, 'name_nb', t.name_nb, 'name_en', t.name_en)
                                     ORDER BY t.slug)
                     FROM product_tags pt JOIN tags t ON t.id = pt.tag_id WHERE pt.product_id = p.id), '[]'::json) AS tags,
           (SELECT count(*) FROM product_variants v WHERE v.product_id = p.id) AS variant_count,
           coalesce(u.purchase_count, 0) AS purchase_count, u.last_purchased_at,
           (SELECT l.price_per_unit FROM receipt_lines l JOIN receipts r ON r.id = l.receipt_id
             WHERE l.product_id = p.id AND r.user_id = $1 AND l.price_per_unit IS NOT NULL
             ORDER BY r.purchased_at DESC NULLS LAST LIMIT 1) AS last_price_per_unit
    FROM products p
    LEFT JOIN LATERAL (
        SELECT count(*) AS purchase_count, max(r.purchased_at) AS last_purchased_at
        FROM receipt_lines l JOIN receipts r ON r.id = l.receipt_id
        WHERE l.product_id = p.id AND r.user_id = $1
    ) u ON TRUE";

#[utoipa::path(get, path = "/products", tag = "catalog", security(("bearer" = [])), params(ProductQuery),
    responses((status = 200, body = ProductPage)))]
async fn list_products(
    State(state): State<AppState>,
    user: AuthUser,
    Query(q): Query<ProductQuery>,
) -> AppResult<Json<ProductPage>> {
    let text = q.q.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let pattern = text.map(|t| format!("%{}%", t.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")));
    let filter = format!(
        "WHERE ($2::text IS NULL
                OR p.name ILIKE $3 OR p.brand ILIKE $3
                OR word_similarity(lower($2), lower(coalesce(p.brand || ' ', '') || p.name)) > 0.4
                OR EXISTS (
                    WITH RECURSIVE anc AS (
                        SELECT t.id, t.parent_id, t.name_nb, t.name_en FROM product_tags pt JOIN tags t ON t.id = pt.tag_id
                        WHERE pt.product_id = p.id
                        UNION ALL
                        SELECT t.id, t.parent_id, t.name_nb, t.name_en FROM tags t JOIN anc ON anc.parent_id = t.id)
                    SELECT 1 FROM anc WHERE anc.name_nb ILIKE $3 OR anc.name_en ILIKE $3))
           AND ($4::uuid IS NULL OR EXISTS (SELECT 1 FROM product_tags pt WHERE pt.product_id = p.id
                                             AND pt.tag_id IN ({})))
           AND (NOT $5 OR coalesce(u.purchase_count, 0) > 0)",
        tag_subtree("$4")
    );
    let items: Vec<ProductSummary> = sqlx::query_as(AssertSqlSafe(format!(
        "{PRODUCT_SUMMARY_SELECT} {filter}
         ORDER BY coalesce(u.purchase_count, 0) DESC, p.name LIMIT $6 OFFSET $7"
    )))
    .bind(user.id)
    .bind(text)
    .bind(&pattern)
    .bind(q.tag_id)
    .bind(q.purchased_only)
    .bind(q.limit.unwrap_or(50).clamp(1, 500))
    .bind(q.offset.unwrap_or(0).max(0))
    .fetch_all(&state.db)
    .await?;
    let total: i64 = sqlx::query_scalar(AssertSqlSafe(format!(
        "SELECT count(*) FROM products p
         LEFT JOIN LATERAL (SELECT count(*) AS purchase_count FROM receipt_lines l JOIN receipts r ON r.id = l.receipt_id
                            WHERE l.product_id = p.id AND r.user_id = $1) u ON TRUE
         {filter}"
    )))
    .bind(user.id)
    .bind(text)
    .bind(&pattern)
    .bind(q.tag_id)
    .bind(q.purchased_only)
    .fetch_one(&state.db)
    .await?;
    Ok(Json(ProductPage { items, total }))
}

#[derive(Serialize, ToSchema, sqlx::FromRow)]
pub struct Variant {
    id: Uuid,
    label: String,
    /// In kg / l / pcs. Null = sold loose.
    size_value: Option<Decimal>,
    ean: Option<String>,
    purchase_count: i64,
}

#[derive(Serialize, ToSchema)]
pub struct ProductDetail {
    #[serde(flatten)]
    summary: ProductSummary,
    variants: Vec<Variant>,
    /// Receipt texts that map to this product.
    aliases: Vec<String>,
}

async fn load_product(db: &sqlx::PgPool, id: Uuid, user_id: Uuid) -> AppResult<ProductDetail> {
    let summary: ProductSummary = sqlx::query_as(AssertSqlSafe(format!("{PRODUCT_SUMMARY_SELECT} WHERE p.id = $2")))
        .bind(user_id)
        .bind(id)
        .fetch_optional(db)
        .await?
        .ok_or(AppError::NotFound)?;
    let variants = sqlx::query_as(
        "SELECT v.id, v.label, v.size_value, v.ean,
                (SELECT count(*) FROM receipt_lines l JOIN receipts r ON r.id = l.receipt_id
                  WHERE l.variant_id = v.id AND r.user_id = $2) AS purchase_count
         FROM product_variants v WHERE v.product_id = $1 ORDER BY v.size_value NULLS FIRST",
    )
    .bind(id)
    .bind(user_id)
    .fetch_all(db)
    .await?;
    let aliases = sqlx::query_scalar(
        "SELECT DISTINCT m.raw_key FROM line_mappings m JOIN product_variants v ON v.id = m.variant_id
         WHERE v.product_id = $1 ORDER BY 1 LIMIT 50",
    )
    .bind(id)
    .fetch_all(db)
    .await?;
    Ok(ProductDetail { summary, variants, aliases })
}

#[utoipa::path(get, path = "/products/{id}", tag = "catalog", security(("bearer" = [])),
    params(("id" = Uuid, Path)), responses((status = 200, body = ProductDetail)))]
async fn get_product(State(state): State<AppState>, user: AuthUser, Path(id): Path<Uuid>) -> AppResult<Json<ProductDetail>> {
    Ok(Json(load_product(&state.db, id, user.id).await?))
}

#[derive(Deserialize, ToSchema)]
pub struct ProductInput {
    name: String,
    brand: Option<String>,
    unit_kind: UnitKind,
    #[serde(default)]
    tag_ids: Vec<Uuid>,
}

#[utoipa::path(post, path = "/products", tag = "catalog", security(("bearer" = [])), request_body = ProductInput,
    responses((status = 200, body = ProductDetail)))]
async fn create_product(State(state): State<AppState>, user: AuthUser, Json(b): Json<ProductInput>) -> AppResult<Json<ProductDetail>> {
    let name = b.name.trim();
    if name.is_empty() {
        return Err(AppError::bad_request("invalid_name", "name is required"));
    }
    let mut tx = state.db.begin().await?;
    let id = catalog::find_or_create_product(&mut tx, name, b.brand.as_deref().filter(|s| !s.trim().is_empty()), b.unit_kind, &[]).await?;
    sqlx::query("INSERT INTO product_tags (product_id, tag_id) SELECT $1, unnest($2::uuid[]) ON CONFLICT DO NOTHING")
        .bind(id)
        .bind(&b.tag_ids)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Json(load_product(&state.db, id, user.id).await?))
}

#[derive(Deserialize, ToSchema)]
pub struct ProductUpdate {
    name: Option<String>,
    brand: Option<String>,
    /// Changing this recomputes unit prices of existing purchases.
    unit_kind: Option<UnitKind>,
    /// Replaces all tags.
    tag_ids: Option<Vec<Uuid>>,
}

#[utoipa::path(patch, path = "/products/{id}", tag = "catalog", security(("bearer" = [])),
    params(("id" = Uuid, Path)), request_body = ProductUpdate, responses((status = 200, body = ProductDetail)))]
async fn update_product(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Json(b): Json<ProductUpdate>,
) -> AppResult<Json<ProductDetail>> {
    let mut tx = state.db.begin().await?;
    if let Some(name) = b.name.as_deref().map(str::trim) {
        if name.is_empty() {
            return Err(AppError::bad_request("invalid_name", "name is required"));
        }
        sqlx::query("UPDATE products SET name = $2 WHERE id = $1").bind(id).bind(name).execute(&mut *tx).await?;
    }
    if let Some(brand) = &b.brand {
        let brand = Some(brand.trim()).filter(|s| !s.is_empty());
        sqlx::query("UPDATE products SET brand = $2 WHERE id = $1").bind(id).bind(brand).execute(&mut *tx).await?;
    }
    if let Some(tags) = &b.tag_ids {
        sqlx::query("DELETE FROM product_tags WHERE product_id = $1").bind(id).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO product_tags (product_id, tag_id) SELECT $1, unnest($2::uuid[]) ON CONFLICT DO NOTHING")
            .bind(id)
            .bind(tags)
            .execute(&mut *tx)
            .await?;
    }
    if let Some(kind) = b.unit_kind {
        sqlx::query("UPDATE products SET unit_kind = $2 WHERE id = $1").bind(id).bind(kind.as_str()).execute(&mut *tx).await?;
        relink_product_lines(&mut tx, id).await?;
    }
    tx.commit().await?;
    Ok(Json(load_product(&state.db, id, user.id).await?))
}

/// Recomputes unit prices for all lines of a product (after unit kind / variant changes).
async fn relink_product_lines(tx: &mut sqlx::PgConnection, product_id: Uuid) -> sqlx::Result<()> {
    type LineRow = (Uuid, Option<Uuid>, Option<String>, Option<f32>, bool, Option<String>);
    let lines: Vec<LineRow> = sqlx::query_as(
        "SELECT id, variant_id, match_source, match_confidence, needs_review, review_reason FROM receipt_lines WHERE product_id = $1",
    )
    .bind(product_id)
    .fetch_all(&mut *tx)
    .await?;
    for (line_id, variant_id, source, conf, needs_review, reason) in lines {
        catalog::link_line(tx, line_id, product_id, variant_id, source.as_deref().unwrap_or("user"), conf.unwrap_or(1.0)).await?;
        if needs_review {
            sqlx::query("UPDATE receipt_lines SET needs_review = TRUE, review_reason = $2 WHERE id = $1")
                .bind(line_id)
                .bind(reason)
                .execute(&mut *tx)
                .await?;
        }
    }
    Ok(())
}

#[utoipa::path(delete, path = "/products/{id}", tag = "catalog", security(("bearer" = [])),
    params(("id" = Uuid, Path)), responses((status = 204), (status = 409, body = crate::error::ErrorBody)))]
async fn delete_product(State(state): State<AppState>, _user: AuthUser, Path(id): Path<Uuid>) -> AppResult<StatusCode> {
    let used: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM receipt_lines WHERE product_id = $1)")
        .bind(id)
        .fetch_one(&state.db)
        .await?;
    if used {
        return Err(AppError::Conflict("product_in_use", "product has purchases; merge it instead".into()));
    }
    sqlx::query("DELETE FROM products WHERE id = $1").bind(id).execute(&state.db).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize, ToSchema)]
pub struct MergeInput {
    /// The product to keep.
    into_id: Uuid,
}

/// Merges a duplicate product into another: purchases, variants, mappings and tags move over.
#[utoipa::path(post, path = "/products/{id}/merge", tag = "catalog", security(("bearer" = [])),
    params(("id" = Uuid, Path)), request_body = MergeInput, responses((status = 200, body = ProductDetail)))]
async fn merge_product(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Json(b): Json<MergeInput>,
) -> AppResult<Json<ProductDetail>> {
    if id == b.into_id {
        return Err(AppError::bad_request("merge_self", "cannot merge a product into itself"));
    }
    let mut tx = state.db.begin().await?;
    let kinds: Vec<String> = sqlx::query_scalar("SELECT unit_kind FROM products WHERE id = ANY($1)")
        .bind([id, b.into_id])
        .fetch_all(&mut *tx)
        .await?;
    if kinds.len() != 2 {
        return Err(AppError::NotFound);
    }
    let variants: Vec<(Uuid, Option<Decimal>)> =
        sqlx::query_as("SELECT id, size_value FROM product_variants WHERE product_id = $1")
            .bind(id)
            .fetch_all(&mut *tx)
            .await?;
    for (vid, size) in variants {
        let target = catalog::find_or_create_variant(&mut tx, b.into_id, size).await?;
        sqlx::query("UPDATE receipt_lines SET variant_id = $2 WHERE variant_id = $1").bind(vid).bind(target).execute(&mut *tx).await?;
        sqlx::query("UPDATE line_mappings SET variant_id = $2 WHERE variant_id = $1")
        .bind(vid)
        .bind(target)
        .execute(&mut *tx)
        .await?;
    }
    sqlx::query("UPDATE receipt_lines SET product_id = $2 WHERE product_id = $1").bind(id).bind(b.into_id).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO product_tags (product_id, tag_id) SELECT $2, tag_id FROM product_tags WHERE product_id = $1 ON CONFLICT DO NOTHING")
        .bind(id)
        .bind(b.into_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM products WHERE id = $1").bind(id).execute(&mut *tx).await?;
    relink_product_lines(&mut tx, b.into_id).await?;
    tx.commit().await?;
    Ok(Json(load_product(&state.db, b.into_id, user.id).await?))
}

#[derive(Deserialize, ToSchema)]
pub struct VariantInput {
    /// Null = sold loose.
    pack_size: Option<f64>,
    /// g | kg | ml | cl | dl | l | pcs
    pack_unit: Option<String>,
    ean: Option<String>,
}

#[utoipa::path(post, path = "/products/{id}/variants", tag = "catalog", security(("bearer" = [])),
    params(("id" = Uuid, Path)), request_body = VariantInput, responses((status = 200, body = ProductDetail)))]
async fn add_variant(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Json(b): Json<VariantInput>,
) -> AppResult<Json<ProductDetail>> {
    let kind: String = sqlx::query_scalar("SELECT unit_kind FROM products WHERE id = $1")
        .bind(id)
        .fetch_optional(&state.db)
        .await?
        .ok_or(AppError::NotFound)?;
    let kind = UnitKind::parse(&kind).unwrap_or(UnitKind::Piece);
    let size = match (b.pack_size, b.pack_unit.as_deref()) {
        (Some(v), Some(u)) => {
            let (size, k) = catalog::to_base_size(v, u).ok_or_else(|| AppError::bad_request("invalid_size", "invalid size"))?;
            if k != kind {
                return Err(AppError::bad_request("size_unit_mismatch", "size unit does not match the product"));
            }
            Some(size)
        }
        _ => None,
    };
    let mut tx = state.db.begin().await?;
    let vid = catalog::find_or_create_variant(&mut tx, id, size).await?;
    if let Some(ean) = b.ean.as_deref().map(str::trim).filter(|e| !e.is_empty()) {
        sqlx::query("UPDATE product_variants SET ean = $2 WHERE id = $1").bind(vid).bind(ean).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(Json(load_product(&state.db, id, user.id).await?))
}

// ------------------------------------------------------------------ tags

#[derive(Serialize, ToSchema, sqlx::FromRow)]
pub struct Tag {
    id: Uuid,
    slug: String,
    name_nb: String,
    name_en: String,
    parent_id: Option<Uuid>,
    is_attribute: bool,
    product_count: i64,
}

#[utoipa::path(get, path = "/tags", tag = "catalog", security(("bearer" = [])), responses((status = 200, body = Vec<Tag>)))]
async fn list_tags(State(state): State<AppState>, _user: AuthUser) -> AppResult<Json<Vec<Tag>>> {
    Ok(Json(
        sqlx::query_as(
            "SELECT t.id, t.slug, t.name_nb, t.name_en, t.parent_id, t.is_attribute,
                    (SELECT count(*) FROM product_tags pt WHERE pt.tag_id = t.id) AS product_count
             FROM tags t ORDER BY t.name_nb",
        )
        .fetch_all(&state.db)
        .await?,
    ))
}

#[derive(Deserialize, ToSchema)]
pub struct TagInput {
    /// Generated from name_en if omitted.
    slug: Option<String>,
    name_nb: String,
    name_en: String,
    parent_id: Option<Uuid>,
    #[serde(default)]
    is_attribute: bool,
}

fn slugify(s: &str) -> String {
    let mut out = String::new();
    for c in s.to_lowercase().chars() {
        match c {
            'a'..='z' | '0'..='9' => out.push(c),
            'æ' => out.push_str("ae"),
            'ø' => out.push('o'),
            'å' => out.push('a'),
            _ if !out.ends_with('-') && !out.is_empty() => out.push('-'),
            _ => {}
        }
    }
    out.trim_end_matches('-').to_string()
}

async fn load_tag(db: &sqlx::PgPool, id: Uuid) -> AppResult<Tag> {
    Ok(sqlx::query_as(
        "SELECT t.id, t.slug, t.name_nb, t.name_en, t.parent_id, t.is_attribute,
                (SELECT count(*) FROM product_tags pt WHERE pt.tag_id = t.id) AS product_count
         FROM tags t WHERE t.id = $1",
    )
    .bind(id)
    .fetch_one(db)
    .await?)
}

#[utoipa::path(post, path = "/tags", tag = "catalog", security(("bearer" = [])), request_body = TagInput,
    responses((status = 200, body = Tag)))]
async fn create_tag(State(state): State<AppState>, _user: AuthUser, Json(b): Json<TagInput>) -> AppResult<Json<Tag>> {
    let slug = slugify(b.slug.as_deref().unwrap_or(&b.name_en));
    if slug.is_empty() || b.name_nb.trim().is_empty() || b.name_en.trim().is_empty() {
        return Err(AppError::bad_request("invalid_tag", "both names are required"));
    }
    let id = Uuid::new_v4();
    let res = sqlx::query("INSERT INTO tags (id, slug, name_nb, name_en, parent_id, is_attribute) VALUES ($1, $2, $3, $4, $5, $6)")
        .bind(id)
        .bind(&slug)
        .bind(b.name_nb.trim())
        .bind(b.name_en.trim())
        .bind(b.parent_id)
        .bind(b.is_attribute)
        .execute(&state.db)
        .await;
    if let Err(sqlx::Error::Database(e)) = &res
        && e.is_unique_violation()
    {
        return Err(AppError::Conflict("tag_exists", format!("tag '{slug}' exists")));
    }
    res?;
    Ok(Json(load_tag(&state.db, id).await?))
}

#[utoipa::path(patch, path = "/tags/{id}", tag = "catalog", security(("bearer" = [])),
    params(("id" = Uuid, Path)), request_body = TagInput, responses((status = 200, body = Tag)))]
async fn update_tag(State(state): State<AppState>, _user: AuthUser, Path(id): Path<Uuid>, Json(b): Json<TagInput>) -> AppResult<Json<Tag>> {
    if b.parent_id == Some(id) {
        return Err(AppError::bad_request("invalid_parent", "a tag cannot be its own parent"));
    }
    if let Some(parent) = b.parent_id {
        let cycle: bool = sqlx::query_scalar(AssertSqlSafe(format!("SELECT $2 IN ({})", tag_subtree("$1"))))
            .bind(id)
            .bind(parent)
            .fetch_one(&state.db)
            .await?;
        if cycle {
            return Err(AppError::bad_request("invalid_parent", "parent is below this tag"));
        }
    }
    sqlx::query("UPDATE tags SET name_nb = $2, name_en = $3, parent_id = $4, is_attribute = $5 WHERE id = $1")
        .bind(id)
        .bind(b.name_nb.trim())
        .bind(b.name_en.trim())
        .bind(b.parent_id)
        .bind(b.is_attribute)
        .execute(&state.db)
        .await?;
    Ok(Json(load_tag(&state.db, id).await?))
}

#[utoipa::path(delete, path = "/tags/{id}", tag = "catalog", security(("bearer" = [])),
    params(("id" = Uuid, Path)), responses((status = 204)))]
async fn delete_tag(State(state): State<AppState>, _user: AuthUser, Path(id): Path<Uuid>) -> AppResult<StatusCode> {
    // Children move up to the deleted tag's parent.
    let mut tx = state.db.begin().await?;
    sqlx::query("UPDATE tags SET parent_id = (SELECT parent_id FROM tags WHERE id = $1) WHERE parent_id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM tags WHERE id = $1").bind(id).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

// ------------------------------------------------------------------ chains & stores

#[derive(Serialize, ToSchema, sqlx::FromRow)]
pub struct Chain {
    id: Uuid,
    name: String,
    group_name: Option<String>,
    aliases: Vec<String>,
    store_count: i64,
}

#[utoipa::path(get, path = "/chains", tag = "catalog", security(("bearer" = [])), responses((status = 200, body = Vec<Chain>)))]
async fn list_chains(State(state): State<AppState>, _user: AuthUser) -> AppResult<Json<Vec<Chain>>> {
    Ok(Json(
        sqlx::query_as(
            "SELECT c.id, c.name, c.group_name, c.aliases, (SELECT count(*) FROM stores s WHERE s.chain_id = c.id) AS store_count
             FROM chains c ORDER BY c.group_name NULLS LAST, c.name",
        )
        .fetch_all(&state.db)
        .await?,
    ))
}

#[derive(Deserialize, ToSchema)]
pub struct ChainInput {
    name: String,
    group_name: Option<String>,
    /// Lowercase names that identify this chain on receipts.
    #[serde(default)]
    aliases: Vec<String>,
}

#[utoipa::path(post, path = "/chains", tag = "catalog", security(("bearer" = [])), request_body = ChainInput,
    responses((status = 200, body = Uuid)))]
async fn create_chain(State(state): State<AppState>, _user: AuthUser, Json(b): Json<ChainInput>) -> AppResult<Json<Uuid>> {
    let id = Uuid::new_v4();
    let aliases: Vec<String> = b.aliases.iter().map(|a| a.trim().to_lowercase()).filter(|a| !a.is_empty()).collect();
    sqlx::query("INSERT INTO chains (id, name, group_name, aliases) VALUES ($1, $2, $3, $4)")
        .bind(id)
        .bind(b.name.trim())
        .bind(b.group_name.as_deref().map(str::trim).filter(|s| !s.is_empty()))
        .bind(aliases)
        .execute(&state.db)
        .await?;
    Ok(Json(id))
}

#[utoipa::path(patch, path = "/chains/{id}", tag = "catalog", security(("bearer" = [])),
    params(("id" = Uuid, Path)), request_body = ChainInput, responses((status = 204)))]
async fn update_chain(State(state): State<AppState>, _user: AuthUser, Path(id): Path<Uuid>, Json(b): Json<ChainInput>) -> AppResult<StatusCode> {
    let aliases: Vec<String> = b.aliases.iter().map(|a| a.trim().to_lowercase()).filter(|a| !a.is_empty()).collect();
    sqlx::query("UPDATE chains SET name = $2, group_name = $3, aliases = $4 WHERE id = $1")
        .bind(id)
        .bind(b.name.trim())
        .bind(b.group_name.as_deref().map(str::trim).filter(|s| !s.is_empty()))
        .bind(aliases)
        .execute(&state.db)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Serialize, ToSchema, sqlx::FromRow)]
pub struct Store {
    id: Uuid,
    name: String,
    address: Option<String>,
    org_number: Option<String>,
    chain_id: Option<Uuid>,
    chain_name: Option<String>,
    /// Receipts from this store (this user).
    receipt_count: i64,
}

#[utoipa::path(get, path = "/stores", tag = "catalog", security(("bearer" = [])), responses((status = 200, body = Vec<Store>)))]
async fn list_stores(State(state): State<AppState>, user: AuthUser) -> AppResult<Json<Vec<Store>>> {
    Ok(Json(
        sqlx::query_as(
            "SELECT s.id, s.name, s.address, s.org_number, s.chain_id, c.name AS chain_name,
                    (SELECT count(*) FROM receipts r WHERE r.store_id = s.id AND r.user_id = $1) AS receipt_count
             FROM stores s LEFT JOIN chains c ON c.id = s.chain_id ORDER BY s.name",
        )
        .bind(user.id)
        .fetch_all(&state.db)
        .await?,
    ))
}

#[derive(Deserialize, ToSchema)]
pub struct StoreInput {
    name: String,
    chain_id: Option<Uuid>,
    address: Option<String>,
}

#[utoipa::path(patch, path = "/stores/{id}", tag = "catalog", security(("bearer" = [])),
    params(("id" = Uuid, Path)), request_body = StoreInput, responses((status = 204)))]
async fn update_store(State(state): State<AppState>, _user: AuthUser, Path(id): Path<Uuid>, Json(b): Json<StoreInput>) -> AppResult<StatusCode> {
    sqlx::query("UPDATE stores SET name = $2, chain_id = $3, address = $4 WHERE id = $1")
        .bind(id)
        .bind(b.name.trim())
        .bind(b.chain_id)
        .bind(b.address.as_deref().map(str::trim).filter(|s| !s.is_empty()))
        .execute(&state.db)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    #[test]
    fn slugs() {
        assert_eq!(super::slugify("Frosne grønnsaker!"), "frosne-gronnsaker");
        assert_eq!(super::slugify("  Smør & margarin "), "smor-margarin");
    }
}
