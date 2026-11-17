use axum::{
    Json,
    body::Body,
    extract::{Multipart, Path, Query, State},
    http::{StatusCode, header},
    response::Response,
};
use sqlx::AssertSqlSafe;
use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::{router::OpenApiRouter, routes};
use uuid::Uuid;

use crate::{
    AppState,
    auth::AuthUser,
    catalog,
    error::{AppError, AppResult},
    files, jobs, pipeline,
};

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_receipts, upload_receipts))
        .routes(routes!(get_receipt, update_receipt, delete_receipt))
        .routes(routes!(receipt_file))
        .routes(routes!(reprocess_receipt))
        .routes(routes!(update_line, delete_line))
}

/// Checks the receipt belongs to the user.
pub async fn ensure_owner(db: &sqlx::PgPool, receipt_id: Uuid, user_id: Uuid) -> AppResult<()> {
    let ok: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM receipts WHERE id = $1 AND user_id = $2)")
        .bind(receipt_id)
        .bind(user_id)
        .fetch_one(db)
        .await?;
    if ok { Ok(()) } else { Err(AppError::NotFound) }
}

/// Returns the receipt id of a line the user owns.
pub async fn line_receipt(db: &sqlx::PgPool, line_id: Uuid, user_id: Uuid) -> AppResult<Uuid> {
    sqlx::query_scalar(
        "SELECT r.id FROM receipt_lines l JOIN receipts r ON r.id = l.receipt_id WHERE l.id = $1 AND r.user_id = $2",
    )
    .bind(line_id)
    .bind(user_id)
    .fetch_optional(db)
    .await?
    .ok_or(AppError::NotFound)
}

// ------------------------------------------------------------------ upload

#[derive(Serialize, ToSchema)]
pub struct UploadResult {
    filename: Option<String>,
    /// The new receipt, or the existing one if this exact file was uploaded before.
    receipt_id: Option<Uuid>,
    duplicate: bool,
    /// Error code if the file was rejected (e.g. "unsupported_file").
    error: Option<String>,
}

/// Upload one or more receipt files (field name `file`, repeatable). Each file becomes one receipt
/// and is processed in the background; poll `GET /receipts/{id}` for its status.
#[utoipa::path(post, path = "/receipts", tag = "receipts", security(("bearer" = [])),
    request_body(content_type = "multipart/form-data", description = "One or more `file` fields (PDF or image)"),
    responses((status = 200, body = Vec<UploadResult>)))]
async fn upload_receipts(
    State(state): State<AppState>,
    user: AuthUser,
    mut multipart: Multipart,
) -> AppResult<Json<Vec<UploadResult>>> {
    let mut results = Vec::new();
    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|e| AppError::bad_request("invalid_upload", e.to_string()))?
    {
        if field.name() != Some("file") {
            continue;
        }
        let filename = field.file_name().map(str::to_string);
        let bytes = field
            .bytes()
            .await
            .map_err(|e| AppError::bad_request("invalid_upload", e.to_string()))?;
        results.push(store_upload(&state, &user, filename, &bytes).await?);
    }
    if results.is_empty() {
        return Err(AppError::bad_request("no_file", "no file in upload"));
    }
    Ok(Json(results))
}

