mod api;
mod auth;
mod catalog;
mod config;
mod error;
mod files;
mod jobs;
mod llm;
mod oidc;
mod pipeline;
mod spa;
mod ssb;
mod stats;

use std::sync::Arc;

use anyhow::Context;
use clap::{Parser, Subcommand};
use sqlx::postgres::PgPoolOptions;
use tracing_subscriber::EnvFilter;

use crate::config::Config;

#[derive(Parser)]
#[command(name = "matoversikt", about = "Self-hosted grocery receipt tracker")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run the HTTP server (API + web app).
    Serve(Config),
    /// Run the background worker that processes receipts.
    Worker(Config),
    /// Apply database migrations and exit.
    Migrate(Config),
    /// Print the OpenAPI spec as JSON (used to generate API clients).
    Openapi,
}

/// Shared state for handlers and the worker.
#[derive(Clone)]
pub struct AppState {
    pub db: sqlx::PgPool,
    pub cfg: Arc<Config>,
    pub llm: llm::LlmClient,
    pub http: reqwest::Client,
    pub oidc: Arc<tokio::sync::OnceCell<oidc::Discovery>>,
}

async fn build_state(cfg: Config) -> anyhow::Result<AppState> {
    let db = PgPoolOptions::new()
        .max_connections(10)
        .connect(&cfg.database_url)
        .await
        .context("connecting to database")?;
    sqlx::migrate!("./migrations").run(&db).await.context("running migrations")?;
    tokio::fs::create_dir_all(cfg.uploads_dir()).await.context("creating uploads dir")?;
    Ok(AppState {
        db,
        llm: llm::LlmClient::new(&cfg)?,
        http: reqwest::Client::builder().timeout(std::time::Duration::from_secs(15)).build()?,
        oidc: Arc::new(tokio::sync::OnceCell::new()),
        cfg: Arc::new(cfg),
    })
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info,sqlx=warn".into()))
        .init();

    match Cli::parse().command {
        Command::Serve(cfg) => {
            let state = build_state(cfg).await?;
            if state.cfg.run_worker {
                let worker_state = state.clone();
                tokio::spawn(async move {
                    if let Err(e) = jobs::run_worker(worker_state).await {
                        tracing::error!(error = ?e, "worker stopped");
                    }
                });
            }
            if state.cfg.ssb_enabled {
                tokio::spawn(ssb::run(state.clone()));
            }
            let app = api::app(state.clone());
            let listener = tokio::net::TcpListener::bind(&state.cfg.bind_addr).await?;
            tracing::info!(addr = state.cfg.bind_addr, base_path = state.cfg.base_path(), "listening");
            axum::serve(listener, app).with_graceful_shutdown(shutdown_signal()).await?;
        }
        Command::Worker(cfg) => {
            let state = build_state(cfg).await?;
            tokio::select! {
                r = jobs::run_worker(state) => r?,
                _ = shutdown_signal() => {}
            }
        }
        Command::Migrate(cfg) => {
            build_state(cfg).await?;
            tracing::info!("migrations applied");
        }
        Command::Openapi => {
            println!("{}", serde_json::to_string_pretty(&api::openapi())?);
        }
    }
    Ok(())
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut s) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            s.recv().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
}
