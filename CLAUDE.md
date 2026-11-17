# Matoversikt

Self-hosted grocery receipt tracker (Rust backend + React SPA, Docker). Norwegian market.

**Start every session by reading `docs/PLAN.md`.** It holds the agreed decisions, architecture,
milestones and the progress log. At the end of a session, update the milestone checkboxes and add a
progress-log entry (what was done, what's next, known issues).

## Rules
- Decisions in `docs/PLAN.md` section 2 were made with the owner. Don't change them without asking.
- Offline by default: never add calls to external services without asking the owner first and
  explaining what data is sent and why. The one approved exception is SSB (`backend/src/ssb.rs`,
  `SSB_ENABLED`); see `docs/PLAN.md` section 2.
- No bundled reverse proxy; the app must work behind any proxy (nginx, Traefik, Caddy) and under a
  sub-path (`BASE_PATH` / `PUBLIC_URL`). Use relative URLs in the frontend (`basePath` in `api/client.ts`).
- All UI text goes through i18n: add keys to both `frontend/src/i18n/nb.json` and `en.json`.
  Backend errors return a stable `code`; translate it under `errors.<code>`.
- Colors come from CSS tokens in `frontend/src/index.css` (light + dark). Charts use the
  `--series-N` slots in fixed order and fold extra series into "Other" (`components/charts.ts`).
- Receipt data is scoped per user; the product catalogue, tags, stores and chains are shared.
- sqlx 0.9 needs `AssertSqlSafe(...)` around SQL built with `format!`. Only build SQL from constants;
  user input always goes through `.bind()`.

## Commands
- Dev database: `DEV_DB_PORT=5433 docker compose -f compose.dev.yml up -d`
  (then `DATABASE_URL=postgres://matoversikt:matoversikt@127.0.0.1:5433/matoversikt`)
- Backend: `cd backend && cargo run -- serve` (add `RUN_WORKER=true` to process receipts in the
  same process, or run `cargo run -- worker` separately). Needs `pdftotext`/`pdftoppm` (poppler).
- Frontend dev server: `cd frontend && pnpm dev` (proxies `/api` to `API_URL`, default `localhost:8080`)
- After changing API endpoints/types: `cd frontend && pnpm gen:api` (regenerates `src/api/schema.d.ts`)
- The release binary embeds `frontend/dist`: run `pnpm build` before `cargo build` to update the UI.
- Tests: `cd backend && cargo test`; `cd frontend && pnpm typecheck`
- Full stack: `cp .env.example .env && docker compose up -d --build`

## Environment notes (owner's machine)
- Port 5432 is taken by another container; use `DEV_DB_PORT=5433`.
- The owner's zsh has a `chpwd` hook that runs `eza --git` after every `cd`, and it sometimes hangs
  the Claude Code bash tool. Don't `cd`: use `pnpm -C frontend ...`, `cargo ... --manifest-path
  backend/Cargo.toml` and absolute paths. Prefer the Write/Edit tools for file changes.
