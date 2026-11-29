# Validation results — executed, with exit codes

Date: 2026-11-29. Host: Windows 11, Node 24.12.0, rustc 1.100.1.

Every number here came from a command that ran. Where something was not run,
it says so.

## 1. Database invariants — `npm run test:db`

Previously this had **never been executed**. No PostgreSQL and no Docker exist
on this host, so real PostgreSQL servers were stood up from the EnterpriseDB
portable binaries:

- **PostgreSQL 17.6** on `127.0.0.1:55432`
- **PostgreSQL 16.10** on `127.0.0.1:55433`

### Results

| Server | Run | Exit | tests | pass | fail |
|---|---|---|---|---|---|
| PG 17.6 | 1 | **0** | 18 | **18** | 0 |
| PG 17.6 | 2 | **0** | 18 | **18** | 0 |
| PG 16.10 | 1 | **0** | 18 | **18** | 0 |
| PG 16.10 | 2 | **0** | 18 | **18** | 0 |

The suite is **18 tests, not 20** — an earlier status note said 20. Corrected.

Each is run twice deliberately: see §1.2.

### 1.1 Two genuine failures found on the first execution

**(a) `lp_fields` — invalid test fixture, not a broken constraint.**

```
Error [PostgresError]: new row for relation "tokens" violates check
constraint "tokens_mint_b58"
detail: 'Failing row contains (mintlpZZZZZZZZZZZZZZZZZZZZZZZZZZ, ...)'
```

`seed('lp')` built the mint `mintlpZZZ…`, and **`l` is not in the base58
alphabet** — `[1-9A-HJ-NP-Za-km-z]` excludes `0`, `O`, `I` and `l` precisely
because they are visually ambiguous. So 0002's `tokens_mint_b58` constraint
did its job and rejected the fixture before the test could reach its own
assertion. The constraint was correct; the test data was not.

Fixed by renaming the tag to `amm` and adding an assertion inside `seed()`
that the generated ids match base58, so the same mistake fails at the point it
is made rather than as a confusing downstream constraint violation.

**(b) RLS posture — 32 tables reported exposed, because 0003 was never applied.**

```
AssertionError: tables exposed without RLS: indexer_state, slot_gaps,
  leaderboard_snapshots, nfts, collections, ... (32 total)
32 !== 0
```

`0003_rls_denyall.sql` was **absent from the CI migration chain**:
`verify.yml` ran `drizzle-kit migrate` and `0002` only. The test was therefore
asserting a deny-all posture against a database where RLS had never been
switched on. This would have failed in CI for the same reason.

Fixed by adding `0003` (and an idempotency re-apply) to the `database` job.

### 1.2 The suite was not re-runnable — found by running it twice

After fixing both failures the suite passed, then **failed with 12 errors on
the second run**:

```
Error [PostgresError]: duplicate key value violates unique constraint "tokens_pkey"
detail: 'Key (mint)=(mintd1ZZZZZZZZZZZZZZZZZZZZZZZZZZ) already exists.'
```

`seed()` used fixed ids and plain `INSERT`s, so the suite worked exactly once
per database. CI hid this behind a fresh service container, but it made the
tests useless for local iteration and would turn any retried CI job red for no
reason.

Fixed with a per-run base58 suffix on every fixture id (`mint`, `asset`,
`pda`, `first_sig`, and the three `chain_events` signatures). Teardown was not
an option: the append-only ledgers' `DELETE` triggers exist specifically to
refuse it.

This is why every result above is from two consecutive runs.

## 2. Migrations — repeatable, and atomic on failure

| Check | PG 17.6 | PG 16.10 |
|---|---|---|
| `drizzle-kit migrate` (0000, 0001) | exit **0** | exit **0** |
| `0002_hardening.sql` first apply | exit **0**, 0 errors | exit **0**, 0 errors |
| `0002_hardening.sql` re-apply | exit **0**, 0 errors | exit **0**, 0 errors |
| `0003_rls_denyall.sql` first apply | exit **0**, 0 errors | exit **0**, 0 errors |
| `0003_rls_denyall.sql` re-apply | exit **0**, 0 errors | exit **0**, 0 errors |

### 2.1 A failed migration DID leave partial schema — now fixed

