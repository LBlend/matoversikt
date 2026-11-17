//! Step 2 of the pipeline: receipt lines -> products.
//!
//! Known texts are matched through learned mappings. Unknown texts are sent to the LLM in small
//! batches together with similar existing products and the tag list. Uncertain results are flagged
//! for review instead of guessed.

use std::collections::HashSet;

use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use crate::{
    catalog::{self, UnitKind},
    llm::LlmClient,
};

const BATCH_SIZE: usize = 10;
/// Below this the product is not linked at all.
const MIN_CONFIDENCE: f64 = 0.5;
/// Below this the product is linked, but the line is flagged for the user to confirm.
const AUTO_CONFIDENCE: f64 = 0.75;

const SYSTEM_PROMPT: &str = r#"You normalize lines from Norwegian grocery receipts into products. Answer with JSON matching the schema only. Return exactly one item per input line, with the same "index".

For each line:
- "product_name": the product in Norwegian without pack size, nicely capitalized, abbreviations expanded. Keep the brand when it is part of how people name the product. Examples: "JARLSBERG 27% 1KG" -> "Jarlsberg gulost 27%", "TINE LETTMELK 0,5% 1L" -> "Tine lettmelk 0,5%", "KJ.DEIG 14% 400G" -> "Kjøttdeig 14%", "BANANER" -> "Bananer".
- "brand": brand name or null.
- "unit_kind": "weight" for food compared per kg, "volume" for drinks/liquids compared per litre, "piece" for things counted (eggs, bags, lightbulbs, single vegetables like cucumber).
- "pack_size" + "pack_unit" (g, kg, ml, cl, dl, l, pcs): the package size ONLY if it is printed in the line text or the product only exists in one size. Otherwise null. Never guess between several sizes.
- "sold_loose": true if the item is weighed at checkout (quantity_unit "kg") or sold loose.
- "existing_product_id": the id of a candidate that is the same product (ignoring pack size), else null.
- "tags": 1-3 of the given tag slugs, the most specific ones (parents are implied). Add attribute tags (organic, lactose-free, plant-based, gluten-free) when the text says so.
- "confidence": 0-1, how sure you are about which product this is. Use < 0.5 if the text is too abbreviated to know."#;

fn schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "items": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        "index": { "type": "integer" },
                        "product_name": { "type": "string" },
                        "brand": { "type": ["string", "null"] },
                        "unit_kind": { "type": "string", "enum": ["weight", "volume", "piece"] },
                        "pack_size": { "type": ["number", "null"] },
                        "pack_unit": { "type": ["string", "null"], "enum": ["g", "kg", "ml", "cl", "dl", "l", "pcs", null] },
                        "sold_loose": { "type": "boolean" },
                        "existing_product_id": { "type": ["string", "null"] },
                        "tags": { "type": "array", "items": { "type": "string" } },
                        "confidence": { "type": "number" }
                    },
                    "required": ["index", "product_name", "brand", "unit_kind", "pack_size", "pack_unit",
                                 "sold_loose", "existing_product_id", "tags", "confidence"],
                    "additionalProperties": false
                }
            }
        },
        "required": ["items"],
        "additionalProperties": false
    })
}

/// The LLM's proposal for one line. Stored as `suggestion` on lines that need review.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Proposal {
    #[serde(default)]
    pub index: usize,
    #[serde(default)]
    pub product_name: String,
    #[serde(default)]
    pub brand: Option<String>,
    #[serde(default)]
    pub unit_kind: Option<String>,
    #[serde(default)]
    pub pack_size: Option<f64>,
    #[serde(default)]
    pub pack_unit: Option<String>,
    #[serde(default)]
    pub sold_loose: bool,
    #[serde(default)]
    pub existing_product_id: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub confidence: f64,
}

#[derive(sqlx::FromRow)]
struct PendingLine {
    id: Uuid,
    raw_text: String,
    quantity: Decimal,
    quantity_unit: String,
    unit_price: Option<Decimal>,
    total_price: Decimal,
}

#[derive(sqlx::FromRow, Serialize)]
struct Candidate {
    id: Uuid,
    name: String,
    brand: Option<String>,
    sizes: Vec<String>,
}

