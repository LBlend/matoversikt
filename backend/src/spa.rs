//! Serves the built React app (embedded into the binary at compile time).

use axum::{
    body::Body,
    extract::State,
    http::{StatusCode, Uri, header},
    response::{IntoResponse, Response},
};
use rust_embed::RustEmbed;

use crate::AppState;

#[derive(RustEmbed)]
#[folder = "../frontend/dist"]
#[allow_missing = true]
struct Assets;

/// Fallback handler: static file if it exists, otherwise index.html (client-side routing).
pub async fn serve(State(state): State<AppState>, uri: Uri) -> Response {
    let base = state.cfg.base_path();
    let path = uri.path().strip_prefix(base.as_str()).unwrap_or(uri.path()).trim_start_matches('/');

    if path.starts_with("api/") {
        return StatusCode::NOT_FOUND.into_response();
    }
    if !path.is_empty()
        && let Some(file) = Assets::get(path)
    {
        let cache = if path.starts_with("assets/") {
            "public, max-age=31536000, immutable" // Vite adds content hashes to these names
        } else {
            "no-cache"
        };
        return Response::builder()
            .header(header::CONTENT_TYPE, file.metadata.mimetype())
            .header(header::CACHE_CONTROL, cache)
            .body(Body::from(file.data.into_owned()))
            .unwrap();
    }
    index(&base)
}

fn index(base: &str) -> Response {
    let Some(file) = Assets::get("index.html") else {
        return (
            StatusCode::NOT_FOUND,
            "Frontend not built. Run `pnpm build` in frontend/ (or use the Vite dev server on :5173).",
        )
            .into_response();
    };
    // The app is built with relative asset paths; <base> makes them resolve under any sub-path.
    let html = String::from_utf8_lossy(&file.data).replacen(
        "<head>",
        &format!(
            "<head><base href=\"{base}/\"><script>window.__BASE_PATH__={};</script>",
            serde_json::to_string(base).unwrap_or_else(|_| "\"\"".into())
        ),
        1,
    );
    Response::builder()
        .header(header::CONTENT_TYPE, "text/html; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-cache")
        .body(Body::from(html))
        .unwrap()
}