async fn store_upload(state: &AppState, user: &AuthUser, filename: Option<String>, bytes: &[u8]) -> AppResult<UploadResult> {
    let reject = |code: &str| UploadResult {
        filename: filename.clone(),
        receipt_id: None,
        duplicate: false,
        error: Some(code.into()),
    };
    if bytes.is_empty() {
        return Ok(reject("empty_file"));
    }
    let Some(mime) = files::sniff_mime(bytes) else { return Ok(reject("unsupported_file")) };

    let sha = hex::encode(Sha256::digest(bytes));
    let existing: Option<Uuid> = sqlx::query_scalar(
        "SELECT r.id FROM receipt_files f JOIN receipts r ON r.id = f.receipt_id WHERE f.sha256 = $1 AND r.user_id = $2 LIMIT 1",
    )
    .bind(&sha)
    .bind(user.id)
    .fetch_optional(&state.db)
    .await?;
    if let Some(id) = existing {
        return Ok(UploadResult { filename, receipt_id: Some(id), duplicate: true, error: None });
    }

    let receipt_id = Uuid::new_v4();
    let rel_path = format!(
        "{}/{}/{}.{}",
        user.id,
        Utc::now().format("%Y/%m"),
        receipt_id,
        files::extension_for(mime)
    );
    let full = state.cfg.uploads_dir().join(&rel_path);
    if let Some(dir) = full.parent() {
        tokio::fs::create_dir_all(dir).await.map_err(anyhow::Error::from)?;
    }
    tokio::fs::write(&full, bytes).await.map_err(anyhow::Error::from)?;

    let mut tx = state.db.begin().await?;
    sqlx::query("INSERT INTO receipts (id, user_id) VALUES ($1, $2)")
        .bind(receipt_id)
        .bind(user.id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO receipt_files (id, receipt_id, path, mime, size_bytes, sha256) VALUES ($1, $2, $3, $4, $5, $6)")
        .bind(Uuid::new_v4())
        .bind(receipt_id)
        .bind(&rel_path)
        .bind(mime)
        .bind(bytes.len() as i64)
        .bind(&sha)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    jobs::enqueue_receipt(&state.db, receipt_id).await?;

    Ok(UploadResult { filename, receipt_id: Some(receipt_id), duplicate: false, error: None })
}

// ------------------------------------------------------------------ list / detail

#[derive(Deserialize, IntoParams)]
pub struct ListParams {
    /// pending | processing | needs_review | done | failed
    status: Option<String>,
    store_id: Option<Uuid>,
    chain_id: Option<Uuid>,
    from: Option<DateTime<Utc>>,
    to: Option<DateTime<Utc>>,
    #[param(default = 50)]
    limit: Option<i64>,
    #[param(default = 0)]
    offset: Option<i64>,
}

#[derive(Serialize, ToSchema, sqlx::FromRow)]
pub struct ReceiptSummary {
    id: Uuid,
    status: String,
    purchased_at: Option<DateTime<Utc>>,
    total: Option<Decimal>,
    currency: String,
    store_id: Option<Uuid>,
    store_name: Option<String>,
    chain_id: Option<Uuid>,
    chain_name: Option<String>,
    line_count: i64,
    review_count: i64,
    created_at: DateTime<Utc>,
}

#[derive(Serialize, ToSchema)]
pub struct ReceiptPage {
    items: Vec<ReceiptSummary>,
    total: i64,
}

const SUMMARY_SELECT: &str = "
    SELECT r.id, r.status, r.purchased_at, r.total, r.currency, r.store_id, s.name AS store_name,
           c.id AS chain_id, c.name AS chain_name,
           (SELECT count(*) FROM receipt_lines l WHERE l.receipt_id = r.id) AS line_count,
           (SELECT count(*) FROM receipt_lines l WHERE l.receipt_id = r.id AND l.needs_review) AS review_count,
           r.created_at
    FROM receipts r
    LEFT JOIN stores s ON s.id = r.store_id
    LEFT JOIN chains c ON c.id = s.chain_id";

const LIST_FILTER: &str = "
    WHERE r.user_id = $1
      AND ($2::text IS NULL OR r.status = $2)
      AND ($3::uuid IS NULL OR r.store_id = $3)
      AND ($4::uuid IS NULL OR s.chain_id = $4)
      AND ($5::timestamptz IS NULL OR r.purchased_at >= $5)
      AND ($6::timestamptz IS NULL OR r.purchased_at < $6)";

#[utoipa::path(get, path = "/receipts", tag = "receipts", security(("bearer" = [])), params(ListParams),
    responses((status = 200, body = ReceiptPage)))]
async fn list_receipts(
    State(state): State<AppState>,
    user: AuthUser,
    Query(p): Query<ListParams>,
) -> AppResult<Json<ReceiptPage>> {
    let items: Vec<ReceiptSummary> = sqlx::query_as(AssertSqlSafe(format!(
        "{SUMMARY_SELECT} {LIST_FILTER}
         ORDER BY coalesce(r.purchased_at, r.created_at) DESC LIMIT $7 OFFSET $8"
    )))
    .bind(user.id)
    .bind(&p.status)
    .bind(p.store_id)
    .bind(p.chain_id)
    .bind(p.from)
    .bind(p.to)
    .bind(p.limit.unwrap_or(50).clamp(1, 500))
    .bind(p.offset.unwrap_or(0).max(0))
    .fetch_all(&state.db)
    .await?;
    let total: i64 = sqlx::query_scalar(AssertSqlSafe(format!(
        "SELECT count(*) FROM receipts r LEFT JOIN stores s ON s.id = r.store_id {LIST_FILTER}"
    )))
    .bind(user.id)
    .bind(&p.status)
    .bind(p.store_id)
    .bind(p.chain_id)
    .bind(p.from)
    .bind(p.to)
    .fetch_one(&state.db)
    .await?;
    Ok(Json(ReceiptPage { items, total }))
}

