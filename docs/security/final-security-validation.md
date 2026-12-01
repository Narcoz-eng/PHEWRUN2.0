# Phew Run 2.0 — final security validation

Date: 2026-11-30 · Host: Windows 11, Node 24.12.0, rustc 1.100.1,
platform-tools v1.52, litesvm 0.18.2, cargo-deny 0.22.2
Artifact: `ad9ffb02982d07d5c108e4dd2e5aebd3959c4b36699ff7023f15c7a87bdaef1f`
(baselined at commit `0071369`, clean tree)

> **SUPERSEDED IN PART — 2026-12-01.** The closure phase that followed this
> document is reported in **`closure-phase-report.md`**, which carries the
> current status of every item below, 101 further tests, seven new findings
> (one of them a deployment blocker), and the CI and validator results. Where
> the two disagree, the later document is current. Specifically superseded
> here: O-1, O-2, O-3, O-5, O-6, O-8, B-1, B-2, the test accounting in §1, and
> the "0 compiler warnings" claim in §2.

**Phew Run is NOT production-ready and is NOT declared secure.** Independent
external audit remains mandatory. A green local suite is not evidence of
production readiness — nothing in this document has executed on Linux, in CI,
or against a real Solana validator.

## 1. Test accounting — unique vs executions

| Suite | Unique | Executions (final sweep) | Command |
|---|---|---|---|
| backend unit (incl. 17 auth primitives) | **111** | 111 | `npm test` |
| database invariants | **18** | 36 | `npm run test:db` |
| auth end-to-end | **29** | 58 | `npm run test:auth` |
| **runtime role escape** | **13** | 26 | `npm run test:role` |
| **HTTP integration** | **23** | 46 | `npm run test:http` |
| authorization model (SQL) | **14** | 28 | `psql -f drizzle/tests/0004_authz_test.sql` |
| runtime role + SECDEF audit (SQL) | **8** | 16 | `psql -f drizzle/tests/0006_runtime_role_test.sql` |
| integration, LiteSVM, 8 binaries | **61** | 61 | `cargo test` in `tests/integration` |
| **Total** | **277 unique** | **382 executions** | |

Executions ×2 where the suite ran on both PostgreSQL **17.6** and **16.10**.
**0 failures. 0 compiler warnings.** Gates: SBF stack gate, `cargo deny check
advisories bans`, crypto backend guard, `npm audit --audit-level=high` — all
exit 0. `check-artifact.sh` exit 0 against the new baseline.

LiteSVM breakdown (8 binaries, all required by the CI guard): `adversarial` 13,
`token2022` 13, `protocol` 9, `concurrent` 8, `transferfee` 7, `lifecycle` 5,
`freeze` 5, `smoke` 1.

**LiteSVM is not a validator.** It has no banking stage, no loader, no real
compute metering and no concurrent scheduler. No result in this document is
offered as validator coverage.

## 2. Evidence levels

| Level | Reached by |
|---|---|
| **IMPLEMENTED** | `validate_no_freeze_authority`, `validate_transfer_fee`, auth service, HTTP server, 0004/0005/0006, validator CI job |
| **COMPILED** | `cargo build-sbf` exit 0 (SBF gate PASS); `tsc --noEmit` exit 0; 8 test binaries, 0 warnings |
| **LOCALLY EXECUTED** | all 382 executions, Windows host |
| **EXECUTED ON LINUX** | **nothing** |
| **EXECUTED AGAINST THE FULL VALIDATOR** | **nothing** |
| **INDEPENDENTLY AUDITED** | **nothing** |

---

## 3. FIXED AND EXECUTED

### F-1 · T-1b · **CRITICAL** · Permanent fund loss via `freeze_authority`

