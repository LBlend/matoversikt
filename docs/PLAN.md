# Matoversikt — plan & progress

Living document. **Update the "Progress log" and milestone checkboxes at the end of every work session**
so the next person (or Claude session) can pick up where you left off.

## 1. Goal

Self-hosted web app for grocery receipts:

- Upload receipts as **photo** (phone camera) or **PDF** (digital receipts).
- OCR / LLM extraction → line items → **canonical products** with size, brand and **tags**
  (e.g. "Jarlsberg gulost 1000 g" → tags `cheese` → `dairy`).
- **Price per kg / litre / piece** so different pack sizes are comparable. If the size or product
  is ambiguous, the app **asks the user** (review queue) instead of guessing.
- Statistics: spend per month, per store, per chain, per product category.
- **Inflation monitor**: price history per product + a personal price index.
- **Chain comparison**: price difference between two chains for products bought at both.
- Search products by name or tag.
- Future: mobile app using the same API.

## 2. Decisions (agreed with the owner, don't change without asking)

| Topic | Decision | Why |
|---|---|---|
| Backend | **Rust**: Axum, SQLx (Postgres), utoipa (OpenAPI) | Small memory footprint next to a local LLM; owner's choice |
| Frontend | **React + Vite + TypeScript**, TanStack Router + Query, Tailwind, ECharts | Plain static SPA, no Node server; skills carry over to React Native. **Not Next.js** (owner's explicit choice) |
| API | REST under `/api/v1`, OpenAPI spec at `/api/openapi.json`, bearer-token auth | Mobile app can generate a client from the spec and log in with tokens |
| LLM | Any **OpenAI-compatible** endpoint (Ollama by default). Model chosen in Settings UI | Server has **no GPU yet**; model must fit whatever hardware is used |
| OCR | PDFs: text layer via `pdftotext` (poppler). Photos / scanned PDFs: vision LLM | Digital PDFs need no OCR; vision LLMs handle crumpled thermal paper better than Tesseract |
| Database | PostgreSQL 17 + `pg_trgm` | Fuzzy search, time-series SQL |
| Jobs | Postgres job table (`FOR UPDATE SKIP LOCKED`), separate `worker` process (same binary) | No Redis needed |
| Deployment | `docker compose`, **no bundled reverse proxy**. App exposes one HTTP port (API + SPA). Example configs for nginx / Traefik / Caddy in `deploy/` | Owner uses nginx; others must be free to use anything |
| Login | Username/password **and** generic **OIDC** (Authentik, Keycloak, Zitadel, Google, ...). Optional `DISABLE_PASSWORD_LOGIN`. An OIDC identity can be linked to an existing account from Settings | Owner uses Authentik |
| Theme | Light / dark / follow system | Owner request |
| Users | Single user now, **multi-user ready**: all receipts are scoped by `user_id`; product catalogue, tags, stores and chains are shared | |
| Language | UI in **Norwegian (nb) and English (en)**. Tags have `name_nb` + `name_en` | |
| Network | **Offline by default.** Any external service must be optional, and the owner must be told *what* and *why* first. Exception approved by the owner: SSB (below) | Privacy |

### External services
- **SSB KPI** (data.ssb.no), **enabled** (owner approved 2026-11-18): official Norwegian consumer
  price index, table 14700 (2025=100, monthly, published ~10th of the month after). Downloaded once a
  day by the `serve` process (`backend/src/ssb.rs`) for the codes tags map to (`tags.ssb_code`,
  seeded in `migrations/0003_ssb.sql`; nearest ancestor's code is used). Plain GET, sends nothing
  personal. Off with `SSB_ENABLED=false`. Data is CC BY 4.0: keep the source line in the UI.
  Note: the older table 03013 (2015=100) stopped at 2025M12; don't switch back to it.
- **Kassalapp API** (kassal.app), NOT enabled, ask first: Norwegian product database (EAN, sizes,
  categories). Would improve automatic size/tag detection. Sends product names to a third party.

## 3. Architecture

```
            any reverse proxy (nginx / traefik / caddy / none)
                               │  :8080
┌──────────────────────────────▼──────────────────────────────┐
│ app container: `matoversikt serve`                           │
│   /api/v1/*  REST API (Axum)        /*  embedded React SPA   │
└───────────────┬─────────────────────────────────────────────┘
                │ Postgres (data + job queue)
┌───────────────▼─────────────┐    ┌──────────────────────────┐
│ worker: `matoversikt worker` │───▶│ LLM (Ollama / llama.cpp / │
│ PDF text, image resize, LLM │    │ vLLM / any OpenAI-compat) │
└─────────────────────────────┘    └──────────────────────────┘
uploads volume: /data/uploads (original receipt files)
```

### Receipt pipeline (worker)
1. Upload → file saved (sha256 for duplicate detection) → receipt `pending` → job queued.
2. **Extract**: PDF with text layer → `pdftotext -layout` → text model.
   Image / scanned PDF → EXIF-rotate, downscale → vision model. Output is JSON constrained by a
   schema: store, date, total, lines (raw text, qty, unit, unit price, line total, discount, deposit).
3. **Validate**: sum of lines vs receipt total. Mismatch → receipt `needs_review`.
4. **Match lines to products**:
   a. Known mapping `(chain, normalized raw text) → variant` → use it, no LLM call.
   b. Otherwise LLM normalizes the line (canonical name, brand, size, unit, sold-by-weight, tags,
      confidence), given trigram-similar existing products as candidates.
   c. Confident → link/create product + variant. Unknown size or low confidence → line goes to the
      **review queue** with suggestions.
5. Compute `price_per_unit` (NOK per kg / l / pcs) for each linked line.
6. User confirmations become **confirmed mappings**, so the same text at the same chain never needs
   the LLM again.

### Data model (see `backend/migrations/`)
- `users`, `api_tokens` (hashed bearer tokens)
- `chains` (name, group e.g. NorgesGruppen) → `stores` (name, address, org number)
- `tags` (slug, name_nb, name_en, parent_id) — hierarchical; tagging "cheese" implies "dairy"
- `products` (canonical "Jarlsberg gulost", brand, unit kind) → `product_variants` (size + unit, EAN;
  size NULL = sold loose by weight) ; `product_tags`
- `receipts` (user, store, date, total, status) → `receipt_files`, `receipt_lines`
  (raw text, qty, prices, variant, normalized amount, price_per_unit, review flags + suggestions)
- `line_mappings` (chain, normalized text → variant, confirmed)
- `jobs` (queue), `settings` (server-wide key/value, e.g. selected LLM models)

### Statistics
- Spend per month, grouped by chain / store / top-level tag.
- Product price history: price per unit over time, per chain.
- **Personal inflation index**: for each month, every product bought is compared with its previous
  observed price per unit; spend-weighted geometric mean of the ratios, chained month to month (base 100).
- **Chain comparison**: products bought at both chains in the period; median price per unit at each;
  basket difference = geometric mean of ratios; shows number of products so the user can judge reliability.
- **SSB comparison**: the official index for the chosen category (or "01 food and non-alcoholic
  beverages" for all items) is rebased to the personal index's first month and drawn next to it.
  Per category (`/stats/inflation/categories`): the personal index restricted to that tag vs SSB,
  over the months both cover (SSB lags about a month). Few compared purchases are flagged in the UI.

## 4. LLM model presets (shown in Settings)

| Hardware | Vision model (photos) | Text model (PDF text, normalization) |
|---|---|---|
| CPU only, ≥ 8 GB RAM | `qwen2.5vl:3b` (slow: 1–3 min per photo) | same model |
| GPU 8 GB | `qwen2.5vl:7b` | same model |
| GPU ≥ 16 GB | `qwen3-vl:8b` or larger | same model |

By default the text model is the vision model, so only one model has to be loaded (important on
CPU). A separate text model can be set. Any model served by the endpoint can be picked in Settings
(presets live in `backend/src/api/settings.rs`). Photos are downscaled to `LLM_IMAGE_MAX_PIXELS`
(total pixels, not longest side, because receipts are tall and narrow). Thinking models work
(`<think>` blocks are stripped) but are slow; prefer instruct models.

## 5. Repository layout

```
backend/            Rust crate `matoversikt` (subcommands: serve, worker, migrate, openapi)
  migrations/       SQLx migrations (run automatically on start)
  src/
frontend/           React + Vite SPA (built into backend binary at release build)
deploy/             Reverse-proxy examples (nginx, traefik, caddy)
tools/              Dev helpers: mock LLM, test PDF generator, screenshot script
docs/PLAN.md        This file
compose.yml         app + worker + postgres (+ optional ollama profile)
Dockerfile          Multi-stage: frontend build → Rust build → slim runtime with poppler
```

## 6. Milestones

- [x] **M1 Skeleton**: repo layout, Cargo + Vite projects, Dockerfile, compose, deploy examples, README
- [x] **M2 Database & auth**: migrations, seed chains + tags, first-run setup, login, bearer tokens, OIDC
- [x] **M3 Upload & pipeline**: upload endpoint, file storage, job queue, worker, PDF text, image prep,
      LLM client, extraction, validation
- [x] **M4 Product matching**: mappings, LLM normalization, auto-create products, review queue API
- [x] **M5 Frontend core**: i18n (nb/en), login/setup + SSO, upload (camera + drag-drop), receipt
      list/detail with original file, line editing, review queue UI, light/dark/system theme
- [x] **M6 Statistics**: monthly spend (chain/group/store/category), category drill-down, product price
      history, inflation index + movers, chain comparison: API + charts
- [x] **M7 Search & catalogue**: product search by name/tag, product/tag editing, merge duplicates
- [x] **M8 Settings**: LLM endpoint status, model picker with presets, account, API tokens, stores, tags
- [ ] **M9 Hardening** (partly done: parsing/stats unit tests, job retries, duplicate uploads, backup docs)
  - [ ] **Test with real receipts and a real model** (most important next step, see section 7)
  - [ ] Integration tests against Postgres (currently only manual end-to-end with the mock LLM)
  - [ ] Verify the OIDC flow against a real Authentik instance (code written, not yet tested live)

### Known gaps / small TODOs
- No way to add a line or a whole receipt manually (only edit/delete lines).
- No UI for creating chains (API exists: `POST /chains`); stores can be re-assigned in Settings.
- Catalogue (products, tags, stores) is shared and editable by every user; fine for single-user,
  revisit for multi-user (admin-only edits?).
- JS bundle is ~1 MB (ECharts); could lazy-load chart pages.
- Review queue returns max 200 lines.
- Chain comparison and inflation use the paid price (after discounts). An option to use the
  undiscounted price could be useful.
- Price index mixes chains (it's "what you paid"); a per-chain index could be added.
- A tag's SSB group (`tags.ssb_code`) can't be edited in the UI yet; new tags inherit their
  parent's group. Non-food tags (household, personal care, ...) have no SSB group.

### Later / ideas
- Mobile app (React Native / Expo) using the generated OpenAPI client
- Tesseract OCR fallback for fast CPU-only processing
- Embedding-based product matching (pgvector)
- Optional Kassalapp integration (see section 2; ask the owner first)
- Per-user settings, household sharing

## 7. Testing

- `cd backend && cargo test`: unit tests for parsing, sizes, unit prices, price index, dates.
- `cd frontend && pnpm typecheck` (types come from the generated OpenAPI schema).
- End to end without a real LLM: `tools/mock_llm.py` + `tools/make_pdf.py` (see `tools/README.md`).
- UI screenshots in light/dark/mobile: `tools/shoot.mjs` (headless Chrome).
- **Real receipts still needed.** The owner offered example receipts from Coop, NorgesGruppen and
  Rema/Reitan. Ask for one PDF (digital receipt) and one phone photo per group, ideally with weighed
  items, discounts and pant. Use them to tune the prompt in `pipeline/extract.rs` and add tests.

## 8. Progress log

Newest first. Each entry: date, what was done, what's next, known issues.

### 2026-12-09 — session 2
- Ran a dev instance (dev DB on 5433, backend with worker, Vite, mock LLM).
- Receipt page: the original-file viewer spun forever when the file request failed; it now shows
  "could not load the original file" (`receipt.fileMissing`). Cause in the dev DB: the 5 receipts
  from session 1 point to upload files that no longer exist in `data/uploads`.
- Demo data for a demo instance (owner request): `tools/demo/seed_demo.py` + `tools/demo/catalogue.json`
  (~80 products). Uploads ~340 generated PDFs through the API; `mock_llm.py` takes the catalogue to
  normalize them into proper products. Checked: all processed, 20 receipts in review on purpose,
  chain comparison gives sensible numbers. Seeded into the `demo` account in the dev DB (358 receipts).
- Deleted the 5 broken session-1 receipts of `leander` (owner approved).
- New chains (migration `0004_more_chains.sql`, owner request): Gigaboks, Matkroken, Jacobs,
  Holdbart (online surplus food). Groups left empty: not known for sure, owner can set them. Also in
  the demo data (Gigaboks monthly stock-up, Jacobs premium, Matkroken during the July holiday,
  Holdbart online orders of long-life goods).
- Public demo (owner decision: matdemo.furumo.eu, read-only account, login shown on the page):
  `READ_ONLY_USERS` and `DEMO_LOGIN=user:password` (that account is always read-only). Enforced in
  the `AuthUser` extractor: any non-GET request except logout → 403 `read_only`. `User.read_only`
  and `AuthConfig.demo_login` in the API; UI shows a demo box on the login page, a read-only note,
  hides upload, and keeps the language per browser for read-only accounts. Setup steps, compose
  override (mock LLM container for seeding), env and nginx example in `deploy/demo/`. Tested
  against the dev instance (all writes refused, reads and receipt files work).
- Next: deploy the demo on the owner's server (steps in `deploy/demo/README.md`; not done, no access).
- Known: the personal price index mixes chains (see "Known gaps"), so in the demo it shows −2 % for
  the last 12 months although every price rises: December 2025 was bought at the expensive chains.
  Comparing each product only with its previous price at the same chain would fix it; that changes
  the agreed method in section 3, ask the owner first.
- Known: each "Open the demo" click creates an API token that stays until logout; tokens of the demo
  account are never cleaned up.

### 2026-11-18 — session 1, continued
- Initial git commit.
- Owner approved fetching from SSB. Added the official consumer price index (table 14700): daily
  download, tag → SSB group mapping, SSB line in the price index chart, "SSB, same months" tile,
  and a per-category "your prices vs SSB" table. Tested against the live SSB API.
- Found why the bash tool hung: the owner's zsh `chpwd` hook runs `eza`; see CLAUDE.md.
- Still waiting for real receipts (owner has none at hand right now).

### 2026-11-17 — session 1
- Agreed on stack and decisions (section 2). Wrote this plan.
- Backend done (M1–M4, plus stats/catalog/settings API): 36 endpoints, unit tests, tested end to end
  against Postgres with a mock LLM (upload → extraction → matching → review → stats → search).
- Added on owner request during the session: OIDC login (generic; Authentik first), dark/light mode.
- Frontend done (M5–M8): all pages, nb/en, light/dark, mobile layout; checked with screenshots.
- Next: real receipts with a real model (tune prompts), live OIDC test with Authentik, M9.
