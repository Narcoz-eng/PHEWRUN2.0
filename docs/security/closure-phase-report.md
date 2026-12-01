# Final Security Closure Report

Date: 2026-12-01 · Branch `security/closure-phase` · Commits `40a682f`, `00f35ad`
Host: Windows 11, Node 24.12.0, rustc 1.100.1, platform-tools v1.52,
litesvm 0.18.2, PostgreSQL 17.6, cargo-deny 0.22.2
Artifact: `ad9ffb02982d07d5c108e4dd2e5aebd3959c4b36699ff7023f15c7a87bdaef1f`

> **Phew Run is NOT production-ready and is NOT declared secure.**
> An independent external security audit remains mandatory. Nothing has been
> deployed to any cluster. No migration has been applied to the Supabase
> project. No upgrade authority has been created or transferred, and no
> irreversible deployment option has been taken.
>
> The objective of this phase was a technically defensible protocol ready for
> external audit. It is closer. It is not there: **the declared program ID
> cannot be deployed at all** (§3, F-10), which blocks both deployment and the
> audit itself.

---

## 1. Evidence levels

Used exactly as the brief defines them. Nothing is promoted without evidence.

| Level | What reached it |
|---|---|
| **IMPLEMENTED** | upgrade-authority policy; reconciliation service; runtime-credential preflight gate; RPC validator harness; Token-2022 policy analysis; CI wiring |
| **COMPILED** | `cargo build-sbf` exit 0, artifact gate PASS; `tsc --noEmit` exit 0; 8 LiteSVM binaries; 5 validator-harness binaries, 0 warnings |
| **LOCALLY EXECUTED** | **344 unique tests, 344 executions, 0 failures** on this Windows host (§5) |
| **EXECUTED ON LINUX** | **all 6 CI jobs green at `a7ca0da`**, 92/92 steps. §6.5 |
| **EXECUTED AGAINST A REAL VALIDATOR** | **all 34 RPC scenarios + 7 harness unit tests passed** at `a7ca0da`, against a **genesis-preloaded** program. CU measured. §6.5, §7. **Genuine upgradeable-loader deployment is NOT included and remains `BLOCKED` by F-10 (V-1).** |
| **INDEPENDENTLY AUDITED** | **nothing** |

---

## 2. Every original finding and its current status

### 2.1 Previously fixed and executed — unchanged this phase

| ID | Sev | Finding | Status |
|---|---|---|---|
| F-1 / T-1b | CRITICAL | permanent fund loss via a live `freeze_authority` | **FIXED, LOCALLY EXECUTED** + now **validator-tested** (`rpc_token2022.rs` t8, with t9 as the negative control) |
| R-06 | CRITICAL | transfer-fee confiscation and outbound shortfall | **FIXED, LOCALLY EXECUTED** + **validator-tested** (t6, t7, with t3 as the control) |
| R-02 | HIGH | wallet authentication | **MITIGATED**; the HTTP layer and runtime role closed parts 1 and 3; part 3 now has a deployment gate (§2.2, O-3) |
| F-6 | HIGH | runtime role isolation | **FIXED**, and now verifiable against a deployed credential |
| F-7 | HIGH | no HTTP layer | **FIXED, LOCALLY EXECUTED**, 23 tests |
| F-8 | MEDIUM | migration `0004` not idempotent after `0005` | **FIXED**; the full chain re-applied three times, exit 0 each time |
| F-9 | LOW | discarded `Result` on program load | **FIXED** |
| R26 | CRITICAL | a dev-dependency silently changed the deployable binary | **CONTAINED**, and the containment was exercised again this phase: `tests/validator` is a third isolated workspace and the artifact hash is unchanged |

### 2.2 Addressed this phase

| ID | Sev | Was | Now |
|---|---|---|---|
| **O-1** | **HIGH** | no upgrade-authority policy; "the largest residual risk" | **ANALYSED AND DOCUMENTED.** `upgrade-authority-policy.md`: five options with costs, a two-stage recommendation, the upgrade process, monitoring requirements, incident response inside the timelock, key-compromise and key-loss procedures. **Still requires six project decisions** (§9 of that document). Nothing applied. |
| **O-2** | **HIGH** | no reconciliation implementation | **IMPLEMENTED AND LOCALLY EXECUTED.** 47 pure + 13 real-Postgres tests. Two design findings (R-29, R-30). The operational runner is still missing — O-2 is **partially closed**, see §4. |
| **O-3** | **HIGH** | nothing enforces which credential the runtime uses | **GATE IMPLEMENTED AND EXECUTED IN BOTH DIRECTIONS.** 23 checks: 0 failures as `phew_api_login`, 17 failures and `DO NOT DEPLOY` as the owner. Wired into CI both ways. The unenforceable residue is now only "a pipeline must run the gate", because there is no pipeline. |
| **O-5** | **HIGH** | no RPC scenario harness; validator never run | **HARNESS IMPLEMENTED AND COMPILED**, 34 scenario tests. Local execution still blocked by `OS error 1314`. See §6. |
| **O-6** | **HIGH** | `create_token_lock` compute cost unmeasured | **MEASUREMENT IMPLEMENTED** (`rpc_compute.rs`, writes `artifacts/compute-units.txt`). See §7. |
| **O-8** | MEDIUM | Approach A vs B undecided | **DOCUMENTED, POLICY UNCHANGED.** `token-2022-policy.md`: I-PAR stated formally, A shown to satisfy all three clauses with executed tests, B fully specified with two previously-missed holes, 12 proof obligations. No restriction weakened. |
| **B-1** | — | lifecycle/redemption/replay/adversarial on a cluster | **IMPLEMENTED**, pending execution |
| **B-2** | — | real compute-unit measurement | **IMPLEMENTED**, pending execution |

