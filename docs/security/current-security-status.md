# Current Security Status

**Phew Run is NOT secure, NOT production-ready and NOT audit-ready.**
Three blockers, **six** unsigned owner decisions, zero independent review.

> **Added 2026-12-03 — the two results that matter most right now.**
>
> **1. External stranding is open today.** Three paths permanently strand a
> holder's principal on the current unmodified program, with no
> `PermanentBurnDelegate`, no Design B and no upgrade authority involved: the
> holder burning their own NFT before maturity (`s1`), a marketplace granted
> `BurnDelegate` (`s2`), and — the serious one — **a marketplace granted only
> `TransferDelegate`, i.e. any ordinary escrowless listing, taking the asset
> and burning it as owner (`s4`)**. The vault keeps the money, the position
> still reads ACTIVE, and `redeem` fails with `BorshIoError`. New findings
> **EXT-1/2/3**;
> [`external-stranding-analysis.md`](external-stranding-analysis.md).
>
> **2. D2 is blocked behind F-10, not behind a decision.** Option C cannot be
> verified on chain because nothing is deployed and the declared program ID has
> no private key. A Squads vault created now would govern an address that must
> change. [`d2-option-c-review.md`](d2-option-c-review.md).
>
> Design B remains **BLOCKED and unimplemented**. `programs/` was not touched
> in this phase.

Date: 2026-12-01 · Branch `security/closure-phase` · HEAD **`bd76d27`**
`main` untouched · no PR · nothing deployed · no migration applied to Supabase

| | |
|---|---|
| Artifact | `ad9ffb02982d07d5c108e4dd2e5aebd3959c4b36699ff7023f15c7a87bdaef1f` |
| Matches approved baseline | ✅ byte for byte |
| Last **verified green** CI | run **#13**, commit **`c8a670f`**, all 6 jobs, **97/97 steps** |
| HEAD CI status | ⏳ run **#14** (`bd76d27`) **in progress** at time of writing |

---

## 0. ⚠️ The deployable artifact has changed and is NOT approved

| | |
|---|---|
| Approved baseline | `ad9ffb02982d07d5c108e4dd2e5aebd3959c4b36699ff7023f15c7a87bdaef1f` |
| **Current build** | **`54084ac6dc440b53aeadd39a95b9ec78b2b175911fff2e3afe824fb367e9ecc3`** |
| Reproducible? | **yes** — `scripts/check-artifact.sh` built it twice to the same hash |
| Gate | **`ARTIFACT INTEGRITY FAILED`** — "deployable artifact changed and is NOT approved" |
| Re-baselined? | **NO.** `--approve` has not been run. |

**Why it changed.** The owner rejected the `Disposition::Burn` design on
2026-12-03 and required that permissionless finalization never destroy an NFT.
Implementing that touched `programs/phew-lock/src/{lib,state}.rs`:
`redeem` now always stores `Disposition::Keep` instead of the caller's choice,
and `finalize_nft`'s contract — that it holds no asset account and no Core
program, so it *cannot* burn — is documented as load-bearing. Details and the
four regression tests:
[`nft-lifecycle-and-transferability.md`](nft-lifecycle-and-transferability.md)
§3.

**Consequence.** The `program` CI job will **fail** until the new hash is
approved. That failure is the mechanism keeping the decision with the owner,
and it must not be bypassed by re-baselining without review.

**Every level-C, D and F result elsewhere in this document was measured against
the OLD artifact**, except the 5 LiteSVM suites re-run after the change (90
tests, 0 failures). Validator evidence from run #18 describes `ad9ffb02…`.

---

## 1. Evidence levels — never collapsed into one label

