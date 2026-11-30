# Phew Run 2.0 — final security validation

Date: 2026-11-30 · Host: Windows 11, Node 24.12.0, rustc 1.100.1,
platform-tools v1.52, litesvm 0.18.2, cargo-deny 0.22.2

**Phew Run is NOT declared secure and NOT mainnet-ready.** Independent external
audit and remediation remain mandatory. This document records what has been
executed, what has not, and every remaining Critical and High finding.

## 1. Test accounting — unique tests vs total executions

Kept separate, as required.

| Suite | Unique tests | Executions recorded | Environments |
|---|---|---|---|
| backend unit (`npm test`) | **94** (21 suites) | 94 | Node 24 |
| database invariants (`test:db`) | **18** | **36** | PG 17.6 + PG 16.10 |
| authorization model | **14** assertions | **56** | PG 17.6 ×3 runs, PG 16.10 ×1 |
| integration (LiteSVM, 6 binaries) | **46** | 46 | LiteSVM + real mainnet programs |
| **Total** | **172 unique** | **232 executions** | |

Integration breakdown (6 binaries, all required by the CI guard):

| Binary | Tests | Covers |
|---|---|---|
| `adversarial.rs` | 13 | rejection matrix |
| `token2022.rs` | 10 | allowed/rejected extensions |
| `protocol.rs` | 9 | admin surface, fee ceiling, timelock, PDA binding |
| `concurrent.rs` | 8 | one position pays exactly once |
| `lifecycle.rs` | 5 | create → transfer → redeem → cannot redeem twice |
| `smoke.rs` | 1 | harness loads the real programs |

**0 failures across all suites. 0 compiler warnings.**

Gates: SBF stack gate exit 0 · `cargo deny check advisories bans` exit 0 ·
crypto backend guard exit 0 · `npm audit --audit-level=high` exit 0 ·
artifact hash matches baseline.

## 2. The ten objectives

| # | Objective | Status | Evidence |
|---|---|---|---|
| 1 | Locked assets cannot be stolen | **PASSED** | `6000` for non-owners; vault authority is the position PDA; 13 adversarial cases all inert |
| 2 | NFTs transfer without changing lock terms | **PASSED** | real `TransferV1`; `unlock_ts`/`created_ts`/`amount_received`/`original_depositor` byte-identical |
| 3 | Only the current legitimate NFT owner can redeem | **PASSED** | `6000` for former owner post-transfer and for a racing attacker |
| 4 | Redemption happens at the correct time | **PASSED** | `6004` at `unlock_ts - 1`, succeeds at exactly `unlock_ts` |
| 5 | Unlocked positions redeemable immediately | **PASSED** | zero-lock redeemed in the same slot; expired lock redeemed while creation paused |
| 6 | Principal cannot be redeemed twice | **PASSED** | `6005` across 8 competition shapes; 1-of-10 in a retry storm |
| 7 | Unsupported token configurations cannot trap funds | **PARTIAL** | 5 of 6 `NEVER_ALLOWED` refused incl. admin override; ConfidentialTransferMint **NOT TESTED** |
| 8 | Concurrent transactions cannot bypass protections | **PASSED (LiteSVM)** / **BLOCKED (validator)** | program guard proven; real scheduler unproven |
| 9 | Backend authorization cannot expose or misassign assets | **PARTIAL** | model designed + 14 assertions passing; **no backend exists** |
| 10 | Database and infrastructure security independently verified | **PARTIAL** | verified by me, not independently; CI never run |

## 3. What changed this phase

| Area | Before | After |
|---|---|---|
| Token-2022 | 1 extension tested | **10 tests**: 3 allowed, 5 forbidden ×2 (plain + override), override semantics |
| Transfer-fee par accounting | untested | **EXECUTED** — 100,000 requested → 95,000 received → `amount_received` = 95,000 |
| Concurrency | 1 single-transaction case | **8 tests** across 7 competition shapes, with dedup vs program-guard explicitly separated |
| Backend authorization | unaddressed Critical | **designed + 14 assertions passing on two PG versions** |
| Integration suite | 28 tests, 4 binaries | **46 tests, 6 binaries** |
| CI suite accounting | bare total, ran `cargo test` twice | single run, all 6 binaries required, ≥46 passed, 0 failed; verified in 3 directions |
| `sha2` yanked crate | undetected | caught by `yanked = "deny"`, bumped 0.11.2 → **0.11.3**, artifact hash unchanged |
| Validator | asserted unavailable | **re-verified**: OS error 1314 at `solana-test-validator.rs:119`, remediation documented |

