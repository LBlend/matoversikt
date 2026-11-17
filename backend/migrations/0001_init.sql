CREATE EXTENSION IF NOT EXISTS pg_trgm;

-- ---------------------------------------------------------------- users & auth
CREATE TABLE users (
    id            UUID PRIMARY KEY,
    username      TEXT NOT NULL UNIQUE,
    password_hash TEXT,                        -- NULL for accounts that only log in via OIDC
    display_name  TEXT,
    locale        TEXT NOT NULL DEFAULT 'nb',
    is_admin      BOOLEAN NOT NULL DEFAULT FALSE,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE api_tokens (
    id           UUID PRIMARY KEY,
    user_id      UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    token_hash   TEXT NOT NULL UNIQUE,         -- sha256 hex of the raw token
    name         TEXT NOT NULL,                -- e.g. "web", "iPhone"
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_used_at TIMESTAMPTZ,
    expires_at   TIMESTAMPTZ
);
CREATE INDEX api_tokens_user_idx ON api_tokens(user_id);

-- External (OIDC) identities linked to a user. issuer + subject identify the person at the provider.
CREATE TABLE user_identities (
    id         UUID PRIMARY KEY,
    user_id    UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    issuer     TEXT NOT NULL,
    subject    TEXT NOT NULL,
    email      TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (issuer, subject)
);
CREATE INDEX user_identities_user_idx ON user_identities(user_id);

-- In-flight OIDC logins (state -> PKCE verifier + nonce). Rows older than 15 minutes are ignored.
CREATE TABLE oidc_states (
    state          TEXT PRIMARY KEY,
    pkce_verifier  TEXT NOT NULL,
    nonce          TEXT NOT NULL,
    link_user_id   UUID REFERENCES users(id) ON DELETE CASCADE,  -- set when linking to an existing account
    created_at     TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- ---------------------------------------------------------------- shops
CREATE TABLE chains (
    id         UUID PRIMARY KEY,
    name       TEXT NOT NULL UNIQUE,           -- "Kiwi"
    group_name TEXT,                           -- "NorgesGruppen"
    aliases    TEXT[] NOT NULL DEFAULT '{}',   -- lowercase names seen on receipts
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE stores (
    id         UUID PRIMARY KEY,
    chain_id   UUID REFERENCES chains(id) ON DELETE SET NULL,
    name       TEXT NOT NULL,                  -- "Kiwi Majorstuen"
    address    TEXT,
    org_number TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX stores_chain_idx ON stores(chain_id);
CREATE INDEX stores_name_trgm ON stores USING gin (name gin_trgm_ops);

-- ---------------------------------------------------------------- catalogue
CREATE TABLE tags (
    id        UUID PRIMARY KEY,
    slug      TEXT NOT NULL UNIQUE,            -- "cheese"
    name_nb   TEXT NOT NULL,
    name_en   TEXT NOT NULL,
    parent_id UUID REFERENCES tags(id) ON DELETE SET NULL,
    -- Attribute tags (organic, lactose-free, ...) describe a product but are not a category;
    -- they are left out of "spending per category" so nothing is counted twice.
    is_attribute BOOLEAN NOT NULL DEFAULT FALSE
);
CREATE INDEX tags_parent_idx ON tags(parent_id);

-- unit_kind: how prices are compared. weight -> NOK/kg, volume -> NOK/l, piece -> NOK/pcs
CREATE TABLE products (
    id         UUID PRIMARY KEY,
    name       TEXT NOT NULL,                  -- "Jarlsberg gulost"
    brand      TEXT,
    unit_kind  TEXT NOT NULL CHECK (unit_kind IN ('weight', 'volume', 'piece')),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX products_name_trgm ON products USING gin (name gin_trgm_ops);

-- A concrete pack size. size_value NULL = sold loose (by weight/volume measured at checkout).
-- size_value is always in the base unit of the product's unit_kind: kg, l or pcs.
CREATE TABLE product_variants (
    id         UUID PRIMARY KEY,
    product_id UUID NOT NULL REFERENCES products(id) ON DELETE CASCADE,
    size_value NUMERIC(12, 4),
    ean        TEXT,
    label      TEXT NOT NULL,                  -- "1 kg", "løsvekt"
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX product_variants_product_idx ON product_variants(product_id);
CREATE UNIQUE INDEX product_variants_size_uq ON product_variants(product_id, size_value) NULLS NOT DISTINCT;

CREATE TABLE product_tags (
    product_id UUID NOT NULL REFERENCES products(id) ON DELETE CASCADE,
    tag_id     UUID NOT NULL REFERENCES tags(id) ON DELETE CASCADE,
    PRIMARY KEY (product_id, tag_id)
);
CREATE INDEX product_tags_tag_idx ON product_tags(tag_id);

-- ---------------------------------------------------------------- receipts
CREATE TABLE receipts (
    id           UUID PRIMARY KEY,
    user_id      UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    store_id     UUID REFERENCES stores(id) ON DELETE SET NULL,
    purchased_at TIMESTAMPTZ,
    total        NUMERIC(12, 2),
    currency     TEXT NOT NULL DEFAULT 'NOK',
    -- pending -> processing -> needs_review | done ; failed on error
    status       TEXT NOT NULL DEFAULT 'pending'
                 CHECK (status IN ('pending', 'processing', 'needs_review', 'done', 'failed')),
    review_notes TEXT[] NOT NULL DEFAULT '{}', -- machine codes, e.g. 'sum_mismatch', 'missing_date'
    extraction   JSONB,                        -- raw LLM output, kept for debugging/reprocessing
    source_text  TEXT,                         -- text layer of PDF, if any
    error        TEXT,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX receipts_user_date_idx ON receipts(user_id, purchased_at DESC);
CREATE INDEX receipts_status_idx ON receipts(user_id, status);

CREATE TABLE receipt_files (
    id         UUID PRIMARY KEY,
    receipt_id UUID NOT NULL REFERENCES receipts(id) ON DELETE CASCADE,
    path       TEXT NOT NULL,                  -- relative to DATA_DIR/uploads
    mime       TEXT NOT NULL,
    size_bytes BIGINT NOT NULL,
    sha256     TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX receipt_files_receipt_idx ON receipt_files(receipt_id);
CREATE INDEX receipt_files_sha_idx ON receipt_files(sha256);

CREATE TABLE receipt_lines (
    id                UUID PRIMARY KEY,
    receipt_id        UUID NOT NULL REFERENCES receipts(id) ON DELETE CASCADE,
    line_no           INT NOT NULL,
    raw_text          TEXT NOT NULL,
    quantity          NUMERIC(12, 4) NOT NULL DEFAULT 1,  -- count, or measured amount
    quantity_unit     TEXT NOT NULL DEFAULT 'pcs' CHECK (quantity_unit IN ('pcs', 'kg', 'l')),
    unit_price        NUMERIC(12, 2),
    discount          NUMERIC(12, 2) NOT NULL DEFAULT 0,  -- positive number = money saved
    total_price       NUMERIC(12, 2) NOT NULL,            -- what was paid for the line, after discount
    is_deposit        BOOLEAN NOT NULL DEFAULT FALSE,     -- pant
    product_id        UUID REFERENCES products(id) ON DELETE SET NULL,          -- known even if size is not
    variant_id        UUID REFERENCES product_variants(id) ON DELETE SET NULL,  -- needs a known size (or loose)
    normalized_amount NUMERIC(14, 4),                     -- total kg / l / pcs bought
    price_per_unit    NUMERIC(14, 4),                     -- NOK per kg / l / pcs
    match_source      TEXT CHECK (match_source IN ('mapping', 'llm', 'user')),
    match_confidence  REAL,
    needs_review      BOOLEAN NOT NULL DEFAULT FALSE,
    review_reason     TEXT,                               -- 'unknown_product', 'unknown_size', 'low_confidence'
    suggestion        JSONB                               -- LLM proposal shown in the review UI
);
CREATE INDEX receipt_lines_receipt_idx ON receipt_lines(receipt_id);
CREATE INDEX receipt_lines_variant_idx ON receipt_lines(variant_id);
CREATE INDEX receipt_lines_product_idx ON receipt_lines(product_id);
CREATE INDEX receipt_lines_review_idx ON receipt_lines(needs_review) WHERE needs_review;

-- Learned "receipt text at chain -> product variant". chain_id NULL = any chain.
CREATE TABLE line_mappings (
    id          UUID PRIMARY KEY,
    chain_id    UUID REFERENCES chains(id) ON DELETE CASCADE,
    raw_key     TEXT NOT NULL,                 -- normalized raw text (see matching::normalize_key)
    variant_id  UUID NOT NULL REFERENCES product_variants(id) ON DELETE CASCADE,
    confirmed   BOOLEAN NOT NULL DEFAULT FALSE,
    times_used  INT NOT NULL DEFAULT 0,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE NULLS NOT DISTINCT (chain_id, raw_key)
);
CREATE INDEX line_mappings_key_trgm ON line_mappings USING gin (raw_key gin_trgm_ops);

-- ---------------------------------------------------------------- infra
CREATE TABLE jobs (
    id         UUID PRIMARY KEY,
    kind       TEXT NOT NULL,
    payload    JSONB NOT NULL,
    status     TEXT NOT NULL DEFAULT 'queued' CHECK (status IN ('queued', 'running', 'done', 'failed')),
    attempts   INT NOT NULL DEFAULT 0,
    run_after  TIMESTAMPTZ NOT NULL DEFAULT now(),
    locked_at  TIMESTAMPTZ,
    last_error TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX jobs_queue_idx ON jobs(run_after) WHERE status = 'queued';

CREATE TABLE settings (
    key   TEXT PRIMARY KEY,
    value JSONB NOT NULL
);
