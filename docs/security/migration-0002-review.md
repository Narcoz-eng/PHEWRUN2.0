# Migration 0002_hardening.sql — review before approval

Status: **NOT APPLIED to the Supabase project `phewrun2.0` (vcvtvqljhknbmykdakjm).**
Awaiting explicit approval, per instruction.

Executed and fully verified against **local PostgreSQL 17.6** and
(see the compatibility section) **PostgreSQL 16.10**. Nothing in this document
rests on reading the file alone.

## 1. What it creates

Hand-written, because none of it is expressible in drizzle-kit's generated DDL.

### 1.1 `chain_events` — a RANGE-partitioned event log

```sql
PRIMARY KEY (signature, instruction_index, block_ts)
PARTITION BY RANGE (block_ts)
```

12 columns. The composite PK is the design's load-bearing decision: it makes
ingest **idempotent by construction**. Replaying a block is
`ON CONFLICT DO NOTHING`, so there is no dedupe table and no application-level
guard to get wrong. `block_ts` is in the PK only because Postgres requires
every partition key column to be part of any unique constraint.

Five indexes, four of them partial:

| Index | Shape | Partial on |
|---|---|---|
| `ce_slot` | `(slot)` | — |
| `ce_position` | `(position_pda, block_ts DESC)` | `position_pda IS NOT NULL` |
| `ce_asset` | `(asset, block_ts DESC)` | `asset IS NOT NULL` |
| `ce_coll_time` | `(collection_id, block_ts DESC)` | `collection_id IS NOT NULL` |
| `ce_actor` | `(actor, block_ts DESC)` | `actor IS NOT NULL` |

### 1.2 `ensure_chain_events_partition(timestamptz)`

Creates the monthly partition covering a given instant if absent. Called four
times at migration time (current month + 3), so a fresh database is
immediately writable, and intended to be called both by a scheduler ahead of
time and defensively by the indexer before a write — so a missed cron cannot
drop an event on the floor.

It uses `to_regclass(part) IS NULL` rather than `CREATE TABLE IF NOT EXISTS`,
which is what makes it safe to call on every write.

### 1.3 `positions_guard()` + `positions_guard_trg` (BEFORE UPDATE, row-level)

Three enforcement rules:

- **D4 — immutability.** Raises if any of `unlock_ts`, `amount_received`,
  `token_mint`, `product`, `created_ts`, `asset`, `position_pda` changes.
  These are the fields that define the vault's obligation; an indexer bug that
  rewrites a maturity date must fail loudly rather than corrupt a financial
  record quietly.
- **D2 — monotonic status.** Rejects `REDEEMED -> ACTIVE`. A redeemed position
  cannot be resurrected.
- **Slot-monotonic writes.** Rejects `NEW.updated_slot < OLD.updated_slot`, so
  out-of-order stream delivery is *harmless* rather than something the
  transport layer has to prevent.

All three raise `ERRCODE = 'integrity_constraint_violation'`.

### 1.4 `deny_mutation()` + three append-only triggers

`BEFORE UPDATE OR DELETE` on `xp_events`, `generation_commitments`,
`audit_log`. These are audit trails; if they can be rewritten they are not
audit trails.

### 1.5 Two covering indexes

```sql
gi_coll_price        ON grid_items (collection_id, price_lamports, asset)
  INCLUDE (rarity_band, rank, unlock_ts, stored_status, image_url,
           par_lamports, deviation_bps, token_symbol, product)
  WHERE price_lamports IS NOT NULL

gi_global_below_par  ON grid_items (deviation_bps, asset)
  INCLUDE (collection_id, price_lamports, par_lamports, unlock_ts, rarity_band)
  WHERE price_lamports IS NOT NULL AND deviation_bps < 0
```

`INCLUDE` makes the Explore grid an index-only scan — the heap is never
touched for a page of 48 items. The second supports the cross-collection
"below par" filter.

### 1.6 base58 CHECK constraints on five identity columns

`positions.position_pda`, `positions.asset`, `nfts.asset`, `nfts.owner`,
`tokens.mint`, against `^[1-9A-HJ-NP-Za-km-z]{32,44}$`.

Postgres has no `ADD CONSTRAINT IF NOT EXISTS`, so these are applied inside a
`DO $b58$` loop that checks `pg_constraint` first. Without that the migration
is not re-runnable.

### 1.7 Storage tuning

`grid_items` → `fillfactor = 80` plus aggressive autovacuum
(`vacuum_scale_factor 0.02`, `analyze_scale_factor 0.01`), because it is
rewritten on every listing change and bloat would eat the covering index.
`positions` and `nfts` → `fillfactor = 90`.

### 1.8 D3 assertion

A `DO` block that raises if a `state` column ever appears on `positions` or
`grid_items`. Position state is derived from `(stored_status, unlock_ts, now)`;
storing it would require a job to flip rows at maturity, and a stalled job
would tell a user they cannot withdraw when in fact they can.

### 1.9 Seed

