# 04 · Database Schema

PostgreSQL 16. Drizzle ORM. DDL below is the specification — migrations are generated from it, not the reverse.

---

## 1. Conventions and the reasoning behind them

| Convention | Choice | Why |
|---|---|---|
| Pubkeys | `TEXT` + `CHECK (length BETWEEN 32 AND 44)` | Base58 is readable in logs, psql and support tickets. `BYTEA` saves ~12 B/row — immaterial below ~500 M rows. **Migration trigger documented in §9.** |
| Token amounts | `NUMERIC(39,0)` | u64 and u128 exactly. `BIGINT` overflows on u128; floating point is never acceptable for balances. |
| SOL prices | `BIGINT` lamports | Exact, fits u64. |
| Chain timestamps | `BIGINT` unix seconds | Matches Solana `Clock.unix_timestamp` byte-for-byte. Never `TIMESTAMPTZ` — converting invites off-by-one at maturity boundaries. |
| Server timestamps | `TIMESTAMPTZ DEFAULT now()` | Ops/audit only, never financial logic. |
| Primary keys | Natural chain keys where one exists | A position's identity *is* its PDA. Surrogate IDs would add a join and an ambiguity. |
| Enums | Native PG `ENUM` | Type safety at the DB boundary; cheaper than text. |
| Soft deletes | **None** | Chain-derived rows are never deleted. Partitions are detached, not rows. |
| `state` column | **Never exists** | Domain rule D3 — `UNLOCKED` is computed. See [01 §2.2](01-product-domain-model.md). |

```sql
CREATE TYPE product_kind    AS ENUM ('TOKEN_LOCK','LP_CPMM','LP_CLMM');
CREATE TYPE stored_status   AS ENUM ('ACTIVE','REDEEMED');
CREATE TYPE disposition     AS ENUM ('BURN','KEEP');
CREATE TYPE reveal_status   AS ENUM ('PENDING_REVEAL','REVEALED');
CREATE TYPE rarity_band     AS ENUM ('COMMON','RARE','EPIC','LEGENDARY','MYTHIC');
CREATE TYPE financial_tier  AS ENUM ('BRONZE','SILVER','GOLD','DIAMOND');
CREATE TYPE collection_tier AS ENUM ('HOUSE','PROJECT','PREMIUM');
CREATE TYPE supply_model    AS ENUM ('OPEN','CAPPED');
CREATE TYPE listing_status  AS ENUM ('OPEN','SOLD','CANCELLED','INVALID');
CREATE TYPE event_kind      AS ENUM (
  'LOCK_CREATED','NFT_MINTED','REVEALED','TRANSFERRED','REDEEMED','NFT_FINALIZED',
  'LISTED','DELISTED','SOLD','OFFER_MADE','OFFER_CANCELLED','OFFER_ACCEPTED',
  'COUPON_CLAIMED','COLLECTION_CREATED','CONFIG_FROZEN','ADMIN_ACTION');

CREATE DOMAIN pubkey AS TEXT CHECK (VALUE ~ '^[1-9A-HJ-NP-Za-km-z]{32,44}$');
CREATE DOMAIN sig    AS TEXT CHECK (length(VALUE) BETWEEN 86 AND 90);
```

---

## 2. Reference data

```sql
CREATE TABLE tokens (
  mint              pubkey PRIMARY KEY,
  symbol            TEXT        NOT NULL,          -- display only, NEVER an identifier
  name              TEXT        NOT NULL,
  decimals          SMALLINT    NOT NULL CHECK (decimals BETWEEN 0 AND 18),
  token_program     pubkey      NOT NULL,          -- SPL Token or Token-2022
  extensions        JSONB       NOT NULL DEFAULT '[]',
  extensions_ok     BOOLEAN     NOT NULL DEFAULT false,  -- passes the §G.2 allow-list
  freeze_authority  pubkey,                        -- disclosed to users; material risk
  logo_url          TEXT,
  usd_price         NUMERIC(20,10),                -- cached, cosmetic, nullable
  usd_price_at      TIMESTAMPTZ,
  first_seen_slot   BIGINT      NOT NULL,
  created_at        TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX tokens_symbol_trgm ON tokens USING gin (symbol gin_trgm_ops);
CREATE INDEX tokens_allowed     ON tokens (extensions_ok) WHERE extensions_ok;

CREATE TABLE wallets (
  address        pubkey PRIMARY KEY,
  handle         TEXT UNIQUE,
  avatar_asset   pubkey,
  prefs          JSONB NOT NULL DEFAULT '{}',   -- default view, disposition, price display
  first_seen_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
  last_seen_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);
```

