use axum::{Json, extract::State};
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{
    AppState,
    auth::AuthUser,
    error::{AppError, AppResult},
    llm::{self, ModelSelection},
};

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new().routes(routes!(get_llm, update_llm)).routes(routes!(status))
}

#[derive(Serialize, ToSchema)]
pub struct Preset {
    id: &'static str,
    vision_model: &'static str,
    /// Null = use the vision model for text too (one model in memory).
    text_model: Option<&'static str>,
}

/// Suggested models per hardware class. Labels/descriptions are translated in the UI by `id`.
const PRESETS: &[Preset] = &[
    Preset { id: "cpu", vision_model: "qwen2.5vl:3b", text_model: None },
    Preset { id: "gpu8", vision_model: "qwen2.5vl:7b", text_model: None },
    Preset { id: "gpu16", vision_model: "qwen3-vl:8b", text_model: None },
];

#[derive(Serialize, ToSchema)]
pub struct LlmSettings {
    base_url: String,
    /// Models in use right now.
    selection: ModelSelection,
    /// Defaults from the environment (used when nothing is selected).
    default_vision_model: String,
    default_text_model: Option<String>,
    reachable: bool,
    error: Option<String>,
    /// Models the endpoint serves. For Ollama: `ollama pull <model>` to add more.
    available_models: Vec<String>,
    presets: Vec<Preset>,
    /// Only admins can change the models.
    can_edit: bool,
}

#[utoipa::path(get, path = "/settings/llm", tag = "settings", security(("bearer" = [])),
    responses((status = 200, body = LlmSettings)))]
async fn get_llm(State(state): State<AppState>, user: AuthUser) -> AppResult<Json<LlmSettings>> {
    let selection = llm::model_selection(&state.db, &state.cfg).await?;
    let (reachable, error, available_models) = match state.llm.list_models().await {
        Ok(models) => (true, None, models),
        Err(e) => (false, Some(format!("{e:#}")), vec![]),
    };
    Ok(Json(LlmSettings {
        base_url: state.llm.base_url().to_string(),
        selection,
        default_vision_model: state.cfg.llm_vision_model.clone(),
        default_text_model: state.cfg.llm_text_model.clone(),
        reachable,
        error,
        available_models,
        presets: PRESETS
            .iter()
            .map(|p| Preset { id: p.id, vision_model: p.vision_model, text_model: p.text_model })
            .collect(),
        can_edit: user.is_admin,
    }))
}

#[derive(Deserialize, ToSchema)]
pub struct LlmUpdate {
    /// Null/empty = use the default.
    vision_model: Option<String>,
    /// Null/empty = use the vision model.
    text_model: Option<String>,
}

#[utoipa::path(put, path = "/settings/llm", tag = "settings", security(("bearer" = [])), request_body = LlmUpdate,
    responses((status = 200, body = LlmSettings)))]
async fn update_llm(State(state): State<AppState>, user: AuthUser, Json(b): Json<LlmUpdate>) -> AppResult<Json<LlmSettings>> {
    user.require_admin()?;
    let clean = |s: Option<String>| s.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let (vision, text) = (clean(b.vision_model), clean(b.text_model));
    if vision.iter().chain(text.iter()).any(|m| m.len() > 200) {
        return Err(AppError::bad_request("invalid_model", "model name too long"));
    }
    sqlx::query(
        "INSERT INTO settings (key, value) VALUES ('llm', $1) ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value",
    )
    .bind(json!({ "vision_model": vision, "text_model": text }))
    .execute(&state.db)
    .await?;
    get_llm(State(state), user).await
}

#[derive(Serialize, ToSchema)]
pub struct SystemStatus {
    version: &'static str,
    jobs_queued: i64,
    jobs_running: i64,
    jobs_failed: i64,
}

#[utoipa::path(get, path = "/settings/status", tag = "settings", security(("bearer" = [])),
    responses((status = 200, body = SystemStatus)))]
async fn status(State(state): State<AppState>, _user: AuthUser) -> AppResult<Json<SystemStatus>> {
    let (q, r, f): (i64, i64, i64) = sqlx::query_as(
        "SELECT count(*) FILTER (WHERE status = 'queued'), count(*) FILTER (WHERE status = 'running'),
                count(*) FILTER (WHERE status = 'failed' AND created_at > now() - interval '7 days')
         FROM jobs",
    )
    .fetch_one(&state.db)
    .await?;
    Ok(Json(SystemStatus { version: env!("CARGO_PKG_VERSION"), jobs_queued: q, jobs_running: r, jobs_failed: f }))
}