0002 had no transaction wrapper. `psql` applies statement-at-a-time, so a
failure partway through commits everything before it. Demonstrated by
appending `SELECT 1/0;` to the file and applying it to a fresh database:

| | exit | `chain_events` | `positions_guard_trg` | b58 constraints |
|---|---|---|---|---|
| before fix, no flags | 3 | **present** | **present** | present |
| before fix, `--single-transaction` | 3 | absent | absent | 0 |
| **after fix, no flags** | 3 | **absent** | **absent** | **0** |

Fixed with explicit `BEGIN;` / `COMMIT;` inside both 0002 and 0003, so
atomicity is a property of the migration rather than of whoever remembers the
right psql flag. All DDL here is transactional (no `CREATE INDEX
CONCURRENTLY`), so the wrapper is safe.

### 2.2 A real CI defect found along the way

CI invoked psql as:

```
psql "$DATABASE_URL" -v ON_ERROR_STOP=1 -f drizzle/0002_hardening.sql
```

With the flag *after* the connection string, psql's Windows argument parser
treats `ON_ERROR_STOP=1` as a second positional — a **username** — warns
`extra command-line argument ... ignored`, and carries on with
`ON_ERROR_STOP` unset. A failing migration would then **not** fail the step.
When reproduced directly, that form hung waiting for a password prompt for the
nonexistent user.

This was my own error first (it produced a bogus "0002 fails on PG 16" result
that sent me chasing a version difference that did not exist), and it is in
the workflow too. All four CI invocations rewritten to the unambiguous form:

```
psql -v ON_ERROR_STOP=1 -d "$DATABASE_URL" -f drizzle/0002_hardening.sql
```

## 3. PostgreSQL 16 vs 17 — no differences