`wallets` rows are created lazily on first sight. **No PII, no email required, no password.** A wallet row holds preferences and nothing that could authorise anything.

---

## 3. Collections and generation

```sql
CREATE TABLE collections (
  id               TEXT PRIMARY KEY,                     -- stable slug
  token_mint       pubkey NOT NULL,                      -- '__HOUSE__' sentinel allowed
  core_collection  pubkey UNIQUE,                        -- on-chain Core collection
  tier             collection_tier NOT NULL,
  supply_model     supply_model    NOT NULL DEFAULT 'OPEN',
  max_supply       INTEGER,                              -- NULL unless CAPPED
  name             TEXT NOT NULL,
  symbol           TEXT NOT NULL,
  description      TEXT,
  banner_url       TEXT,
  avatar_url       TEXT,
  royalty_bps      SMALLINT NOT NULL DEFAULT 250 CHECK (royalty_bps BETWEEN 0 AND 1000),
  active           BOOLEAN NOT NULL DEFAULT true,
  created_slot     BIGINT NOT NULL,
  created_at       TIMESTAMPTZ NOT NULL DEFAULT now(),
  CONSTRAINT capped_needs_supply CHECK (supply_model <> 'CAPPED' OR max_supply IS NOT NULL),
  CONSTRAINT open_has_no_supply  CHECK (supply_model <> 'OPEN'   OR max_supply IS NULL)
);
CREATE UNIQUE INDEX collections_mint_active ON collections (token_mint) WHERE active;
```

`open_has_no_supply` makes the anti-fiction rule structural: an `OPEN` collection **cannot** store a cap, so no endpoint can accidentally advertise one.

```sql
-- Append-only. A revision is a new row; rows are never UPDATEd.
CREATE TABLE generation_commitments (
  id                   BIGSERIAL PRIMARY KEY,
  collection_id        TEXT NOT NULL REFERENCES collections(id),
  version              INTEGER NOT NULL,
  trait_config_hash    TEXT NOT NULL,
  rarity_table_hash    TEXT NOT NULL,
  rarity_table         JSONB NOT NULL,          -- 4×5 integer bps matrix
  tier_thresholds      NUMERIC(39,0)[] NOT NULL,
  generator_hash       TEXT NOT NULL,
  generator_version    INTEGER NOT NULL,
  algorithm            TEXT NOT NULL,           -- 'WeightedOpenSupply' | 'CommittedPool'
  merkle_root          TEXT,                    -- CommittedPool only
  frozen_slot          BIGINT NOT NULL,
  frozen_at            TIMESTAMPTZ NOT NULL DEFAULT now(),
  UNIQUE (collection_id, version)
);
CREATE RULE gc_no_update AS ON UPDATE TO generation_commitments DO INSTEAD NOTHING;

CREATE TABLE traits (
  id             TEXT PRIMARY KEY,
  collection_id  TEXT NOT NULL REFERENCES collections(id),
  category       TEXT NOT NULL,
  name           TEXT NOT NULL,
  layer          SMALLINT NOT NULL,
  weight         INTEGER NOT NULL CHECK (weight > 0),
  asset_uri      TEXT,
  sha256         TEXT,
  rules          JSONB NOT NULL DEFAULT '{}',   -- requires / excludes / bands
  mint_count     INTEGER NOT NULL DEFAULT 0,    -- maintained by aggregator
  UNIQUE (collection_id, category, name)
);
CREATE INDEX traits_coll_cat ON traits (collection_id, category);
```

---

## 4. The core: positions and NFTs

