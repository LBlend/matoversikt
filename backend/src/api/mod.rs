//! HTTP API. Everything lives under `/api/v1`; the spec is served at `/api/openapi.json`.

mod auth;
mod catalog;
mod receipts;
mod review;
mod settings;
mod stats;

use axum::{Json, Router, extract::DefaultBodyLimit, response::Redirect, routing::get};
use tower_http::{limit::RequestBodyLimitLayer, trace::TraceLayer};
use utoipa::{
    Modify, OpenApi,
    openapi::security::{HttpAuthScheme, HttpBuilder, SecurityScheme},
};
use utoipa_axum::router::OpenApiRouter;

use crate::{AppState, spa};

#[derive(OpenApi)]
#[openapi(
    info(title = "Matoversikt API", description = "Grocery receipt tracker. Authenticate with `Authorization: Bearer <token>` (see /auth/login)."),
    modifiers(&BearerAuth),
    components(schemas(crate::error::ErrorBody))
)]
struct ApiDoc;

struct BearerAuth;

impl Modify for BearerAuth {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        let components = openapi.components.get_or_insert_with(Default::default);
        components.add_security_scheme(
            "bearer",
            SecurityScheme::Http(HttpBuilder::new().scheme(HttpAuthScheme::Bearer).build()),
        );
    }
}

fn api_router() -> OpenApiRouter<AppState> {
    OpenApiRouter::with_openapi(ApiDoc::openapi()).nest(
        "/api/v1",
        OpenApiRouter::new()
            .merge(auth::router())
            .merge(receipts::router())
            .merge(review::router())
            .merge(catalog::router())
            .merge(stats::router())
            .merge(settings::router()),
    )
}

pub fn openapi() -> utoipa::openapi::OpenApi {
    api_router().into_openapi()
}

pub fn app(state: AppState) -> Router {
    let max_upload = state.cfg.max_upload_mb * 1024 * 1024;
    let (api, spec) = api_router().split_for_parts();
    let inner = Router::new()
        .merge(api)
        .route("/api/openapi.json", get(move || async move { Json(spec) }))
        .route("/api/health", get(|| async { "ok" }))
        .fallback(spa::serve)
        .layer(DefaultBodyLimit::disable())
        .layer(RequestBodyLimitLayer::new(max_upload + 64 * 1024));

    let base = state.cfg.base_path();
    let router = if base.is_empty() {
        inner
    } else {
        let target = format!("{base}/");
        Router::new()
            .route("/", get(move || async move { Redirect::temporary(&target) }))
            // `nest` matches "/base" but not "/base/", which is what browsers and proxies use.
            .route(&format!("{base}/"), get(spa::serve))
            .nest(&base, inner)
    };
    router.layer(TraceLayer::new_for_http()).with_state(state)
}
