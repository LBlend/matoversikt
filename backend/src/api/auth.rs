use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
    response::Redirect,
};
use sqlx::AssertSqlSafe;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::{router::OpenApiRouter, routes};
use uuid::Uuid;

use crate::{
    AppState,
    auth::{self, AuthUser},
    error::{AppError, AppResult},
    oidc,
};

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(auth_config))
        .routes(routes!(setup))
        .routes(routes!(register))
        .routes(routes!(login))
        .routes(routes!(logout))
        .routes(routes!(me, update_me))
        .routes(routes!(list_tokens, create_api_token))
        .routes(routes!(delete_token))
        .routes(routes!(oidc_login))
        .routes(routes!(oidc_link))
        .routes(routes!(oidc_callback))
}

#[derive(Serialize, ToSchema)]
pub struct OidcInfo {
    enabled: bool,
    label: String,
}

#[derive(Serialize, ToSchema)]
pub struct AuthConfig {
    /// No account exists yet: show the first-run setup screen.
    needs_setup: bool,
    password_login: bool,
    registration_open: bool,
    oidc: OidcInfo,
    /// Public demo instance: login shown on the login page (DEMO_LOGIN). The account is read-only.
    demo_login: Option<DemoLogin>,
}

#[derive(Serialize, ToSchema)]
pub struct DemoLogin {
    username: String,
    password: String,
}

#[derive(Serialize, ToSchema, sqlx::FromRow)]
pub struct User {
    id: Uuid,
    username: String,
    display_name: Option<String>,
    /// "nb" or "en"
    locale: String,
    is_admin: bool,
    has_password: bool,
    created_at: DateTime<Utc>,
    /// The account may only look (e.g. a public demo); every change is refused with `read_only`.
    #[sqlx(skip)]
    read_only: bool,
}

#[derive(Serialize, ToSchema)]
pub struct LoginResponse {
    /// Bearer token. Store it; it is only shown once.
    token: String,
    user: User,
}

#[derive(Deserialize, ToSchema)]
pub struct Credentials {
    username: String,
    password: String,
    /// Name for the created token, e.g. "web" or "iPhone".
    #[serde(default)]
    token_name: Option<String>,
}

const USER_COLUMNS: &str =
    "id, username, display_name, locale, is_admin, password_hash IS NOT NULL AS has_password, created_at";

async fn load_user(state: &AppState, id: Uuid) -> AppResult<User> {
    let mut user: User = sqlx::query_as(AssertSqlSafe(format!("SELECT {USER_COLUMNS} FROM users WHERE id = $1")))
        .bind(id)
        .fetch_one(&state.db)
        .await?;
    user.read_only = state.cfg.is_read_only(&user.username);
    Ok(user)
}

async fn user_count(db: &sqlx::PgPool) -> AppResult<i64> {
    Ok(sqlx::query_scalar("SELECT count(*) FROM users").fetch_one(db).await?)
}

fn password_login_enabled(state: &AppState) -> bool {
    !(state.cfg.disable_password_login && state.cfg.oidc.enabled())
}

#[utoipa::path(get, path = "/auth/config", tag = "auth", responses((status = 200, body = AuthConfig)))]
async fn auth_config(State(state): State<AppState>) -> AppResult<Json<AuthConfig>> {
    let count = user_count(&state.db).await?;
    Ok(Json(AuthConfig {
        needs_setup: count == 0 && password_login_enabled(&state),
        password_login: password_login_enabled(&state),
        registration_open: state.cfg.allow_registration && password_login_enabled(&state),
        oidc: OidcInfo { enabled: state.cfg.oidc.enabled(), label: state.cfg.oidc.oidc_button_label.clone() },
        demo_login: state
            .cfg
            .demo_login()
            .map(|(username, password)| DemoLogin { username: username.into(), password: password.into() }),
    }))
}

fn validate_credentials(c: &Credentials) -> AppResult<()> {
    let name = c.username.trim();
    if name.len() < 2 || name.len() > 64 {
        return Err(AppError::bad_request("invalid_username", "username must be 2-64 characters"));
    }
    if c.password.chars().count() < 8 {
        return Err(AppError::bad_request("weak_password", "password must be at least 8 characters"));
    }
    Ok(())
}

async fn create_user(state: &AppState, c: &Credentials, is_admin: bool) -> AppResult<LoginResponse> {
    validate_credentials(c)?;
    let hash = auth::hash_password(&c.password)?;
    let id = Uuid::new_v4();
    let res = sqlx::query("INSERT INTO users (id, username, password_hash, is_admin) VALUES ($1, $2, $3, $4)")
        .bind(id)
        .bind(c.username.trim())
        .bind(hash)
        .bind(is_admin)
        .execute(&state.db)
        .await;
    if let Err(sqlx::Error::Database(e)) = &res
        && e.is_unique_violation()
    {
        return Err(AppError::Conflict("username_taken", "username is taken".into()));
    }
    res?;
    let token = auth::create_token(&state.db, id, c.token_name.as_deref().unwrap_or("web")).await?;
    Ok(LoginResponse { token, user: load_user(state, id).await? })
}