- **Root cause.** `freeze_authority` is a field on the **base** mint, not an extension, so the extension allow-list could not see it. The program contained no reference to freeze anywhere, and `validate_mint` returned `Ok` immediately for `spl_token::ID`.
- **Files/functions.** `programs/phew-lock/src/token22.rs` (`validate_mint`, `validate_redeemable`); `errors.rs`.
- **Exploit, measured on a plain legacy SPL mint with NO extensions:** lock accepted → vault holds 200,000 → freeze authority calls `FreezeAccount(vault)` → redeem returns `Custom(17)` `AccountFrozen`, delivered **0**, position left **ACTIVE** so the holder retries forever. 200,000 permanently inaccessible. Freezing the *claimant's* account works too (`z3`), so the user can be targeted instead of the protocol.
- **Fixed.** Yes. `validate_no_freeze_authority()` called from both validators, on both token programs, **not** gated on the admin override. `None` is permanent because `SetAuthority` cannot install an authority where none exists. New error `6022`.
- **Commit.** `0071369`.
- **Test.** `cd tests/integration && cargo test --test freeze -- --nocapture`
- **Exit code.** `0`. **Result:** 5/5 passed. `z1` → `6022` at lock time, nothing custodied; `z2` is the negative control proving a no-freeze-authority mint still locks and redeems in full.
- **Remaining limitation.** Excludes every mint with a live freeze authority — a large share of real tokens. There is no safe alternative: the authority can freeze at any time.
- **Independent audit still required.** Yes.

### F-2 · T-1 (as filed) · **downgraded to Low** · `DefaultAccountState`

- **Root cause of the original concern.** Assumed an extension authority could freeze an existing vault.
- **Measurement says otherwise.** `DefaultAccountState = Frozen` is refused by Token-2022 itself without a freeze authority (`Custom(16)`, `z4`). Changing the default after a lock affects **only accounts created afterwards** — the existing vault kept its state and redeemed 200,000 in full (`z5`).
- **Fixed.** Not a defect in the end; the dangerous half was F-1. Remains **rejected by default, admissible only by explicit admin review**.
- **Test / exit.** `cargo test --test freeze`, exit `0`, 5/5.
- **Remaining limitation.** `T-2`: a mint admitted by override whose default later becomes Frozen would stop *new* claimant accounts being usable. The vault and existing accounts are unaffected.

### F-3 · R-06 · **CRITICAL** · Transfer-fee shortfall and total confiscation

- **Root cause.** Par was measured on the inbound leg only, and `transfer_fee_config_authority` could raise the fee to 100% (`MAX_FEE_BASIS_POINTS`, effective `epoch + 2`).
- **Exploits, both measured.** Honest static 5% mint: promised 95,000, **delivered 90,250**. Mutable authority: promised 99,000, redeem **succeeded**, vault drained, **delivered 0**, NFT consumed.
- **Fixed.** `validate_transfer_fee()` — authority must be `None` **and** both older/newer fees `0` bps.
- **Commit.** `ef1fb4b`. **Test.** `cargo test --test transferfee`. **Exit `0`**, 7/7. `f6`: promised 100,000, **delivered 100,000, shortfall 0**. `f7`: `SetTransferFee` after lock → `Custom(29)`.
- **Remaining limitation.** Approach-A policy excludes all fee-bearing tokens. Approach-B code is written (`token-2022-validation.md` §1.3) and is an **OPEN decision**.

### F-4 · R-02 part 1 · **CRITICAL** · No wallet ownership verification

- **Root cause.** `app.wallet` had no trustworthy source.
- **Fixed.** Ed25519 via `node:crypto` (OpenSSL) over a message the server reconstructs from its own stored state, bound to wallet/domain/action/nonce/issued-at/expiry. Atomic single-use nonce. sha256-hashed sessions.
- **Commit.** `c277b86`. **Tests.** `npm test` (17 unit), `npm run test:auth` (29 e2e). **Exit `0`** both, on PG 17.6 and 16.10.
- **Sharpest result.** 8 concurrent replays of one valid nonce → **exactly 1 succeeds**, `used_at` set exactly once.

### F-5 · R-02 part 2 · **CRITICAL** · Mid-transaction identity promotion *(my own defect)*

