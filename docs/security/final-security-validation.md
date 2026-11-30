# Phew Run 2.0 — final security validation

Date: 2026-11-30 · Host: Windows 11, Node 24.12.0, rustc 1.100.1,
platform-tools v1.52, litesvm 0.18.2, cargo-deny 0.22.2
Artifact: `74cc7c6552511f49ef27bd3503feea2aa4fb2665cb1defc5d5276fdf4b76e104`

**Phew Run is NOT declared secure and NOT mainnet-ready.** Independent
external audit and remediation remain mandatory. Nothing has been pushed,
deployed, or applied to production.

## 1. Did R-02 and R-06 get resolved?

### R-06 — Token-2022 transfer-fee integrity: **VERIFIED** for the implemented policy

It was filed as High. It is **Critical**, and both defects were *executed*
against the pre-fix program:

| Defect | Promised | Delivered | Attacker needed? |
|---|---|---|---|
| Outbound-fee shortfall, honest static 5% mint | 95,000 | **90,250** | **no** |
| Total confiscation, mutable fee authority | 99,000 | **0** | yes, the fee authority |

In the second case redemption **succeeded** — the NFT was consumed and the
principal was gone, with no error for the user to retry.

Fixed by `validate_transfer_fee()`, called from both `validate_mint` and
`validate_redeemable`, not gated on the admin override. A `TransferFeeConfig`
mint is accepted only when the authority is `None` (so `SetTransferFee` fails
`NoAuthorityExists` forever) **and** both fee entries are 0 bps.

**Evidence:** `transferfee.rs`, 7 tests, exit 0. `f6` — promised 100,000,
**delivered 100,000, shortfall 0**. `f7` — `SetTransferFee` after lock returns
`Custom(29)`, and full par is still delivered three epochs later.

**Open:** the Approach-A-versus-B economic policy. A excludes the entire
fee-on-transfer market; B admits it safely by recording par net of the fee.
Exact code for B is in `token-2022-validation.md` §1.3. **Your decision, not
mine to take silently.**

### R-02 — wallet authentication: **MITIGATED**, not VERIFIED

Real Ed25519 verification via `node:crypto` (OpenSSL), a canonical message
bound to six fields, an atomic single-use nonce, hashed bearer sessions, and a
write-once database identity.

**Evidence:** 17 unit + **29 end-to-end** + 14 SQL assertions, exit 0, on
PostgreSQL 17.6 (three runs) and 16.10. The end-to-end suite drives the same
functions a handler would call, with genuine keypairs — not SQL-only.

The sharpest result: **8 concurrent replays of one valid nonce → exactly 1
succeeds**, 7 rejected `nonce_invalid`, `used_at` set exactly once.

**Why not VERIFIED:**

1. **No HTTP layer.** `fastify` is still imported nowhere. CORS, CSRF, cookies,
   TLS and header parsing are **NOT TESTED**.
2. **0004 and 0005 are unapplied** to Supabase.
3. **The production connection must log in as a role that cannot escape.**
   Tests connect as owner and `SET LOCAL ROLE phew_api`; a compromised handler
   could `RESET ROLE` and regain owner rights. Production needs a dedicated
   `LOGIN` role whose only membership is `phew_api`. **Nothing enforces this
   yet — it is the weakest link in the chain today.**
4. Nothing has run on Linux or in CI.

**The most serious hole fixed this phase was in my own code.**
`withAuthenticatedTx` originally set `app.wallet` with `set_config`; a
compromised handler in the same transaction could call `set_config` again and
promote itself to any wallet. Now `app.wallet` is write-once via
`begin_session` (SECURITY DEFINER, raises if already set) **and** `set_config`
is revoked from `phew_api`. Proven by the e2e test *"a handler CANNOT change
the established identity"*.

## 2. Test accounting — unique vs executions

| Suite | Unique | Executions (final sweep) |
|---|---|---|
| backend unit (incl. 17 auth primitives) | **111** | 111 |
| database invariants | **18** | 36 (PG 17.6 + 16.10) |
| auth end-to-end | **29** | 58 (both versions) |
| authorization model (SQL) | **14** | 28 (both versions) |
| integration, LiteSVM, 7 binaries | **56** | 56 |
| **Total** | **228 unique** | **289 executions** |

**0 failures. 0 compiler warnings.**

Integration breakdown, all required by the CI guard:

| Binary | Tests |
|---|---|
| `adversarial.rs` | 13 |
| `token2022.rs` | 13 |
| `protocol.rs` | 9 |
| `concurrent.rs` | 8 |
| `transferfee.rs` | 7 |
| `lifecycle.rs` | 5 |
| `smoke.rs` | 1 |

