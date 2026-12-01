# Current Security Status

**Phew Run is NOT secure, NOT production-ready and NOT audit-ready.**
Three blockers, four unsigned owner decisions, zero independent review.

Date: 2026-12-01 · Branch `security/closure-phase` · HEAD **`c8a670f`**
`main` untouched · no PR · nothing deployed · no migration applied to Supabase

| | |
|---|---|
| Artifact | `ad9ffb02982d07d5c108e4dd2e5aebd3959c4b36699ff7023f15c7a87bdaef1f` |
| Matches approved baseline | ✅ byte for byte |
| Last **verified green** CI | run **#10**, commit **`a7ca0da`**, all 6 jobs, 92/92 steps |
| Later commits CI status | ⚠️ **unverified** — see §2.2 |

---

## 1. Evidence levels — never collapsed into one label

| | Level | State |
|---|---|---|
| **A** | Windows local execution | ✅ **396** test-runner tests (see [`test-inventory.md`](test-inventory.md)) |
| **B** | Linux CI execution | ✅ at `a7ca0da`; later commits unverified |
| **C** | LiteSVM — real mpl-core binary, **in-process SVM, not a validator** | ✅ 82 tests, 9 binaries |
| **D** | **Genesis preload** (`--bpf-program`) | ✅ account exists, executable, bytes identical to the hash-gated artifact |
| **E** | **Genuine upgradeable-loader deployment** | 🔴 **BLOCKED by F-10. Never attempted.** |
| **F** | Full real-validator lifecycle over RPC | ✅ 34/34 scenarios — **against D, not E** |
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
| backend unit (domain, ingest, auth, reconciliation core, **S1-3 findings**) | **183** | ✅ | ⚠️ 158 verified at `a7ca0da`; +25 unverified |
| database invariants | 18 | ✅ | ✅ |
| auth end-to-end | 29 | ✅ | ✅ |
| runtime role escape | 13 | ✅ | ✅ |
| HTTP integration | 23 | ✅ | ✅ |
| reconciliation vs real Postgres | 13 | ✅ | ✅ |
| **S1-3 finding lifecycle vs real Postgres** | **28** | ✅ | ⚠️ unverified |
| authorization model (SQL) | 14 | ✅ | ✅ |
| runtime role + SECDEF audit (SQL) | 8 | ✅ | ✅ |
| LiteSVM integration, **9 binaries** incl. **R1 coreplugins 21** | **82** | ✅ | ⚠️ 76 verified at `a7ca0da`; +6 unverified |
| validator harness unit | 7 | ✅ | ✅ |
| validator RPC scenarios | 34 | ❌ cannot run locally | ✅ 34/34 |
| **Total executed locally (test-runner tests)** | **396** | **0 failures** | |

**The validator RPC scenarios (34) are NOT in the local total** — they cannot
run on this host (`OS error 1314`) and are CI-only. 396 + 34 = **430 distinct
tests**.

Reported **separately**, never added to a test total:

| Category | Count |
|---|---|
| SQL assertion lines (`0004` 14, `0006` 8) | 22 |
| Preflight gate check executions (23 × 2 directions) | 46 |

`phew_api_login` 0 failures; owner 17 failures and `DO NOT DEPLOY`.

> **Correction.** An earlier version of this document claimed **434** locally
> executed tests. That was an arithmetic error and is retracted. The measured
> figure is **396**; the intermediate **418** was internally consistent but
> wrongly counted the 22 SQL assertion lines as tests. Full reconciliation:
> [`test-inventory.md`](test-inventory.md).

### 2.2 The CI verification gap, stated plainly

Commits `b4fe531` (R1-b), `cfabdba` (S1-3), `007d117` (R25) and `c8a670f`
(decision docs) are **pushed but not CI-verified by me.** GitHub's unauthenticated API rate limit (60 requests
per hour) was exhausted while polling, so I could not read the run result.

