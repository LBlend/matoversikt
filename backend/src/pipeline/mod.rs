//! Receipt processing: file -> extraction -> lines -> product matching -> status.

pub mod extract;
pub mod normalize;

use anyhow::Context;
use base64::Engine;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{AppState, catalog, files, llm};

/// Max PDF pages rendered for scanned PDFs.
const MAX_PDF_PAGES: u32 = 3;

pub async fn process_receipt(state: &AppState, receipt_id: Uuid) -> anyhow::Result<()> {
    let db = &state.db;
    sqlx::query("UPDATE receipts SET status = 'processing', error = NULL, updated_at = now() WHERE id = $1")
        .bind(receipt_id)
        .execute(db)
        .await?;

    let (path, mime): (String, String) =
        sqlx::query_as("SELECT path, mime FROM receipt_files WHERE receipt_id = $1 ORDER BY created_at LIMIT 1")
            .bind(receipt_id)
            .fetch_one(db)
            .await
            .context("receipt has no file")?;
    let full_path = state.cfg.uploads_dir().join(&path);
    let models = llm::model_selection(db, &state.cfg).await?;

    // ---- 1. read the receipt
    let mut source_text = None;
    let (model, content) = if mime == "application/pdf" {
        let text = files::pdf_text(&full_path).await?;
        if files::pdf_text_is_usable(&text) {
            source_text = Some(text.clone());
            (models.text_model.clone(), Value::String(format!("Receipt text:\n\n{text}")))
        } else {
            let pages = files::pdf_to_images(&full_path, MAX_PDF_PAGES).await?;
            (models.vision_model.clone(), image_content(state, pages).await?)
        }
    } else {
        let bytes = tokio::fs::read(&full_path).await?;
        (models.vision_model.clone(), image_content(state, vec![bytes]).await?)
    };

    let answer = state
        .llm
        .chat_json(&model, extract::SYSTEM_PROMPT, content, "receipt", &extract::schema())
        .await?;
    let extracted: extract::Extracted =
        serde_json::from_value(answer.clone()).context("LLM answer does not match the receipt schema")?;

    // ---- 2. store receipt header + lines
    let lines = extract::clean_lines(&extracted.lines);
    let purchased_at = extracted
        .purchased_at
        .as_deref()
        .and_then(|s| extract::parse_purchased_at(s, state.cfg.timezone));
    let notes = extract::receipt_notes(&extracted, &lines, purchased_at);
    let (store_id, chain_id) = catalog::resolve_store(
        db,
        extracted.store_name.as_deref(),
        extracted.chain.as_deref(),
        extracted.store_address.as_deref(),
        extracted.org_number.as_deref(),
    )
    .await?;

    let mut tx = db.begin().await?;
    sqlx::query("DELETE FROM receipt_lines WHERE receipt_id = $1")
        .bind(receipt_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "UPDATE receipts SET store_id = $2, purchased_at = $3, total = $4, extraction = $5, source_text = $6,
             review_notes = $7, updated_at = now()
         WHERE id = $1",
    )
    .bind(receipt_id)
    .bind(store_id)
    .bind(purchased_at)
    .bind(extracted.total.map(|t| extract::dec(t, 2)))
    .bind(&answer)
    .bind(&source_text)
    .bind(&notes)
    .execute(&mut *tx)
    .await?;
    for (i, l) in lines.iter().enumerate() {
        sqlx::query(
            "INSERT INTO receipt_lines (id, receipt_id, line_no, raw_text, quantity, quantity_unit, unit_price,
                                        discount, total_price, is_deposit)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
        )
        .bind(Uuid::new_v4())
        .bind(receipt_id)
        .bind(i as i32 + 1)
        .bind(&l.raw_text)
        .bind(l.quantity)
        .bind(l.quantity_unit)
        .bind(l.unit_price)
        .bind(l.discount)
        .bind(l.total_price)
        .bind(l.is_deposit)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;

    // ---- 3. products
    normalize::match_receipt_lines(db, &state.llm, &models.text_model, receipt_id, chain_id).await?;

    refresh_status(db, receipt_id).await?;
    Ok(())
}

async fn image_content(state: &AppState, images: Vec<Vec<u8>>) -> anyhow::Result<Value> {
    let max_pixels = state.cfg.llm_image_max_pixels;
    // Image decoding/resizing is CPU heavy; keep it off the async runtime.
    let prepared = tokio::task::spawn_blocking(move || {
        images
            .iter()
            .map(|img| files::prepare_image(img, max_pixels))
            .collect::<anyhow::Result<Vec<_>>>()
    })
    .await??;
    let mut parts = vec![json!({ "type": "text", "text": "Extract this receipt." })];
    for jpeg in prepared {
        let b64 = base64::engine::general_purpose::STANDARD.encode(jpeg);
        parts.push(json!({ "type": "image_url", "image_url": { "url": format!("data:image/jpeg;base64,{b64}") } }));
    }
    Ok(Value::Array(parts))
}

/// Sets status to `needs_review` or `done` depending on open notes and lines.
pub async fn refresh_status(db: &sqlx::PgPool, receipt_id: Uuid) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE receipts r SET status = CASE
             WHEN cardinality(r.review_notes) > 0
               OR EXISTS (SELECT 1 FROM receipt_lines l WHERE l.receipt_id = r.id AND l.needs_review)
             THEN 'needs_review' ELSE 'done' END,
           updated_at = now()
         WHERE r.id = $1 AND r.status IN ('processing', 'needs_review', 'done')",
    )
    .bind(receipt_id)
    .execute(db)
    .await?;
    Ok(())
}
