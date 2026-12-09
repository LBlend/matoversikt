use std::path::PathBuf;

/// Runtime configuration. Every option can be set with an environment variable.
#[derive(clap::Args, Debug, Clone)]
pub struct Config {
    /// Postgres connection string.
    #[arg(long, env = "DATABASE_URL")]
    pub database_url: String,

    /// Directory for uploaded receipt files.
    #[arg(long, env = "DATA_DIR", default_value = "./data")]
    pub data_dir: PathBuf,

    /// Address the HTTP server listens on.
    #[arg(long, env = "BIND_ADDR", default_value = "0.0.0.0:8080")]
    pub bind_addr: String,

    /// Serve the app under a sub-path, e.g. "/matoversikt". Empty = root.
    #[arg(long, env = "BASE_PATH", default_value = "")]
    pub base_path: String,

    /// Public URL of the app as seen by browsers, including any sub-path,
    /// e.g. "https://mat.example.com". Required for OIDC login (used for the redirect URL).
    #[arg(long, env = "PUBLIC_URL")]
    pub public_url: Option<String>,

    /// Allow creating more accounts after the first (admin) account exists.
    #[arg(long, env = "ALLOW_REGISTRATION", default_value_t = false)]
    pub allow_registration: bool,

    /// Disable username/password login (only OIDC). Requires OIDC to be configured.
    #[arg(long, env = "DISABLE_PASSWORD_LOGIN", default_value_t = false)]
    pub disable_password_login: bool,

    /// Comma-separated usernames that may only look, e.g. a public demo account. Every change
    /// (upload, edit, delete, settings, tokens) is refused for them.
    #[arg(long, env = "READ_ONLY_USERS", value_delimiter = ',', default_value = "")]
    pub read_only_users: Vec<String>,

    /// Public demo: "username:password" shown on the login page. That account is always read-only.
    #[arg(long, env = "DEMO_LOGIN")]
    pub demo_login: Option<String>,

    #[command(flatten)]
    pub oidc: OidcConfig,

    /// Max upload size in megabytes.
    #[arg(long, env = "MAX_UPLOAD_MB", default_value_t = 25)]
    pub max_upload_mb: usize,

    /// OpenAI-compatible endpoint, e.g. http://ollama:11434/v1
    #[arg(long, env = "LLM_BASE_URL", default_value = "http://localhost:11434/v1")]
    pub llm_base_url: String,

    /// API key for the LLM endpoint (not needed for Ollama).
    #[arg(long, env = "LLM_API_KEY")]
    pub llm_api_key: Option<String>,

    /// Default vision model, used until one is picked in Settings.
    #[arg(long, env = "LLM_VISION_MODEL", default_value = "qwen2.5vl:3b")]
    pub llm_vision_model: String,

    /// Default text model (PDF text, product normalization). Unset = use the vision model,
    /// so only one model has to be loaded (recommended on CPU-only servers).
    #[arg(long, env = "LLM_TEXT_MODEL")]
    pub llm_text_model: Option<String>,

    /// Timeout for one LLM request, in seconds. CPU inference can be slow.
    #[arg(long, env = "LLM_TIMEOUT_SECS", default_value_t = 600)]
    pub llm_timeout_secs: u64,

    /// Photos are scaled down to at most this many pixels before going to the vision model.
    /// Receipts are tall and narrow, so this limits total pixels rather than the longest side.
    /// More pixels = better reading of small text, but slower (especially on CPU).
    #[arg(long, env = "LLM_IMAGE_MAX_PIXELS", default_value_t = 1_500_000)]
    pub llm_image_max_pixels: u32,

    /// Time zone receipts are printed in; also used for grouping statistics by month.
    #[arg(long, env = "TIMEZONE", default_value = "Europe/Oslo")]
    pub timezone: chrono_tz::Tz,

    /// Also run the background worker inside the `serve` process (single-container setups).
    #[arg(long, env = "RUN_WORKER", default_value_t = false)]
    pub run_worker: bool,

