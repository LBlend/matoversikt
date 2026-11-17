//! Official consumer price index (KPI) from Statistics Norway (SSB), used as a reference for the
//! personal price index. Only public statistics are downloaded; no request carries user data.
//!
//! Source: SSB table 14700 "Konsumprisindeks, etter vare- og tjenestegruppe (2025=100)",
//! PxWebApi v2, licensed CC BY 4.0. Published around the 10th of each month for the month before.

use std::{collections::HashMap, time::Duration};

use anyhow::{Context, bail};
use chrono::{NaiveDate, Utc};
use rust_decimal::{Decimal, prelude::FromPrimitive};
use serde::Deserialize;
use serde_json::json;

use crate::AppState;

const TABLE_URL: &str = "https://data.ssb.no/api/pxwebapi/v2/tables/14700/data";
/// Always downloaded, whatever the tags map to: total CPI, food and non-alcoholic beverages, food.
const BASE_CODES: [&str; 3] = ["00", "01", "01.1"];
/// Code used for "all products" (most of what is bought in a grocery store).
pub const ALL_FOOD: &str = "01";
const FIRST_MONTH: &str = "2015M01";
const REFRESH_AFTER: chrono::TimeDelta = chrono::TimeDelta::hours(20);
const SETTINGS_KEY: &str = "ssb";

/// Background loop: refresh once a day (and right away if tags map to codes not downloaded yet).
pub async fn run(state: AppState) {
    // Give the server a moment to start; failures are retried on the next round.
    tokio::time::sleep(Duration::from_secs(5)).await;
    loop {
        match refresh_if_stale(&state).await {
            Ok(true) => tracing::info!("downloaded consumer price index from SSB"),
            Ok(false) => {}
            Err(e) => {
                tracing::warn!(error = format!("{e:#}"), "could not download consumer price index from SSB");
                let _ = save_status(&state, None, Some(format!("{e:#}"))).await;
            }
        }
        tokio::time::sleep(Duration::from_secs(3600)).await;
    }
}

#[derive(Deserialize, Default)]
struct Status {
    fetched_at: Option<chrono::DateTime<Utc>>,
}

async fn wanted_codes(state: &AppState) -> anyhow::Result<Vec<String>> {
    let mut codes: Vec<String> = sqlx::query_scalar("SELECT DISTINCT ssb_code FROM tags WHERE ssb_code IS NOT NULL")
        .fetch_all(&state.db)
        .await?;
    codes.extend(BASE_CODES.iter().map(|c| c.to_string()));
    codes.sort();
    codes.dedup();
    Ok(codes)
}

async fn refresh_if_stale(state: &AppState) -> anyhow::Result<bool> {
    let status: Status = sqlx::query_scalar::<_, serde_json::Value>("SELECT value FROM settings WHERE key = $1")
        .bind(SETTINGS_KEY)
        .fetch_optional(&state.db)
        .await?
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default();
    let codes = wanted_codes(state).await?;
    let missing: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM unnest($1::text[]) c WHERE NOT EXISTS (SELECT 1 FROM official_cpi_groups g WHERE g.code = c)",
    )
    .bind(&codes)
    .fetch_one(&state.db)
    .await?;
    let fresh = status.fetched_at.is_some_and(|t| Utc::now() - t < REFRESH_AFTER);
    if fresh && missing == 0 {
        return Ok(false);
    }

    let nb = fetch(&state.http, &codes, "no").await?;
    let en = fetch(&state.http, &codes, "en").await?;

    let mut tx = state.db.begin().await?;
    for (code, label_nb) in &nb.labels {
        let label_en = en.labels.get(code).unwrap_or(label_nb);
        sqlx::query(
            "INSERT INTO official_cpi_groups (code, label_nb, label_en) VALUES ($1, $2, $3)
             ON CONFLICT (code) DO UPDATE SET label_nb = EXCLUDED.label_nb, label_en = EXCLUDED.label_en",
        )
        .bind(code)
        .bind(clean_label(label_nb))
        .bind(clean_label(label_en))
        .execute(&mut *tx)
        .await?;
    }
    let (mut codes_col, mut months_col, mut values_col) = (Vec::new(), Vec::new(), Vec::new());
    for (code, month, value) in &nb.values {
        codes_col.push(code.clone());
        months_col.push(*month);
        values_col.push(Decimal::from_f64(*value).context("index value")?.round_dp(2));
    }
    sqlx::query(
        "INSERT INTO official_cpi (code, month, value)
         SELECT * FROM unnest($1::text[], $2::date[], $3::numeric[])
         ON CONFLICT (code, month) DO UPDATE SET value = EXCLUDED.value",
    )
    .bind(&codes_col)
    .bind(&months_col)
    .bind(&values_col)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;

    save_status(state, Some(Utc::now()), None).await?;
    Ok(true)
}