CI runs `postgres:16`; the Supabase project runs **17.12.0.002** (an earlier
note said 17.6.1 — that is the *legacy* project's version).

After applying the identical chain to both servers and measuring with the same
query:

| | PG 16.10 | PG 17.6 |
|---|---|---|
| `chain_events` monthly partitions | 4 | 4 |
| non-internal triggers | 4 | 4 |
| base58 CHECK constraints | 5 | 5 |
| covering indexes present | 2 | 2 |
| `public` tables without RLS | 0 | 0 |
| `test:db` | 18/18, exit 0 | 18/18, exit 0 |

**No behavioural difference.** Nothing in 0002/0003 uses syntax newer than
PG 16: RANGE partitioning (10+), `INCLUDE` covering indexes (11+), plpgsql
triggers, `to_regclass`, and `ALTER TABLE … SET (fillfactor)` are all long
established. PG 17's `MERGE … RETURNING`, new `COPY` options and incremental
backup are unused.

Residual gap: **neither 16 nor 17.12 has been tested with 0002 applied on
Supabase itself**, because 0002 is unapproved there. The local 17.6 and
Supabase 17.12 are different patch levels.

## 4. Protocol runtime tests — LiteSVM against the real artifact

`tests/integration/` runs `target/deploy/phew_lock.so` — the actual deployable
binary — alongside four programs dumped from mainnet, not mocks:

| Program | Source | Bytes |
|---|---|---|
| mpl-core | `solana program dump -u m CoREENx…` | 848,320 |
| SPL Token | `…TokenkegQfeZ…` | 108,600 |
| Token-2022 | `…TokenzQdBNbLqP5…` | 1,382,016 |
| Associated Token | `…ATokenGPvbdGVxr1b…` | 105,032 |

### Results: 10 tests, 10 passed, exit 0

`smoke.rs` (1) + `protocol.rs` (9). Real Anchor error codes, not assertions
about strings:

| Test | Proves | Observed |
|---|---|---|
| `harness_loads_both_programs` | both programs load and are executable | slot 459648000 |
| `t_init_creates_config` | config PDA created and owned by the program | 219 bytes |
| `t_init_rejects_fee_above_its_own_ceiling` | fee > ceiling refused at creation | `Custom(6018)` FeeAboveMaximum |
| `t_set_lock_fee_requires_authority` | outsider cannot change fees | `Custom(6003)` NotAuthority |
| `t_authority_cannot_exceed_immutable_fee_ceiling` | **the authority itself** cannot breach the ceiling; boundary value accepted | `Custom(6018)`, then ok |
| `t_authority_transfer_is_timelocked` | early accept refused | `Custom(6019)` TimelockPending |
| `t_unproposed_party_cannot_accept_authority` | only the proposed key may accept | `Custom(6003)` |
| `t_redeem_against_forged_asset_fails_closed` | a forged asset derives an uninitialised position PDA | `Custom(3012)` AccountNotInitialized |
| `t_redeem_account_list_contains_no_admin_gate` | redeem takes exactly 7 accounts, none the config, 1 signer | structural |
| `t_creation_pause_has_no_redemption_counterpart` | `set_creation_paused` exists; no redemption pause is dispatchable under 5 plausible names | ok |

The forged-asset result is the instant-redemption property stated as a
mechanism rather than a check: nothing in `redeem` "validates" the asset. The
position PDA is seeded by it, so an asset the protocol never minted resolves
to an account that was never initialised, and the instruction cannot proceed.
Confirmed at runtime, error 3012.

### 4.1 What is NOT covered — stated plainly

The create → redeem happy path is **not implemented**, and therefore neither
is the full redemption matrix. It needs a Core collection whose update
authority is the config PDA, minted through mpl-core first; that fixture does
not exist yet.

**Not done, not claimed:**

- T1–T18 as a numbered matrix — 9 admin/binding tests exist; the labelled
  matrix does not
- the redemption matrix over (locked/unlocked × owner/non-owner × redeemed/not)
- **double-redemption prevention at runtime** — the `AlreadyRedeemed` guard is
  present in source and unexercised; this is the single most important gap
- NFT transfer not resetting `unlock_ts`
- transaction atomicity of `create_token_lock` (fee + transfer + position + mint)
- Metaplex Core lifecycle (freeze/thaw/burn, `finalize_nft`)
- Token-2022 hostile-extension rejection at runtime
- `solana-test-validator` — unavailable on this host (`OS error 1314`,
  symlink privilege). LiteSVM is supplementary and does not replace it.

## 5. Supply chain

`cargo deny check advisories bans` → **exit 0**, `advisories ok, bans ok`,
with three explicitly named advisory IDs and no blanket allowlist. The crypto
backend guard passes positively and **fails** when an AVX-512 selection is
injected. Full detail in `supply-chain-audit.md`.

## 6. Honest summary of status changes

| Area | Before | After |
|---|---|---|
| `npm run test:db` | never executed | **18/18, exit 0, on PG 16.10 and 17.6, twice each** |
| migration idempotency | asserted | **executed, exit 0, both versions, both files** |
| failed-migration atomicity | unknown | **was broken, fixed, verified in 3 configurations** |
| test suite re-runnability | unknown | **was broken, fixed, verified** |
| 0003 in CI chain | missing | **added** |
| psql `ON_ERROR_STOP` in CI | silently ineffective | **fixed, 4 call sites** |
| PG 16 vs 17 | untested | **identical, measured** |
| protocol runtime tests | 1 smoke test | **10 tests, exit 0, against the real artifact** |
| cargo-deny audit | failing, unpinned, unconfigured | **exit 0, pinned 0.22.2, 3 dispositions, guarded** |
| create → redeem happy path | absent | **still absent** |
| double-redemption at runtime | unproven | **still unproven** |

## 7. Reproducing

```bash
# database (needs a PostgreSQL; CI provides postgres:16)
export DATABASE_URL=postgres://user@host:port/db
cd backend
npx drizzle-kit migrate
psql -v ON_ERROR_STOP=1 -d "$DATABASE_URL" -f drizzle/0002_hardening.sql
psql -v ON_ERROR_STOP=1 -d "$DATABASE_URL" -f drizzle/0003_rls_denyall.sql
npm run test:db          # expect 18/18, exit 0 — and it is now safe to re-run

# protocol runtime
cargo build-sbf
solana program dump -u m CoREENxT6tW1HoK8ypY1SxRMZTcVPm7R94rH4PZNhX7d .tmp/mpl_core.so
solana program dump -u m TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA .tmp/spl_token.so
solana program dump -u m TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb .tmp/spl_token_2022.so
solana program dump -u m ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL .tmp/spl_ata.so
cd tests/integration && cargo test -- --nocapture   # expect 10 passed, exit 0

# supply chain
cargo deny check advisories bans
bash scripts/check-crypto-backend.sh
```