/// First-run setup: creates the admin account. Only works while no account exists.
#[utoipa::path(post, path = "/auth/setup", tag = "auth", request_body = Credentials,
    responses((status = 200, body = LoginResponse), (status = 409, body = crate::error::ErrorBody)))]
async fn setup(State(state): State<AppState>, Json(c): Json<Credentials>) -> AppResult<Json<LoginResponse>> {
    if user_count(&state.db).await? > 0 {
        return Err(AppError::Conflict("already_setup", "an account already exists".into()));
    }
    Ok(Json(create_user(&state, &c, true).await?))
}

#[utoipa::path(post, path = "/auth/register", tag = "auth", request_body = Credentials,
    responses((status = 200, body = LoginResponse)))]
async fn register(State(state): State<AppState>, Json(c): Json<Credentials>) -> AppResult<Json<LoginResponse>> {
    if !state.cfg.allow_registration || !password_login_enabled(&state) {
        return Err(AppError::Forbidden);
    }
    Ok(Json(create_user(&state, &c, false).await?))
}

#[utoipa::path(post, path = "/auth/login", tag = "auth", request_body = Credentials,
    responses((status = 200, body = LoginResponse), (status = 401, body = crate::error::ErrorBody)))]
async fn login(State(state): State<AppState>, Json(c): Json<Credentials>) -> AppResult<Json<LoginResponse>> {
    if !password_login_enabled(&state) {
        return Err(AppError::Forbidden);
    }
    let row: Option<(Uuid, Option<String>)> =
        sqlx::query_as("SELECT id, password_hash FROM users WHERE lower(username) = lower($1)")
            .bind(c.username.trim())
            .fetch_optional(&state.db)
            .await?;
    let user_id = match row {
        Some((id, Some(hash))) if auth::verify_password(&c.password, &hash) => id,
        _ => return Err(AppError::Unauthorized),
    };
    let token = auth::create_token(&state.db, user_id, c.token_name.as_deref().unwrap_or("web")).await?;
    Ok(Json(LoginResponse { token, user: load_user(&state, user_id).await? }))
}

/// Revokes the token used for this request.
#[utoipa::path(post, path = "/auth/logout", tag = "auth", security(("bearer" = [])), responses((status = 204)))]
async fn logout(State(state): State<AppState>, user: AuthUser) -> AppResult<StatusCode> {
    sqlx::query("DELETE FROM api_tokens WHERE id = $1").bind(user.token_id).execute(&state.db).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(get, path = "/auth/me", tag = "auth", security(("bearer" = [])), responses((status = 200, body = User)))]
async fn me(State(state): State<AppState>, user: AuthUser) -> AppResult<Json<User>> {
    Ok(Json(load_user(&state, user.id).await?))
}

#[derive(Deserialize, ToSchema)]
pub struct UpdateMe {
    display_name: Option<String>,
    locale: Option<String>,
    /// Required when changing the password of an account that has one.
    current_password: Option<String>,
    new_password: Option<String>,
}

#[utoipa::path(patch, path = "/auth/me", tag = "auth", security(("bearer" = [])), request_body = UpdateMe,
    responses((status = 200, body = User)))]
async fn update_me(State(state): State<AppState>, user: AuthUser, Json(body): Json<UpdateMe>) -> AppResult<Json<User>> {
    if let Some(locale) = &body.locale {
        if !["nb", "en"].contains(&locale.as_str()) {
            return Err(AppError::bad_request("invalid_locale", "locale must be nb or en"));
        }
        sqlx::query("UPDATE users SET locale = $2 WHERE id = $1").bind(user.id).bind(locale).execute(&state.db).await?;
    }
    if let Some(name) = &body.display_name {
        let name = Some(name.trim()).filter(|n| !n.is_empty());
        sqlx::query("UPDATE users SET display_name = $2 WHERE id = $1").bind(user.id).bind(name).execute(&state.db).await?;
    }
    if let Some(new_password) = &body.new_password {
        if new_password.chars().count() < 8 {
            return Err(AppError::bad_request("weak_password", "password must be at least 8 characters"));
        }
        let current: Option<String> = sqlx::query_scalar("SELECT password_hash FROM users WHERE id = $1")
            .bind(user.id)
            .fetch_one(&state.db)
            .await?;
        if let Some(hash) = current
            && !auth::verify_password(body.current_password.as_deref().unwrap_or_default(), &hash)
        {
            return Err(AppError::bad_request("wrong_password", "current password is wrong"));
        }
        sqlx::query("UPDATE users SET password_hash = $2 WHERE id = $1")
            .bind(user.id)
            .bind(auth::hash_password(new_password)?)
            .execute(&state.db)
            .await?;
    }
    Ok(Json(load_user(&state, user.id).await?))
}

