# Validation results — executed, with exit codes

Date: 2026-11-30 · Host: Windows 11, Node 24.12.0, rustc 1.100.1,
platform-tools v1.52 (rustc 1.89.0-dev), litesvm 0.18.2

Every number here came from a command that ran. Where something was not run,
it says so. Companion documents:

- `redemption-e2e-results.md` — the lifecycle
- `redemption-adversarial-results.md` — the rejection matrix
- `legacy-project-containment.md` — the legacy Supabase exposure
- `supply-chain-evidence.md` — per-exception reachability
- `migration-0002-review.md` — 0002 review, still unapproved

## 1. Totals

| Suite | Command | Tests | Exit |
|---|---|---|---|
| backend guards | `npm run guard` | — | **0** |
| typecheck | `npm run typecheck` | — | **0** |
| backend unit | `npm test` | **94 / 94** | **0** |
| database, PG 17.6 | `npm run test:db` | **18 / 18** | **0** |
| database, PG 16.10 | `npm run test:db` | **18 / 18** | **0** |
| integration (4 binaries) | `cargo test` in `tests/integration` | **28 / 28** | **0** |
| SBF stack gate | `bash scripts/check-sbf.sh` | — | **0** |
| supply chain | `cargo deny check advisories bans` | — | **0** |
| crypto backend guard | `bash scripts/check-crypto-backend.sh` | — | **0** |
| npm audit | `npm audit --audit-level=high` | 0 high / 4 moderate | **0** |

**140 tests, 0 failures.**

## 2. Protocol runtime — 28 tests against the real artifact

Four binaries. `cargo test` in `tests/integration`:

| Binary | Tests | Covers |
|---|---|---|
| `lifecycle.rs` | **5** | create → transfer → redeem → cannot redeem twice |
| `adversarial.rs` | **13** | the 18-case rejection matrix |
| `protocol.rs` | **9** | admin surface, fee ceiling, timelock, PDA binding |
| `smoke.rs` | **1** | harness loads the real programs |

Executing `phew_lock.so` (the deployable artifact, sha256 `f660f54c7204…`)
alongside four programs dumped from mainnet: mpl-core, SPL Token, Token-2022,
Associated Token.

### The acceptance criterion

> a legitimate user can lock assets, transfer the NFT without changing its
> terms, redeem at the correct time, and nobody can redeem those assets twice
> or claim another user's principal

**PASSED**, by execution:

| Property | Code | Result |
|---|---|---|
| lock assets | — | vault holds 500,000 under the position PDA |
| transfer NFT without changing terms | — | `unlock_ts`/`created_ts`/`amount_received`/`original_depositor` byte-identical across a real `TransferV1` |
| redeem at the correct time | — | paid 500,000 to the current owner at `unlock_ts` |
| cannot redeem before unlock | `6004` | LockStillActive, nothing moved |
| **cannot redeem twice** | `6005` | AlreadyRedeemed, nothing moved |
| cannot claim another's principal | `6000` | NotAssetOwner (former owner, post-transfer) |
| two redemptions in one transaction | `InstructionError(1, 6005)` | whole tx rolled back, **zero** payouts, position still ACTIVE |
| admin cannot admit a fund-trapping mint | `6012` | PermanentDelegate refused **even with `allow_mint`** |

### Test-count discrepancy (Priority 3) — resolved

The earlier report said "10 runtime tests" while a run showed 9. Both were
correct in context and the documents conflated them: `9` was
`cargo test --test protocol`; `10` was the full suite (`protocol` 9 + `smoke`
1, plus two empty harnesses — the lib unittest target and doc-tests). The
total is now **28**.

The CI guard was also weak: it ran `cargo test` **twice** (the graded step and
the counting step could disagree), and asserted only a bare total, which could
be satisfied while a whole suite was missing. Rewritten to run **once** and
assert, against that same output:

- each of `lifecycle`, `adversarial`, `protocol`, `smoke` ran
- at most 2 binaries reported `running 0 tests` (the two expected empty harnesses)
- `failed` total is 0
- `passed` total ≥ 28

**Verified in three directions:** passes on the real log (exit 0); fails when a
suite is removed (exit 1); fails when a test fails (exit 1).

## 3. Database

18/18 on both PostgreSQL versions, twice each. Earlier status notes said 20
tests; it is **18**.

### Defects found by executing it for the first time

1. **`lp_fields` fixture was invalid.** `seed('lp')` built mint
   `mintlpZZZ…`, and `l` is not in the base58 alphabet
   (`[1-9A-HJ-NP-Za-km-z]` excludes `0`, `O`, `I`, `l`). 0002's
   `tokens_mint_b58` correctly rejected it before the test reached its own
   assertion. The constraint was right; the fixture was not. Fixed, plus a
   base58 assertion inside `seed()` so the same mistake fails at the point it
   is made.
2. **0003 was missing from the CI chain.** The RLS assertion ran against a
   database where RLS had never been enabled and reported 32 exposed tables
   for that reason alone. 0003 now applies (twice, for idempotency).