/// Matches all unlinked, non-deposit lines of a receipt.
pub async fn match_receipt_lines(
    db: &PgPool,
    llm: &LlmClient,
    model: &str,
    receipt_id: Uuid,
    chain_id: Option<Uuid>,
) -> anyhow::Result<()> {
    let lines: Vec<PendingLine> = sqlx::query_as(
        "SELECT id, raw_text, quantity, quantity_unit, unit_price, total_price FROM receipt_lines
         WHERE receipt_id = $1 AND product_id IS NULL AND NOT is_deposit ORDER BY line_no",
    )
    .bind(receipt_id)
    .fetch_all(db)
    .await?;

    let mut unknown = Vec::new();
    for line in lines {
        if !apply_mapping(db, &line, chain_id).await? {
            unknown.push(line);
        }
    }
    if unknown.is_empty() {
        return Ok(());
    }

    let chain_name: Option<String> = match chain_id {
        Some(id) => sqlx::query_scalar("SELECT name FROM chains WHERE id = $1").bind(id).fetch_optional(db).await?,
        None => None,
    };
    let tags: Vec<(String, String)> = sqlx::query_as("SELECT slug, name_en FROM tags ORDER BY slug").fetch_all(db).await?;
    let tag_list = tags.iter().map(|(s, n)| format!("{s} ({n})")).collect::<Vec<_>>().join(", ");
    let valid_tags: HashSet<String> = tags.into_iter().map(|(s, _)| s).collect();

    for batch in unknown.chunks(BATCH_SIZE) {
        let mut candidates: Vec<Candidate> = Vec::new();
        let mut seen = HashSet::new();
        for line in batch {
            for c in similar_products(db, &line.raw_text).await? {
                if seen.insert(c.id) {
                    candidates.push(c);
                }
            }
        }
        let input: Vec<Value> = batch
            .iter()
            .enumerate()
            .map(|(i, l)| {
                json!({
                    "index": i,
                    "text": l.raw_text,
                    "quantity": l.quantity,
                    "quantity_unit": l.quantity_unit,
                    "unit_price": l.unit_price,
                    "total_price": l.total_price,
                })
            })
            .collect();
        let user = format!(
            "Chain: {}\n\nTag slugs: {tag_list}\n\nCandidate existing products:\n{}\n\nLines:\n{}",
            chain_name.as_deref().unwrap_or("unknown"),
            serde_json::to_string_pretty(&candidates)?,
            serde_json::to_string_pretty(&input)?,
        );

        let answer = match llm.chat_json(model, SYSTEM_PROMPT, Value::String(user), "products", &schema()).await {
            Ok(a) => a,
            Err(e) => {
                tracing::warn!(error = ?e, "product normalization failed; flagging lines for review");
                for line in batch {
                    flag_line(db, line.id, "unknown_product", None).await?;
                }
                continue;
            }
        };
        let proposals: Vec<Proposal> = serde_json::from_value(answer["items"].clone()).unwrap_or_default();
        let candidate_ids: HashSet<Uuid> = candidates.iter().map(|c| c.id).collect();

        for (i, line) in batch.iter().enumerate() {
            match proposals.iter().find(|p| p.index == i) {
                Some(p) => apply_proposal(db, line, p, chain_id, &candidate_ids, &valid_tags).await?,
                None => flag_line(db, line.id, "unknown_product", None).await?,
            }
        }
    }
    Ok(())
}