## 4. Defects found in my own work, by executing it

Recorded because they are the reason to execute rather than inspect:

1. **`AlreadyProcessed` masquerading as double-redemption protection.** A
   retried redemption builds a byte-identical message; the runtime deduplicated
   it and the program was never invoked. The whole `concurrent.rs` suite is
   built around not repeating this.
2. **Over-allocated Token-2022 mints.** 700 bytes failed `InitializeMint2` with
   `InvalidAccountData` for all ten tests, including the control. Correct is
   82 bare, `166 + Σ(4 + tlv_len)` with extensions.
3. **`TransferHook` sized 65 instead of 64** — I had included a field belonging
   to the *account* extension, not the mint extension.
4. **`gen_random_bytes` is pgcrypto**, which vanilla PostgreSQL lacks; the
   authorization migration failed outright on clean PG 17. Now core
   `gen_random_uuid()`.
5. **Blockhash differentiation does not work in LiteSVM** —
   `expire_blockhash()` invalidates the old hash, so six of eight concurrency
   tests died with `BlockhashNotFound`. Fee-payer differentiation instead.
6. **Non-re-runnable test fixtures**, twice (`auth_nonces` PK, `xp_events`
   append-only). Fixed by asserting isolation properties and run-scoping ids.

## 5. Risk register — Critical and High

| ID | Sev | Risk | Status | Remediation | Remaining limitation |
|---|---|---|---|---|---|
| **R-01** | **Critical** | Backend connecting as `service_role` bypasses RLS entirely; all authorization becomes application code with no database backstop | **Mitigation designed + tested** (14 assertions, 2 PG versions) | Apply 0004; run request handlers as `phew_api` (`NOBYPASSRLS`); reserve `service_role` for indexer/migrations | 0004 **not applied** to Supabase; no backend exists to use it |
| **R-02** | **Critical** | **Wallet ownership is never verified.** `app.wallet` — the identity every policy depends on — has no trustworthy source | **NOT IMPLEMENTED** | Implement ed25519 signed-message verification binding domain, nonce, issued-at, expiry | The entire authorization model is inert until this exists |
| **R-03** | **High** | **Nothing has executed in CI.** Every result here is from one Windows host. Eight workflow corrections are themselves unverified | **NOT TESTED** | Push and run the workflow | Requires explicit authorization, not given |
| **R-04** | **High** | `solana-test-validator` has never run: no deployment through the loader, no real CU metering, no real scheduler | **BLOCKED** — OS error 1314 (symlink privilege) | Windows Developer Mode, or elevated shell, or add a validator job to Linux CI (recommended) | LiteSVM does not substitute; the project's own standing decision says so |
| **R-05** | **High** | Migration 0002 **not applied** to Supabase, so D2/D4 enforcement, append-only ledgers and partitioning do not exist in the deployed project | Reviewed; atomicity defect fixed | Apply after approval | TypeScript guards mirror the rules, but "the app checks it" is not an invariant |
| **R-06** | **High** | **A transfer fee raised after lock creation could pay out less than `amount_received`.** `validate_redeemable` checks forbidden extensions but **not fee rates** | **NOT TESTED — and a possible gap in the logic, not only the tests** | Either re-check the fee rate at redemption and fail with a specific error, or document that fee-bearing mints carry this risk | Newly identified this phase; see `token-2022-validation.md` |
| **R-07** | **High** | Post-lock hostile mint state is untested. `validate_redeemable` exists precisely because a mint can turn hostile after a lock | **NOT TESTED** | Construct a mint that acquires a forbidden extension post-creation, or document it as unreachable via the normal instruction set | Not reachable through standard Token-2022 instructions |
| **R-08** | **High** | `ConfidentialTransferMint` rejection is unexecuted — 1 of 6 `NEVER_ALLOWED` extensions | **NOT TESTED** | Build the ElGamal/auditor initializer | Rejection is the same code path as the five proven cases — an argument, not evidence |
| **R-09** | **High** | Concurrency proven only under LiteSVM's sequential executor; a real banking stage scheduling two transactions in one block is unproven | **PASSED (LiteSVM)** / **BLOCKED (validator)** | Same as R-04 | Solana's write-lock serialisation is assumed, not measured |
| **R-10** | **High** | `chain_events` pre-creates only 4 monthly partitions; writes beyond that window fail on the parent | **Open** | Schedule `ensure_chain_events_partition`, or call it defensively in the indexer | Blocks production ingest ~4 months out |
| **R-11** | **High** | No independent security audit | **Open** | Commission one | Mandatory before mainnet |
| **R-12** | **High** | `create_token_lock` compute cost unmeasured. It performs a Core CPI plus two token CPIs and may exceed the CU budget on a real cluster | **NOT TESTED** | Measure on a validator | Blocked by R-04 |