#[derive(Serialize, ToSchema, sqlx::FromRow)]
pub struct ReceiptLine {
    pub id: Uuid,
    pub line_no: i32,
    pub raw_text: String,
    pub quantity: Decimal,
    /// pcs | kg | l
    pub quantity_unit: String,
    pub unit_price: Option<Decimal>,
    pub discount: Decimal,
    pub total_price: Decimal,
    pub is_deposit: bool,
    pub product_id: Option<Uuid>,
    pub product_name: Option<String>,
    pub brand: Option<String>,
    pub unit_kind: Option<String>,
    pub variant_id: Option<Uuid>,
    pub variant_label: Option<String>,
    pub normalized_amount: Option<Decimal>,
    /// NOK per kg / l / piece (see unit_kind)
    pub price_per_unit: Option<Decimal>,
    /// mapping | llm | user
    pub match_source: Option<String>,
    pub match_confidence: Option<f32>,
    pub needs_review: bool,
    /// unknown_product | unknown_size | low_confidence
    pub review_reason: Option<String>,
    #[schema(value_type = Option<Object>)]
    pub suggestion: Option<serde_json::Value>,
}

pub const LINE_SELECT: &str = "
    SELECT l.id, l.line_no, l.raw_text, l.quantity, l.quantity_unit, l.unit_price, l.discount, l.total_price,
           l.is_deposit, l.product_id, p.name AS product_name, p.brand, p.unit_kind, l.variant_id,
           v.label AS variant_label, l.normalized_amount, l.price_per_unit, l.match_source, l.match_confidence,
           l.needs_review, l.review_reason, l.suggestion
    FROM receipt_lines l
    LEFT JOIN products p ON p.id = l.product_id
    LEFT JOIN product_variants v ON v.id = l.variant_id";

#[derive(Serialize, ToSchema)]
pub struct ReceiptDetail {
    #[serde(flatten)]
    summary: ReceiptSummary,
    /// Receipt-level problems: sum_mismatch, missing_date, missing_store, missing_total, no_lines
    review_notes: Vec<String>,
    error: Option<String>,
    file_mime: Option<String>,
    lines: Vec<ReceiptLine>,
}

pub async fn load_detail(db: &sqlx::PgPool, id: Uuid, user_id: Uuid) -> AppResult<ReceiptDetail> {
    let summary: ReceiptSummary = sqlx::query_as(AssertSqlSafe(format!("{SUMMARY_SELECT} WHERE r.id = $1 AND r.user_id = $2")))
        .bind(id)
        .bind(user_id)
        .fetch_optional(db)
        .await?
        .ok_or(AppError::NotFound)?;
    let (review_notes, error): (Vec<String>, Option<String>) =
        sqlx::query_as("SELECT review_notes, error FROM receipts WHERE id = $1").bind(id).fetch_one(db).await?;
    let file_mime: Option<String> =
        sqlx::query_scalar("SELECT mime FROM receipt_files WHERE receipt_id = $1 ORDER BY created_at LIMIT 1")
            .bind(id)
            .fetch_optional(db)
            .await?;
    let lines = sqlx::query_as(AssertSqlSafe(format!("{LINE_SELECT} WHERE l.receipt_id = $1 ORDER BY l.line_no")))
        .bind(id)
        .fetch_all(db)
        .await?;
    Ok(ReceiptDetail { summary, review_notes, error, file_mime, lines })
}

#[utoipa::path(get, path = "/receipts/{id}", tag = "receipts", security(("bearer" = [])),
    params(("id" = Uuid, Path)), responses((status = 200, body = ReceiptDetail)))]
async fn get_receipt(State(state): State<AppState>, user: AuthUser, Path(id): Path<Uuid>) -> AppResult<Json<ReceiptDetail>> {
    Ok(Json(load_detail(&state.db, id, user.id).await?))
}