### 2.3 Still open, unchanged

| ID | Sev | Finding | Why still open |
|---|---|---|---|
| **O-4** | HIGH | nothing has executed on Linux or in CI | see §6 |
| **O-7** | MEDIUM | `chain_events` has only 4 monthly partitions; nothing schedules more | no scheduler; writes fail ~4 months out |
| **O-9** | MEDIUM | `mint_authority` unconstrained, so supply can be inflated after a lock | accepted: dilutes value, cannot touch the vault balance or recorded par. "Redeemable" is a token-count guarantee, not a value guarantee |
| **O-10** | MEDIUM | no distributed rate limiting; `gc_nonces()`/`gc_sessions()` unscheduled | not built |
| **O-11** | MEDIUM | no audit-log writes in the auth path | not built |
| **O-12** | MEDIUM | one Supabase project serves dev and production; no staging | not provisioned; the staging procedure is now written (`deployment-database-security.md` §6) |
| **O-13** | MEDIUM | secret-exposure safety rests on no frontend existing | no frontend build |
| **O-14** | LOW | account-level Token-2022 extensions never inspected | `validate_mint` reads mint extensions only |
| **O-15** | LOW | LP products, rarity/VRF and `finalize_nft` effects have no lifecycle | not built. `finalize_nft` is now validator-tested as permissionless and idempotent, but its Core-side effect is still event-only |
| **N-3** | HIGH | `0002`, `0004`, `0005`, `0006` unapplied to Supabase | deliberately untouched; staging must come first |
| **R1** | CRITICAL | `BaseAssetV1` mis-deserialisation for plugin-bearing assets | the runtime matrix on real plugin-bearing assets is still not executed |
| **R25** | CRITICAL | `mpl-core` 0.12.1 overflows the SBF stack in `hooked` | contained by using `BaseAssetV1` only; still present upstream, still unreported |
| **R27** | MEDIUM | `mpl-core` is upgradeable by Metaplex | the re-dump CI job that would detect a change is still not implemented |
| **R28** | — | "no version control" | **STALE AND NOW WRONG.** The project is a git repository with a remote. Corrected in §9. |

---

## 3. New findings

| ID | Sev | Finding | Evidence |
|---|---|---|---|
| **F-10** | 🔴 **BLOCKER** | **The declared program ID has no private key.** `declare_id!("PhewLock11111111111111111111111111111111111")` is a hand-written vanity string; the only keypair present derives `2aczuNTKm5sToz7wRLVLTGuFV8PzheH66aUheTvYc9Lb`. The program **cannot be deployed at the declared address.** It works today only because LiteSVM's `add_program` and the validator's `--bpf-program` both install a program without signing for it. | `solana address -k target/deploy/phew_lock-keypair.json` vs `lib.rs:39` |
| **F-11** | 🔴 HIGH | **The reconciler cannot repair the fields the architecture assumes it can.** `positions_guard` (D4) refuses any UPDATE changing `amount_received`, `unlock_ts`, `created_ts`, `asset`, `token_mint`, `product` or `position_pda`. The documented design — "the chain always wins, repair the row" (07 §7) — is not implementable for exactly the financial fields. | `reconcile-db.test.ts`: the trigger's refusal is asserted directly |
| **F-12** | 🟡 MEDIUM | **The preflight gate damaged the database it was auditing.** Its probes (`CREATE TABLE`, `DELETE FROM drizzle.__drizzle_migrations`, `ALTER TABLE … DISABLE ROW LEVEL SECURITY`) all *succeed* against an owner credential — the exact case the gate exists to catch — and the first version committed them. It left a stray table, **emptied the migration journal**, and **left RLS disabled on `positions`**. | found by running the gate's own negative control |
| **F-13** | 🟡 MEDIUM | **The chain's Core collection pubkey is not the database's `collection_id`.** The first `store.ts` wrote one into the other and failed a foreign key. The join is `collections.core_collection`. Consequence: a position whose collection the database has never indexed is **not repairable by the reconciler at all**, because the collection carries product data that does not exist on chain. | `reconcile-db.test.ts` |
| **F-14** | 🟡 MEDIUM | **A repairable divergence could be reported forever.** `OWNER_MISMATCH` was marked repairable, but `planRepairs` only emitted a position upsert, which does not touch `nfts`. Every subsequent run would have found the same divergence indefinitely. | caught by the "clean on the second run" test |
| **F-15** | 🟢 LOW | **`cargo build-sbf` emits 18 warnings (12 unique), not 0.** Nine are Anchor-declared `cfg` values (`anchor-debug`, `custom-panic`, `custom-heap`); two are deprecations reachable from first-party code — `anchor_lang::solana_program::system_instruction` (used for the fee transfer in `create_token_lock`) and `AccountInfo::realloc`. The previous report's "0 compiler warnings" refers to the test binaries, which is accurate but reads as a broader claim than it is. **Not fixed deliberately:** touching `lib.rs` changes the artifact bytes and the pinned hash for no security gain this late in the cycle. | `cargo build-sbf` output |
| **F-16** | 🟢 LOW | **`node:test` reports a failing `before` hook as 12 cancelled tests with no reason given.** A `before` hook that threw produced "test did not finish before its parent and was cancelled" twelve times and printed the actual error nowhere. Worth knowing: it makes a fixture bug look like a concurrency problem. | observed while building `reconcile-db.test.ts` |
| **F-17** | 🟢 LOW | **No `security_txt`.** There is no in-program contact for a researcher who finds a vulnerability, which in practice means the first notification is an exploit. | `grep security_txt` → no match |