3. **The suite was not re-runnable.** Fixed ids + plain `INSERT`s meant it
   worked once per database, then died on `tokens_pkey`. CI hid this behind a
   fresh service container. Fixed with a per-run base58 suffix on every
   fixture id. Teardown was not an option: the append-only ledgers' DELETE
   triggers exist to refuse it.

### Migrations are atomic — they were not

0002 had no transaction wrapper, so a mid-file failure committed everything
before it. Demonstrated by appending `SELECT 1/0;`:

| | exit | `chain_events` | `positions_guard_trg` | b58 constraints |
|---|---|---|---|---|
| before fix, no flags | 3 | **present** | **present** | present |
| before fix, `--single-transaction` | 3 | absent | absent | 0 |
| **after fix, no flags** | 3 | **absent** | **absent** | **0** |

Fixed with explicit `BEGIN`/`COMMIT` inside 0002 **and** 0003, so atomicity
belongs to the migration rather than to whoever remembers the right psql flag.

### A real CI defect

CI invoked `psql "$DATABASE_URL" -v ON_ERROR_STOP=1 -f …`. With the flag
*after* the connection string, psql's Windows parser treats `ON_ERROR_STOP=1`
as a **username**, warns `extra command-line argument ... ignored`, and
continues with `ON_ERROR_STOP` unset — so a failing migration would **not**
fail the step. Reproduced directly: that form hung waiting for a password
prompt for the nonexistent user.

This was my own error first — it produced a bogus "0002 fails on PG 16" result
that sent me chasing a version difference that did not exist. All four CI call
sites rewritten to `psql -v ON_ERROR_STOP=1 -d "$DATABASE_URL" -f …`.

### PG 16 vs 17 — no differences

| | PG 16.10 | PG 17.6 |
|---|---|---|
| `chain_events` monthly partitions | 4 | 4 |
| non-internal triggers | 4 | 4 |
| base58 CHECK constraints | 5 | 5 |
| covering indexes | 2 | 2 |
| `public` tables without RLS | 0 | 0 |
| `test:db` | 18/18, exit 0 | 18/18, exit 0 |

Nothing in 0002/0003 uses syntax newer than PG 16. The Supabase project runs
**17.12.0.002** — a different patch level from the local 17.6, and **not**
tested with 0002 applied, because 0002 remains unapproved there.

## 4. Artifact integrity and workspace isolation

| Check | Result |
|---|---|
| `target/deploy/phew_lock.so` sha256 | `f660f54c720448969af81bae529eace6ae438372486747360dde62def58a6b22` |
| Baseline | **identical** |
| `litesvm` in root `Cargo.lock` | **0** |
| `litesvm` in `tests/integration/Cargo.lock` | 1 |
| `tests/integration` declares its own `[workspace]` | yes |

The hash held while adding `sha2` and 19 new tests to the test crate — which
is the whole point of R26's isolation, now demonstrated under real churn
rather than asserted.

SBF stack gate: **PASS**, exit 0. Three overflow diagnostics, all cross-checked
against the 1,277-symbol unstripped artifact and all confirmed dead-stripped.

## 5. Secrets and personal information

| Check | Result |
|---|---|
| Secret/PII-shaped added lines in the staged diff | **0** |
| Browser-reachable files (23) referencing supabase or `service_role` | **0** |
| Service-role key **value** anywhere in the repo | **none** — `.env.example` has `SUPABASE_SERVICE_ROLE_KEY=` empty, as are `SUPABASE_PUBLISHABLE_KEY=` and `SUPABASE_DB_PASSWORD=` |
| `.env` tracked by git | **no** (`.gitignore`: `.env`, `.env.*`, `!.env.example`) |
| Secret-shaped additions across all history | **0** |
| Private keys (`.pem`/`.key`/keypair JSON) in history | **none** |

One earlier grep appeared to match a service-role key in the repo; it was
matching my own documentation sentence describing the placeholder as empty.
Re-checked and clean.

The new project **cannot** leak the key through a frontend bundle because no
Supabase client is constructed anywhere in the codebase and the key's value is
not in the repository. It also cannot appear in public API responses, because
there is no API (§6). This is a property of nothing being built yet, not of a
control that was implemented — see R-02.

## 6. What is still not built

- **No backend.** `fastify` is a declared dependency imported nowhere; no
  routes; no auth implementation. `auth_nonces` exists only as a table
  definition. Endpoint authorization is therefore **NOT TESTED**, not passing.
- **No LP products.** `ProductKind::LpCpmm` / `LpClmm` have no lifecycle.
- **No rarity/VRF reveal.**
- **`finalize_nft`** (Burn/Keep disposition) is untested.

## 7. Risk register — Critical and High