#[derive(Deserialize, ToSchema)]
pub struct UpdateReceipt {
    purchased_at: Option<DateTime<Utc>>,
    total: Option<Decimal>,
    store_id: Option<Uuid>,
    /// Create/find a store by name instead of picking store_id.
    store_name: Option<String>,
    chain_id: Option<Uuid>,
    /// Mark receipt-level problems as handled.
    #[serde(default)]
    clear_notes: bool,
}

#[utoipa::path(patch, path = "/receipts/{id}", tag = "receipts", security(("bearer" = [])),
    params(("id" = Uuid, Path)), request_body = UpdateReceipt, responses((status = 200, body = ReceiptDetail)))]
async fn update_receipt(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Json(b): Json<UpdateReceipt>,
) -> AppResult<Json<ReceiptDetail>> {
    ensure_owner(&state.db, id, user.id).await?;
    let db = &state.db;
    if let Some(at) = b.purchased_at {
        sqlx::query("UPDATE receipts SET purchased_at = $2, review_notes = array_remove(review_notes, 'missing_date') WHERE id = $1")
            .bind(id).bind(at).execute(db).await?;
    }
    if let Some(total) = b.total {
        sqlx::query("UPDATE receipts SET total = $2, review_notes = array_remove(review_notes, 'missing_total') WHERE id = $1")
            .bind(id).bind(total).execute(db).await?;
    }
    let store_id = match (b.store_id, b.store_name.as_deref().map(str::trim).filter(|s| !s.is_empty())) {
        (Some(s), _) => Some(s),
        (None, Some(name)) => {
            let existing: Option<Uuid> = sqlx::query_scalar(
                "SELECT id FROM stores WHERE lower(name) = lower($1) AND chain_id IS NOT DISTINCT FROM $2 LIMIT 1",
            )
            .bind(name)
            .bind(b.chain_id)
            .fetch_optional(db)
            .await?;
            match existing {
                Some(s) => Some(s),
                None => {
                    let sid = Uuid::new_v4();
                    sqlx::query("INSERT INTO stores (id, chain_id, name) VALUES ($1, $2, $3)")
                        .bind(sid).bind(b.chain_id).bind(name).execute(db).await?;
                    Some(sid)
                }
            }
        }
        _ => None,
    };
    if let Some(sid) = store_id {
        sqlx::query("UPDATE receipts SET store_id = $2, review_notes = array_remove(review_notes, 'missing_store') WHERE id = $1")
            .bind(id).bind(sid).execute(db).await?;
    }
    if b.clear_notes {
        sqlx::query("UPDATE receipts SET review_notes = '{}' WHERE id = $1").bind(id).execute(db).await?;
    }
    pipeline::refresh_status(db, id).await?;
    Ok(Json(load_detail(db, id, user.id).await?))
}

#[utoipa::path(delete, path = "/receipts/{id}", tag = "receipts", security(("bearer" = [])),
    params(("id" = Uuid, Path)), responses((status = 204)))]
async fn delete_receipt(State(state): State<AppState>, user: AuthUser, Path(id): Path<Uuid>) -> AppResult<StatusCode> {
    ensure_owner(&state.db, id, user.id).await?;
    let paths: Vec<String> = sqlx::query_scalar("SELECT path FROM receipt_files WHERE receipt_id = $1")
        .bind(id)
        .fetch_all(&state.db)
        .await?;
    sqlx::query("DELETE FROM receipts WHERE id = $1").bind(id).execute(&state.db).await?;
    for p in paths {
        let _ = tokio::fs::remove_file(state.cfg.uploads_dir().join(p)).await;
    }
    Ok(StatusCode::NO_CONTENT)
}

/// The original uploaded file.
#[utoipa::path(get, path = "/receipts/{id}/file", tag = "receipts", security(("bearer" = [])),
    params(("id" = Uuid, Path)), responses((status = 200, content_type = "application/octet-stream")))]
async fn receipt_file(State(state): State<AppState>, user: AuthUser, Path(id): Path<Uuid>) -> AppResult<Response> {
    ensure_owner(&state.db, id, user.id).await?;
    let (path, mime): (String, String) =
        sqlx::query_as("SELECT path, mime FROM receipt_files WHERE receipt_id = $1 ORDER BY created_at LIMIT 1")
            .bind(id)
            .fetch_optional(&state.db)
            .await?
            .ok_or(AppError::NotFound)?;
    let bytes = tokio::fs::read(state.cfg.uploads_dir().join(path)).await.map_err(|_| AppError::NotFound)?;
    Ok(Response::builder()
        .header(header::CONTENT_TYPE, mime)
        .header(header::CACHE_CONTROL, "private, max-age=86400")
        .body(Body::from(bytes))
        .unwrap())
}