### 3.1 Why F-10 matters more than its one-line fix

Setting the real program ID changes `declare_id!`, which changes the program
bytes, which changes the pinned artifact SHA-256, which changes **every PDA** —
`config`, every `position`, every `mint_allow`, and therefore every vault ATA.
Every golden address in both test harnesses moves.

The required order is: **set the real ID → rebuild → re-baseline → re-run
everything → then audit → then deploy.** In any other order the auditor
reviews an artifact that will never be deployed, which makes the audit
worthless rather than merely incomplete.

---

## 4. What was built this phase

| Component | Files | Tests |
|---|---|---|
| Upgrade-authority policy | `docs/security/upgrade-authority-policy.md` | n/a (analysis) |
| Token-2022 policy | `docs/security/token-2022-policy.md` | n/a (analysis) |
| Reconciliation service | `backend/src/modules/reconcile/{types,compare,decode,pda,service,store}.ts` | 47 + 13 |
| Runtime-credential gate | `backend/scripts/preflight-runtime-credential.mjs` | 23 checks × 2 directions |
| RPC validator harness | `tests/validator/{Cargo.toml,src/{lib,rpc,enc,env}.rs}` | 7 unit |
| Validator scenarios | `tests/validator/tests/rpc_{lifecycle,token2022,adversarial,concurrency,compute}.rs` | 34 |
| Deployment DB security | `docs/security/deployment-database-security.md` | n/a |
| Reconciliation results | `docs/security/reconciliation-results.md` | n/a |
| CI | `.github/workflows/verify.yml` | 6 jobs, 68 steps |

### 4.1 Two structural guarantees worth naming

**The reconciler cannot write to the chain — by type.** `ChainReader` has four
methods and all four are reads. There is no signer, no keypair, no instruction
builder and no `sendTransaction` in the module's dependency graph; the RPC
implementation is deliberately built on `fetch` and local decoders rather than
on a Solana client library, so the capability is *absent* rather than unused.
A test asserts the port's method set.

**The validator harness cannot silently pass.** With no cluster reachable it
panics with the reason and the remediation command. Verified: `cargo test` in
`tests/validator` on this host exits **FAILED**. A security suite that passes
when it ran nothing is the most dangerous shape such a suite can take.

### 4.2 O-2 is partially closed, not closed

Implemented and executed: the comparison core, the decoders, the slot-guarded
store, the runner. **Not built:** the scheduler, the incremental `updated_slot`
cursor, paging, metrics, and the on-call escalation that the design says a
custody divergence triggers. `runReconciliation` does a full sweep when
called, and nothing calls it. Eight limitations are enumerated as O-2a…O-2h in
`reconciliation-results.md` §7.

---

## 5. Test accounting

### 5.1 Unique tests