```sql
CREATE TABLE positions (
  position_pda      pubkey PRIMARY KEY,
  asset             pubkey NOT NULL UNIQUE,              -- D1: one position per asset
  collection_id     TEXT   NOT NULL REFERENCES collections(id),
  token_mint        pubkey NOT NULL REFERENCES tokens(mint),
  product           product_kind NOT NULL,

  amount_received   NUMERIC(39,0) NOT NULL CHECK (amount_received > 0),
  unlock_ts         BIGINT NOT NULL,
  created_ts        BIGINT NOT NULL,
  financial_tier    financial_tier NOT NULL,

  stored_status     stored_status NOT NULL DEFAULT 'ACTIVE',
  disposition       disposition,
  redeemed_ts       BIGINT,
  redeemed_amount   NUMERIC(39,0),

  original_depositor pubkey NOT NULL,
  vault_ata          pubkey NOT NULL,

  -- LP-only
  amm_program       pubkey,
  amm_pool          pubkey,
  amm_position_nft  pubkey,
  tick_lower        INTEGER,
  tick_upper        INTEGER,
  coupon_accrued    NUMERIC(39,0) NOT NULL DEFAULT 0,

  created_slot      BIGINT NOT NULL,
  updated_slot      BIGINT NOT NULL,
  first_sig         sig NOT NULL,

  CONSTRAINT redeemed_coherent CHECK (
    (stored_status = 'REDEEMED') = (redeemed_ts IS NOT NULL)),       -- D5
  CONSTRAINT redeemed_has_amount CHECK (
    stored_status <> 'REDEEMED' OR redeemed_amount IS NOT NULL),
  CONSTRAINT lp_fields CHECK (
    (product = 'TOKEN_LOCK') = (amm_program IS NULL)),
  CONSTRAINT coupon_only_clmm CHECK (
    product = 'LP_CLMM' OR coupon_accrued = 0)
);
```

**No `state` column.** Query by predicate:

```sql
-- UNLOCKED              stored_status='ACTIVE' AND unlock_ts <= :now
-- ACTIVE_LOCKED         stored_status='ACTIVE' AND unlock_ts >  :now
```

Supporting indexes — partial, so they stay small:

```sql
CREATE INDEX pos_owner_lookup   ON positions (collection_id, stored_status, unlock_ts);
CREATE INDEX pos_unlocking_soon ON positions (unlock_ts)
  WHERE stored_status = 'ACTIVE';                       -- "maturing next" queries
CREATE INDEX pos_token          ON positions (token_mint, stored_status);
CREATE INDEX pos_updated_slot   ON positions (updated_slot);   -- reconciler cursor
CREATE INDEX pos_clmm_coupon    ON positions (product)
  WHERE product = 'LP_CLMM' AND stored_status = 'ACTIVE';
```

Immutability is enforced, not merely documented:

```sql
CREATE OR REPLACE FUNCTION positions_guard() RETURNS trigger AS $$
BEGIN
  IF OLD.unlock_ts       <> NEW.unlock_ts
  OR OLD.amount_received <> NEW.amount_received
  OR OLD.token_mint      <> NEW.token_mint
  OR OLD.product         <> NEW.product
  OR OLD.created_ts      <> NEW.created_ts
  OR OLD.asset           <> NEW.asset THEN
    RAISE EXCEPTION 'D4: immutable position field modified on %', OLD.position_pda;
  END IF;
  IF OLD.stored_status = 'REDEEMED' AND NEW.stored_status = 'ACTIVE' THEN
    RAISE EXCEPTION 'D2: stored_status is monotonic (% )', OLD.position_pda;
  END IF;
  RETURN NEW;
END $$ LANGUAGE plpgsql;

CREATE TRIGGER positions_guard_trg BEFORE UPDATE ON positions
  FOR EACH ROW EXECUTE FUNCTION positions_guard();
```

An indexer bug that tries to rewrite a maturity date fails loudly instead of silently corrupting a financial record.