Gates: SBF stack gate exit 0 · `cargo deny check advisories bans` exit 0 ·
crypto backend guard exit 0 · `npm audit --audit-level=high` exit 0 ·
`check-artifact.sh` exit 0 (matches the approved baseline).

## 3. Evidence levels

| Level | What reached it |
|---|---|
| **IMPLEMENTED** | `validate_transfer_fee`, auth service, 0004/0005, validator CI job, suite guard |
| **COMPILED** | `cargo build-sbf` exit 0 (1293 symbols); `tsc --noEmit` exit 0; 7 test binaries, 0 warnings |
| **LOCALLY EXECUTED** | all 289 executions above, on Windows |
| **EXECUTED ON LINUX** | **nothing** |
| **EXECUTED AGAINST THE FULL VALIDATOR** | **nothing** |
| **INDEPENDENTLY AUDITED** | **nothing** |

## 4. Risk register

Format: severity · root cause · exploit scenario · mitigation · proving test ·
remaining limitation · status.

### Critical

**C-1 — service-role backend would bypass RLS entirely**
*Root cause:* `service_role` has `BYPASSRLS`; the plan of record had the
backend connect with it. *Exploit:* one missing `WHERE wallet = $1` is a
cross-user breach, not a bug. *Mitigation:* `phew_api` role with
`NOBYPASSRLS`; RLS policies mirroring the on-chain owner rule; no grant at all
on `fee_ledger`/`auth_nonces`/`auth_sessions`. *Proving test:* authz T1–T12 +
e2e *"cross-user access is denied through the real handler path"*, *"the api
role still cannot reach financial records"*. *Limitation:* **0004/0005
unapplied; production must connect as a non-escapable LOGIN role (unenforced).**
**Status: MITIGATED.**

**C-2 — wallet ownership was never verified**
*Root cause:* `app.wallet` had no trustworthy source. *Exploit:* any caller
could assert any identity. *Mitigation:* Ed25519 verification over a
server-reconstructed message bound to wallet/domain/action/nonce/issued-at/
expiry; identity taken from server state only. *Proving test:* 29 e2e tests,
notably *"rejects a forged wallet claim"*, *"rejects a signature made by the
WRONG wallet"*, *"rejects a signature over a MODIFIED message"*.
*Limitation:* no HTTP layer; L-3 role escape. **Status: MITIGATED.**

### High

| ID | Risk | Status | Proving test / blocker |
|---|---|---|---|
| **H-1** | **Nothing has executed in CI.** 12+ workflow corrections are unverified, including the new validator job | **OPEN** | needs push authorization |
| **H-2** | `solana-test-validator` has never run: no loader deployment, no real CU metering, no real scheduler | **OPEN / BLOCKED** | OS error 1314 locally; CI job written but unrun |
| **H-3** | No HTTP layer, so the auth flow is unproven over the wire | **OPEN** | `fastify` imported nowhere |
| **H-4** | Production DB connection could `RESET ROLE` back to owner | **OPEN** | deployment requirement, unenforced |
| **H-5** | 0002/0004/0005 unapplied to Supabase — no database-layer D2/D4, append-only, partitioning, RLS policies or sessions in the deployed project | **OPEN** | awaiting approval |
| **H-6** | `chain_events` pre-creates only 4 monthly partitions | **OPEN** | needs a scheduler before production ingest |
| **H-7** | No independent security audit | **OPEN** | mandatory before mainnet |
| **H-8** | `create_token_lock` compute cost unmeasured (Core CPI + 2 token CPIs) | **OPEN / BLOCKED** | needs H-2 |
| **H-9** | Concurrency proven only under LiteSVM's sequential executor | **MITIGATED** | 8 competition shapes pass; real scheduler needs H-2 |
| **H-10** | No rate limiting; nonce issuance is an unauthenticated write | **OPEN** | needs an edge limit + per-wallet cap |

### Medium

| ID | Risk | Status |
|---|---|---|
| M-1 | `DefaultAccountState` admissible by override; its authority can later set Frozen, and `validate_redeemable` does not check it (**T-1**) | **OPEN** |
| M-2 | Approach-A policy excludes all fee-on-transfer tokens | **OPEN** (product decision) |
| M-3 | One Supabase project serves dev and production; no branch | **OPEN** |
| M-4 | Secret-exposure safety is a consequence of no frontend existing | **OPEN** |
| M-5 | Account-level Token-2022 extensions never validated | **OPEN** |
| M-6 | `withdraw_withheld_authority` unvalidated | **OPEN** |
| M-7 | No audit-log writes in the auth path | **OPEN** |
| M-8 | `gc_nonces()` / `gc_sessions()` unscheduled | **OPEN** |
| M-9 | Observed one-off flake in the `concurrent` binary under full-suite parallelism; not diagnosed | **OPEN** |
| M-10 | 83 duplicate crates from `mpl-core`'s `anchor` feature | **MITIGATED** (dead-stripped) |
| M-11 | 4 moderate npm advisories (esbuild dev server → drizzle-kit, devDeps) | **MITIGATED** (not suppressed) |
| M-12 | bincode 1.3.3 unmaintained and present in the artifact | **MITIGATED** (no defect; monitored) |
| M-13 | LP products, rarity/VRF, `finalize_nft` have no lifecycle or tests | **OPEN** |
| M-14 | base58 implemented in-repo, not an audited library | **MITIGATED** (property-tested) |
| M-15 | Session TTL fixed, no sliding renewal, no re-auth for privileged actions | **OPEN** |