/// Uses a learned mapping for the line's text, if there is one.
async fn apply_mapping(db: &PgPool, line: &PendingLine, chain_id: Option<Uuid>) -> anyhow::Result<bool> {
    let found: Option<(Uuid, Uuid, bool)> = sqlx::query_as(
        "SELECT m.id, m.variant_id, m.confirmed FROM line_mappings m
         WHERE m.raw_key = $1 AND (m.chain_id = $2 OR m.chain_id IS NULL)
         ORDER BY (m.chain_id IS NULL), m.confirmed DESC LIMIT 1",
    )
    .bind(catalog::normalize_key(&line.raw_text))
    .bind(chain_id)
    .fetch_optional(db)
    .await?;
    let Some((mapping_id, variant_id, confirmed)) = found else { return Ok(false) };

    let mut tx = db.begin().await?;
    let Some(product_id) = catalog::variant_product(&mut tx, variant_id).await? else { return Ok(false) };
    let confidence = if confirmed { 1.0 } else { 0.9 };
    catalog::link_line(&mut tx, line.id, product_id, Some(variant_id), "mapping", confidence).await?;
    sqlx::query("UPDATE line_mappings SET times_used = times_used + 1 WHERE id = $1")
        .bind(mapping_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(true)
}

async fn similar_products(db: &PgPool, raw_text: &str) -> sqlx::Result<Vec<Candidate>> {
    sqlx::query_as(
        "SELECT p.id, p.name, p.brand,
                coalesce(array_agg(v.label ORDER BY v.size_value) FILTER (WHERE v.id IS NOT NULL), '{}') AS sizes
         FROM products p LEFT JOIN product_variants v ON v.product_id = p.id
         WHERE word_similarity(lower(p.name), lower($1)) > 0.3
            OR similarity(lower(coalesce(p.brand || ' ', '') || p.name), lower($1)) > 0.2
         GROUP BY p.id
         ORDER BY greatest(word_similarity(lower(p.name), lower($1)),
                           similarity(lower(coalesce(p.brand || ' ', '') || p.name), lower($1))) DESC
         LIMIT 4",
    )
    .bind(raw_text)
    .fetch_all(db)
    .await
}

async fn flag_line(db: &PgPool, line_id: Uuid, reason: &str, suggestion: Option<&Proposal>) -> sqlx::Result<()> {
    sqlx::query("UPDATE receipt_lines SET needs_review = TRUE, review_reason = $2, suggestion = $3 WHERE id = $1")
        .bind(line_id)
        .bind(reason)
        .bind(suggestion.map(|s| serde_json::to_value(s).unwrap_or_default()))
        .execute(db)
        .await?;
    Ok(())
}

/// Decides what to do with a proposal: link, link + ask, or only ask.
async fn apply_proposal(
    db: &PgPool,
    line: &PendingLine,
    p: &Proposal,
    chain_id: Option<Uuid>,
    candidate_ids: &HashSet<Uuid>,
    valid_tags: &HashSet<String>,
) -> anyhow::Result<()> {
    let name = p.product_name.trim();
    if name.is_empty() || p.confidence < MIN_CONFIDENCE {
        return Ok(flag_line(db, line.id, "unknown_product", Some(p)).await?);
    }

    let pack = match (p.pack_size, p.pack_unit.as_deref()) {
        (Some(size), Some(unit)) => catalog::to_base_size(size, unit),
        _ => None,
    };
    let measured = line.quantity_unit != "pcs";
    let kind = if line.quantity_unit == "kg" {
        UnitKind::Weight
    } else if line.quantity_unit == "l" {
        UnitKind::Volume
    } else {
        pack.map(|(_, k)| k)
            .or_else(|| p.unit_kind.as_deref().and_then(UnitKind::parse))
            .unwrap_or(UnitKind::Piece)
    };
    let tags: Vec<String> = p.tags.iter().filter(|t| valid_tags.contains(*t)).cloned().collect();

    let mut tx = db.begin().await?;
    let existing = p
        .existing_product_id
        .as_deref()
        .and_then(|s| Uuid::parse_str(s).ok())
        .filter(|id| candidate_ids.contains(id));
    let product_id = match existing {
        Some(id) => id,
        None => catalog::find_or_create_product(&mut tx, name, p.brand.as_deref(), kind, &tags).await?,
    };
    // Use the stored product's unit kind from here on (an existing product may differ from the proposal).
    let product_kind: String = sqlx::query_scalar("SELECT unit_kind FROM products WHERE id = $1")
        .bind(product_id)
        .fetch_one(&mut *tx)
        .await?;
    let product_kind = UnitKind::parse(&product_kind).unwrap_or(kind);

    let size: Option<Option<Decimal>> = if measured || p.sold_loose {
        Some(None) // loose variant
    } else if let Some((size, _)) = pack.filter(|(_, k)| *k == product_kind) {
        Some(Some(size))
    } else if product_kind == UnitKind::Piece {
        Some(Some(Decimal::ONE))
    } else {
        None // size unknown: ask the user
    };

    let variant_id = match size {
        Some(s) => Some(catalog::find_or_create_variant(&mut tx, product_id, s).await?),
        None => None,
    };
    catalog::link_line(&mut tx, line.id, product_id, variant_id, "llm", p.confidence as f32).await?;

    let confident = p.confidence >= AUTO_CONFIDENCE;
    match (variant_id, confident) {
        (Some(v), true) => catalog::remember_mapping(&mut tx, chain_id, &line.raw_text, v, false).await?,
        (None, _) => {
            sqlx::query("UPDATE receipt_lines SET needs_review = TRUE, review_reason = 'unknown_size', suggestion = $2 WHERE id = $1")
                .bind(line.id)
                .bind(serde_json::to_value(p)?)
                .execute(&mut *tx)
                .await?;
        }
        (Some(_), false) => {
            sqlx::query("UPDATE receipt_lines SET needs_review = TRUE, review_reason = 'low_confidence', suggestion = $2 WHERE id = $1")
                .bind(line.id)
                .bind(serde_json::to_value(p)?)
                .execute(&mut *tx)
                .await?;
        }
    }
    tx.commit().await?;
    Ok(())
}