async fn save_status(state: &AppState, fetched_at: Option<chrono::DateTime<Utc>>, error: Option<String>) -> anyhow::Result<()> {
    // Keep the last successful fetch time when recording an error.
    sqlx::query(
        "INSERT INTO settings (key, value) VALUES ($1, $2)
         ON CONFLICT (key) DO UPDATE SET value = jsonb_build_object(
             'fetched_at', COALESCE(EXCLUDED.value->'fetched_at', settings.value->'fetched_at'),
             'error', EXCLUDED.value->'error')",
    )
    .bind(SETTINGS_KEY)
    .bind(json!({ "fetched_at": fetched_at, "error": error }))
    .execute(&state.db)
    .await?;
    Ok(())
}

struct Table {
    labels: HashMap<String, String>,
    values: Vec<(String, NaiveDate, f64)>,
}

async fn fetch(http: &reqwest::Client, codes: &[String], lang: &str) -> anyhow::Result<Table> {
    let res = http
        .get(TABLE_URL)
        .timeout(Duration::from_secs(60))
        .query(&[
            ("lang", lang),
            ("outputFormat", "json-stat2"),
            ("valueCodes[VareTjenesteGrp]", &codes.join(",")),
            ("valueCodes[ContentsCode]", "KpiIndMnd"),
            ("valueCodes[Tid]", &format!("from({FIRST_MONTH})")),
        ])
        .send()
        .await
        .context("requesting data.ssb.no")?;
    if !res.status().is_success() {
        let status = res.status();
        let body = res.text().await.unwrap_or_default();
        bail!("data.ssb.no answered {status}: {}", body.chars().take(300).collect::<String>());
    }
    parse_json_stat(&res.json().await?)
}

#[derive(Deserialize)]
struct JsonStat {
    id: Vec<String>,
    size: Vec<usize>,
    dimension: HashMap<String, Dimension>,
    value: Vec<Option<f64>>,
}

#[derive(Deserialize)]
struct Dimension {
    category: Category,
}

#[derive(Deserialize)]
struct Category {
    index: HashMap<String, usize>,
    #[serde(default)]
    label: HashMap<String, String>,
}

/// Parse a JSON-stat 2.0 dataset with dimensions group × contents (one) × month.
fn parse_json_stat(v: &serde_json::Value) -> anyhow::Result<Table> {
    let d: JsonStat = serde_json::from_value(v.clone()).context("unexpected answer from data.ssb.no")?;
    let pos = |name: &str| d.id.iter().position(|x| x == name).with_context(|| format!("dimension {name} missing"));
    let (g, t) = (pos("VareTjenesteGrp")?, pos("Tid")?);
    if d.size.iter().enumerate().any(|(i, &n)| i != g && i != t && n != 1) {
        bail!("expected a single measure in the SSB answer");
    }
    // Row-major strides.
    let mut strides = vec![1; d.size.len()];
    for i in (0..d.size.len().saturating_sub(1)).rev() {
        strides[i] = strides[i + 1] * d.size[i + 1];
    }
    let groups = &d.dimension.get("VareTjenesteGrp").context("groups")?.category;
    let months = &d.dimension.get("Tid").context("months")?.category;

    let mut values = Vec::new();
    for (code, &gi) in &groups.index {
        for (tid, &ti) in &months.index {
            let Some(month) = parse_month(tid) else { continue };
            if let Some(Some(value)) = d.value.get(gi * strides[g] + ti * strides[t]) {
                values.push((code.clone(), month, *value));
            }
        }
    }
    Ok(Table { labels: groups.label.clone(), values })
}

/// "2026M10" -> 2026-10-01
fn parse_month(s: &str) -> Option<NaiveDate> {
    let (y, m) = s.split_once('M')?;
    NaiveDate::from_ymd_opt(y.parse().ok()?, m.parse().ok()?, 1)
}

/// SSB appends a durability marker to some groups, e.g. "Ost (IV)" / "Cheese (ND)".
fn clean_label(s: &str) -> String {
    let s = s.trim();
    match s.rsplit_once(" (") {
        Some((head, tail)) if tail.len() <= 3 && tail.ends_with(')') && tail[..tail.len() - 1].chars().all(|c| c.is_ascii_uppercase()) => {
            head.to_string()
        }
        _ => s.to_string(),
    }
}