### Medium

| ID | Risk |
|---|---|
| R-13 | One Supabase project serves dev and production; no branch or staging project |
| R-14 | Secret-exposure safety is a consequence of nothing being built, not an implemented control. Needs a bundle grep in CI once a frontend build exists |
| R-15 | `SET LOCAL` correctness depends on every request running in an explicit transaction; outside one it fails closed (no rows) rather than erroring |
| R-16 | `TokenMetadata` and `ScaledUiAmount` allow-listed but unexecuted |
| R-17 | 83 duplicate crates from `mpl-core`'s `anchor` feature pulling a second Anchor runtime. Dead-stripped; removable only via a deliberate artifact-hash change |
| R-18 | 4 moderate npm advisories (esbuild dev server → drizzle-kit, devDependencies only). Below the `high` gate, not suppressed |
| R-19 | bincode 1.3.3 unmaintained **and present in the artifact** (2 symbols). No defect; accepted on the merits with monitoring |
| R-20 | `gc_nonces()` unscheduled; expired nonces accumulate |
| R-21 | LP products (`LpCpmm`, `LpClmm`), rarity/VRF reveal and `finalize_nft` have no lifecycle or tests |
| R-22 | 0002's D3 guard omits a `table_schema` filter; a same-named table in another schema would trip it |
| R-23 | `phew-lock` has no `license` field |

## 6. Artifact integrity

| Check | Result |
|---|---|
| `target/deploy/phew_lock.so` sha256 | `f660f54c720448969af81bae529eace6ae438372486747360dde62def58a6b22` |
| Baseline | **identical** |
| `litesvm` in root `Cargo.lock` | **0** |
| `litesvm` in `tests/integration/Cargo.lock` | 1 |
| `tests/integration` own `[workspace]` | yes |

The hash held across this entire phase, which added `sha2` to the test crate,
18 new tests, and a `sha2` bump in the **root** lockfile. The `sha2 0.11.2 →
0.11.3` update was predicted not to affect the artifact (the SBF build uses
0.10.9) and the hash confirmed it. No artifact change occurred, so the R26
`--approve REASON=` flow was not needed — and would have been required if it
had.

Two dependency additions were attempted and **reverted** because they broke
resolution: `spl-token-2022` and `solana-hash` both pull an incompatible
`solana-account 4.7.0`. Encodings were hand-written against the vendored source
instead, with TLV assertions to catch mistakes.

## 7. Restrictions observed

| Restriction | Observed |
|---|---|
| No UI/UX redesign | yes |
| No NFT artwork | yes |
| No marketplace expansion | yes |
| No unrelated features | yes |
| No mainnet deployment | yes |
| No production database changes without approval | yes — 0002 and 0004 both unapplied |
| No repository push without approval | yes — committed locally only |
| No work on the old project | yes — read-only dependency check only (§9 of the review), zero writes, zero migrations |

## 8. Recommended next steps, in order

1. **Authorize a push** so CI can run. Eight workflow corrections are unverified,
   and CI is also the cheapest route to validator evidence (R-03, R-04).
2. **Implement ed25519 signed-message verification** (R-02). Nothing else in the
   authentication path means anything until it exists.
3. **Decide R-06** — whether `validate_redeemable` should check fee *rates*.
   This is a protocol question, not a test gap, and it is the one new potential
   logic defect found this phase.
4. **Approve 0002 and 0004** for Supabase, or say explicitly that the deployed
   project stays without database-layer enforcement.
5. Add a `solana-test-validator` job to Linux CI (R-04, R-09, R-12).
6. Commission the independent audit (R-11).

## 9. Status label index

| Label | Meaning | Used for |
|---|---|---|
| IMPLEMENTED | code exists | 0004 migration, authz model, suite-accounting guard |
| COMPILED | compilation succeeded | all 6 integration binaries, 0 warnings |
| EXECUTED | test actually ran | 232 test executions |
| PASSED | ran and passed | 172 unique tests, 0 failures |
| FAILED | ran and failed | Token-2022 "every extension" coverage (3 of 11 missing) |
| BLOCKED | exact blocker documented | validator (OS error 1314), CI (needs push authorization) |
| NOT TESTED | no execution evidence | ConfidentialTransferMint, post-lock hostile state, fee-raise-after-lock, LP products, finalize_nft, CU limits |