- **Root cause.** `withAuthenticatedTx` set `app.wallet` with `set_config`. A compromised handler runs in the same transaction and could call `set_config` again to become any wallet, making every RLS policy advisory.
- **Fixed.** `begin_session` (SECURITY DEFINER) installs the identity and **raises if already set**; `set_config` is **revoked from `phew_api`**; 0005 fails if the revoke did not take.
- **Commit.** `c277b86`. **Test.** `npm run test:auth` → *"a handler CANNOT change the established identity"*. **Exit `0`**.

### F-6 · R-02 part 3 · **CRITICAL** · Runtime role could escape to owner

- **Root cause.** Reaching `phew_api` by `SET ROLE` from an owner connection means `RESET ROLE` restores owner, and table owners bypass RLS on their own tables.
- **Fixed.** `0006_runtime_role_isolation.sql`: `phew_api_login` — LOGIN, NOSUPERUSER, NOBYPASSRLS, NOINHERIT, NOCREATEROLE, owns nothing, no CREATE on public, member of exactly one role whose own membership list is empty. `phew_migrator` documents credential separation. The migration's verification block fails rather than installing a false sense of isolation.
- **Commit.** `0071369`.
- **Tests.** `npm run test:role` (13, **connecting as `phew_api_login`**) and `psql -f drizzle/tests/0006_runtime_role_test.sql` (8 assertions incl. a SECURITY DEFINER audit of all 8 functions).
- **Exit codes.** `0` and `0`, on both PostgreSQL versions.
- **Found by that test:** because the role is `NOINHERIT`, `issueNonce` failed `permission denied` — **the auth endpoints would have broken in production**. Fixed with `asApiRole()`.
- **Remaining limitation.** The migration cannot enforce *which* credential the deployed service uses. That is a deployment fact — see O-3.

### F-7 · **HIGH** · No HTTP layer *(R-02 part 4)*

- **Root cause.** The auth flow existed only as library functions; CORS, origin, CSRF posture, payload bounds and error shapes were untested.
- **Fixed.** `backend/src/http/server.ts` — Fastify, bearer tokens (not cookies), strict `Origin` validation on every mutating request, exact-match CORS allowlist with no credentialed CORS, optional TLS enforcement, 8 KB body limit, separate per-IP rate limits for nonce and verify, one generic `authentication_failed` body, no token or signature in any log line, Ajv with `removeAdditional:false` and `coerceTypes:false`.
- **Commit.** `0071369`. **Test.** `npm run test:http`. **Exit `0`**, 23/23, both PG versions.
- **Found by a test:** Fastify defaults to silently stripping unknown body properties; an auth surface should reject them. Now 400.
- **Remaining limitation.** `app.inject()` runs the real router, hooks, validation and error handling but not a TCP socket, so TLS termination and real network behaviour are **NOT TESTED**. The rate limiter is in-process: it does not survive restart or coordinate across instances.

### F-8 · **MEDIUM** · Migration `0004` was not idempotent after `0005`

- **Root cause.** Both defined `claim_nonce` with different return types; `CREATE OR REPLACE` cannot change a return type.
- **Found by** re-applying every migration in sequence rather than each in isolation.
- **Fixed.** Nonce-function ownership moved to 0005; 0004/0005 are an ordered pair. **Test.** all five migrations applied three times in a row, exit `0` each time.

### F-9 · **LOW** · Discarded `Result` on program load

- **Root cause.** `svm.add_program(...)` returned a `Result` that was ignored, so a failed load would have produced a half-configured VM and confusing downstream failures.
- **Fixed.** Panics with context. **Commit.** `0071369`. **Test.** `cargo test`, exit `0`, 0 warnings.

---

## 4. IMPLEMENTED BUT NOT EXECUTED