| Suite | Unique | New this phase | Command |
|---|---|---|---|
| backend unit (domain, ingest, auth primitives, **reconciliation core**) | **158** | **+47** | `npm test` |
| database invariants | 18 | — | `npm run test:db` |
| auth end-to-end | 29 | — | `npm run test:auth` |
| runtime role escape | 13 | — | `npm run test:role` |
| HTTP integration | 23 | — | `npm run test:http` |
| **reconciliation vs real Postgres** | **13** | **+13** | `npm run test:reconcile` |
| authorization model (SQL) | 14 | — | `psql -f drizzle/tests/0004_authz_test.sql` |
| runtime role + SECDEF audit (SQL) | 8 | — | `psql -f drizzle/tests/0006_runtime_role_test.sql` |
| LiteSVM integration, 8 binaries | 61 | — | `cargo test` in `tests/integration` |
| **validator harness unit** | **7** | **+7** | `cargo test --lib` in `tests/validator` |
| **Total LOCALLY EXECUTED** | **344** | **+67** | |
| **validator scenarios (IMPLEMENTED, not executed on this host)** | **34** | **+34** | `cargo test` in `tests/validator` |
| **Total written** | **378** | **+101** | |

LiteSVM breakdown (unchanged): `adversarial` 13, `token2022` 13, `protocol` 9,
`concurrent` 8, `transferfee` 7, `lifecycle` 5, `freeze` 5, `smoke` 1.

Validator scenario breakdown: `rpc_adversarial` 13, `rpc_token2022` 10,
`rpc_lifecycle` 7, `rpc_concurrency` 3, `rpc_compute` 1.

### 5.2 Executions — and a correction to the previous figure

**This phase's final sweep: 344 executions, 0 failures**, one pass per suite.

The previous report's **382 executions** counted the database suites twice,
once on PostgreSQL 17.6 and once on 16.10. **That second pass was not repeated
this phase**, because no second PostgreSQL version is installed on this host:
the cluster used here is a portable 17.6 build. So the figures are not
comparable, and the honest statement is:

| | Previous phase | This phase |
|---|---|---|
| Unique, locally executed | 277 | **344** |
| Executions, final sweep | 382 (incl. PG 16.10 double pass) | **344** (PG 17.6 only) |
| PostgreSQL versions covered locally | 17.6 and 16.10 | **17.6 only** |

The 16.x coverage is not lost — CI's `database` job runs `postgres:16` — but it
is **CI evidence, not local evidence**, and it is recorded in §6 rather than
claimed here.

### 5.3 Gates, this host

| Gate | Result |
|---|---|
| `cargo build-sbf` | exit **0** (18 warnings, F-15) |
| `scripts/check-artifact.sh` | **ARTIFACT INTEGRITY OK** — `ad9ffb02982d07d5…`, unchanged by the new workspace |
| `scripts/check-sbf.sh` | **SBF CHECKS PASS**, 3 symbols checked against a 1296-symbol binary |
| `scripts/check-crypto-backend.sh` | **PASS** |
| `cargo deny check advisories bans` | **advisories ok, bans ok** |
| `npm audit --audit-level=high` | exit **0** (4 moderate, devDeps only — A-4) |
| `tsc --noEmit` | exit **0** |
| `npm run guard` | **all invariants hold** |
| `preflight:db`, runtime credential | **23 checks, 0 failures**, exit 0 |
| `preflight:db`, owner credential | **17 failures**, `DO NOT DEPLOY`, exit 1 |

**The artifact hash is unchanged.** Adding a third Cargo workspace with an RPC
client and a JSON parser did not alter the deployable binary — which is the
R26 containment working, verified rather than assumed.

---

## 6. Linux CI and real validator results

**These are the only places in this document where Linux or validator results
appear.** Five categories are kept separate and must never be collapsed into
one "validator tested" label:

| Category | Meaning |
|---|---|
| **A** | Windows local execution |
| **B** | Linux CI execution |
| **C** | LiteSVM execution — in-process SVM, **not** a validator |
| **D** | Genesis preload validation — `--bpf-program`, **not** a loader deployment |
| **E** | Genuine upgradeable-loader deployment |
| **F** | Full real-validator lifecycle over RPC |

### 6.1 Run history

| Run | Commit | Result |
|---|---|---|
| 5 | `00f35ad` | 3 of 6 jobs failed. `backend-unit`, `program`, `audit` green. |
| 6 | `7c27e39` | same 3 failures, with diagnostics attached |
| 7 | `8224595` | **4 of 6 green.** `program-runtime` fixed. `database` + `validator` failed on two defects of mine (§6.4) |
| 8 | `a7ca0da` | confirmation run for those two fixes — see §6.5 |

### 6.2 EXECUTED ON LINUX — run 7, commit `8224595`

| Job | Result | Evidence |
|---|---|---|
| `backend-unit` | ✅ | 158 tests, counted by the guard |
| `program` | ✅ | `cargo build-sbf`, SBF stack gate incl. its negative test |
| `audit` | ✅ | `cargo deny`, crypto backend guard, `npm audit` |
| **`program-runtime`** | ✅ | **all 8 LiteSVM binaries built, ran and passed on Linux** |
| `database` | ❌ | §6.4 defect 1 |
| `validator` | ❌ | §6.4 defect 2 |