```sql
CREATE TABLE nfts (
  asset           pubkey PRIMARY KEY REFERENCES positions(asset),
  collection_id   TEXT   NOT NULL REFERENCES collections(id),
  owner           pubkey NOT NULL,
  commitment_id   BIGINT REFERENCES generation_commitments(id),

  reveal_status   reveal_status NOT NULL DEFAULT 'PENDING_REVEAL',
  rarity_band     rarity_band,
  seq             BIGINT,                       -- monotonic per collection
  vrf_request     pubkey,
  roll            INTEGER,                      -- the x in [0,10000)
  applicable_bps  SMALLINT,
  draw_attempts   SMALLINT NOT NULL DEFAULT 0,

  rarity_score    NUMERIC(12,4),
  rank            INTEGER,
  traits          JSONB NOT NULL DEFAULT '{}',
  image_url       TEXT,
  metadata_uri    TEXT,
  is_frozen       BOOLEAN NOT NULL DEFAULT false,
  burned          BOOLEAN NOT NULL DEFAULT false,

  updated_slot    BIGINT NOT NULL,
  CONSTRAINT revealed_has_band CHECK (reveal_status <> 'REVEALED' OR rarity_band IS NOT NULL)
);
CREATE INDEX nfts_owner      ON nfts (owner) WHERE NOT burned;
CREATE INDEX nfts_coll_rank  ON nfts (collection_id, rank);
CREATE INDEX nfts_pending    ON nfts (collection_id, seq) WHERE reveal_status = 'PENDING_REVEAL';
CREATE INDEX nfts_traits_gin ON nfts USING gin (traits jsonb_path_ops);
CREATE UNIQUE INDEX nfts_coll_seq ON nfts (collection_id, seq) WHERE seq IS NOT NULL;
```

---

## 5. Market

```sql
CREATE TABLE listings (
  id             BIGSERIAL PRIMARY KEY,
  asset          pubkey NOT NULL REFERENCES nfts(asset),
  seller         pubkey NOT NULL,
  escrow_pda     pubkey NOT NULL,
  price_lamports BIGINT NOT NULL CHECK (price_lamports > 0),
  status         listing_status NOT NULL DEFAULT 'OPEN',
  created_slot   BIGINT NOT NULL,
  closed_slot    BIGINT,
  created_sig    sig NOT NULL,
  closed_sig     sig
);
CREATE UNIQUE INDEX listings_one_open ON listings (asset) WHERE status = 'OPEN';
CREATE INDEX listings_seller ON listings (seller, status);

CREATE TABLE offers (
  id             BIGSERIAL PRIMARY KEY,
  asset          pubkey REFERENCES nfts(asset),          -- NULL ⇒ collection-wide
  collection_id  TEXT REFERENCES collections(id),
  bidder         pubkey NOT NULL,
  price_lamports BIGINT NOT NULL CHECK (price_lamports > 0),
  expires_ts     BIGINT,
  status         listing_status NOT NULL DEFAULT 'OPEN',
  created_slot   BIGINT NOT NULL,
  CONSTRAINT offer_target CHECK (num_nonnulls(asset, collection_id) = 1)
);
CREATE INDEX offers_asset ON offers (asset, status, price_lamports DESC);
CREATE INDEX offers_coll  ON offers (collection_id, status, price_lamports DESC)
  WHERE collection_id IS NOT NULL;

CREATE TABLE trades (
  id              BIGSERIAL PRIMARY KEY,
  asset           pubkey NOT NULL REFERENCES nfts(asset),
  collection_id   TEXT NOT NULL REFERENCES collections(id),
  buyer           pubkey NOT NULL,
  seller          pubkey NOT NULL,
  price_lamports  BIGINT NOT NULL,
  fee_lamports    BIGINT NOT NULL,
  royalty_lamports BIGINT NOT NULL DEFAULT 0,
  venue           TEXT NOT NULL DEFAULT 'phewrun',
  slot            BIGINT NOT NULL,
  block_ts        BIGINT NOT NULL,
  signature       sig NOT NULL UNIQUE
);
CREATE INDEX trades_coll_time ON trades (collection_id, block_ts DESC);
CREATE INDEX trades_asset     ON trades (asset, block_ts DESC);

CREATE TABLE coupon_claims (
  id             BIGSERIAL PRIMARY KEY,
  position_pda   pubkey NOT NULL REFERENCES positions(position_pda),
  claimant       pubkey NOT NULL,
  mint_a         pubkey NOT NULL, amount_a NUMERIC(39,0) NOT NULL,
  mint_b         pubkey NOT NULL, amount_b NUMERIC(39,0) NOT NULL,
  protocol_cut_a NUMERIC(39,0) NOT NULL DEFAULT 0,
  protocol_cut_b NUMERIC(39,0) NOT NULL DEFAULT 0,
  slot           BIGINT NOT NULL,
  signature      sig NOT NULL UNIQUE
);
```