| | Level | State |
|---|---|---|
| **A** | Windows local execution | ✅ **453** test-runner tests (see [`test-inventory.md`](test-inventory.md)) |
| **B** | Linux CI execution | ✅ **all 6 jobs green at `9390035`** (run **#18**, id 46949977675). Also green at `bd76d27` (#14) and `47991b7` (#15). The two held commits are docs-only and provably identical in every executable path — see 2.2 |
| **C** | LiteSVM — real mpl-core binary, **in-process SVM, not a validator** | ✅ 82 tests, 9 binaries |
| **D** | **Genesis preload** (`--bpf-program`) | ✅ account exists, executable, bytes identical to the hash-gated artifact — **at the OLD hash. See the artifact notice below.** |
| **E** | **Genuine upgradeable-loader deployment** | 🔴 **BLOCKED by F-10. Never attempted.** |
| **F** | Full real-validator lifecycle over RPC | ✅ **47/47 scenarios, run #18** — **against D, not E**. Includes **R1-a 13/13 in 82.41 s** |
| **G** | Independent external audit | ❌ **nothing** |

**D and E are different things.** `--bpf-program` preloads a program account
into genesis: no `ProgramData`, no upgrade authority, no loader. Level F is
real and is reported against level D. **Level E is what an auditor will ask
for.**

---

## 2. Test inventory

### 2.1 Executed

| Suite | Count | A (local) | B (Linux CI) |
|---|---|---|---|
| backend unit (domain, ingest, auth, reconciliation core, **S1-3 findings**) | **187** | ✅ | ✅ at `c8a670f` for 183 |
| database invariants | 18 | ✅ | ✅ |
| auth end-to-end | 29 | ✅ | ✅ |
| runtime role escape | 13 | ✅ | ✅ |
| HTTP integration | 23 | ✅ | ✅ |
| reconciliation vs real Postgres | 13 | ✅ | ✅ |
| **S1-3 finding lifecycle vs real Postgres** | **28** | ✅ | ✅ at `c8a670f` |
| **escalation + residual findings vs real Postgres**, as the real non-superuser roles | **34** | ✅ | ✅ **run #18** for 26; the 8 RES-1/3/6 tests not yet in CI |
| LiteSVM integration, **10 binaries** incl. **R1 coreplugins 21** and **burnprobe 8** | **98** | ✅ | ✅ at `c8a670f` for 82; a19–a26 and burnprobe not yet in CI |
| validator harness unit | **10** | ✅ | ✅ **run #18**, 10 passed |
| **Total executed locally (test-runner tests)** | **453** | **0 failures** | |

`187 + 18 + 29 + 13 + 23 + 13 + 28 + 34 = 345`, then `345 + 98 + 10 = 453`.
Measured 2026-12-02 against a local PostgreSQL 17.6 with migrations
`0000`–`0009` applied.

Not in the local total, because they cannot run on this host (`OS error
1314`):

| Suite | Count | Executed? |
|---|---|---|
| validator RPC scenarios — lifecycle 7, token2022 10, adversarial 13, concurrency 3, compute 1 | 34 | ✅ in CI at `bd76d27`, `47991b7`, **`9390035` (#18)** |
| **validator RPC core-plugin scenarios (R1-a)** | **13** | ✅ **run #18, 13 passed / 0 failed / 0 ignored / 0 filtered, 82.41 s** |
| **validator RPC transferability scenarios (I16)** | **6** | 🔴 **written, compiling, executed NOWHERE** |

`436 + 47 + 6 = 489` distinct tests. **483 have executed at least once**, with
0 failures; the 13 R1-a tests that had executed nowhere ran in run #18.

**Six have executed nowhere:** `rpc_transferability.rs` t1–t6, invariant
**I16**. Eleven more are at level A only — a19/a20/a21 and the 8
residual-finding tests. Every guard was raised so a run that omits any of them
fails (LiteSVM ≥85, escalation ≥34, validator ≥63), but a raised guard is a
promise about the next run, not evidence from a past one.

R1 nevertheless stays `MITIGATED`: its closure gate was never execution alone,
but independent review of what the 13 tests assert, plus R1-b's 13 untested
plugin variants.

Three suites changed size since the previous revision, and every increase is
new tests rather than a recount: `test:escalation` 24 → 26 (two catalog tests
for the SDF-02 defect), validator harness unit 7 → 10 (three golden-vector
tests for the mpl-core plugin encodings), and LiteSVM `adversarial.rs` 13 → 15
(two invariants that had **no test at all** — see
[`invariant-register.md`](invariant-register.md)).

The SQL assertion scripts, counted in their own category below: authorization
model `0004` 14 PASS, runtime role + SECDEF audit `0006` 8 PASS.

Reported **separately**, never added to a test total:

| Category | Count |
|---|---|
| SQL assertion lines (`0004` 14, `0006` 8) | 22 |
| Preflight gate check executions (23 × 2 directions) | 46 |

`phew_api_login` 0 failures; owner 17 failures and `DO NOT DEPLOY`.

> **Correction, and the trail since.** An earlier version of this document
> claimed **434** locally executed tests. That was an arithmetic error and is
> **retracted** — it was never true. **418** was internally consistent but
> wrongly counted the 22 SQL assertion lines as tests, so it is **wrong** too.
> **396** and **420** are **superseded**: each was correct when measured, of a
> smaller codebase. The current measured figure is **425**. A retracted figure
> and a superseded figure are different things, and
> [`test-inventory.md`](test-inventory.md) §0 keeps them apart so a reader who
> finds **396** in an older document can tell which it is.

### 2.2 CI verification status

Retrieved from the GitHub Actions API on **2026-12-02**. The repository has 16
workflow runs; branch `security/closure-phase`, workflow `verify`.

| Run | Run id | Commit | Result | What it verifies |
|---|---|---|---|---|
| **#11** | 46711778225 | `cfabdba` | ✅ success | **S1-3** (0007 applied + idempotent + 28 findings tests) and **R1-b** — the guard requires all 9 LiteSVM binaries and ≥82 passed |
| **#12** | 46713422738 | `007d117` | ✅ success | the **R25** `mpl-core` pin, with the artifact gate and SBF gate green |
| **#13** | 46713470428 | `c8a670f` | ✅ success, **97/97** | `audit` 12/12 · `backend-unit` 10/10 · `database` **33/33** · `program` 12/12 · `program-runtime` 10/10 · `validator` 20/20 |
| **#14** | 46716520422 | `bd76d27` | ✅ **success, 97/97** | the **RLS-1 fix** and the inventory reconciliation |
| **#15** | 46716760775 | `47991b7` | ✅ **success, 97/97** | same six jobs, same step counts |
| **#16** | 46946584164 | `b4089d1` | 🔴 **failure**, 4/6 jobs | RES-4. `database` red at step 26 and `audit` red at step 8 — both diagnosed and fixed; see [`test-inventory.md`](test-inventory.md) §5.2 |
| **#17** | 46948631022 | `dea164d` | 🔴 **startup failure**, 0 jobs | R1-a + the SDF-02 fix. Two `working-directory` keys on one step; `yaml.safe_load` accepted the file, Actions did not. Now guarded by `scripts/check-workflow.py` |
| **#18** | **46949977675** | **`9390035`** | ✅ **success, 6/6 jobs** | the CI fixes, the R25 repro, the role matrix — **and the first execution of the R1-a suite**: `rpc_core_plugins` 13 passed / 0 failed / 0 ignored / 0 filtered, 82.41 s |

**Correction to the previous revision.** It said "#14 in progress" and listed
`bd76d27` among the unverified commits. Run #14 has since completed
successfully, so **`bd76d27` is verified and the RLS-1 fix is green on Linux**.
What remains unverified is a different and smaller set, for a different reason:

* **`715d919` and `5649d18` have no run and never will.** They were
  intermediate commits inside a push whose tip was `bd76d27`, and GitHub
  Actions creates one run per push event, for the tip. Their *content* is
  inside run #14 because `bd76d27` contains it; **no run tested those trees as
  such**. "Covered by #14" is the honest phrasing, not "verified".
* **`b4089d1` had no run for a full day.** `GET /actions/runs?head_sha=b4089d1…`
  returned `total_count: 0` as late as 2026-12-02T19:00Z, with nothing queued.
  Run #16 was created minutes later. The RES-4 lifecycle was therefore
  unverified on Linux throughout, and this document said it was green nowhere.
* **`dea164d`** — R1-a and the SDF-02 fix — produced run #17, which failed
  **at startup**: zero jobs, zero check runs, no annotation.
* **`9390035`** produced run **#18**, green in all six jobs. This is the run
  that executed the R1-a suite and the RES-4 escalation suite on Linux for the
  first time.
* **`98415d8` and `51b01b4` are local and unpushed**, so no run exists for
  either. Run #18's evidence is attributed to HEAD **only because the
  attribution is provable**: `git diff --name-only 9390035 51b01b4` lists four
  files, all under `docs/`, and the git tree hashes of `programs/`, `backend/`,
  `tests/`, `.github/`, `scripts/`, `Cargo.toml`, `Cargo.lock` and `deny.toml`
  are byte-identical between the two. `test-inventory.md` §5.1a shows the
  hashes so the comparison can be repeated rather than trusted.

The lesson recorded rather than smoothed over: a pushed commit is not a tested
commit, and in this repository a run can be absent rather than merely pending.
Every CI claim above names a run id so it can be checked.

`database` grows from 33 to 34 steps at `dea164d`: apply `0009`, assert its
idempotency, and assert the catalog directly.

### 2.3 Implemented but NOT executed

| Item | Why |
|---|---|
| **R1-a — the 13 real-validator core-plugin scenarios** | **written and compiling, executed nowhere.** `solana-test-validator` panics on this host with `OS error 1314` (`ERROR_PRIVILEGE_NOT_HELD`, symlink creation), re-confirmed 2026-12-02; the CI run that would execute them has not completed |
| Genuine loader-deployment checks (level E) | `BLOCKED` by F-10 |
| Reconciliation runner / scheduler / pager | not built (O-2a, O-2d) |
| `RpcChainReader` against a live cluster | not pointed at one (O-2b) |
| PoC-6 compositor renderer and validators | scope reduced on owner redirect; **nothing run** |

---

## 3. Blockers

| ID | Severity | Status | One line |
|---|---|---|---|
| **F-10** | 🔴 BLOCKER | `REQUIRES_OWNER_DECISION` | the declared program ID has no private key; the program cannot be deployed, and no PDA is preserved by any fix (proven by derivation) |
| **R1** | 🔴 Critical | **`MITIGATED`** | `BaseAssetV1` vs plugin-bearing Core assets — 21 tests executed at level C, **13 more written at level F but never run**; closure needs the level-F run to be green **and** independent review |
| **R25** | 🔴 Critical | **`MITIGATED`** | mpl-core `hooked` overflows the SBF stack by 144/8/48 bytes; symbols dead-stripped and banned in source; **upstream report not made** |

---

## 4. Movement this iteration

| ID | Before | After | Evidence |
|---|---|---|---|
| **RES-4** | escalation deadline set once, never re-armed | **resolved in the database**, pending review | `0008`: leased claims via `FOR UPDATE SKIP LOCKED`, a doubling interval capped at 16×, a 7-day horizon, re-arming on state change, and a guard that refuses to let an unresolved finding exist without a `next_escalation_at`. **26 tests as the real `phew_reconciler` / `phew_escalator` roles**, both `NOSUPERUSER` and `NOBYPASSRLS` |
| **R1-a** | no level-F suite existed | **13 tests written, compiling, executed nowhere** | `tests/validator/tests/rpc_core_plugins.rs`. R1 stays `MITIGATED`; see 2.3 for why nothing stronger is claimed |
| **R1-b disclosure** | "3 of 19 plugin variants" | **all 19 named, 6 marked exercised, 13 marked untested** | [`r1-core-plugins-report.md`](r1-core-plugins-report.md) §4.1 |
| **SDF-02** | introduced by `0008 §5b` | **fixed in `0009`** | making `findings_guard` SECURITY DEFINER left PostgreSQL's default PUBLIC `EXECUTE` in place. Severity LOW — the function returns `trigger`, which PostgreSQL refuses to call directly — but fixed, because the protection was a property of the return type and not of anything the schema asserted. Found by preflight **SDF-02**, by no test; 2 catalog tests added that fail when the grant is restored |
| **RLS / role access** | asserted in migrations | **measured per role, per statement** | [`role-access-matrix.md`](role-access-matrix.md). `findings_health()` as `phew_api_login` raises `permission denied` rather than returning "healthy, zero findings"; no runtime role can write `audit_log` at all |
| **R25 disclosure** | prepared, facts and inferences mixed | **verified / hypothesis / not-claimed split, plus a 25-line standalone repro** | [`r25-upstream-report.md`](r25-upstream-report.md) §0 and §5a. The repro depends only on `mpl-core` and `solana-program` and produces **byte-identical** offsets, which is what makes it mpl-core's bug rather than ours. **Still NOT submitted** |
| **test inventory** | 420 | **425, with arithmetic shown** | [`test-inventory.md`](test-inventory.md). +2 catalog tests, +3 encoding tests; 13 counted as written-never-executed rather than folded in |
| **CI state** | "`bd76d27` unverified, #14 in progress" | **run ids recorded per commit; two commits have no run at all** | 2.2 |

### 4.1 Carried forward from earlier iterations

| ID | Status | One line |
|---|---|---|
| **R1** | `MITIGATED` | 21 level-C tests; production asset is already plugin-bearing at 289 bytes; a frozen NFT still redeemed in full; no permanent delegate attachable |
| **S1-3** | `RESOLVED_PENDING_REVIEW` | 5-state lifecycle; a financial finding can never be suppressed, refused at CHECK, trigger and application layers |
| **R25** | `MITIGATED` | symbols confirmed absent from the shipped binary; `mpl-core` pinned `=0.12.1`; artifact measured unchanged |
| **F-10** | `REQUIRES_OWNER_DECISION` | PDA derivation proof: `config` / `position` / vault all differ between candidate IDs |
| **RLS-1** | fixed in `0008`, **green on Linux at run #14** | `FORCE ROW LEVEL SECURITY` with no policy returned zero rows to the table's own owner, silently |

---

## 5. Open findings

Authoritative list with closure criteria:
[`finding-register.md`](finding-register.md).

**High and above, open:** F-10, R1, R25, O-1, O-2a, O-2d, O-2g/O-3b, O-3a,
R4, R18, R19, R24, **RES-2** (blocked on O-2g).

**Residual S1-3 findings:** RES-1, RES-4, RES-5, RES-6 →
`RESOLVED_PENDING_REVIEW`. **RES-3** open at reduced scope. **RES-2** open and
untouched by design — a partial fix that looked like authorisation without
being it would be worse than the open finding.

**New this iteration:** [`invariant-register.md`](invariant-register.md), now
**16** financial invariants with enforcement, adversarial test and evidence per
invariant, plus
[`nft-lifecycle-and-transferability.md`](nft-lifecycle-and-transferability.md).

Two entries need your attention:

* **I7** — "only `redeem` can move the vault" is load-bearing and currently
  maintained by reading the source; no test enumerates the IDL to assert it.
  Close before an external audit. **I7 is explicitly not a transfer
  restriction**, and `t6` measures that independence by attacking the vault as
  the NFT's legitimate owner.
* **I16-C — `Disposition::Burn`.** The one identified, unfixed conflict with the
  owner's unrestricted-transferability requirement. `redeem` stores a
  claimant-chosen `Burn` on **every** position redeemed so far, and
  `finalize_nft` is **permissionless**. If its Core effects are built as the
  source comment describes, any stranger could burn a later buyer's asset on a
  predecessor's instruction. Latent only because `finalize_nft` does nothing on
  chain yet. **`REQUIRES_OWNER_DECISION`** — the correction changes production
  behaviour, so it is proposed and not applied.

**`RISK_ACCEPTED_PENDING_OWNER_APPROVAL`:** R13, O-9 — carried by engineering
judgement only, which is not a decision.

**Closed this phase with executed evidence:** O-4, O-6, R17, R28, F-8, F-9,
F-12, F-13, R26.

---

## 6. Compute units

Measured at level F, run #9, commit `6c7a41a`. SPL and Token-2022 **separate**:

| Instruction | SPL | Token-2022 |
|---|---:|---:|
| `create_token_lock` | 82,386 (41.2%) | 91,616 (45.8%) |
| `redeem` | 18,680 (9.3%) | 20,792 (10.4%) |
| `finalize_nft` | 3,567 (1.8%) | `NOT APPLICABLE` |

Clients do **not** need extra compute. No min/median/max is claimed — no
instruction has been measured twice under identical conditions. Full provenance
and eight `NOT MEASURED` paths: [`compute-units-report.md`](compute-units-report.md).

**Every figure expires when F-10 changes the program ID.**

---

## 7. Decisions required from the owner

| # | Decision | Default if left undecided |
|---|---|---|
| **D1** | program identity (3 options) | **nothing ships** |
| **D2** | upgrade authority | 🔴 **the worst option** — the deploying wallet silently becomes a single-EOA upgrade authority |
| **D3** | transfer-fee policy (A stays in force) | A continues, which is safe; but `--final` would close Approach B permanently |
| **D4** | R13 and O-9 risk acceptances | the risks stay live and **unowned** |

All four: [`owner-decisions.md`](owner-decisions.md).

---

## 8. Required before an external audit

| # | Prerequisite | State |
|---|---|---|
| 1 | the audited artifact is the artifact that will be deployed | 🔴 **blocked by F-10** — the single most important prerequisite, unmet |
| 2 | reproducible build, pinned toolchain, published hash | ✅ |
| 3 | threat model and invariants written down | ✅ |
| 4 | a test suite the auditor can run and extend | ✅ **482 distinct, all executed, 0 failures** — 435 local + 47 CI |
| 5 | known findings disclosed, not hidden | ✅ |
| 6 | upgrade-authority model decided | 🔴 documented, **not decided** |
| 7 | database authorization model executed | ✅ both credential directions |
| 8 | **R1 closed with level-F evidence** | 🟡 **level-F evidence now EXISTS and is green** (run #18, 13/13). Still `MITIGATED`: the remaining gate is **independent review**, plus R1-b's 13 untested plugin variants |
| 9 | **R25 reported upstream** | 🔴 not done, and free |
| 10 | CI green on the exact commit under audit | 🟡 **green at `9390035` (run #18, 6/6).** HEAD is `51b01b4`, two docs-only commits further on, with every executable path proven identical. Not green on HEAD's own SHA, because HEAD is unpushed. §2.2 |

**Recommended order:** F-10 (cheap, unblocks everything), then R25's upstream
report (D5, free, and now backed by a standalone reproduction), then the D2
decisions. **R1 at level F is done** — what it needs now is an independent
reviewer, which is prerequisite 8 and also prerequisite G, and which no amount
of further test-writing can supply.

---

## 9. Standing rules observed

No pushes to `main`. No PR. No keys generated. No program identity changed. No
deployment. No production migration. No custody or redemption semantics
changed. No security check weakened. No Token-2022 support expanded. No
finding marked closed without executed evidence. No art production started.
The approved artifact baseline is preserved and verified.