/// Runs extraction again (e.g. after switching to a better model). Replaces all lines.
#[utoipa::path(post, path = "/receipts/{id}/reprocess", tag = "receipts", security(("bearer" = [])),
    params(("id" = Uuid, Path)), responses((status = 202)))]
async fn reprocess_receipt(State(state): State<AppState>, user: AuthUser, Path(id): Path<Uuid>) -> AppResult<StatusCode> {
    ensure_owner(&state.db, id, user.id).await?;
    sqlx::query("UPDATE receipts SET status = 'pending', error = NULL WHERE id = $1").bind(id).execute(&state.db).await?;
    jobs::enqueue_receipt(&state.db, id).await?;
    Ok(StatusCode::ACCEPTED)
}

// ------------------------------------------------------------------ lines

#[derive(Deserialize, ToSchema)]
pub struct UpdateLine {
    raw_text: Option<String>,
    quantity: Option<Decimal>,
    /// pcs | kg | l
    quantity_unit: Option<String>,
    total_price: Option<Decimal>,
    is_deposit: Option<bool>,
}

/// Fix OCR mistakes on a line. Unit price is recomputed.
#[utoipa::path(patch, path = "/lines/{id}", tag = "receipts", security(("bearer" = [])),
    params(("id" = Uuid, Path)), request_body = UpdateLine, responses((status = 200, body = ReceiptLine)))]
async fn update_line(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    Json(b): Json<UpdateLine>,
) -> AppResult<Json<ReceiptLine>> {
    let receipt_id = line_receipt(&state.db, id, user.id).await?;
    if let Some(u) = &b.quantity_unit
        && !["pcs", "kg", "l"].contains(&u.as_str())
    {
        return Err(AppError::bad_request("invalid_unit", "quantity_unit must be pcs, kg or l"));
    }
    if b.quantity.is_some_and(|q| q <= Decimal::ZERO) {
        return Err(AppError::bad_request("invalid_quantity", "quantity must be positive"));
    }
    let mut tx = state.db.begin().await?;
    sqlx::query(
        "UPDATE receipt_lines SET raw_text = coalesce($2, raw_text), quantity = coalesce($3, quantity),
             quantity_unit = coalesce($4, quantity_unit), total_price = coalesce($5, total_price),
             is_deposit = coalesce($6, is_deposit)
         WHERE id = $1",
    )
    .bind(id)
    .bind(b.raw_text.as_deref().map(str::trim))
    .bind(b.quantity)
    .bind(&b.quantity_unit)
    .bind(b.total_price)
    .bind(b.is_deposit)
    .execute(&mut *tx)
    .await?;
    // Recompute the unit price with the corrected numbers.
    let (product_id, variant_id, source, conf, needs_review): (Option<Uuid>, Option<Uuid>, Option<String>, Option<f32>, bool) =
        sqlx::query_as("SELECT product_id, variant_id, match_source, match_confidence, needs_review FROM receipt_lines WHERE id = $1")
            .bind(id)
            .fetch_one(&mut *tx)
            .await?;
    if let Some(pid) = product_id
        && !needs_review
    {
        catalog::link_line(&mut tx, id, pid, variant_id, source.as_deref().unwrap_or("user"), conf.unwrap_or(1.0)).await?;
    }
    tx.commit().await?;
    pipeline::refresh_status(&state.db, receipt_id).await?;
    let line = sqlx::query_as(AssertSqlSafe(format!("{LINE_SELECT} WHERE l.id = $1"))).bind(id).fetch_one(&state.db).await?;
    Ok(Json(line))
}

#[utoipa::path(delete, path = "/lines/{id}", tag = "receipts", security(("bearer" = [])),
    params(("id" = Uuid, Path)), responses((status = 204)))]
async fn delete_line(State(state): State<AppState>, user: AuthUser, Path(id): Path<Uuid>) -> AppResult<StatusCode> {
    let receipt_id = line_receipt(&state.db, id, user.id).await?;
    sqlx::query("DELETE FROM receipt_lines WHERE id = $1").bind(id).execute(&state.db).await?;
    pipeline::refresh_status(&state.db, receipt_id).await?;
    Ok(StatusCode::NO_CONTENT)
}