    /// Download the official consumer price index from Statistics Norway (data.ssb.no) once a
    /// day, to compare with your own prices. Only public statistics are fetched; nothing about
    /// you or your receipts is sent. Set to false to keep the server fully offline.
    #[arg(long, env = "SSB_ENABLED", default_value_t = true, action = clap::ArgAction::Set)]
    pub ssb_enabled: bool,
}

/// Generic OpenID Connect login (Authentik, Keycloak, Zitadel, Google, ...).
/// Enabled when issuer, client id and client secret are set.
#[derive(clap::Args, Debug, Clone)]
pub struct OidcConfig {
    /// Issuer URL. Authentik: https://auth.example.com/application/o/<app-slug>/
    #[arg(long, env = "OIDC_ISSUER_URL")]
    pub oidc_issuer_url: Option<String>,

    #[arg(long, env = "OIDC_CLIENT_ID")]
    pub oidc_client_id: Option<String>,

    #[arg(long, env = "OIDC_CLIENT_SECRET")]
    pub oidc_client_secret: Option<String>,

    #[arg(long, env = "OIDC_SCOPES", default_value = "openid profile email")]
    pub oidc_scopes: String,

    /// Text on the login button, e.g. "Authentik".
    #[arg(long, env = "OIDC_BUTTON_LABEL", default_value = "SSO")]
    pub oidc_button_label: String,

    /// Create an account automatically the first time someone logs in via OIDC.
    /// The very first account is always created (and becomes admin).
    #[arg(long, env = "OIDC_AUTO_REGISTER", default_value_t = true, action = clap::ArgAction::Set)]
    pub oidc_auto_register: bool,

    /// If set, members of this group (from the `groups` claim) become admins on login.
    #[arg(long, env = "OIDC_ADMIN_GROUP")]
    pub oidc_admin_group: Option<String>,
}

impl OidcConfig {
    pub fn enabled(&self) -> bool {
        [&self.oidc_issuer_url, &self.oidc_client_id, &self.oidc_client_secret]
            .iter()
            .all(|v| v.as_deref().is_some_and(|s| !s.is_empty()))
    }
}

impl Config {
    /// DEMO_LOGIN split into (username, password).
    pub fn demo_login(&self) -> Option<(&str, &str)> {
        let (user, password) = self.demo_login.as_deref()?.split_once(':')?;
        Some((user.trim(), password)).filter(|(u, p)| !u.is_empty() && !p.is_empty())
    }

    /// The account may not change anything (READ_ONLY_USERS, or the DEMO_LOGIN account).
    pub fn is_read_only(&self, username: &str) -> bool {
        let username = username.trim();
        self.demo_login().is_some_and(|(u, _)| u.eq_ignore_ascii_case(username))
            || self.read_only_users.iter().any(|u| !u.trim().is_empty() && u.trim().eq_ignore_ascii_case(username))
    }

    /// PUBLIC_URL without trailing slash.
    pub fn public_url(&self) -> Option<String> {
        self.public_url.as_deref().map(|u| u.trim_end_matches('/').to_string()).filter(|u| !u.is_empty())
    }

    pub fn uploads_dir(&self) -> PathBuf {
        self.data_dir.join("uploads")
    }

    /// Normalized base path: "" or "/something" (no trailing slash).
    /// Taken from BASE_PATH, or else from the path part of PUBLIC_URL.
    pub fn base_path(&self) -> String {
        let from_public = self
            .public_url
            .as_deref()
            .and_then(|u| reqwest::Url::parse(u).ok())
            .map(|u| u.path().to_string())
            .unwrap_or_default();
        let raw = if self.base_path.trim().is_empty() { from_public.as_str() } else { self.base_path.as_str() };
        let trimmed = raw.trim().trim_end_matches('/');
        if trimmed.is_empty() {
            String::new()
        } else if trimmed.starts_with('/') {
            trimmed.to_string()
        } else {
            format!("/{trimmed}")
        }
    }
}
