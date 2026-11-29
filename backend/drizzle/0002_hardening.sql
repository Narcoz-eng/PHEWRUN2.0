-- 0002_hardening.sql
--
-- Hand-written. Everything here is a guarantee drizzle-kit cannot express but
-- that the architecture depends on. Reviewed line by line; do not regenerate.
--
--   1. chain_events as a RANGE-partitioned table
--   2. the positions immutability + monotonicity trigger  (invariants D2, D4)
--   3. append-only enforcement on ledger tables
--   4. the covering index the Explore grid actually uses
--   5. base58 format checks on identity columns
--   6. storage tuning for the update-heavy read model
--   7. a guard proving no `state` column was ever added  (invariant D3)

--------------------------------------------------------------------------------
-- 1. chain_events — partitioned monthly by block_ts
--------------------------------------------------------------------------------
-- The PK is (signature, instruction_index, block_ts). That tuple makes ingest
-- idempotent BY CONSTRUCTION: replaying a block is ON CONFLICT DO NOTHING.
-- No dedupe table, no application-level guard.

-- Atomic. Without this the migration applies statement-at-a-time: a failure
-- partway through leaves a partially-built schema behind. Verified on
-- PostgreSQL 17.6 by injecting a failure at the end of this file --
-- without the transaction, chain_events, positions_guard_trg and all four
-- monthly partitions survived the failure; with it, nothing did.
--
-- Atomicity belongs to the migration, not to whoever remembers to pass
-- psql --single-transaction.
BEGIN;

CREATE TABLE IF NOT EXISTS chain_events (
  signature          text        NOT NULL,
  instruction_index  smallint    NOT NULL,
  slot               bigint      NOT NULL,
  block_ts           bigint      NOT NULL,
  chain_id           smallint    NOT NULL DEFAULT 1,
  program            text        NOT NULL,
  kind               event_kind  NOT NULL,
  position_pda       text,
  asset              text,
  collection_id      text,
  actor              text,
  payload            jsonb       NOT NULL DEFAULT '{}'::jsonb,
  ingested_at        timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY (signature, instruction_index, block_ts)
) PARTITION BY RANGE (block_ts);

CREATE INDEX IF NOT EXISTS ce_slot      ON chain_events (slot);
CREATE INDEX IF NOT EXISTS ce_position  ON chain_events (position_pda, block_ts DESC) WHERE position_pda IS NOT NULL;
CREATE INDEX IF NOT EXISTS ce_asset     ON chain_events (asset, block_ts DESC)        WHERE asset IS NOT NULL;
CREATE INDEX IF NOT EXISTS ce_coll_time ON chain_events (collection_id, block_ts DESC) WHERE collection_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS ce_actor     ON chain_events (actor, block_ts DESC)        WHERE actor IS NOT NULL;

-- Creates the partition covering `at` if it does not exist. Called by the
-- scheduler three months ahead, and defensively by the indexer before a write
-- so a missed cron can never drop an event on the floor.
CREATE OR REPLACE FUNCTION ensure_chain_events_partition(at timestamptz)
RETURNS void AS $$
DECLARE
  start_ts timestamptz := date_trunc('month', at);
  end_ts   timestamptz := start_ts + interval '1 month';
  part     text := format('chain_events_%s', to_char(start_ts, 'YYYY_MM'));
BEGIN
  IF to_regclass(part) IS NULL THEN
    EXECUTE format(
      'CREATE TABLE %I PARTITION OF chain_events FOR VALUES FROM (%s) TO (%s)',
      part, extract(epoch FROM start_ts)::bigint, extract(epoch FROM end_ts)::bigint);
  END IF;
END $$ LANGUAGE plpgsql;

-- Current month plus three ahead, so a fresh database is immediately writable.
SELECT ensure_chain_events_partition(now());
SELECT ensure_chain_events_partition(now() + interval '1 month');
SELECT ensure_chain_events_partition(now() + interval '2 month');
SELECT ensure_chain_events_partition(now() + interval '3 month');

