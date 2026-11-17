//! Generic OpenID Connect login (authorization code flow with PKCE).
//!
//! Works with any standard provider (Authentik, Keycloak, Zitadel, Google, ...). The ID token is
//! received directly from the provider's token endpoint over TLS, which OIDC Core §3.1.3.7 allows
//! as the means of validating it; we still check issuer, audience, nonce and expiry.

use base64::Engine;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::{
    AppState,
    error::{AppError, AppResult},
};

const STATE_TTL_MINUTES: i32 = 15;

#[derive(Debug, Clone, Deserialize)]
pub struct Discovery {
    pub issuer: String,
    pub authorization_endpoint: String,
    pub token_endpoint: String,
}

#[derive(Debug, Deserialize)]
struct Claims {
    iss: String,
    sub: String,
    aud: serde_json::Value,
    exp: i64,
    #[serde(default)]
    nonce: Option<String>,
    #[serde(default)]
    preferred_username: Option<String>,
    #[serde(default)]
    email: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    groups: Option<Vec<String>>,
}

fn b64url(bytes: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

fn random_string() -> String {
    b64url(&rand::random::<[u8; 32]>())
}

pub fn redirect_uri(state: &AppState) -> AppResult<String> {
    let public = state
        .cfg
        .public_url()
        .ok_or_else(|| AppError::bad_request("oidc_not_configured", "PUBLIC_URL must be set for OIDC login"))?;
    Ok(format!("{public}/api/v1/auth/oidc/callback"))
}

async fn discovery(state: &AppState) -> AppResult<&Discovery> {
    let oidc = &state.cfg.oidc;
    if !oidc.enabled() {
        return Err(AppError::bad_request("oidc_not_configured", "OIDC login is not configured"));
    }
    let issuer = oidc.oidc_issuer_url.as_deref().unwrap_or_default().trim_end_matches('/');
    state
        .oidc
        .get_or_try_init(|| async {
            let url = format!("{issuer}/.well-known/openid-configuration");
            let d: Discovery = state
                .http
                .get(&url)
                .send()
                .await
                .and_then(|r| r.error_for_status())
                .map_err(|e| anyhow::anyhow!("OIDC discovery at {url} failed: {e}"))?
                .json()
                .await
                .map_err(|e| anyhow::anyhow!("invalid OIDC discovery document: {e}"))?;
            Ok::<_, AppError>(d)
        })
        .await
}

/// Starts a login. Returns the provider URL to redirect the browser to.
pub async fn start(state: &AppState, link_user_id: Option<Uuid>) -> AppResult<String> {
    let d = discovery(state).await?;
    let oidc = &state.cfg.oidc;
    let (st, verifier, nonce) = (random_string(), random_string(), random_string());
    let challenge = b64url(&Sha256::digest(verifier.as_bytes()));

    sqlx::query("DELETE FROM oidc_states WHERE created_at < now() - make_interval(mins => $1)")
        .bind(STATE_TTL_MINUTES)
        .execute(&state.db)
        .await?;
    sqlx::query("INSERT INTO oidc_states (state, pkce_verifier, nonce, link_user_id) VALUES ($1, $2, $3, $4)")
        .bind(&st)
        .bind(&verifier)
        .bind(&nonce)
        .bind(link_user_id)
        .execute(&state.db)
        .await?;

    let mut url = reqwest::Url::parse(&d.authorization_endpoint).map_err(anyhow::Error::from)?;
    url.query_pairs_mut()
        .append_pair("response_type", "code")
        .append_pair("client_id", oidc.oidc_client_id.as_deref().unwrap_or_default())
        .append_pair("redirect_uri", &redirect_uri(state)?)
        .append_pair("scope", &oidc.oidc_scopes)
        .append_pair("state", &st)
        .append_pair("nonce", &nonce)
        .append_pair("code_challenge", &challenge)
        .append_pair("code_challenge_method", "S256");
    Ok(url.into())
}

/// Completes a login: exchanges the code, validates the ID token, finds or creates the user.
pub async fn finish(state: &AppState, code: &str, st: &str) -> AppResult<Uuid> {
    let d = discovery(state).await?;
    let oidc = &state.cfg.oidc;
    let client_id = oidc.oidc_client_id.as_deref().unwrap_or_default();

    let row: Option<(String, String, Option<Uuid>)> = sqlx::query_as(
        "DELETE FROM oidc_states WHERE state = $1 AND created_at > now() - make_interval(mins => $2)
         RETURNING pkce_verifier, nonce, link_user_id",
    )
    .bind(st)
    .bind(STATE_TTL_MINUTES)
    .fetch_optional(&state.db)
    .await?;
    let (verifier, nonce, link_user_id) =
        row.ok_or_else(|| AppError::bad_request("oidc_invalid_state", "login expired, please try again"))?;

    #[derive(Deserialize)]
    struct TokenResponse {
        id_token: String,
    }
    let redirect = redirect_uri(state)?;
    let resp = state
        .http
        .post(&d.token_endpoint)
        .form(&[
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", redirect.as_str()),
            ("client_id", client_id),
            ("client_secret", oidc.oidc_client_secret.as_deref().unwrap_or_default()),
            ("code_verifier", verifier.as_str()),
        ])
        .send()
        .await
        .map_err(anyhow::Error::from)?;
    if !resp.status().is_success() {
        let body = resp.text().await.unwrap_or_default();
        tracing::warn!(body, "OIDC token exchange failed");
        return Err(AppError::bad_request("oidc_token_failed", "the login provider rejected the login"));
    }
    let tokens: TokenResponse = resp.json().await.map_err(anyhow::Error::from)?;
    let claims = decode_claims(&tokens.id_token)?;

    let aud_ok = match &claims.aud {
        serde_json::Value::String(a) => a == client_id,
        serde_json::Value::Array(a) => a.iter().any(|v| v.as_str() == Some(client_id)),
        _ => false,
    };
    let invalid = |why: &str| AppError::bad_request("oidc_invalid_token", format!("invalid ID token: {why}"));
    if claims.iss.trim_end_matches('/') != d.issuer.trim_end_matches('/') {
        return Err(invalid("issuer"));
    }
    if !aud_ok {
        return Err(invalid("audience"));
    }
    if claims.nonce.as_deref() != Some(nonce.as_str()) {
        return Err(invalid("nonce"));
    }
    if claims.exp < chrono::Utc::now().timestamp() {
        return Err(invalid("expired"));
    }

    let user_id = find_or_create_user(state, &claims, link_user_id).await?;

    if let Some(group) = oidc.oidc_admin_group.as_deref().filter(|g| !g.is_empty()) {
        let is_admin = claims.groups.as_ref().is_some_and(|g| g.iter().any(|x| x == group));
        sqlx::query("UPDATE users SET is_admin = $2 WHERE id = $1")
            .bind(user_id)
            .bind(is_admin)
            .execute(&state.db)
            .await?;
    }
    Ok(user_id)
}

fn decode_claims(id_token: &str) -> AppResult<Claims> {
    let payload = id_token
        .split('.')
        .nth(1)
        .ok_or_else(|| AppError::bad_request("oidc_invalid_token", "malformed ID token"))?;
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(payload.trim_end_matches('='))
        .map_err(|_| AppError::bad_request("oidc_invalid_token", "malformed ID token"))?;
    serde_json::from_slice(&bytes).map_err(|_| AppError::bad_request("oidc_invalid_token", "malformed ID token"))
}

async fn find_or_create_user(state: &AppState, c: &Claims, link_user_id: Option<Uuid>) -> AppResult<Uuid> {
    let db = &state.db;
    let existing: Option<Uuid> =
        sqlx::query_scalar("SELECT user_id FROM user_identities WHERE issuer = $1 AND subject = $2")
            .bind(&c.iss)
            .bind(&c.sub)
            .fetch_optional(db)
            .await?;

    if let Some(link_to) = link_user_id {
        return match existing {
            Some(uid) if uid == link_to => Ok(uid),
            Some(_) => Err(AppError::Conflict(
                "oidc_already_linked",
                "this login is already linked to another account".into(),
            )),
            None => {
                insert_identity(&mut *db.acquire().await?, link_to, c).await?;
                Ok(link_to)
            }
        };
    }
    if let Some(uid) = existing {
        return Ok(uid);
    }

    let user_count: i64 = sqlx::query_scalar("SELECT count(*) FROM users").fetch_one(db).await?;
    if user_count > 0 && !state.cfg.oidc.oidc_auto_register {
        return Err(AppError::bad_request(
            "registration_closed",
            "no account is linked to this login; log in with a password and link it in Settings",
        ));
    }

    let base = c
        .preferred_username
        .clone()
        .or_else(|| c.email.as_ref().and_then(|e| e.split('@').next().map(str::to_string)))
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "user".to_string());
    let mut username = base.clone();
    let mut n = 2;
    while sqlx::query_scalar::<_, bool>("SELECT EXISTS (SELECT 1 FROM users WHERE lower(username) = lower($1))")
        .bind(&username)
        .fetch_one(db)
        .await?
    {
        username = format!("{base}-{n}");
        n += 1;
    }

    let id = Uuid::new_v4();
    let mut tx = db.begin().await?;
    sqlx::query("INSERT INTO users (id, username, password_hash, display_name, is_admin) VALUES ($1, $2, NULL, $3, $4)")
        .bind(id)
        .bind(&username)
        .bind(&c.name)
        .bind(user_count == 0)
        .execute(&mut *tx)
        .await?;
    insert_identity(&mut tx, id, c).await?;
    tx.commit().await?;
    Ok(id)
}

async fn insert_identity(db: &mut sqlx::PgConnection, user_id: Uuid, c: &Claims) -> sqlx::Result<()> {
    sqlx::query("INSERT INTO user_identities (id, user_id, issuer, subject, email) VALUES ($1, $2, $3, $4, $5)")
        .bind(Uuid::new_v4())
        .bind(user_id)
        .bind(&c.iss)
        .bind(&c.sub)
        .bind(&c.email)
        .execute(db)
        .await?;
    Ok(())
}