| ID | Item | Why not executed |
|---|---|---|
| **N-1** | The `validator` CI job (13 steps): starts `solana-test-validator`, asserts the programs are executable, **byte-compares the deployed program against the built artifact**, archives versions/hashes/logs | Requires authorized push. Never run. |
| **N-2** | All CI wiring: 8-binary guard (≥61), `test:auth` (≥29), `test:role` (≥13), `test:http` (≥23), authz (≥14), role SQL (≥8), 0004–0006 apply + idempotency, pinned cargo-deny, crypto guard | Requires authorized push. |
| **N-3** | `0002`, `0004`, `0005`, `0006` | Not applied to Supabase; awaiting explicit approval. |

**Correction to the earlier validator job:** it downloaded SPL Token and the
Associated Token Account program but loaded only mpl-core, Token-2022 and
`phew_lock` via `--bpf-program`. On a real validator SPL Token and ATA are
**built-in**, so they do not need loading — but the downloads were then
pointless except as hash evidence. This is recorded rather than silently
changed, because whether to keep them as provenance artifacts or drop them is
a judgement call, and the RPC harness that would need them does not exist yet.

---

## 5. OPEN

| ID | Sev | Finding | Root cause | Remaining limitation |
|---|---|---|---|---|
| **O-1** | **HIGH** | **No upgrade-authority policy.** Nothing in the repo documents or constrains who holds the BPF loader upgrade authority, and there is no `security_txt`. A compromised upgrade authority can replace the program and drain every vault — it defeats every control in this document. | Never addressed | **The largest residual risk in the system.** Needs a multisig or a `--final` decision, documented, before any deployment. |
| **O-2** | **HIGH** | **No reconciliation implementation.** `reconciliation_runs` exists as a table; no code compares on-chain par against the indexed value, so a wrong indexer projection would go undetected. | Not built | The on-chain state is authoritative, but nothing detects divergence. |
| **O-3** | **HIGH** | The deployed service must authenticate as `phew_api_login`, with migrations run from a separate owner credential the service never holds. 0006 creates the roles; nothing enforces which one the runtime uses. | Deployment-time fact | Unenforceable by migration. Must be verified in the deployment pipeline. |
| **O-4** | **HIGH** | Nothing has executed in CI or on Linux. | No push authorization | Every number here is from one Windows host. |
| **O-5** | **HIGH** | `solana-test-validator` has never run: no loader deployment, no real compute metering, no real scheduler, no RPC scenario harness. | `OS error 1314` locally; CI job unrun | See `validator-results.md`. |
| **O-6** | **HIGH** | `create_token_lock` compute cost unmeasured (Core CPI + 2 token CPIs). | Needs O-5 | Could exceed the CU budget on a real cluster. |
| **O-7** | **MEDIUM** | `chain_events` pre-creates only 4 monthly partitions; nothing schedules more. | No scheduler | Writes fail ~4 months out. |
| **O-8** | **MEDIUM** | Approach-A vs B fee policy. | Policy decision | Excludes all fee-bearing tokens. Code for B is written. |
| **O-9** | **MEDIUM** | `mint_authority` unconstrained, so supply can be inflated after a lock. | Accepted | Dilutes value; cannot touch the vault balance or recorded par. "Redeemable" is a token-count guarantee, not a value guarantee. |
| **O-10** | **MEDIUM** | No rate limiting beyond the in-process limiter; no distributed limit; `gc_nonces()`/`gc_sessions()` unscheduled. | Not built | Nonce issuance is an unauthenticated write. |
| **O-11** | **MEDIUM** | No audit-log writes in the auth path. | Not built | Sign-ins, failures and revocations are not recorded. |
| **O-12** | MEDIUM | One Supabase project serves dev and production; no branch or staging. | Not provisioned | |
| **O-13** | MEDIUM | Secret-exposure safety still rests on no frontend existing; no bundle check in CI. | No frontend build | |
| **O-14** | LOW | Account-level Token-2022 extensions never inspected; group/member and `ConfidentialMintBurn` untested individually. | `validate_mint` reads mint extensions only | |
| **O-15** | LOW | LP products, rarity/VRF and `finalize_nft` have no lifecycle or tests. | Not built | |