I am not claiming those commits are green. They are green **locally**. An
authenticated session (`gh auth login`) would remove this limitation
permanently.

### 2.3 Implemented but NOT executed

| Item | Why |
|---|---|
| Genuine loader-deployment checks (level E) | `BLOCKED` by F-10 |
| Reconciliation runner / scheduler / pager | not built (O-2a, O-2d) |
| `RpcChainReader` against a live cluster | not pointed at one (O-2b) |
| PoC-6 compositor renderer and validators | scope reduced on owner redirect; **nothing run** |

---

## 3. Blockers

| ID | Severity | Status | One line |
|---|---|---|---|
| **F-10** | 🔴 BLOCKER | `REQUIRES_OWNER_DECISION` | the declared program ID has no private key; the program cannot be deployed, and no PDA is preserved by any fix (proven by derivation) |
| **R1** | 🔴 Critical | **`MITIGATED`** | `BaseAssetV1` vs plugin-bearing Core assets — 21 tests at level C; closure needs level F |
| **R25** | 🔴 Critical | **`MITIGATED`** | mpl-core `hooked` overflows the SBF stack by 144/8/48 bytes; symbols dead-stripped and banned in source; **upstream report not made** |

---

## 4. Movement this iteration

| ID | Before | After | Evidence |
|---|---|---|---|
| **R1** | `OPEN` since M1, never executed | **`MITIGATED`** | 21 tests. The production asset is **already plugin-bearing** (289 bytes, `Plugin::Attributes`); owner read stable across 289→301→312-byte layouts; **a frozen NFT still redeemed 200,000/200,000**; **no permanent delegate can be attached at all** — owner and stranger both refused, with a same-caller control proving it is the plugin's authority class and not the caller |
| **S1-3** | `OPEN` | **`RESOLVED_PENDING_REVIEW`** | 5-state lifecycle in `0007`; 25 pure + 28 real-Postgres tests; **a financial finding can never be suppressed** — refused by CHECK constraint, trigger and application, with `is_financial` immutable so it cannot become two statements |
| **R25** | `OPEN`, unexplained | **`MITIGATED`**, documented | exact offsets captured; symbols independently confirmed absent from the 1,296-symbol binary; `mpl-core` pinned `=0.12.1` with the artifact **measured unchanged** |
| **F-10** | analysed | ten dimensions + **PDA derivation proof** | `config`/`position`/vault all differ between the candidate IDs; the derived `config` PDA matches what the running program prints |
| **O-1, O-8, R13, O-9** | scattered | **one sign-off surface** | [`owner-decisions.md`](owner-decisions.md) |

---

## 5. Open findings

Authoritative list with closure criteria:
[`finding-register.md`](finding-register.md).

**High and above, open:** F-10, R1, R25, O-1, O-2a, O-2d, O-2g/O-3b, O-3a,
R4, R18, R19, R24.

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
| 4 | a test suite the auditor can run and extend | ✅ 396 local + 34 CI, 0 failures |
| 5 | known findings disclosed, not hidden | ✅ |
| 6 | upgrade-authority model decided | 🔴 documented, **not decided** |
| 7 | database authorization model executed | ✅ both credential directions |
| 8 | **R1 closed with level-F evidence** | 🟡 `MITIGATED` at level C |
| 9 | **R25 reported upstream** | 🔴 not done, and free |
| 10 | CI green on the exact commit under audit | 🟡 green at `a7ca0da`; §2.2 |

**Recommended order:** F-10 (cheap, unblocks everything), then R25's upstream
report (free), then the D2 decisions, then R1 at level F.

---

## 9. Standing rules observed

No pushes to `main`. No PR. No keys generated. No program identity changed. No
deployment. No production migration. No custody or redemption semantics
changed. No security check weakened. No Token-2022 support expanded. No
finding marked closed without executed evidence. No art production started.
The approved artifact baseline is preserved and verified.