--------------------------------------------------------------------------------
-- 2. positions guard — invariants D2 and D4
--------------------------------------------------------------------------------
-- An indexer bug that rewrites a maturity date or resurrects a redeemed
-- position must fail loudly, not corrupt a financial record quietly. The
-- TypeScript guards in src/domain/state.ts mirror this; both exist on purpose.

CREATE OR REPLACE FUNCTION positions_guard() RETURNS trigger AS $$
BEGIN
  IF OLD.unlock_ts       IS DISTINCT FROM NEW.unlock_ts
  OR OLD.amount_received IS DISTINCT FROM NEW.amount_received
  OR OLD.token_mint      IS DISTINCT FROM NEW.token_mint
  OR OLD.product         IS DISTINCT FROM NEW.product
  OR OLD.created_ts      IS DISTINCT FROM NEW.created_ts
  OR OLD.asset           IS DISTINCT FROM NEW.asset
  OR OLD.position_pda    IS DISTINCT FROM NEW.position_pda THEN
    RAISE EXCEPTION
      'D4 violation: immutable position field modified on % (asset %)',
      OLD.position_pda, OLD.asset
      USING ERRCODE = 'integrity_constraint_violation';
  END IF;

  IF OLD.stored_status = 'REDEEMED' AND NEW.stored_status = 'ACTIVE' THEN
    RAISE EXCEPTION
      'D2 violation: stored_status is monotonic, REDEEMED -> ACTIVE on %',
      OLD.position_pda
      USING ERRCODE = 'integrity_constraint_violation';
  END IF;

  -- Slot-monotonic application: an older observation must never overwrite a
  -- newer one. Out-of-order stream delivery becomes harmless rather than
  -- something the transport has to prevent.
  IF NEW.updated_slot < OLD.updated_slot THEN
    RAISE EXCEPTION
      'stale write rejected on %: updated_slot % < existing %',
      OLD.position_pda, NEW.updated_slot, OLD.updated_slot
      USING ERRCODE = 'integrity_constraint_violation';
  END IF;

  RETURN NEW;
END $$ LANGUAGE plpgsql;

DROP TRIGGER IF EXISTS positions_guard_trg ON positions;
CREATE TRIGGER positions_guard_trg
  BEFORE UPDATE ON positions
  FOR EACH ROW EXECUTE FUNCTION positions_guard();

--------------------------------------------------------------------------------
-- 3. append-only ledgers
--------------------------------------------------------------------------------
-- These are audit trails. If they can be rewritten they are not audit trails.

CREATE OR REPLACE FUNCTION deny_mutation() RETURNS trigger AS $$
BEGIN
  RAISE EXCEPTION '% is append-only; % is not permitted', TG_TABLE_NAME, TG_OP
    USING ERRCODE = 'integrity_constraint_violation';
END $$ LANGUAGE plpgsql;

DROP TRIGGER IF EXISTS xp_events_append_only ON xp_events;
CREATE TRIGGER xp_events_append_only
  BEFORE UPDATE OR DELETE ON xp_events
  FOR EACH ROW EXECUTE FUNCTION deny_mutation();

DROP TRIGGER IF EXISTS gc_append_only ON generation_commitments;
CREATE TRIGGER gc_append_only
  BEFORE UPDATE OR DELETE ON generation_commitments
  FOR EACH ROW EXECUTE FUNCTION deny_mutation();

DROP TRIGGER IF EXISTS audit_append_only ON audit_log;
CREATE TRIGGER audit_append_only
  BEFORE UPDATE OR DELETE ON audit_log
  FOR EACH ROW EXECUTE FUNCTION deny_mutation();

--------------------------------------------------------------------------------
-- 4. the covering index for the Explore grid
--------------------------------------------------------------------------------
-- The busiest query in the product. INCLUDE makes it an index-only scan, so
-- the heap is never touched for a page of 48 items. Target p95 < 8 ms.