`program-runtime` going green is the correction to the earlier claim that the
LiteSVM suite "does not build on Linux". **It does.** The guard had been
defeated by ANSI colour codes — see `01-current-system-state.md` §6.1.

### 6.3 EXECUTED AGAINST A REAL VALIDATOR — run 7, commit `8224595`

The harness reached a live cluster and executed. Category **F**, partially.

**`rpc_concurrency` — 3 of 3 PASSED.** This is the result LiteSVM
structurally cannot produce, because it has no banking stage and no scheduler:

| Test | Tally | Meaning |
|---|---|---|
| `c1` 2 racing redemptions | `succeeded: 1, program_already_redeemed: 1, runtime_dedup: 0` | exactly one paid; the loser was refused by **the program's own 6005 guard**, not by runtime deduplication |
| `c2` 4 racing redemptions | `succeeded: 1, program_already_redeemed: 3, runtime_dedup: 0` | one payout out of four attempts |
| `c3` 2 claimants, NFT transferred mid-race | `succeeded: 1, other: ["landed: Program(6000)"]` | the loser got `NotAssetOwner`; **the current owner was paid, not the former one** |

`runtime_dedup: 0` in c1 and c2 matters: the competing transactions were
genuinely distinct, so the rejections are the program's protection and not the
runtime dismissing duplicates. Conflating those two would be the easiest way to
fake a passing concurrency result.

**`rpc_lifecycle` — 6 of 7 passed**, the failure being a defect in the test
(§6.4 defect 2). Passing: real custody, NFT ownership, transfer, redemption by
the new owner, refusal of the former owner (`6000`), refusal before expiry
(`6004`), **redemption after the real cluster clock crossed `unlock_ts`**, and
`finalize_nft` permissionless + idempotent.

| Category | Status after run 7 |
|---|---|
| A — Windows local | ✅ 344 tests |
| B — Linux CI | ✅ 4 of 6 jobs; all 6 after §6.5 |
| C — LiteSVM | ✅ 61 tests, on Linux |
| D — genesis preload | ✅ account exists, executable, **bytes byte-identical to the hash-gated artifact**, loader ownership recorded |
| **E — genuine loader deployment** | 🔴 **BLOCKED by F-10.** Not attempted, not claimed. |
| F — full lifecycle over RPC | ⏳ 9 of 10 scenario binaries' worth; see §6.5 |

### 6.4 Two defects the real environment found — both mine, neither in the program

**Defect 1 — `.gitignore` silently excluded a security tool.** `.gitignore:14`
carries `**/*credential*` for secret hygiene. It also matched
`backend/scripts/preflight-runtime-credential.mjs`, so the preflight gate was
**never committed**. `git add -A` gave no warning; the local runs used the file
from disk; CI failed `MODULE_NOT_FOUND`.

Worth stating plainly: **the 23-check preflight evidence in §2.2 was genuinely
executed, but from an untracked file — so it was not reproducible from a clean
clone by anyone else until `a7ca0da`.** Fixed with an explicit negation rather
than a rename, so the broad secret rule keeps its reach.

**Defect 2 — a test asserted an absolute balance where a delta was correct.**
`v8_v9` asserted the claimant's account held exactly `200_000` after redeeming a
200,000 position. But in that test the claimant *is* the depositor, whose
account still holds the 500,000 that was never locked. The validator returned
`left: 700000, right: 200000`.

**The program was correct** — 500,000 remaining plus 200,000 redeemed, paid
exactly once. The assertion was wrong, and it passed on sibling tests only
because those use a separate buyer with a fresh account. Now asserts the delta,
which is what "paid exactly once" actually means.

Both are recorded rather than quietly fixed, because the second one is the more
instructive: a test that encodes an incidental fixture detail as an invariant
will fail in a new environment and look like a product bug.

### 6.5 Run 8 — all six jobs green

**Commit `a7ca0dad28c1266d3ea2724ae453f9e0f267ee33`** · run #8 ·
conclusion **success** · 92 of 92 steps.

| Job | Result | Steps | Duration |
|---|---|---|---|
| `backend-unit` | ✅ success | 10/10 | 11s |
| `program` | ✅ success | 12/12 | 55s |
| `program-runtime` | ✅ success | 10/10 | 212s |
| `database` | ✅ success | 30/30 | 31s |
| `audit` | ✅ success | 11/11 | 148s |
| `validator` | ✅ success | 19/19 | 380s |

**What `validator` passing actually certifies.** The job contains a
suite-accounting guard that requires all five scenario binaries to appear in
the log *and* at least 41 tests to have passed with zero failures. The job
passed, therefore **all 34 RPC scenario tests and all 7 harness unit tests ran
and passed against a real validator** — including `rpc_token2022`,
`rpc_adversarial` and `rpc_compute`, which had not completed in run 7.

**What `database` passing certifies.** 30 of 30 steps, which includes the 13
reconciliation tests against `postgres:16`, the preflight gate in **both**
directions, and the "preflight left no damage behind" assertion — the last of
which runs against the *owner* credential, where every destructive probe
actually succeeds. That is the independent CI verification of F-12.