---

## 6. The read model — how the grid stays fast

The Explore grid is the busiest query in the product and naturally spans `nfts × positions × listings × collections`. A four-way join at 2,000 rps with filters on rarity, status, price and tier is the wrong thing to ask Postgres to do on every request.

**Decision: a purpose-built denormalised read model, `grid_items`, maintained by the indexer in the same transaction that writes the normalised rows.** CQRS-lite — one table, one writer, no eventual-consistency gap with its sources.

```sql
CREATE TABLE grid_items (
  asset            pubkey PRIMARY KEY REFERENCES nfts(asset),
  collection_id    TEXT   NOT NULL,
  token_mint       pubkey NOT NULL,
  token_symbol     TEXT   NOT NULL,

  -- denormalised position facts
  stored_status    stored_status NOT NULL,
  unlock_ts        BIGINT NOT NULL,
  product          product_kind NOT NULL,
  amount_received  NUMERIC(39,0) NOT NULL,
  par_lamports     BIGINT,                      -- par valued in lamports, refreshed by aggregator
  financial_tier   financial_tier NOT NULL,

  -- denormalised nft facts
  rarity_band      rarity_band,
  rank             INTEGER,
  reveal_status    reveal_status NOT NULL,
  owner            pubkey NOT NULL,
  image_url        TEXT,
  seq              BIGINT,

  -- denormalised listing facts (NULL when unlisted)
  listing_id       BIGINT,
  price_lamports   BIGINT,
  listed_at_slot   BIGINT,
  deviation_bps    INTEGER,                     -- (price/par - 1) * 10000; NULL if unlisted
  last_sale_lamports BIGINT,

  updated_slot     BIGINT NOT NULL
);
```

Indexes built for the exact shapes the UI issues:

```sql
-- primary grid: a collection sorted by price, listed only  (covering → index-only scan)
CREATE INDEX gi_coll_price ON grid_items
  (collection_id, price_lamports, asset)
  INCLUDE (rarity_band, rank, unlock_ts, stored_status, image_url, par_lamports, deviation_bps)
  WHERE price_lamports IS NOT NULL;

-- "below par" — the signature Phew Run filter
CREATE INDEX gi_below_par ON grid_items (collection_id, deviation_bps, asset)
  WHERE price_lamports IS NOT NULL AND deviation_bps < 0;

-- "redeemable now", cross-collection
CREATE INDEX gi_redeemable ON grid_items (unlock_ts, price_lamports, asset)
  WHERE stored_status = 'ACTIVE';

CREATE INDEX gi_rank   ON grid_items (collection_id, rank, asset) WHERE rank IS NOT NULL;
CREATE INDEX gi_owner  ON grid_items (owner, unlock_ts);
CREATE INDEX gi_band   ON grid_items (collection_id, rarity_band, price_lamports, asset);
CREATE INDEX gi_coupon ON grid_items (collection_id, price_lamports)
  WHERE product = 'LP_CLMM';
```

**Keyset pagination — never `OFFSET`:**

```sql
SELECT asset, rarity_band, rank, price_lamports, par_lamports,
       deviation_bps, unlock_ts, stored_status, image_url
FROM   grid_items
WHERE  collection_id = $1
  AND  price_lamports IS NOT NULL
  AND  ($2::rarity_band IS NULL OR rarity_band = $2)
  AND  (price_lamports, asset) > ($3, $4)        -- cursor
ORDER  BY price_lamports, asset
LIMIT  48;
```

Constant cost at page 1 or page 500. Target **p95 < 8 ms** on the replica, verified by the load suite.

### Aggregates — maintained, never computed on read