| ID | Sev | Risk | Status |
|---|---|---|---|
| **R-01** | **Critical** | **Legacy Supabase project is publicly exposing 55 real email addresses, 30 linked wallet addresses and the identity of 2 admin accounts** to anyone holding its anon key (public by design). Live since 2026-01-23. | Containment SQL written, tested on a disposable replica through 6 transitions including rollback. **NOT APPLIED — awaiting approval.** Two attempts were declined at the tool permission layer. |
| **R-02** | **Critical** | When the backend is built and connects as `service_role`, RLS is bypassed entirely and **100% of authorization becomes application code with no database-layer backstop**. The current deny-all posture protects only against direct API access. | Open design decision. Mitigation: connect as a restricted role with `SET LOCAL ROLE` / `request.jwt.claims` per request. The append-only triggers are the only control that binds `service_role`. |
| **R-03** | **High** | `solana-test-validator` has never been run. All runtime evidence is LiteSVM, which is an in-process VM, not a cluster: no banking stage, no real fee markets, no concurrent transaction scheduling, no CPI depth/compute limits identical to production. | **BLOCKED** on this host (`OS error 1314`, symlink privilege). Linux CI is the designated environment and has not executed it. |
| **R-04** | **High** | **Competing concurrent redemptions across slots** are untested. `a16` covers two instructions in one transaction; two clients racing is not reproducible in LiteSVM's single-threaded model. | **NOT TESTED.** The argument is the `AlreadyRedeemed` guard plus writing terminal state *before* the transfer — an argument, not a result. Needs a real validator (R-03). |
| **R-05** | **High** | **Nothing has been executed in CI.** Every result in these documents comes from a Windows development host. The workflow has been corrected in four places but not run. | **NOT TESTED** — not pushed. |
| **R-06** | **High** | Migration 0002 is unapplied on Supabase, so the database-layer D2/D4 enforcement, append-only ledgers and partitioning **do not exist in the deployed project**. TypeScript guards mirror them, but "the app checks it" is not an invariant. | Reviewed, atomicity defect fixed, **awaiting explicit approval**. |
| **R-07** | **High** | `chain_events` pre-creates only 4 monthly partitions. With no scheduler, writes beyond that window fail on the parent table. | Open. Needs the scheduler or the defensive indexer call before production ingest. |
| **R-08** | **High** | Legacy project holds **45 live OAuth token sets** (`accessToken`, `refreshToken`, `idToken`, `password`). Not reachable by `anon`, but deleting the project revokes none of them. | Open. Rotation at the identity providers is required independently of disposal. |
| **R-09** | **High** | **Transfer-fee Token-2022 mints untested.** `amount_received` is computed as the post-transfer vault delta specifically for this case, and that path has never executed. A wrong par value is a direct financial error. | **NOT TESTED.** |
| **R-10** | **High** | 5 of 6 `NEVER_ALLOWED` Token-2022 extensions untested (only PermanentDelegate exercised): TransferHook, NonTransferable, Pausable, ConfidentialTransferMint, MintCloseAuthority. TransferHook is the most dangerous — arbitrary code could block redemption forever. | **NOT TESTED.** |
| **R-11** | **High** | No independent security audit. | Mandatory before mainnet. |

### Medium, recorded for completeness

| ID | Risk |
|---|---|
| R-12 | `Comment_insert_consolidated` on the legacy project has `OR true`, making its WITH CHECK vacuous — impersonation if Supabase Auth is ever enabled. Fixed in the containment SQL, not applied. |
| R-13 | 83 duplicate crates from `mpl-core`'s `anchor` feature pulling a second Anchor runtime (R29). Dead-stripped; removable only via a deliberate artifact-hash change. |
| R-14 | 4 moderate npm advisories (esbuild dev server → drizzle-kit, all devDependencies). Below the `high` gate, not suppressed. |
| R-15 | bincode 1.3.3 is unmaintained **and present in the artifact** (2 symbols). No defect; accepted on the merits with monitoring. |
| R-16 | 0002's D3 guard queries `information_schema.columns` without a `table_schema` filter — a same-named table in another schema would trip it. |
| R-17 | `phew-lock` has no `license` field (R30). |

## 8. Explicitly not claimed

Phew Run is **not** declared secure and **not** mainnet-ready. An independent
security audit and remediation remain mandatory. Nothing has been deployed, no
production migration applied, no production data modified, and nothing pushed.

## 9. Reproducing

```bash
# protocol runtime — 28 tests
cargo build-sbf
solana program dump -u m CoREENxT6tW1HoK8ypY1SxRMZTcVPm7R94rH4PZNhX7d .tmp/mpl_core.so
solana program dump -u m TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA .tmp/spl_token.so
solana program dump -u m TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb .tmp/spl_token_2022.so
solana program dump -u m ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL .tmp/spl_ata.so
cd tests/integration && cargo test -- --nocapture     # expect 28 passed, exit 0

# database (CI provides postgres:16)
export DATABASE_URL=postgres://user@host:port/db
cd backend && npx drizzle-kit migrate
psql -v ON_ERROR_STOP=1 -d "$DATABASE_URL" -f drizzle/0002_hardening.sql
psql -v ON_ERROR_STOP=1 -d "$DATABASE_URL" -f drizzle/0003_rls_denyall.sql
npm run test:db                                        # expect 18/18, exit 0

# supply chain + integrity
cargo deny check advisories bans
bash scripts/check-crypto-backend.sh
bash scripts/check-sbf.sh
sha256sum target/deploy/phew_lock.so                   # f660f54c7204…
```