#[derive(Serialize, ToSchema, sqlx::FromRow)]
pub struct TokenInfo {
    id: Uuid,
    name: String,
    created_at: DateTime<Utc>,
    last_used_at: Option<DateTime<Utc>>,
    /// True for the token used to make this request.
    #[sqlx(default)]
    current: bool,
}

#[utoipa::path(get, path = "/auth/tokens", tag = "auth", security(("bearer" = [])),
    responses((status = 200, body = Vec<TokenInfo>)))]
async fn list_tokens(State(state): State<AppState>, user: AuthUser) -> AppResult<Json<Vec<TokenInfo>>> {
    let tokens: Vec<TokenInfo> = sqlx::query_as(
        "SELECT id, name, created_at, last_used_at, id = $2 AS current FROM api_tokens WHERE user_id = $1
         ORDER BY created_at DESC",
    )
    .bind(user.id)
    .bind(user.token_id)
    .fetch_all(&state.db)
    .await?;
    Ok(Json(tokens))
}

#[derive(Deserialize, ToSchema)]
pub struct NewToken {
    name: String,
}

#[derive(Serialize, ToSchema)]
pub struct CreatedToken {
    token: String,
}

/// Creates a long-lived token, e.g. for a mobile app or scripts.
#[utoipa::path(post, path = "/auth/tokens", tag = "auth", security(("bearer" = [])), request_body = NewToken,
    responses((status = 200, body = CreatedToken)))]
async fn create_api_token(
    State(state): State<AppState>,
    user: AuthUser,
    Json(body): Json<NewToken>,
) -> AppResult<Json<CreatedToken>> {
    let name = body.name.trim();
    if name.is_empty() {
        return Err(AppError::bad_request("invalid_name", "name is required"));
    }
    Ok(Json(CreatedToken { token: auth::create_token(&state.db, user.id, name).await? }))
}

#[utoipa::path(delete, path = "/auth/tokens/{id}", tag = "auth", security(("bearer" = [])),
    params(("id" = Uuid, Path)), responses((status = 204)))]
async fn delete_token(State(state): State<AppState>, user: AuthUser, Path(id): Path<Uuid>) -> AppResult<StatusCode> {
    sqlx::query("DELETE FROM api_tokens WHERE id = $1 AND user_id = $2")
        .bind(id)
        .bind(user.id)
        .execute(&state.db)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Browser entry point for OIDC login: redirects to the provider.
#[utoipa::path(get, path = "/auth/oidc/login", tag = "auth", responses((status = 307)))]
async fn oidc_login(State(state): State<AppState>) -> AppResult<Redirect> {
    Ok(Redirect::temporary(&oidc::start(&state, None).await?))
}

#[derive(Serialize, ToSchema)]
pub struct RedirectUrl {
    url: String,
}

/// Starts linking an OIDC identity to the logged-in account. Open the returned URL in the browser.
#[utoipa::path(post, path = "/auth/oidc/link", tag = "auth", security(("bearer" = [])),
    responses((status = 200, body = RedirectUrl)))]
async fn oidc_link(State(state): State<AppState>, user: AuthUser) -> AppResult<Json<RedirectUrl>> {
    Ok(Json(RedirectUrl { url: oidc::start(&state, Some(user.id)).await? }))
}

#[derive(Deserialize, IntoParams)]
pub struct CallbackParams {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
}

/// The provider redirects here. On success the browser is sent to the web app with a token in the
/// URL fragment (`/login/callback#token=...`), on failure with `#error=<code>`.
#[utoipa::path(get, path = "/auth/oidc/callback", tag = "auth", params(CallbackParams), responses((status = 307)))]
async fn oidc_callback(State(state): State<AppState>, Query(q): Query<CallbackParams>) -> Redirect {
    let app = state.cfg.public_url().unwrap_or_else(|| state.cfg.base_path());
    let result = async {
        if let Some(err) = q.error {
            tracing::warn!(err, "OIDC provider returned an error");
            return Err(AppError::bad_request("oidc_denied", "login was cancelled or denied"));
        }
        let (Some(code), Some(st)) = (q.code, q.state) else {
            return Err(AppError::bad_request("oidc_invalid_state", "missing code"));
        };
        let user_id = oidc::finish(&state, &code, &st).await?;
        auth::create_token(&state.db, user_id, "web (sso)").await
    }
    .await;
    match result {
        Ok(token) => Redirect::temporary(&format!("{app}/login/callback#token={token}")),
        Err(e) => {
            let code = match &e {
                AppError::BadRequest(code, _) | AppError::Conflict(code, _) => *code,
                _ => {
                    tracing::error!(error = ?e, "OIDC login failed");
                    "oidc_failed"
                }
            };
            Redirect::temporary(&format!("{app}/login/callback#error={code}"))
        }
    }
}