```sql
CREATE TABLE collection_stats (
  collection_id     TEXT PRIMARY KEY REFERENCES collections(id),
  minted_count      INTEGER NOT NULL DEFAULT 0,     -- NOT "supply" — OPEN collections grow
  listed_count      INTEGER NOT NULL DEFAULT 0,
  owner_count       INTEGER NOT NULL DEFAULT 0,
  floor_lamports    BIGINT,                         -- NULL when genuinely unlisted
  best_offer_lamports BIGINT,
  volume_24h        BIGINT NOT NULL DEFAULT 0,
  volume_7d         BIGINT NOT NULL DEFAULT 0,
  volume_all        BIGINT NOT NULL DEFAULT 0,
  sales_24h         INTEGER NOT NULL DEFAULT 0,
  median_deviation_bps INTEGER,
  par_total         NUMERIC(39,0) NOT NULL DEFAULT 0,
  refreshed_at      TIMESTAMPTZ NOT NULL DEFAULT now()
);
```

`floor_lamports` is `NULL` when no open listing exists, and the API renders `null` as *"No listings"*. It is never coerced to `0` — a zero floor is a lie that propagates into every downstream display.

---

## 7. Chain events — partitioned

```sql
CREATE TABLE chain_events (
  signature          sig    NOT NULL,
  instruction_index  SMALLINT NOT NULL,
  slot               BIGINT NOT NULL,
  block_ts           BIGINT NOT NULL,
  program            pubkey NOT NULL,
  kind               event_kind NOT NULL,
  position_pda       pubkey,
  asset              pubkey,
  collection_id      TEXT,
  actor              pubkey,
  payload            JSONB NOT NULL,
  ingested_at        TIMESTAMPTZ NOT NULL DEFAULT now(),
  PRIMARY KEY (signature, instruction_index, block_ts)
) PARTITION BY RANGE (block_ts);
```

`(signature, instruction_index)` in the PK makes ingest **idempotent by construction** — replaying a block is a no-op via `ON CONFLICT DO NOTHING`. No dedupe table, no application-level guard.

```sql
CREATE INDEX ce_slot      ON chain_events (slot);
CREATE INDEX ce_position  ON chain_events (position_pda, block_ts DESC) WHERE position_pda IS NOT NULL;
CREATE INDEX ce_asset     ON chain_events (asset, block_ts DESC) WHERE asset IS NOT NULL;
CREATE INDEX ce_coll_time ON chain_events (collection_id, block_ts DESC) WHERE collection_id IS NOT NULL;
CREATE INDEX ce_actor     ON chain_events (actor, block_ts DESC) WHERE actor IS NOT NULL;
```

Monthly partitions, created three months ahead by a scheduled job, detached to cold storage after 13 months. Keeps every index small enough to stay in cache and keeps `VACUUM` cheap — the two things that actually kill a high-volume event table.

```sql
CREATE TABLE chain_events_2026_12 PARTITION OF chain_events
  FOR VALUES FROM (1764547200) TO (1767225600);
```

---

## 8. Operational tables