---

## 6. BLOCKED

| ID | Item | Exact blocker |
|---|---|---|
| **B-1** | Full Token Lock lifecycle, redemption, transfer, replay, adversarial and Token-2022 cases **on a real validator** | No RPC client harness. The LiteSVM suites target LiteSVM directly and cannot be pointed at an RPC endpoint. |
| **B-2** | Real compute-unit measurement | Needs B-1. |
| **B-3** | Validator execution on this host | `solana-test-validator` panics `OS error 1314` at `solana-test-validator.rs:119` — the ledger symlink needs a privilege this account lacks. Fix: Windows Developer Mode, an elevated shell, or Linux CI. |
| **B-4** | Testing the latest commits in CI | No push authorization. |
| **B-5** | `ConfidentialTransferMint` *acceptance* path | Rejection is proven; constructing a working confidential mint needs ElGamal/auditor setup not built. |
| **B-6** | Post-lock acquisition of a `NEVER_ALLOWED` extension | Not reachable through the standard Token-2022 instruction set — extensions cannot be added to an initialized mint. |

---

## 7. ACCEPTED V1 LIMITATIONS

| ID | Limitation | Rationale |
|---|---|---|
| **A-1** | No mint with a live `freeze_authority` is accepted | No safe alternative exists; the authority can freeze at any time. |
| **A-2** | No fee-bearing mint is accepted | Fail-safe until the Approach-B decision. |
| **A-3** | 83 duplicate crates from `mpl-core`'s `anchor` feature | Dead-stripped (`kaigan` contributes 0 symbols). Removing it changes the artifact hash. |
| **A-4** | 4 moderate npm advisories (esbuild dev server → drizzle-kit, devDeps only) | Below the `high` gate, not suppressed, visible on every run. |
| **A-5** | bincode 1.3.3 unmaintained **and present in the artifact** (2 symbols) | A maintenance notice, not a defect. Monitored via `unmaintained = "all"`. |
| **A-6** | base58 implemented in-repo | Property-tested round-trip over every length 0–64 plus leading-zero vectors. Two attempts to add crates this phase broke dependency resolution. |
| **A-7** | CSRF tokens not implemented | Bearer tokens in `Authorization`, not cookies, so there is no ambient credential to ride on. Strict `Origin` validation instead. **If cookies are ever introduced this must change.** |
| **A-8** | The intermittent full-suite failure is diagnosed, not fixed | Environmental, not a code defect — see §8. No retry was added. |

---

## 8. The flake: diagnosed, not retried

**Signature.** `error: test failed, to rerun pass --test concurrent`, with **no
failing test named, no panic, and the run stopping partway** — cargo aborts
when a binary fails to *launch*. An assertion failure always names the test.

**Evidence.**

| Observation | Implication |
|---|---|
| Not reproducible at `--test-threads=16/32/64`, 9 runs | not concurrency or resource pressure |
| 12 consecutive runs with no rebuild all passed | not a latent data race |
| Failures cluster in the first runs after a **rebuild** | the freshly-written `.exe` is the variable |
| Precedent in this project: `rustc.exe … (never executed) Caused by: Access is denied. (os error 5)` | the host does lock newly-written executables |

**Conclusion.** A Windows-host artifact — almost certainly antivirus scanning
freshly-built test binaries — not a defect in this code. Expected not to occur
on the Linux CI runner.

**Action taken.** No retry. Program binaries are now cached once per process
(300 fewer file opens per run), which is faster and is explicitly documented as
**not** the fix. That cleanup did surface a real defect (F-9).

---

## 9. Priority 7 review — areas audited this round

