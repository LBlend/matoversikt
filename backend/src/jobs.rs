//! Tiny Postgres-backed job queue and the worker loop that drains it.

use std::time::Duration;

use serde_json::{Value, json};
use uuid::Uuid;

use crate::{AppState, pipeline};

pub const PROCESS_RECEIPT: &str = "process_receipt";
const MAX_ATTEMPTS: i32 = 3;

pub async fn enqueue_receipt(db: &sqlx::PgPool, receipt_id: Uuid) -> sqlx::Result<()> {
    sqlx::query("INSERT INTO jobs (id, kind, payload) VALUES ($1, $2, $3)")
        .bind(Uuid::new_v4())
        .bind(PROCESS_RECEIPT)
        .bind(json!({ "receipt_id": receipt_id }))
        .execute(db)
        .await?;
    Ok(())
}

#[derive(sqlx::FromRow)]
struct Job {
    id: Uuid,
    kind: String,
    payload: Value,
    attempts: i32,
}

async fn claim(db: &sqlx::PgPool) -> sqlx::Result<Option<Job>> {
    sqlx::query_as(
        "UPDATE jobs SET status = 'running', locked_at = now(), attempts = attempts + 1
         WHERE id = (SELECT id FROM jobs WHERE status = 'queued' AND run_after <= now()
                     ORDER BY created_at FOR UPDATE SKIP LOCKED LIMIT 1)
         RETURNING id, kind, payload, attempts",
    )
    .fetch_optional(db)
    .await
}

/// Runs forever, processing one job at a time (the LLM is the bottleneck anyway).
pub async fn run_worker(state: AppState) -> anyhow::Result<()> {
    // Jobs left 'running' by a crashed worker are retried.
    sqlx::query("UPDATE jobs SET status = 'queued' WHERE status = 'running' AND locked_at < now() - interval '30 minutes'")
        .execute(&state.db)
        .await?;
    tracing::info!(llm = state.llm.base_url(), "worker started");

    loop {
        let job = match claim(&state.db).await {
            Ok(Some(job)) => job,
            Ok(None) => {
                tokio::time::sleep(Duration::from_secs(2)).await;
                continue;
            }
            Err(e) => {
                tracing::error!(error = ?e, "claiming job failed");
                tokio::time::sleep(Duration::from_secs(10)).await;
                continue;
            }
        };
        tracing::info!(job = %job.id, kind = job.kind, attempt = job.attempts, "running job");
        let result = run_job(&state, &job).await;
        if let Err(e) = finish(&state, &job, result).await {
            tracing::error!(error = ?e, job = %job.id, "recording job result failed");
        }
    }
}

async fn run_job(state: &AppState, job: &Job) -> anyhow::Result<()> {
    match job.kind.as_str() {
        PROCESS_RECEIPT => {
            let id: Uuid = serde_json::from_value(job.payload["receipt_id"].clone())?;
            pipeline::process_receipt(state, id).await
        }
        other => anyhow::bail!("unknown job kind {other}"),
    }
}

async fn finish(state: &AppState, job: &Job, result: anyhow::Result<()>) -> sqlx::Result<()> {
    let db = &state.db;
    match result {
        Ok(()) => {
            sqlx::query("UPDATE jobs SET status = 'done', last_error = NULL WHERE id = $1")
                .bind(job.id)
                .execute(db)
                .await?;
        }
        Err(e) => {
            let msg = format!("{e:#}");
            tracing::warn!(job = %job.id, error = msg, "job failed");
            let retry = job.attempts < MAX_ATTEMPTS;
            sqlx::query(
                "UPDATE jobs SET status = $2, last_error = $3,
                     run_after = now() + make_interval(secs => 30 * attempts * attempts)
                 WHERE id = $1",
            )
            .bind(job.id)
            .bind(if retry { "queued" } else { "failed" })
            .bind(&msg)
            .execute(db)
            .await?;
            if job.kind == PROCESS_RECEIPT
                && let Ok(id) = serde_json::from_value::<Uuid>(job.payload["receipt_id"].clone())
            {
                sqlx::query("UPDATE receipts SET status = $2, error = $3, updated_at = now() WHERE id = $1")
                    .bind(id)
                    .bind(if retry { "pending" } else { "failed" })
                    .bind(&msg)
                    .execute(db)
                    .await?;
            }
        }
    }
    Ok(())
}
