//! Password hashing and bearer-token authentication.
//!
//! Clients (web and mobile) log in with username + password and get an opaque token back.
//! Only the sha256 of the token is stored. Send it as `Authorization: Bearer <token>`.

use argon2::{
    Argon2,
    password_hash::{PasswordHasher, PasswordVerifier, phc::PasswordHash},
};
use axum::{
    extract::FromRequestParts,
    http::{Method, request::Parts},
};
use base64::Engine;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::{
    AppState,
    error::{AppError, AppResult},
};

pub fn hash_password(password: &str) -> anyhow::Result<String> {
    Argon2::default()
        .hash_password(password.as_bytes())
        .map(|h| h.to_string())
        .map_err(|e| anyhow::anyhow!("hashing password: {e}"))
}

pub fn verify_password(password: &str, hash: &str) -> bool {
    match PasswordHash::new(hash) {
        Ok(parsed) => Argon2::default()
            .verify_password(password.as_bytes(), &parsed)
            .is_ok(),
        Err(_) => false,
    }
}

pub fn hash_token(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}

/// Creates a token for the user and returns the raw token (shown to the client once).
pub async fn create_token(db: &sqlx::PgPool, user_id: Uuid, name: &str) -> AppResult<String> {
    let bytes: [u8; 32] = rand::random();
    let token = format!(
        "mo_{}",
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
    );
    sqlx::query("INSERT INTO api_tokens (id, user_id, token_hash, name) VALUES ($1, $2, $3, $4)")
        .bind(Uuid::new_v4())
        .bind(user_id)
        .bind(hash_token(&token))
        .bind(name)
        .execute(db)
        .await?;
    Ok(token)
}

/// Requests a read-only account may make: reading, and logging out.
fn is_safe_request(method: &Method, path: &str) -> bool {
    matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS)
        || (*method == Method::POST && path.ends_with("/auth/logout"))
}

/// The authenticated user. Add as a handler argument to require login.
#[derive(Debug, Clone)]
pub struct AuthUser {
    pub id: Uuid,
    pub is_admin: bool,
    pub token_id: Uuid,
}

impl AuthUser {
    pub fn require_admin(&self) -> AppResult<()> {
        if self.is_admin { Ok(()) } else { Err(AppError::Forbidden) }
    }
}

impl FromRequestParts<AppState> for AuthUser {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Self::Rejection> {
        let header = parts
            .headers
            .get(axum::http::header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .ok_or(AppError::Unauthorized)?;
        let token = header
            .strip_prefix("Bearer ")
            .ok_or(AppError::Unauthorized)?
            .trim();

        let row: Option<(Uuid, Uuid, bool, String)> = sqlx::query_as(
            "UPDATE api_tokens t SET last_used_at = now()
             FROM users u
             WHERE t.token_hash = $1 AND u.id = t.user_id
               AND (t.expires_at IS NULL OR t.expires_at > now())
             RETURNING t.id, u.id, u.is_admin, u.username",
        )
        .bind(hash_token(token))
        .fetch_optional(&state.db)
        .await?;

        let (token_id, id, is_admin, username) = row.ok_or(AppError::Unauthorized)?;
        // Read-only accounts (public demo): every request that could change something is refused
        // here, so no handler can forget the check. Logging out is still allowed.
        if state.cfg.is_read_only(&username) && !is_safe_request(&parts.method, parts.uri.path()) {
            return Err(AppError::ReadOnly);
        }
        Ok(AuthUser { id, is_admin, token_id })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_roundtrip() {
        let hash = hash_password("hunter42").unwrap();
        assert!(verify_password("hunter42", &hash));
        assert!(!verify_password("wrong", &hash));
    }

    #[test]
    fn read_only_requests() {
        assert!(is_safe_request(&Method::GET, "/api/v1/receipts"));
        assert!(is_safe_request(&Method::POST, "/api/v1/auth/logout"));
        assert!(is_safe_request(&Method::POST, "/matoversikt/api/v1/auth/logout"));
        assert!(!is_safe_request(&Method::POST, "/api/v1/receipts"));
        assert!(!is_safe_request(&Method::PATCH, "/api/v1/auth/me"));
        assert!(!is_safe_request(&Method::DELETE, "/api/v1/receipts/x"));
        assert!(!is_safe_request(&Method::PUT, "/api/v1/settings/llm"));
    }
}