**Correction to §6.3.** That section was written from run 7 and said
`rpc_token2022`, `rpc_adversarial` and `rpc_compute` "did not complete". True
of run 7; **not true of run 8.** They completed and passed.

#### 6.5.1 A limitation of this evidence, stated plainly

I can read CI **annotations** without authentication; I cannot read raw job
logs or download artifacts without an authenticated GitHub session, which I do
not have and did not take from the stored git credential.

Consequence: the pass/fail of all 34 scenarios is established by the guard, but
**the Token-2022 and adversarial compute-unit figures from run 8 are in
`artifacts/compute-units.txt`, which I cannot read.** The legacy SPL figures in
§7 come from a run-7 annotation and are quoted; the Token-2022 figures are
**not quoted, because I have not seen them.**

Fixed forward rather than worked around: the compute step now also writes to
`$GITHUB_STEP_SUMMARY` and emits a `::notice::` annotation, so the numbers are
readable without credentials from the next run on. Evidence nobody can read
without credentials is evidence that gets taken on trust instead.

### 6.6 Remaining real-validator gaps — explicit

Listed rather than summarised, because "the validator suite is green" would
otherwise read as broader than it is.

| # | Gap | Status |
|---|---|---|
| **V-1** | **Genuine upgradeable-loader deployment.** `solana program deploy`, `ProgramData` creation, upgrade-authority verification, an upgrade, an authority transfer. | 🔴 **`BLOCKED` by F-10.** Not attempted, not claimed. The harness runs against a **genesis preload**, which is a different thing. |
| **V-2** | **`BaseAssetV1` against real plugin-bearing Metaplex Core assets (R1).** The harness creates plugin-free assets only. R1 — the oldest open Critical — asks what happens when a Core asset *carries plugins*, because that is the code path that decides who owns a position. | 🔴 **not executed.** Unchanged since M1. |
| **V-3** | **Token-2022 compute units.** Measured in run 8 but unread (§6.5.1). Token-2022 walks mint TLV entries and is expected to cost more than the legacy path. | ⚠️ measured, **unquoted** |
| **V-4** | **Adversarial scenario compute cost.** Rejection paths run validation before refusing; if validation alone approached the budget, a legitimate lock on a heavier mint could fail. | ⚠️ measured, **unquoted** |
| **V-5** | **CU distribution, not single samples.** `create_token_lock` varies with `init_if_needed` on the vault (first vs. subsequent) and with mint extension count. One sample each. | ❌ not characterised |
| **V-6** | **Loaded-cluster behaviour.** No measurement under contention or with priority fees. | ❌ not attempted |
| **V-7** | **Account-level Token-2022 extensions (O-14).** `validate_mint` reads *mint* extensions only. | ❌ not inspected |
| **V-8** | **`ConfidentialTransferMint` acceptance (B-5).** Rejection is proven; constructing a working confidential mint needs ElGamal setup that does not exist. | ❌ not built |
| **V-9** | **`finalize_nft` Core-side effects (O-15).** Proven permissionless and idempotent on a real validator; the burn / attribute flip is still event-only and therefore has no lifecycle to test. | ❌ not implemented |
| **V-10** | **Multi-validator / fork behaviour.** A single-node test validator has no leader changes, no forks and no reorgs. | ❌ out of scope for a test validator |

**V-1 and V-2 are the two that matter for the audit.** V-1 is blocked on an
owner decision; V-2 is blocked on nothing and is the oldest open Critical in
the project.

---

## 7. Compute-unit measurements

**EXECUTED AGAINST A REAL VALIDATOR**, run 7, commit `8224595`. Read from
`meta.computeUnitsConsumed` — the cluster's own metering, not an estimate.
Closes **O-6** and **B-2**.

| Instruction | CU | % of the 200,000 default per-instruction budget |
|---|---|---|
| **`create_token_lock`** (SPL Token, new vault, Core CPI + 2 token CPIs) | **86,845** | 43% |
| **`redeem`** | **24,680** | 12% |
| **`finalize_nft`** | **3,568** | 1.8% |

Transaction signatures are recorded in the CI log and archived with the job's
artifacts.

### 7.1 What this settles

`create_token_lock` was the open question — it performs a Metaplex Core
`CreateV2` CPI, an ATA creation and a `transfer_checked`, and if it exceeded
200,000 CU then **every client would have to request extra compute or every
lock would fail on mainnet.** That was listed as O-6 and could not be answered
by LiteSVM, which does not meter realistically.

**At 86,845 CU it fits inside the default budget with ~2.3× headroom.** Clients
do **not** need `set_compute_unit_limit` for the legacy SPL path.

`redeem` at 24,680 CU is comfortably inside the default, which matters more
than the create cost: a redemption that needed a raised budget would be a
withdrawal that fails for naive clients.

