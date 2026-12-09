//! Step 1 of the pipeline: receipt (text or images) -> structured lines.

use chrono::{DateTime, Datelike, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const SYSTEM_PROMPT: &str = r#"You extract data from Norwegian grocery receipts (Kiwi, Rema 1000, Coop Extra, Meny, Spar, Joker, Coop Obs, Coop Mega, Coop Prix, Bunnpris, Gigaboks, Matkroken, Jacobs, Oda, Holdbart, ...). Answer with JSON matching the schema only.

Rules:
- One entry in "lines" per purchased item, in receipt order. "text" is the item text exactly as printed, without the price.
- Numbers use a dot as decimal separator (the receipt prints 24,90 -> 24.90).
- "total_price" is the amount charged for the line. "quantity" is the number of items, or the weight when the item is weighed:
  "BANANER 0,834 kg x 29,90 kr/kg 24,94" -> quantity 0.834, quantity_unit "kg", unit_price 29.90, total_price 24.94.
  "2 x 19,90  39,80" -> quantity 2, quantity_unit "pcs", unit_price 19.90, total_price 39.80.
- Discounts printed as their own line (RABATT, TILBUD, KAMPANJE, "-10,00", member/Trumf price reductions) are output as their own line with a NEGATIVE total_price, directly after the item they belong to.
- Bottle/can deposit lines (PANT) get is_deposit = true.
- Do NOT output subtotal, TOTAL, MVA/VAT breakdowns, payment/card lines, change (VEKSEL), bonus or "Du sparte"/"Totalt spart" summary lines.
- "total" is the final amount paid (TOTALT / Å BETALE / SUM / BETALT).
- "purchased_at": purchase date and time as "YYYY-MM-DD HH:MM" (or "YYYY-MM-DD" if no time is printed).
- "chain": the grocery chain, e.g. "Kiwi", "Rema 1000", "Coop Extra", "Meny". "store_name": the store name as printed. "org_number": the 9-digit organisation number (Org.nr / Foretaksregisteret), digits only.
- Use null for anything that is not visible. Never invent items or numbers."#;

pub fn schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "store_name": { "type": ["string", "null"] },
            "chain": { "type": ["string", "null"] },
            "store_address": { "type": ["string", "null"] },
            "org_number": { "type": ["string", "null"] },
            "purchased_at": { "type": ["string", "null"] },
            "total": { "type": ["number", "null"] },
            "lines": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        "text": { "type": "string" },
                        "quantity": { "type": "number" },
                        "quantity_unit": { "type": "string", "enum": ["pcs", "kg", "l"] },
                        "unit_price": { "type": ["number", "null"] },
                        "total_price": { "type": "number" },
                        "is_deposit": { "type": "boolean" }
                    },
                    "required": ["text", "quantity", "quantity_unit", "unit_price", "total_price", "is_deposit"],
                    "additionalProperties": false
                }
            }
        },
        "required": ["store_name", "chain", "store_address", "org_number", "purchased_at", "total", "lines"],
        "additionalProperties": false
    })
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Extracted {
    #[serde(default)]
    pub store_name: Option<String>,
    #[serde(default)]
    pub chain: Option<String>,
    #[serde(default)]
    pub store_address: Option<String>,
    #[serde(default)]
    pub org_number: Option<String>,
    #[serde(default)]
    pub purchased_at: Option<String>,
    #[serde(default)]
    pub total: Option<f64>,
    #[serde(default)]
    pub lines: Vec<ExtractedLine>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtractedLine {
    pub text: String,
    #[serde(default = "one")]
    pub quantity: f64,
    #[serde(default)]
    pub quantity_unit: String,
    #[serde(default)]
    pub unit_price: Option<f64>,
    pub total_price: f64,
    #[serde(default)]
    pub is_deposit: bool,
}

fn one() -> f64 {
    1.0
}

/// A cleaned-up line ready to be stored.
#[derive(Debug, Clone, PartialEq)]
pub struct CleanLine {
    pub raw_text: String,
    pub quantity: Decimal,
    pub quantity_unit: &'static str,
    pub unit_price: Option<Decimal>,
    pub discount: Decimal,
    pub total_price: Decimal,
    pub is_deposit: bool,
}

pub fn dec(v: f64, dp: u32) -> Decimal {
    Decimal::try_from(v).unwrap_or_default().round_dp(dp)
}

/// Normalizes units and folds separate discount lines into the item above them.
pub fn clean_lines(lines: &[ExtractedLine]) -> Vec<CleanLine> {
    let mut out: Vec<CleanLine> = Vec::new();
    for l in lines {
        let text = l.text.trim();
        if text.is_empty() {
            continue;
        }
        let total = dec(l.total_price, 2);
        let is_discount = total < Decimal::ZERO && !l.is_deposit;
        if is_discount
            && let Some(prev) = out.iter_mut().rev().find(|p| !p.is_deposit && p.total_price > Decimal::ZERO)
        {
            prev.discount += -total;
            prev.total_price += total;
            continue;
        }
        let quantity_unit = match l.quantity_unit.to_lowercase().as_str() {
            "kg" => "kg",
            "l" => "l",
            _ => "pcs",
        };
        let quantity = if l.quantity > 0.0 { dec(l.quantity, 4) } else { Decimal::ONE };
        out.push(CleanLine {
            raw_text: text.to_string(),
            quantity,
            quantity_unit,
            unit_price: l.unit_price.map(|p| dec(p, 2)),
            discount: Decimal::ZERO,
            total_price: total,
            is_deposit: l.is_deposit || looks_like_deposit(text),
        });
    }
    out
}

fn looks_like_deposit(text: &str) -> bool {
    let t = text.to_lowercase();
    t == "pant" || t.starts_with("pant ") || t.ends_with(" pant") || t.contains("panteautomat")
}

/// Parses the date formats models (and receipts) commonly produce, as local time in `tz`.
pub fn parse_purchased_at(s: &str, tz: chrono_tz::Tz) -> Option<DateTime<Utc>> {
    let s = s.trim();
    const DT_FORMATS: &[&str] = &[
        "%Y-%m-%d %H:%M",
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%dT%H:%M",
        "%Y-%m-%dT%H:%M:%S",
        "%d.%m.%Y %H:%M",
        "%d.%m.%Y %H:%M:%S",
        "%d.%m.%y %H:%M",
        "%d/%m/%Y %H:%M",
    ];
    const D_FORMATS: &[&str] = &["%Y-%m-%d", "%d.%m.%Y", "%d.%m.%y", "%d/%m/%Y"];
    // Reject obviously wrong years (misread digits, or "%Y" reading "26" as year 26).
    let plausible = |d: &NaiveDateTime| (2000..=2100).contains(&d.date().year());
    let noon = NaiveTime::from_hms_opt(12, 0, 0).unwrap();
    let naive = DT_FORMATS
        .iter()
        .filter_map(|f| NaiveDateTime::parse_from_str(s, f).ok())
        .chain(D_FORMATS.iter().filter_map(|f| NaiveDate::parse_from_str(s, f).ok()).map(|d| d.and_time(noon)))
        .find(plausible)?;
    tz.from_local_datetime(&naive).earliest().map(|d| d.with_timezone(&Utc))
}

/// Codes describing receipt-level problems. Shown translated in the UI.
pub fn receipt_notes(ex: &Extracted, lines: &[CleanLine], purchased_at: Option<DateTime<Utc>>) -> Vec<String> {
    let mut notes = Vec::new();
    if lines.is_empty() {
        notes.push("no_lines".to_string());
    }
    if purchased_at.is_none() {
        notes.push("missing_date".to_string());
    }
    if ex.store_name.is_none() && ex.chain.is_none() {
        notes.push("missing_store".to_string());
    }
    match ex.total {
        None => notes.push("missing_total".to_string()),
        Some(total) => {
            let sum: Decimal = lines.iter().map(|l| l.total_price).sum();
            // Cash payments are rounded to whole kroner, so allow up to 50 øre difference.
            if (sum - dec(total, 2)).abs() > Decimal::new(50, 2) {
                notes.push("sum_mismatch".to_string());
            }
        }
    }
    notes
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal_macros::dec as d;

    fn line(text: &str, qty: f64, unit: &str, total: f64) -> ExtractedLine {
        ExtractedLine {
            text: text.into(),
            quantity: qty,
            quantity_unit: unit.into(),
            unit_price: None,
            total_price: total,
            is_deposit: false,
        }
    }

    #[test]
    fn folds_discounts_into_previous_item() {
        let lines = vec![
            line("JARLSBERG 27% 1KG", 1.0, "pcs", 159.0),
            line("RABATT", 1.0, "pcs", -30.0),
            line("PANT", 1.0, "pcs", 3.0),
            line("BANANER", 0.834, "kg", 24.94),
        ];
        let clean = clean_lines(&lines);
        assert_eq!(clean.len(), 3);
        assert_eq!(clean[0].total_price, d!(129.00));
        assert_eq!(clean[0].discount, d!(30.00));
        assert!(clean[1].is_deposit);
        assert_eq!(clean[2].quantity_unit, "kg");
        assert_eq!(clean[2].quantity, d!(0.834));
    }

    #[test]
    fn parses_dates_in_oslo_time() {
        let tz = chrono_tz::Europe::Oslo;
        let dt = parse_purchased_at("2026-07-01 18:30", tz).unwrap();
        assert_eq!(dt.to_rfc3339(), "2026-07-01T16:30:00+00:00");
        assert!(parse_purchased_at("17.11.2026 09:05", tz).is_some());
        assert!(parse_purchased_at("17.11.26", tz).is_some());
        assert!(parse_purchased_at("1926-01-01", tz).is_none());
        assert!(parse_purchased_at("garbage", tz).is_none());
    }

    #[test]
    fn flags_sum_mismatch() {
        let ex = Extracted {
            chain: Some("Kiwi".into()),
            total: Some(100.0),
            ..Default::default()
        };
        let lines = clean_lines(&[line("MELK", 1.0, "pcs", 24.9)]);
        let notes = receipt_notes(&ex, &lines, None);
        assert!(notes.contains(&"sum_mismatch".to_string()));
        assert!(notes.contains(&"missing_date".to_string()));
    }
}