| Area | Finding |
|---|---|
| PDA derivation and account ownership | `["position", asset]` binding verified at runtime; a forged asset derives an uninitialised PDA (`3012`) |
| Account substitution | 3 address constraints (`config.treasury`, `mpl_core::ID`, `position.token_mint`); wrong position/vault/mint/program all rejected (`2006`/`2015`/`2012`/`2023`) |
| Signer and authority validation | `6000` for non-owners; 4 admin instructions behind `has_one = authority`; timelocked authority transfer |
| Token custody | Vault authority is the position PDA in both `create` and `redeem` |
| Token-2022 behaviour | 13 + 7 + 5 tests; full policy in `token-2022-validation.md` §3 |
| Redemption accounting | Par is what arrived; transfer-fee mints now rejected so promised == delivered |
| Duplicate claims and replay | `6005`; 8 competition shapes |
| Concurrent execution | 8 tests; dedup vs program guard separated explicitly |
| CPI error handling / atomicity | Failed create leaves no debit, no position, no NFT; two redeems in one tx roll back entirely |
| **Admin authority and upgrade controls** | **O-1 — no upgrade-authority policy exists. Largest residual risk.** |
| Database privilege boundaries | 0006 + 13 escape tests from the restricted connection |
| RLS policies | 0 tables without RLS; 0 unconditional public SELECT policies |
| Session security | hashed tokens, immutable wallet, one-way revocation, expiry, revoke-all |
| **Indexer trust boundaries** | `phew_api` has SELECT only on `positions` — writes require a separate, highly privileged credential. Separation is correct; that credential is unmanaged (O-3) |
| **Reconciliation correctness** | **O-2 — not implemented** |
| Integer overflow / precision | `overflow-checks = true` in the release profile; 4 `checked_*` call sites; no raw arithmetic on amounts |
| DoS / resource exhaustion | `max_positions`, `max_lock_seconds`, immutable fee ceiling all enforced; partition horizon is O-7 |
| **On-chain vs backend assumptions** | `LockPosition::is_unlocked` and TS `positionState` agree, including the **inclusive** `now >= unlock_ts` boundary, which `a10_a11` confirms at runtime |

---

## 10. Recommended order

1. **Authorize a push.** O-4, O-5, B-4 and all of §4 depend on it, and CI is the only available route to validator evidence.
2. **Settle the upgrade authority (O-1).** It is the one risk that defeats everything else in this document, and it is currently undocumented.
3. **Confirm the deployment credential (O-3).** One deployment fact the whole authorization model rests on.
4. **Decide the Approach-A/B fee policy (O-8).** Code is written.
5. **Approve 0002/0004/0005/0006**, or state that the deployed project stays without database-layer enforcement.
6. Build the RPC scenario harness (B-1, B-2) and implement reconciliation (O-2).
7. Commission the independent audit.

## 11. Reproducing

```bash
cd backend && npm run guard && npm run typecheck && npm test   # 111

export DATABASE_URL=postgres://user@host:port/db
npx drizzle-kit migrate
for f in 0002_hardening 0003_rls_denyall 0004_api_role_authz \
         0005_auth_sessions 0006_runtime_role_isolation; do
  psql -v ON_ERROR_STOP=1 -d "$DATABASE_URL" -f "drizzle/$f.sql"
done
npm run test:db    # 18        npm run test:auth  # 29
npm run test:role  # 13        npm run test:http  # 23
psql -v ON_ERROR_STOP=1 -d "$DATABASE_URL" -f drizzle/tests/0004_authz_test.sql       # 14 PASS
psql -v ON_ERROR_STOP=1 -d "$DATABASE_URL" -f drizzle/tests/0006_runtime_role_test.sql #  8 PASS

cargo build-sbf
for p in CoREENxT6tW1HoK8ypY1SxRMZTcVPm7R94rH4PZNhX7d:mpl_core \
         TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA:spl_token \
         TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb:spl_token_2022 \
         ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL:spl_ata; do
  solana program dump -u m "${p%%:*}" ".tmp/${p##*:}.so"
done
cd tests/integration && cargo test   # 61 across 8 binaries

cargo deny check advisories bans
bash scripts/check-crypto-backend.sh
bash scripts/check-sbf.sh
bash scripts/check-artifact.sh       # must match ad9ffb02982d07d5…
```