CREATE INDEX IF NOT EXISTS gi_coll_price
  ON grid_items (collection_id, price_lamports, asset)
  INCLUDE (rarity_band, rank, unlock_ts, stored_status, image_url,
           par_lamports, deviation_bps, token_symbol, product)
  WHERE price_lamports IS NOT NULL;

-- Cross-collection "below par" discovery, the signature Phew Run filter.
CREATE INDEX IF NOT EXISTS gi_global_below_par
  ON grid_items (deviation_bps, asset)
  INCLUDE (collection_id, price_lamports, par_lamports, unlock_ts, rarity_band)
  WHERE price_lamports IS NOT NULL AND deviation_bps < 0;

--------------------------------------------------------------------------------
-- 5. base58 format checks on identity columns
--------------------------------------------------------------------------------
-- Applied only to the columns that establish identity. A malformed pubkey
-- reaching these would mean the decoder is misaligned, and we would rather
-- reject the write than index a position keyed by garbage.

-- Postgres has no ADD CONSTRAINT IF NOT EXISTS, so each is guarded. Without
-- this the migration is not re-runnable and CI's idempotency check fails
-- (caught by the `migrations are idempotent` step, run 46263381325).
DO $b58$
DECLARE
  r record;
BEGIN
  FOR r IN
    SELECT * FROM (VALUES
      ('positions','positions_pda_b58','position_pda'),
      ('positions','positions_asset_b58','asset'),
      ('nfts','nfts_asset_b58','asset'),
      ('nfts','nfts_owner_b58','owner'),
      ('tokens','tokens_mint_b58','mint')
    ) AS t(tbl, con, col)
  LOOP
    IF NOT EXISTS (
      SELECT 1 FROM pg_constraint WHERE conname = r.con
        AND conrelid = format('public.%I', r.tbl)::regclass
    ) THEN
      EXECUTE format(
        'ALTER TABLE public.%I ADD CONSTRAINT %I CHECK (%I ~ ''^[1-9A-HJ-NP-Za-km-z]{32,44}$'')',
        r.tbl, r.con, r.col);
    END IF;
  END LOOP;
END
$b58$;

--------------------------------------------------------------------------------
-- 6. storage tuning
--------------------------------------------------------------------------------
-- grid_items is rewritten on every listing change. fillfactor leaves room for
-- HOT updates on-page, and the aggressive autovacuum keeps bloat from eating
-- the covering index that the grid depends on.

ALTER TABLE grid_items SET (
  fillfactor = 80,
  autovacuum_vacuum_scale_factor = 0.02,
  autovacuum_analyze_scale_factor = 0.01
);

ALTER TABLE positions SET (fillfactor = 90);
ALTER TABLE nfts       SET (fillfactor = 90);

--------------------------------------------------------------------------------
-- 7. invariant D3 — there is no `state` column, and there never will be
--------------------------------------------------------------------------------
-- ACTIVE_LOCKED vs UNLOCKED is derived from (stored_status, unlock_ts, now).
-- Storing it would need a job to flip rows at maturity, and a stalled job
-- would tell a user they cannot withdraw when in fact they can.

DO $$
BEGIN
  IF EXISTS (
    SELECT 1 FROM information_schema.columns
    WHERE table_name IN ('positions', 'grid_items') AND column_name = 'state'
  ) THEN
    RAISE EXCEPTION
      'D3 violation: a `state` column exists. Position state is DERIVED, never stored. See docs/architecture/01-product-domain-model.md section 2.2.';
  END IF;
END $$;

--------------------------------------------------------------------------------
-- 8. seed
--------------------------------------------------------------------------------
INSERT INTO chains (id, name, kind, explorer, active)
VALUES (1, 'solana-mainnet', 'svm', 'https://solscan.io', true)
ON CONFLICT (id) DO NOTHING;
COMMIT;