## 5. Defects found in my own work this phase

Recorded because they are the argument for executing rather than inspecting:

1. **`withAuthenticatedTx` allowed mid-transaction identity promotion** — the
   most serious, and mine.
2. **`sha2 0.11.2` was yanked upstream** — caught only because `yanked = "deny"`
   is stricter than the default. Bumped to 0.11.3; predicted no artifact change
   (SBF uses 0.10.9) and the hash confirmed it.
3. **Over-allocated Token-2022 mints** failed all ten tests at once.
4. **`TransferHook` TLV sized 65 instead of 64.**
5. **`TokenMetadata` discriminator wrong** — `initialize_account`, not
   `initialize_account_data`.
6. **`gen_random_bytes` is pgcrypto**, so 0004 failed on vanilla PG 17.
7. **0005 could not apply** — `CREATE OR REPLACE` cannot change a return type.
8. **0004 became non-idempotent after 0005** — found by re-applying every
   migration in sequence rather than in isolation.
9. **Blockhash differentiation does not work in LiteSVM** — six concurrency
   tests died `BlockhashNotFound`.
10. **Non-re-runnable fixtures**, three times.
11. **An earlier validator CI job ended in `exit 1`**, which would have made CI
    permanently red.

## 6. Restrictions observed

| Restriction | Observed |
|---|---|
| New Phew Run 2.0 only | yes |
| No legacy-project work | yes — one read-only cross-project dependency check (none found); zero writes, zero migrations |
| No UI/UX or artwork | yes |
| No mainnet deployment | yes |
| No production DB migrations without approval | yes — 0002, 0004, 0005 all unapplied |
| No push without authorization | yes — 5 commits local |
| No weakening checks to make CI green | yes — `yanked = "deny"` kept and it caught a real issue; the validator job reports its gap rather than faking coverage |
| No hiding advisories or unsupported Token-2022 behaviour | yes — 3 advisories dispositioned by ID, every untested extension listed |
| No claim of full security | yes |

## 7. Recommended order

1. **Authorize a push.** 12+ workflow corrections and the validator job are
   unverified, and CI is the only available route to validator evidence
   (H-1, H-2).
2. **Decide the Approach-A/B fee policy** (M-2). Exact code is written.
3. **Settle the production connection role** (H-4). It is a one-line
   deployment fact that the whole authorization model rests on.
4. **Approve 0002, 0004, 0005** for Supabase, or state explicitly that the
   deployed project stays without database-layer enforcement.
5. Build the HTTP layer against `phew_api` only (H-3), with rate limiting
   (H-10) and audit-log writes (M-7).
6. Write the RPC scenario harness so the validator job covers lifecycle and
   adversarial cases (H-2, H-8).
7. Commission the independent audit (H-7).

## 8. Reproducing

```bash
# backend (111 unit, no DB)
cd backend && npm run guard && npm run typecheck && npm test

# database + auth (needs PostgreSQL; CI provides postgres:16)
export DATABASE_URL=postgres://user@host:port/db
npx drizzle-kit migrate
for f in 0002_hardening 0003_rls_denyall 0004_api_role_authz 0005_auth_sessions; do
  psql -v ON_ERROR_STOP=1 -d "$DATABASE_URL" -f "drizzle/$f.sql"
done
npm run test:db                                      # 18/18
npm run test:auth                                    # 29/29
psql -v ON_ERROR_STOP=1 -d "$DATABASE_URL" -f drizzle/tests/0004_authz_test.sql  # 14 PASS

# protocol runtime (56 across 7 binaries)
cargo build-sbf
for p in CoREENxT6tW1HoK8ypY1SxRMZTcVPm7R94rH4PZNhX7d:mpl_core \
         TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA:spl_token \
         TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb:spl_token_2022 \
         ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL:spl_ata; do
  solana program dump -u m "${p%%:*}" ".tmp/${p##*:}.so"
done
cd tests/integration && cargo test

# gates
cargo deny check advisories bans
bash scripts/check-crypto-backend.sh
bash scripts/check-sbf.sh
bash scripts/check-artifact.sh      # must match 74cc7c6552511f49…
```