// ------------------------------------------------------------------ lookups for the API

pub struct Group {
    pub code: String,
    pub label_nb: String,
    pub label_en: String,
}

/// The SSB group for a tag: its own code, or the nearest ancestor's. `None` tag = all food.
pub async fn group_for_tag(db: &sqlx::PgPool, tag_id: Option<uuid::Uuid>) -> anyhow::Result<Option<Group>> {
    let code: Option<String> = match tag_id {
        None => Some(ALL_FOOD.to_string()),
        Some(id) => sqlx::query_scalar(
            "WITH RECURSIVE up AS (SELECT id, parent_id, ssb_code, 0 AS depth FROM tags WHERE id = $1
                                   UNION ALL SELECT t.id, t.parent_id, t.ssb_code, up.depth + 1
                                   FROM tags t JOIN up ON t.id = up.parent_id)
             SELECT ssb_code FROM up WHERE ssb_code IS NOT NULL ORDER BY depth LIMIT 1",
        )
        .bind(id)
        .fetch_optional(db)
        .await?,
    };
    let Some(code) = code else { return Ok(None) };
    Ok(sqlx::query_as::<_, (String, String, String)>("SELECT code, label_nb, label_en FROM official_cpi_groups WHERE code = $1")
        .bind(code)
        .fetch_optional(db)
        .await?
        .map(|(code, label_nb, label_en)| Group { code, label_nb, label_en }))
}

/// Monthly index values ("YYYY-MM" -> value) for the given codes within [from, to).
pub async fn values(db: &sqlx::PgPool, codes: &[String], from: NaiveDate, to: NaiveDate) -> anyhow::Result<HashMap<String, HashMap<String, f64>>> {
    let rows: Vec<(String, String, f64)> = sqlx::query_as(
        "SELECT code, to_char(month, 'YYYY-MM'), value::float8 FROM official_cpi
         WHERE code = ANY($1) AND month >= date_trunc('month', $2::date) AND month < $3",
    )
    .bind(codes)
    .bind(from)
    .bind(to)
    .fetch_all(db)
    .await?;
    let mut out: HashMap<String, HashMap<String, f64>> = HashMap::new();
    for (code, month, value) in rows {
        out.entry(code).or_default().insert(month, value);
    }
    Ok(out)
}

/// Latest month SSB has published ("YYYY-MM"), if anything was downloaded.
pub async fn latest_month(db: &sqlx::PgPool) -> anyhow::Result<Option<String>> {
    Ok(sqlx::query_scalar("SELECT to_char(max(month), 'YYYY-MM') FROM official_cpi WHERE code = $1")
        .bind(ALL_FOOD)
        .fetch_one(db)
        .await?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels() {
        assert_eq!(clean_label("Ost (IV)"), "Ost");
        assert_eq!(clean_label("Cheese (ND)"), "Cheese");
        assert_eq!(clean_label(" I alt "), "I alt");
        assert_eq!(clean_label("Kjøtt (fersk)"), "Kjøtt (fersk)");
    }

    #[test]
    fn json_stat() {
        let v = json!({
            "id": ["VareTjenesteGrp", "ContentsCode", "Tid"],
            "size": [2, 1, 3],
            "dimension": {
                "VareTjenesteGrp": {"category": {"index": {"00": 0, "01": 1}, "label": {"00": "I alt", "01": "Mat"}}},
                "ContentsCode": {"category": {"index": {"KpiIndMnd": 0}}},
                "Tid": {"category": {"index": {"2026M08": 0, "2026M09": 1, "2026M10": 2}}}
            },
            "value": [100.0, 101.0, null, 99.0, 98.5, 97.0]
        });
        let t = parse_json_stat(&v).unwrap();
        let mut vals = t.values.clone();
        vals.sort_by(|a, b| (&a.0, a.1).cmp(&(&b.0, b.1)));
        assert_eq!(vals.len(), 5);
        assert_eq!(vals[1], ("00".into(), NaiveDate::from_ymd_opt(2026, 9, 1).unwrap(), 101.0));
        assert_eq!(vals[4], ("01".into(), NaiveDate::from_ymd_opt(2026, 10, 1).unwrap(), 97.0));
        assert_eq!(t.labels["01"], "Mat");
    }
}
