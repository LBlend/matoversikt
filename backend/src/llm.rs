//! Minimal client for OpenAI-compatible chat endpoints (Ollama, llama.cpp server, vLLM, ...).

use std::time::Duration;

use anyhow::{Context, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use utoipa::ToSchema;

use crate::config::Config;

#[derive(Clone)]
pub struct LlmClient {
    http: reqwest::Client,
    base_url: String,
    api_key: Option<String>,
}

/// Models currently selected for the pipeline.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ModelSelection {
    /// Used for photos and scanned PDFs.
    pub vision_model: String,
    /// Used for PDF text and product normalization.
    pub text_model: String,
}

impl LlmClient {
    pub fn new(cfg: &Config) -> anyhow::Result<Self> {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(cfg.llm_timeout_secs))
            .connect_timeout(Duration::from_secs(10))
            .build()?;
        Ok(Self {
            http,
            base_url: cfg.llm_base_url.trim_end_matches('/').to_string(),
            api_key: cfg.llm_api_key.clone().filter(|k| !k.is_empty()),
        })
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    fn request(&self, method: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
        let req = self.http.request(method, format!("{}{}", self.base_url, path));
        match &self.api_key {
            Some(key) => req.bearer_auth(key),
            None => req,
        }
    }

    /// Model ids served by the endpoint.
    pub async fn list_models(&self) -> anyhow::Result<Vec<String>> {
        #[derive(Deserialize)]
        struct Models {
            data: Vec<ModelEntry>,
        }
        #[derive(Deserialize)]
        struct ModelEntry {
            id: String,
        }
        let resp = self
            .request(reqwest::Method::GET, "/models")
            .timeout(Duration::from_secs(10))
            .send()
            .await
            .context("LLM endpoint unreachable")?;
        if !resp.status().is_success() {
            bail!("LLM endpoint returned {}", resp.status());
        }
        let mut ids: Vec<String> = resp.json::<Models>().await?.data.into_iter().map(|m| m.id).collect();
        ids.sort();
        Ok(ids)
    }

    /// Sends a chat request whose answer must follow `schema`, and returns the parsed JSON.
    pub async fn chat_json(
        &self,
        model: &str,
        system: &str,
        user_content: Value,
        schema_name: &str,
        schema: &Value,
    ) -> anyhow::Result<Value> {
        let body = json!({
            "model": model,
            "temperature": 0,
            "messages": [
                { "role": "system", "content": system },
                { "role": "user", "content": user_content },
            ],
            "response_format": {
                "type": "json_schema",
                "json_schema": { "name": schema_name, "schema": schema, "strict": true }
            }
        });
        let started = std::time::Instant::now();
        let resp = self
            .request(reqwest::Method::POST, "/chat/completions")
            .json(&body)
            .send()
            .await
            .context("LLM request failed")?;
        let status = resp.status();
        let text = resp.text().await?;
        if !status.is_success() {
            bail!("LLM returned {status}: {}", truncate(&text, 500));
        }
        let parsed: Value = serde_json::from_str(&text).context("LLM response is not JSON")?;
        let content = parsed["choices"][0]["message"]["content"]
            .as_str()
            .ok_or_else(|| anyhow!("LLM response has no content: {}", truncate(&text, 500)))?;
        tracing::info!(model, elapsed_ms = started.elapsed().as_millis() as u64, "LLM call done");
        extract_json(content)
    }
}

/// Parses the JSON object in a model answer, tolerating `<think>` blocks and code fences.
pub fn extract_json(content: &str) -> anyhow::Result<Value> {
    let mut s = content;
    if let Some(end) = s.find("</think>") {
        s = &s[end + "</think>".len()..];
    }
    if let Ok(v) = serde_json::from_str::<Value>(s.trim()) {
        return Ok(v);
    }
    let start = s.find('{').ok_or_else(|| anyhow!("no JSON object in LLM answer"))?;
    let end = s.rfind('}').ok_or_else(|| anyhow!("no JSON object in LLM answer"))?;
    serde_json::from_str(&s[start..=end]).with_context(|| format!("invalid JSON from LLM: {}", truncate(s, 300)))
}

fn truncate(s: &str, max: usize) -> String {
    if s.len() <= max {
        s.to_string()
    } else {
        let mut end = max;
        while !s.is_char_boundary(end) {
            end -= 1;
        }
        format!("{}…", &s[..end])
    }
}

/// Reads the selected models from the settings table, falling back to the config defaults.
pub async fn model_selection(db: &sqlx::PgPool, cfg: &Config) -> anyhow::Result<ModelSelection> {
    let value: Option<Value> = sqlx::query_scalar("SELECT value FROM settings WHERE key = 'llm'")
        .fetch_optional(db)
        .await?;
    let get = |k: &str| {
        value
            .as_ref()
            .and_then(|v| v.get(k))
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    let vision_model = get("vision_model").unwrap_or_else(|| cfg.llm_vision_model.clone());
    let text_model = get("text_model")
        .or_else(|| cfg.llm_text_model.clone().filter(|s| !s.is_empty()))
        .unwrap_or_else(|| vision_model.clone());
    Ok(ModelSelection { vision_model, text_model })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_plain_and_wrapped_json() {
        assert_eq!(extract_json(r#"{"a":1}"#).unwrap()["a"], 1);
        assert_eq!(extract_json("<think>hmm {x}</think>\n```json\n{\"a\":2}\n```").unwrap()["a"], 2);
        assert!(extract_json("nothing here").is_err());
    }
}