### 7.2 Limitations of this measurement

| Limitation |
|---|
| Token-2022 `create_token_lock` and `redeem` were measured by `rpc_compute.rs`, which did not complete in run 7 — the job aborted on the `rpc_lifecycle` failure before reaching it. Token-2022 walks mint TLV entries and is expected to cost more. **Not yet measured.** |
| Single-sample, not a distribution. CU for `create_token_lock` varies with `init_if_needed` on the vault (first vs. subsequent) and with mint extension count. |
| Measured against a **genesis-preloaded** program. Loader-deployed execution is not expected to differ in CU, but it has not been confirmed (category E, blocked by F-10). |
| No measurement under a loaded cluster or with priority fees. |

---

## 8. Remaining limitations

### 8.1 Blocking deployment

| # | Limitation |
|---|---|
| 1 | **F-10: the declared program ID has no key.** Blocks deployment and invalidates the audit target until fixed and re-baselined. |
| 2 | **No upgrade authority exists.** Six decisions outstanding (`upgrade-authority-policy.md` §9). Without them the deploying wallet silently becomes a single-EOA upgrade authority — Option A, rejected. |
| 3 | **No `security_txt`** (F-17). |
| 4 | **No deployment pipeline**, so the O-3 preflight gate guards nothing yet. |
| 5 | **No staging environment**; `0002`/`0004`/`0005`/`0006` unapplied to Supabase. |
| 6 | **No upgrade monitoring** (`upgrade-authority-policy.md` §6) — without it the recommended timelock protects nobody. |
| 7 | **No reconciliation runner or escalation** (O-2a, O-2d). The reconciler exists; nothing runs it and nothing pages on a custody divergence. |
| 8 | **No indexer/reconciler database credential** (O-2g, O-3b). |

### 8.2 Known gaps in coverage

| # | Limitation |
|---|---|
| 9 | **R1 is still open.** The `BaseAssetV1` deserialisation question for plugin-bearing Core assets has never been exercised at runtime against a real plugin-bearing asset. The validator harness creates plugin-free assets. |
| 10 | **R25 is still present upstream and unreported to Metaplex.** |
| 11 | **R27**: no CI job re-dumps mainnet mpl-core to detect an upgrade beneath us. |
| 12 | Approach B for Token-2022 is specified but unimplemented; 12 proof obligations outstanding. |
| 13 | TLS termination and real network behaviour are **NOT TESTED** — `app.inject()` runs the real router but not a socket. |
| 14 | The in-process rate limiter does not survive restart or coordinate across instances. |
| 15 | Local PostgreSQL coverage this phase is 17.6 only (§5.2). |
| 16 | `ConfidentialTransferMint` *acceptance* remains untested (B-5); rejection is proven. |
| 17 | Account-level Token-2022 extensions are never inspected (O-14). |
| 18 | The validator harness duplicates the LiteSVM harness's instruction encodings rather than sharing them, to keep litesvm out of its dependency graph. Drift is contained by pinned discriminator golden vectors, not prevented. |

---

## 9. Corrections to earlier documents

Recorded rather than silently edited.

| Document | Correction |
|---|---|
| `remaining-risks.md` §4, **R28** | States "The project is not a git repository… the CI workflow cannot run." **Stale and wrong**: the repository exists with remote `Narcoz-eng/PHEWRUN2.0`, and CI has now run. The environment table in that section is also stale. |
| `remaining-risks.md` §4 | "PostgreSQL / Docker: absent" — a portable PostgreSQL 17.6 was used this phase without an administrative install. |
| `final-security-validation.md` §2 | "0 compiler warnings" is accurate for the test binaries but reads as a claim about the whole build. `cargo build-sbf` emits 18 (F-15). |
| `validator-results.md` | Every "BLOCKED — no RPC harness" row is superseded; the harness exists. Updated in place with a dated section. |
| `architecture/07` §7 | "The chain always wins… `db.repair(chain, diff)`" is **not implementable** for the D4 field set (F-11). |
| `token-2022-validation.md` §1.3 | The Approach-B sketch is incomplete: it omits the `older == newer` requirement and the transfer-the-gross requirement. Corrected in `token-2022-policy.md` §3.2. |
| Previous execution count | 382 vs 344 — different scopes, not a regression (§5.2). |

---

## 10. Deployment prerequisites

In order. Each is blocking.

1. Set the real program ID; rebuild; re-baseline the artifact; re-run every
   suite and gate. (F-10)
2. Add `security_txt` with a real contact. (F-17)
3. Decide and create the upgrade multisig; transfer the authority **in the same
   session as the deploy**. (`upgrade-authority-policy.md` §4)
4. Create the separate `config.authority` multisig and hand over via
   `propose_authority` / `accept_authority`.
5. Stand up upgrade monitoring before accepting the first deposit.
6. Provision staging; rehearse the full migration chain and its rollback;
   run the preflight gate against it.