```sql
CREATE TABLE indexer_state (
  stream            TEXT PRIMARY KEY,         -- 'phew_lock' | 'phew_market' | 'phew_registry'
  last_slot         BIGINT NOT NULL,
  last_signature    sig,
  finalized_slot    BIGINT NOT NULL,
  lag_slots         INTEGER NOT NULL DEFAULT 0,
  healthy           BOOLEAN NOT NULL DEFAULT true,
  updated_at        TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE slot_gaps (                       -- detected holes awaiting backfill
  stream      TEXT NOT NULL,
  from_slot   BIGINT NOT NULL,
  to_slot     BIGINT NOT NULL,
  filled      BOOLEAN NOT NULL DEFAULT false,
  detected_at TIMESTAMPTZ NOT NULL DEFAULT now(),
  filled_at   TIMESTAMPTZ,
  PRIMARY KEY (stream, from_slot)
);

CREATE TABLE reconciliation_runs (
  id            BIGSERIAL PRIMARY KEY,
  started_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
  finished_at   TIMESTAMPTZ,
  accounts_read INTEGER NOT NULL DEFAULT 0,
  drift_found   INTEGER NOT NULL DEFAULT 0,
  drift_repaired INTEGER NOT NULL DEFAULT 0,
  details       JSONB NOT NULL DEFAULT '[]'
);

CREATE TABLE fee_ledger (
  id             BIGSERIAL PRIMARY KEY,
  kind           TEXT NOT NULL,              -- 'lock_creation' | 'settlement' | 'coupon_cut' | 'collection'
  payer          pubkey NOT NULL,
  amount_lamports BIGINT,
  token_mint     pubkey,
  token_amount   NUMERIC(39,0),
  position_pda   pubkey,
  slot           BIGINT NOT NULL,
  signature      sig NOT NULL,
  UNIQUE (signature, kind, payer)
);

CREATE TABLE notifications (
  id          BIGSERIAL PRIMARY KEY,
  wallet      pubkey NOT NULL,
  kind        TEXT NOT NULL,
  payload     JSONB NOT NULL,
  read_at     TIMESTAMPTZ,
  created_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX notif_unread ON notifications (wallet, created_at DESC) WHERE read_at IS NULL;

CREATE TABLE audit_log (                      -- every privileged backend action
  id          BIGSERIAL PRIMARY KEY,
  actor       TEXT NOT NULL,
  action      TEXT NOT NULL,
  target      TEXT,
  before      JSONB,
  after       JSONB,
  ip          INET,
  created_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE auth_nonces (                    -- sign-in with Solana
  nonce       TEXT PRIMARY KEY,
  wallet      pubkey NOT NULL,
  expires_at  TIMESTAMPTZ NOT NULL,
  used_at     TIMESTAMPTZ
);
CREATE INDEX auth_nonces_gc ON auth_nonces (expires_at);
```

---

## 9. Operational notes

**Replication.** Primary takes indexer writes only. Two streaming replicas serve all reads; the gateway refuses a replica whose `pg_last_xact_replay_timestamp()` lags > 10 s and falls back to the primary with a counter incremented.

**Pooling.** PgBouncer in transaction mode, `max_client_conn 2000`, `default_pool_size 25` per database. Application pools capped at 20 per pod. Prepared statements disabled at the pooler level or pinned per session — transaction-mode pooling and server-side prepared statements do not mix.

**Vacuum.** `grid_items` is update-heavy (every listing change rewrites a row) and needs `autovacuum_vacuum_scale_factor = 0.02` plus `fillfactor = 80` to keep HOT updates on-page.

**Backups.** WAL archiving to object storage, PITR window 14 days, nightly base backup, **monthly restore rehearsal with timing recorded.** A backup nobody has restored is not a backup.

**The reassuring property:** this database is fully reconstructible from chain state. A catastrophic data loss costs a replay window, not user funds — and the reconciler ([07](07-indexing-and-reconciliation.md)) is the same code path that does it.

**Pubkey migration trigger.** Revisit `TEXT` → `BYTEA` when `chain_events` passes ~500 M rows or when pubkey index bloat exceeds 15 % of total index size. Both are tracked as Grafana panels so the decision is driven by data rather than taste.

---

## 10. Query-pattern coverage check

| Query | Index used | Target p95 |
|---|---|---|
| Collection grid, sort by price, filter band | `gi_coll_price` / `gi_band` (index-only) | 8 ms |
| "Below par" across a collection | `gi_below_par` | 6 ms |
| "Redeemable now" cross-collection | `gi_redeemable` | 10 ms |
| Portfolio by wallet | `gi_owner` | 5 ms |
| Position detail + history | PK + `ce_position` | 6 ms |
| Collection list sorted by volume | `collection_stats` seq scan (≤ 500 rows) | 2 ms |
| Activity feed, recent | `ce_coll_time` on current partition | 9 ms |
| Trait filter | `nfts_traits_gin` | 25 ms |
| Upcoming unlocks | `pos_unlocking_soon` | 4 ms |

No query in the product requires a sequential scan of `positions`, `nfts`, `grid_items` or `chain_events`. Any new endpoint that would is a design review failure, not a tuning problem.