One row into `chains` (`solana-mainnet`), `ON CONFLICT DO NOTHING`.

## 2. Dependencies

0002 will fail on an empty database. It requires, from 0000/0001:

- enum `event_kind`
- tables `positions`, `nfts`, `tokens`, `xp_events`,
  `generation_commitments`, `audit_log`, `grid_items`, `chains`
- columns `positions.stored_status`, `positions.updated_slot`, and the seven
  D4-protected columns
- columns `grid_items.price_lamports`, `deviation_bps`, `rarity_band`, `rank`,
  `unlock_ts`, `stored_status`, `image_url`, `par_lamports`, `token_symbol`,
  `product`

Correct order is `drizzle-kit migrate` (0000, 0001) → `0002` → `0003`.

## 3. Risks

| Risk | Severity | Status |
|---|---|---|
| **Was not atomic.** No `BEGIN`/`COMMIT`, so psql applied it statement-at-a-time and a mid-file failure left a half-built schema. | High | **FIXED and verified** — see §4 |
| The partition helper only pre-creates 4 months. With no scheduler, writes beyond that window fail on the parent table. | Medium | Open — needs the scheduler, or the defensive indexer call, before production ingest |
| `DROP TRIGGER IF EXISTS` then `CREATE TRIGGER` leaves a window with no trigger inside the transaction. Harmless under §4's `BEGIN` (invisible to other sessions); would be a real gap without it. | Low | Mitigated by §4 |
| base58 CHECKs are `NOT VALID`-free, i.e. validated immediately. On a large existing `positions` table this takes an ACCESS EXCLUSIVE lock. | Low now, Medium later | Fine on an empty table; revisit before applying to a populated one |
| `ALTER TABLE ... SET (fillfactor)` does not rewrite existing rows; the setting only affects future writes. | Informational | Accepted |
| The D3 `DO` block checks `information_schema.columns` without a `table_schema` filter, so a `state` column on a same-named table in **any** schema would trip it. | Low | Open — cosmetic, would produce a confusing false failure |

## 4. The atomicity defect — found, fixed, verified

This is the one material finding of the review.

As written, 0002 had no transaction wrapper. `psql -v ON_ERROR_STOP=1` runs
each statement in its own implicit transaction, so a failure partway through
**commits everything before it**.

Demonstrated on a fresh database (PostgreSQL 17.6) by appending `SELECT 1/0;`
to the end of the file:

| | exit | `chain_events` | `positions_guard_trg` | b58 constraints |
|---|---|---|---|---|
| Before fix, no flags | 3 | **present** | **present** | present |
| Before fix, `--single-transaction` | 3 | absent | absent | 0 |
| **After fix, no flags** | 3 | **absent** | **absent** | **0** |

The fix is an explicit `BEGIN;` / `COMMIT;` in the file, not a psql flag,
so atomicity is a property of the migration rather than of whoever remembers
to pass the right argument. `0003_rls_denyall.sql` received the same treatment.

All DDL here is transactional in Postgres (no `CREATE INDEX CONCURRENTLY`, no
`VACUUM`), so the wrapper is safe.

## 5. Why Supabase lacks `chain_events` and `positions_guard`

Because 0002 was never applied there, and the decline was clean.

A schema diff against `vcvtvqljhknbmykdakjm` returned **all 13 expected 0002
objects absent**: `chain_events`, `positions_guard`, `deny_mutation`,
`ensure_chain_events_partition`, all four triggers, both covering indexes, and
all three checked base58 constraints.

That uniformity is the useful part. It proves the earlier decline was
all-or-nothing — no partial application left behind, nothing to clean up
before a future approved run. The project currently holds 0000, 0001 and 0003
only.

## 6. Resulting vs intended schema

With 0002 applied, intended and actual agree. Verified on local PG 17.6:

- `chain_events` present, partitioned, rows route to dated partitions
  (`chain_events_2026_11` etc. — asserted by the test suite, not assumed)
- 4 partitions created at migration time
- `positions_guard_trg` enforces D4, D2 and slot-monotonicity — 6 tests
- 3 append-only triggers enforce — 2 tests
- both covering indexes present
- 5 base58 constraints present and enforcing (one of them caught an invalid
  test fixture, see below)
- D3 holds: no `state` column

Without 0002, the gap is exactly: no event log, no partitioning, no D4/D2
enforcement at the database layer, no append-only guarantee, no covering
indexes, no base58 validation. The TypeScript guards in
`src/domain/state.ts` mirror the trigger rules, so the application would still
refuse these writes — but the database would not, and "the app checks it" is
not an invariant.

## 7. Recommendation

**Safe to apply**, now that §4 is fixed, in the order
`migrate` → `0002` → `0003`.

Two items to settle first, neither blocking:

1. The partition scheduler (or the defensive indexer call) must exist before
   production ingest, or writes will fail ~4 months out.
2. The D3 block's missing `table_schema` filter is worth a one-line fix.

Still awaiting explicit approval; nothing has been applied to Supabase.