7. Provision the runtime, migrator and indexer credentials separately; wire the
   preflight gate into the deploy as a blocking step.
8. Build the reconciliation runner and its escalation path.
9. Verify the deployed bytes against the audited artifact on chain; publish the
   hash.
10. Decide the Token-2022 A/B policy **before** any move toward immutability.

---

## 11. Independent audit prerequisites

What an auditor needs in order for the engagement to be worth commissioning.

| # | Prerequisite | State |
|---|---|---|
| 1 | **The audited artifact is the artifact that will be deployed** | ❌ **blocked by F-10.** This is the single most important prerequisite and it is not met. |
| 2 | A reproducible build with a pinned toolchain and a published hash | ✅ byte-reproducible; `platform-tools v1.52`; gate enforced in CI |
| 3 | The threat model and invariants written down | ✅ `security-invariants.md`, `risk-register.md` |
| 4 | A test suite the auditor can run and extend | ✅ 344 executed, 378 written, across LiteSVM, a real validator and real Postgres |
| 5 | Known findings disclosed, not hidden | ✅ this report, plus 17 open items and 8 accepted limitations |
| 6 | The upgrade-authority model documented | ✅ documented; ❌ **not decided** |
| 7 | Database authorization model executable and executed | ✅ including the runtime-credential gate in both directions |
| 8 | R1 closed with runtime evidence | ❌ **not executed.** An auditor will ask about `BaseAssetV1` against plugin-bearing assets and the answer is still "compiles, never run". |
| 9 | R25 reported upstream | ❌ |
| 10 | CI green on the exact commit under audit | see §6 |
| 11 | Compute costs known | see §7 |

**Recommended order:** F-10 first — it is cheap and everything downstream
depends on it. Then R1, because it is the oldest Critical and an auditor will
open with it. Then the upgrade-authority decisions. The audit is worth
commissioning once 1, 6 and 8 are met.

---

## 12. Definition of Done

Assessed against the brief's eight criteria. Marked honestly.

| # | Criterion | Status |
|---|---|---|
| 1 | Upgrade authority policy decided and documented | ⚠️ **documented, NOT decided.** Six decisions remain with the project; `--final` deliberately not taken. |
| 2 | CI has actually executed successfully | ✅ **yes.** All 6 jobs green, 92/92 steps, commit `a7ca0da` (§6.5). |
| 3 | The real validator lifecycle tests have executed | ⚠️ **substantially.** All 34 RPC scenarios passed against a real validator. But **against a genesis preload, not a loader deployment** — V-1 is `BLOCKED` by F-10 — and **R1 (plugin-bearing Core assets) is still not executed** (V-2). See §6.6. |
| 4 | Compute units have been measured | ✅ **yes** for the legacy SPL path: create 86,845 / redeem 24,680 / finalize 3,568 CU, from the cluster's own metering. Token-2022 not yet measured (§7.2). |
| 5 | Runtime database credentials verified | ✅ **yes**, 23 checks in both directions, on a real cluster, plus CI. |
| 6 | Reconciliation implemented and tested | ⚠️ **partially.** Comparison core and store implemented and executed (60 tests). No runner, no scheduler, no escalation (O-2a, O-2d). |
| 7 | Token-2022 policy documented and consistent | ✅ **yes.** I-PAR formal, A proven against it, B specified with 12 obligations, policy unchanged. |
| 8 | Every remaining blocker explicitly listed | ✅ **yes**, §8 and §10. |

**This phase is NOT complete**, and criteria 1 and 6 are the reason — both
require decisions or infrastructure that are not mine to create.

---

## 13. Compliance with the phase's non-negotiable rules

| Rule | Compliance |
|---|---|
| 1. No UI/UX development | ✅ none |
| 2. No new NFT/rarity/marketplace/LP/AMM features | ✅ none |
| 3. No weakening of security restrictions for token compatibility | ✅ none. The freeze-authority and fee policies are unchanged, and `token-2022-policy.md` §5 explicitly declines to carve an `allow_mint` path for stablecoins. |
| 4. No suppressed, skipped or retried failing tests | ✅ none. No `#[ignore]`, no retry wrapper, no `skipIf`. The validator harness fails loudly rather than skipping when no cluster is present. |
| 5. No unevidenced Linux/CI/validator/production claims | ✅ §6 and §7 are the only places such results appear, and the evidence levels in §1 are applied throughout. |
| 6. No mainnet deployment | ✅ none |
| 7. No pushes without authorization | ✅ authorization given for a branch; pushed to `security/closure-phase`; **no pull request opened**; `main` untouched. |
| 8. Existing passing tests and invariants preserved | ✅ 277 prior unique tests still pass; the artifact hash is unchanged; no invariant relaxed. One design change (F-11) made a divergence class *stricter* — alert-only instead of auto-repaired. |
