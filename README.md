# Matoversikt

Self-hosted grocery receipt tracker for the Norwegian market. Upload a photo or PDF of a receipt,
and a local AI model reads it: store, date, every line, discounts and pant. Lines are matched to
products with pack sizes and categories, so you can see:

- spending per month, per store, per chain (Kiwi, Rema 1000, Coop Extra, ...) and per group
  (NorgesGruppen, Coop, Reitan)
- spending per category (dairy → cheese → ...), with drill-down
- price history per product, compared per kg / litre / piece, so a 700 g and a 1 kg cheese are
  comparable
- your **personal inflation**: a price index built from what you actually buy, next to the official
  consumer price index from Statistics Norway (SSB), overall and per category (your cheese prices
  vs SSB's "Ost")
- **chain comparison**: how much cheaper or more expensive one chain is for the items you buy at both
- search by product or category ("ost", "meieri", "cheese", "dairy")

When the app isn't sure which product or pack size a line is, it **asks you** and remembers the
answer for next time.

The UI is in Norwegian and English, with light and dark mode. Everything runs locally; no data
leaves your server. The only outgoing request is a daily download of public price statistics from
SSB (`data.ssb.no`), which sends nothing about you; set `SSB_ENABLED=false` to turn it off.

## Quick start

```sh
cp .env.example .env          # set POSTGRES_PASSWORD at least
docker compose --profile ollama up -d --build
docker compose exec ollama ollama pull qwen2.5vl:3b
```

Open http://localhost:8080 and create the first account (it becomes the admin).

Already running Ollama (or another OpenAI-compatible server) elsewhere? Skip `--profile ollama` and
set `LLM_BASE_URL` in `.env`, e.g. `http://192.168.1.10:11434/v1`.

## Choosing a model

Pick the model under **Settings → AI model**. Suggestions:

| Hardware | Model | Notes |
|---|---|---|
| CPU only | `qwen2.5vl:3b` | Works, but a photo takes 1–3 minutes. PDFs with text are much faster. |
| GPU 8 GB | `qwen2.5vl:7b` | Good balance. |
| GPU 16 GB+ | `qwen3-vl:8b` | More accurate. |

Install a model with `docker compose exec ollama ollama pull <model>`; it then shows up in Settings.
For a GPU, uncomment the `deploy` block of the `ollama` service in `compose.yml` (needs the NVIDIA
container toolkit).

Digital receipts (PDF with text) are read without OCR, so they are both faster and more accurate
than photos.

## Reverse proxy

The app serves everything (web UI + API) on one port and doesn't include a proxy, so use whatever
you already have. Examples are in [`deploy/`](deploy/):

- **nginx**: [`deploy/nginx.conf`](deploy/nginx.conf). Remember `client_max_body_size`, since phone
  photos are larger than nginx's 1 MB default.
- **Traefik**: [`deploy/compose.traefik.yml`](deploy/compose.traefik.yml)
- **Caddy**: [`deploy/Caddyfile`](deploy/Caddyfile)

Set `PUBLIC_URL` to the address users open (e.g. `https://mat.example.com`). Sub-paths work too:
`PUBLIC_URL=https://example.com/matoversikt`.

## Single sign-on (Authentik, Keycloak, ...)

Any OpenID Connect provider works. For Authentik:

1. Create an **OAuth2/OpenID Provider** (confidential client) and an Application using it.
2. Redirect URI: `<PUBLIC_URL>/api/v1/auth/oidc/callback`
3. In `.env`:
   ```
   PUBLIC_URL=https://mat.example.com
   OIDC_ISSUER_URL=https://auth.example.com/application/o/<application-slug>/
   OIDC_CLIENT_ID=...
   OIDC_CLIENT_SECRET=...
   OIDC_BUTTON_LABEL=Authentik
   ```

New SSO users get an account on first login (`OIDC_AUTO_REGISTER`). Control who gets in by binding
the application to a group in Authentik. Members of `OIDC_ADMIN_GROUP` become admins. An existing
password account can be linked under **Settings → Account**. Set `DISABLE_PASSWORD_LOGIN=true` to
allow only SSO.

## API and mobile apps

Everything the web UI does goes through a REST API under `/api/v1`, documented as OpenAPI 3.1 at
`/api/openapi.json`. Authenticate with `POST /api/v1/auth/login` (or create a key under
**Settings → API keys**) and send `Authorization: Bearer <token>`.

## Backups

Back up the `pgdata` volume (or run `docker compose exec db pg_dump -U matoversikt matoversikt`)
and the `uploads` volume (the original receipt files).

## Development

See [`CLAUDE.md`](CLAUDE.md) for commands and [`docs/PLAN.md`](docs/PLAN.md) for architecture,
decisions and progress.

- Backend: Rust (Axum, SQLx, utoipa), in `backend/`
- Frontend: React + Vite + TypeScript (TanStack Router/Query, Tailwind, ECharts), in `frontend/`
- Database: PostgreSQL 17; the job queue also lives in Postgres
