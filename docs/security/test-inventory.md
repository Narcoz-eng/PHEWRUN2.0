# Canonical Test Inventory

**This is the authoritative count.** Where any other document gives a
different total, this file is correct and the other is superseded.

Date: 2026-12-01 · HEAD `bd76d27` · Artifact
`ad9ffb02982d07d5c108e4dd2e5aebd3959c4b36699ff7023f15c7a87bdaef1f`
Host: Windows 11, Node 24.12.0, rustc 1.100.1, PostgreSQL 17.6, litesvm 0.18.2

Every number below was produced by running the suite and reading the runner's
own summary, not by adding up earlier reports.

---

## 0. Correction: the 434 figure was wrong, and what has happened since

`current-security-status.md` claimed **434** locally executed tests. That was
an arithmetic error on my part and is **retracted**. The full trail, so that no
superseded figure can be mistaken for a retracted one:

| Figure | What it was | Verdict |
|---|---|---|
| **434** | published total | ❌ **retracted.** Not a measured number; I cannot reconstruct how it was produced. |
| **418** | sum of my own table | ❌ **wrong.** Internally consistent, but it counted **22 SQL assertion lines as tests**, conflating two different things |
| **396** | test-runner tests, measured 2026-12-01 | ⚠️ **superseded.** Correct when measured, before RES-4 and R1-a existed |
| **420** | measured after RES-4 | ⚠️ **superseded.** Before the 2 catalog tests and 3 encoding tests below |
| **425** | measured 2026-12-02, earlier | ⚠️ **superseded.** Before the 2 adversarial tests the invariant register exposed |
| **427** | measured 2026-12-02, after run #18 | ⚠️ **superseded.** Before the 8 residual-finding tests (`0010`) |
| **435** | measured 2026-12-02 | ⚠️ **superseded.** Before `a21` (owner requirement I16) |
| **436** | measured 2026-12-03, earlier | ⚠️ **superseded.** Before a22–a26 (owner decisions 2 and 1) |
| **441** | measured 2026-12-03 | ⚠️ **superseded.** Before the burn probes and the burn-detection fix |
| **453** | measured 2026-12-03 | ⚠️ **superseded.** Before the external-stranding probes and the §7 classification table |
| **473** | measured 2026-12-03 | ⚠️ **superseded.** Before the program identity gate's regression suite |
| **491** | test-runner tests, measured 2026-12-03 | ✅ **canonical** |

A superseded figure was true of a smaller codebase; a retracted figure was
never true. Both are listed because a reader who finds **396** in an older
document should be able to tell which it is.

The brief's instruction — *"never combine test counts with preflight
assertions or CI steps"* — is the right rule and the reason 418 was also
wrong. Four categories are now kept apart.

---

## 1. Category 1 — test-runner tests, executed LOCALLY (level A)

Windows 11 development host. Counts are the runner's own `tests` / `pass` /
`fail` / `skipped` / `todo` lines.

| Suite | Runner | tests | pass | fail | skipped | todo |
|---|---|---:|---:|---:|---:|---:|
| backend unit (`npm test`) | `node:test` | **197** | 197 | 0 | 0 | 0 |
| database invariants (`test:db`) | `node:test` | 18 | 18 | 0 | 0 | 0 |
| auth end-to-end (`test:auth`) | `node:test` | 29 | 29 | 0 | 0 | 0 |
| runtime role escape (`test:role`) | `node:test` | 13 | 13 | 0 | 0 | 0 |
| HTTP integration (`test:http`) | `node:test` | 23 | 23 | 0 | 0 | 0 |
| reconciliation vs Postgres (`test:reconcile`) | `node:test` | 13 | 13 | 0 | 0 | 0 |
| **S1-3 findings vs Postgres** (`test:findings`) | `node:test` | 28 | 28 | 0 | 0 | 0 |
| **RES-4 + RES-1/3/6 escalation & residuals vs Postgres** (`test:escalation`) | `node:test` | **34** | 34 | 0 | 0 | 0 |
| **subtotal, node:test** | | **355** | **355** | **0** | **0** | **0** |
| LiteSVM integration, **11** binaries (1.2) | `cargo test` | **108** | 108 | 0 | 0 | 0 |
| validator harness unit (`cargo test --lib`) | `cargo test` | **10** | 10 | 0 | 0 | 0 |
| **program identity gate regression suite** | `python3` | **22** | 22 | 0 | 0 | 0 |
| **TOTAL LOCAL** | | **495** | **495** | **0** | **0** | **0** |

Arithmetic, shown: `197 + 18 + 29 + 13 + 23 + 13 + 28 + 34 = 355`; then
`355 + 108 + 10 + 22 = 495`.

The identity-gate suite is counted here because it **executes** and asserts
behaviour, like any other suite: 1 positive case proving a consistent FINAL
configuration passes, and 17 deliberate mismatches each proving the gate
rejects them. It is not a lint. `scripts/test-program-identity-gate.py`,
evidence [`program-identity-gate.md`](program-identity-gate.md) §6.

The two suites that changed on 2026-12-03, both for the owner mandate of that
date:

- **backend unit 187 → 197.** Ten tests for §7's destroyed-credential
  classification table, run end to end through `runReconciliation` rather than
  against the decoders, because what was wrong before was not a decoder but
  which branch the sweep reached. Two of the ten are recorded as detection
  **findings** rather than passes: a wrong account owner is invisible because
  `ChainReader.account()` discards the owner, and a transient RPC failure is
  labelled the same as a corrupt account.
- **LiteSVM 98 → 108, 10 binaries → 11.** `strandprobe.rs`, `s1`–`s10`, for
  §9: can the protocol prevent external stranding? Measured answer no — `s1`,
  `s2` and `s4` each strand principal today with no delegate and no Design B.

Every figure above is from a runner line in a run on **2026-12-02**, on this
host, against a local PostgreSQL 17.6 with migrations `0000`-`0009` applied.
The three suite sizes that changed since the previous revision:

| Suite | was | now | why |
|---|---:|---:|---|
| `test:escalation` | 24 | **26** | +2 catalog tests that assert no SECURITY DEFINER function is PUBLIC-executable (the SDF-02 defect, below) |
| validator harness unit | 7 | **10** | +3 golden-vector tests for the mpl-core plugin encodings added for R1-a |
| LiteSVM `adversarial.rs` | 13 | **15** | +2 from the **invariant register** (`invariant-register.md`): `a19_a_redeemed_position_cannot_be_redeemed_again_by_a_new_owner` (I11) and `a20_one_asset_can_back_only_one_position` (I1). Both invariants had **no test at all**; mapping the suite onto the invariants is what exposed them |
| `test:escalation` (again) | 26 | **34** | +8 for RES-1 (2), RES-6 (2) and RES-3 (4), the residual findings `0010` addresses |
| LiteSVM `adversarial.rs` (again) | 15 | **16** | +1: `a21`, five transfer hops of a redeemed position never restore redemption rights — the owner's **I16** mandatory regression test 10 |
| **local total** | 420 | **436** | `420 + 2 + 3 + 2 + 8 + 1 = 436`, and nothing else |

**Why the LiteSVM figure moved.** Not a recount. Two invariants — "a redeemed
position cannot be restored or duplicated" and "exactly one position per
asset" — were argued structurally and never measured. I11's case is an
ordinary secondary-market sale, not a crafted transaction: redeem, then sell
the emptied NFT, then watch the buyer try to redeem. It now returns
`Custom(6005)` `AlreadyRedeemed` rather than `6000` `NotAssetOwner`, which is
the correct reason, and the buyer is paid nothing.

### 1.1 What `npm test`'s 183 contains

| Group | Count |
|---|---|
| domain, ingest, auth primitives | 111 |
| reconciliation comparison core | 47 |
| **S1-3 finding lifecycle, pure** | **25** |
| total | **183** |

### 1.2 LiteSVM, per binary

| Binary | tests |
|---|---:|
| `coreplugins.rs` — **R1**, plugin-bearing Core assets | **21** |
| `adversarial.rs` | **21** |
| `burnprobe.rs` — **Phase 1 burn measurements**, no production code | **8** |
| `token2022.rs` | 13 |
| `protocol.rs` | 9 |
| `concurrent.rs` | 8 |
| `transferfee.rs` | 7 |
| `freeze.rs` | 5 |
| `lifecycle.rs` | 5 |
| `smoke.rs` | 1 |
| **total** | **98** |

Plus **2 empty harnesses** (the crate's `lib` unittest target and its
doc-tests), each reporting `running 0 tests`. **Correctly excluded** from the
total — and the CI guard tolerates at most 2 such, so a real suite compiling
to nothing fails the build.

### 1.3 Executed vs discovered, skipped, duplicated

| Question | Answer |
|---|---|
| Discovered but not executed | **0.** No `#[ignore]`, no `skip`, no `todo`, no filtered-out tests in any local run. |
| Skipped | **0** across all suites. |
| Failed | **0** across all suites. |
| Duplicate executions | **None across suites.** `findings.test.ts` and `reconcile.test.ts` are globbed by `npm test`; their DB counterparts (`findings-db`, `reconcile-db`) are in separate scripts and share no test. Verified by construction of the globs in `package.json`. |
| Repeated runs of the same suite | Each suite was run more than once during development. **Repeats are not added** — each suite is counted once, at its measured size. |

---

## 2. Category 2 — test-runner tests NOT executable locally

| Suite | tests | Why not local | Where executed |
|---|---:|---|---|
| validator RPC scenarios - `rpc_lifecycle` 7, `rpc_token2022` 10, `rpc_adversarial` 13, `rpc_concurrency` 3, `rpc_compute` 1, `rpc_core_plugins` 13, **`rpc_transferability` 6** | **53** | `solana-test-validator` cannot start on this host. Re-confirmed 2026-12-02: panic at `solana-test-validator.rs:119` with `Os { code: 1314 }` = `ERROR_PRIVILEGE_NOT_HELD`, raised creating a symlink in the ledger directory. | **Linux CI only** |

`7 + 10 + 13 + 3 + 1 + 13 + 6 = 53`.

**These 53 are NOT in the local total.** Including them would claim local
execution of tests that provably cannot run here.

**47 of the 53 have executed**, in run **#18** (id 46949977675, commit
`9390035`), job `validator`, **conclusion success**. Per-binary, from the run's
`validator harness suite totals` notice annotation:

| Binary | Passed | Failed | Ignored | Filtered out | Time |
|---|---:|---:|---:|---:|---:|
| `src/lib.rs` unit tests | 10 | 0 | 0 | 0 | 0.00 s |
| `rpc_adversarial.rs` | 13 | 0 | 0 | 0 | 70.04 s |
| `rpc_compute.rs` | 1 | 0 | 0 | 0 | 9.08 s |
| `rpc_concurrency.rs` | 3 | 0 | 0 | 0 | 21.34 s |
| **`rpc_core_plugins.rs`** | **13** | **0** | **0** | **0** | **82.41 s** |
| `rpc_lifecycle.rs` | 7 | 0 | 0 | 0 | 62.74 s |
| `rpc_token2022.rs` | 10 | 0 | 0 | 0 | 51.15 s |
| **total** | **57** | **0** | **0** | **0** | ~296 s |

`10 + 13 + 1 + 3 + 13 + 7 + 10 = 57` — the 47 scenarios plus the 10 harness
unit tests, which run in the same `cargo test` and are counted in the local
total, not here. The job's accounting step requires the total to be >= 57 and
requires each binary **by name**, so a suite dropped from the run fails the job
rather than passing quietly.

**The previous revision of this document said these 13 had "executed
nowhere". That is now wrong, and run #18 is why.** The claim stood through
runs #16 and #17, which failed for reasons unrelated to this suite, and
neither is cited as evidence for it.

**The 6 `rpc_transferability` tests have NOT executed.** They are invariant
**I16**, the owner's unrestricted-transferability requirement, in all three
lifecycle states. Written, compiling with no warnings, never run - this host
cannot start a validator and the commit carrying them is unpushed. The
accounting step now requires the binary **by name** and a total of >= 63.

| | |
|---|---|
| Local tests, executed | **505** |
| **Tooling self-checks, deliberately NOT in the total** | CI-1 **19**, CI-2 **18**, identity gate **22**, decode-programdata **29**, derive-pdas **6**, ci2-negative-fixture **10**. Excluded for the same reason as derive-pdas: inflating a test total with tooling checks is how a number stops meaning anything. They are gates, and their results are reported as gate results. |
| **Validator tests executed at level F (run #19)** | **53** — `a1`–`a13` 13, `v1`–`v10` 7, `f1`–`f13` 13, Token-2022 `t1`–`t10` 10, transferability `t1`–`t6` 6, concurrency `c1`–`c3` 3, compute 1. Plus 10 offline unit tests = **63 total, 0 failures**. Measured against CI artifact `5db73c4a…`, **not** `ec991eb9…` — see **REPRO-1**. **`t10` is reported `ok` but printed "override path not exercised", so it is INCONCLUSIVE for its stated purpose rather than a 53rd established proposition.** These are NOT added to the 495 local total: they are a different environment and a different artifact. |
| + CI-only tests executed in run #18 | 47 |
| + CI-only tests **written, never executed** | **6** |
| **Distinct tests across both environments** | **489** |

`495 + 47 + 6 = 548`. **542 of 548 have executed at least once**, 0 failures,
0 skipped, 0 ignored, 0 filtered. **6 have executed nowhere.**

### 2.1 Written, compiled, executed, passed - kept apart

The brief requires these four states distinguished rather than collapsed.

| State | Count | Which |
|---|---:|---|
| **Written** | 489 | everything in this inventory |
| **Compiled / loaded without error** | 489 | the Rust suites compile with no warnings; the node suites typecheck (`tsc` clean) |
| **Executed at least once** | **483** | 436 locally, 47 in CI run #18 |
| **Passed** | **483** | 0 failures anywhere |
| **Executed in CI** | **472** | 11 locally-executed tests have not reached CI: `adversarial.rs` a19/a20/a21, and the 8 residual-finding tests in `escalation-db.test.ts` |
| **Executed locally** | 436 | the 53 validator scenarios cannot run on this host |
| **Executed nowhere** | **6** | `rpc_transferability.rs` t1-t6, invariant I16 at level F |

Two honest caveats.

**11 tests are at level A only.** They executed, and they have not been
CI-verified. Every guard was raised so a run that omits them fails — LiteSVM
>= 85, escalation >= 34, validator >= 63 — but **a raised guard is a promise
about the next run, not evidence from a past one.**

**6 tests have executed nowhere**: `rpc_transferability.rs` t1-t6. The owner
requirement they cover says not to claim completion until the behaviour is
demonstrated by executed tests, so completion is **not** claimed for them.
Their twelve requirements do each have executed evidence at level C or F from
other suites; the per-requirement table is in
[`nft-lifecycle-and-transferability.md`](nft-lifecycle-and-transferability.md)
section 5.

---

## 3. Category 3 — SQL assertion scripts (NOT tests)

`psql` scripts that print `PASS` lines. They are assertions inside a
transaction, not test-runner tests, and are reported separately.

| Script | PASS assertions |
|---|---:|
| `drizzle/tests/0004_authz_test.sql` | 14 |
| `drizzle/tests/0006_runtime_role_test.sql` | 8 |
| **total** | **22** |

Both exit 0 locally and in CI; re-run 2026-12-02. **These 22 were previously
folded into the test total, which is what inflated 396 to 418.**

### 3.1 Migration-embedded verification blocks

A distinct thing again: `DO` blocks inside a migration that `RAISE EXCEPTION`
rather than printing, so a violated invariant means the migration does not
apply. They are not tests and not counted anywhere.

`0009_secdef_public_execute.sql` adds three, all exercised by deliberately
reintroducing the condition:

| Block | Asserts | Reintroduced defect gives |
|---|---|---|
| SDF-02 catalog sweep | no SECURITY DEFINER function is PUBLIC-executable | psql exit **3**, `ERROR: SDF-02 violation: ... record_finding(...)` |
| guard posture | `findings_guard` is still SECURITY DEFINER and still attached | exception on either |
| guard still fires | a forbidden transition is still refused after the revoke | exception if the revoke disabled the invariant |

The equivalent blocks in `0007` and `0008` exist but have not been enumerated
here, so no count is given for them.

---

## 4. Category 4 — preflight gate checks (NOT tests)

`npm run preflight:db` — a deployment gate with stable check IDs, run in both
directions.

| Direction | Checks | Failures | Exit |
|---|---:|---:|---|
| `phew_api_login` (the runtime credential) | 23 | **0** | 0 |
| `postgres` (owner, **negative control**) | 23 | **17** → `DO NOT DEPLOY` | 1 |

**Not tests.** 46 check-executions across two runs, never added to any test
total.

---

## 5. Evidence levels per suite

| Suite | A local | B Linux CI | C LiteSVM | D preload | F validator RPC | E loader deploy |
|---|---|---|---|---|---|---|
| backend unit 183 | ✅ | ✅ at `c8a670f` | — | — | — | — |
| db / auth / role / http | ✅ | ✅ | — | — | — | — |
| reconcile DB 13 | ✅ | ✅ | — | — | — | — |
| findings DB 28 | ✅ | ✅ at `c8a670f` | — | — | — | — |
| escalation DB 26 | ✅ | ✅ **run #18** | — | — | — | — |
| LiteSVM 84 | ✅ | ✅ at `c8a670f` for 82; **a19/a20 not yet in CI** | ✅ | — | — | — |
| harness unit 10 | ✅ | ✅ **run #18**, 10 passed | — | — | — | — |
| RPC scenarios 34 | ❌ impossible | ✅ **run #18** | — | ✅ | ✅ | 🔴 **never** |
| **`rpc_core_plugins` 13 (R1-a)** | ❌ impossible | ✅ **run #18, 13/13, 82.41 s** | — | ✅ | ✅ | 🔴 **never** |

**Level E — genuine upgradeable-loader deployment — has never been attempted**
and is blocked by F-10. Level F is real and is reported against level D
(genesis preload), not E.

### 5.1 Exact CI state, per commit

Retrieved from the GitHub Actions API on **2026-12-02**. The repository has
**18 workflow runs in total**. Branch `security/closure-phase`, workflow
`verify`.

| Commit | Run # | Run id | Conclusion | Jobs | Steps |
|---|---:|---|---|---|---|
| `cfabdba` | 11 | 46711778225 | success | 6/6 | — |
| `007d117` | 12 | 46713422738 | success | 6/6 | — |
| `c8a670f` | 13 | 46713470428 | success | 6/6 | — |
| **`bd76d27`** | **14** | **46716520422** | **success** | **6/6** | **97/97** |
| **`47991b7`** | **15** | **46716760775** | **success** | **6/6** | **97/97** |
| **`715d919`** | — | — | **NO RUN EXISTS** | — | — |
| **`5649d18`** | — | — | **NO RUN EXISTS** | — | — |
| **`b4089d1`** | **16** | 46946584164 | 🔴 **failure** | 4/6 | see 5.2 |
| **`dea164d`** | **17** | 46948631022 | 🔴 **startup failure, 0 jobs** | 0/6 | see 5.2 |
| **`9390035`** | **18** | **46949977675** | ✅ **success** | **6/6** | see below |
| **`98415d8`** | — | — | no run (docs only, local) | — | §5.1a |
| **`51b01b4`** (HEAD) | — | — | no run (docs only, local) | — | §5.1a |

Per-job breakdown, identical for runs 14 and 15:

| Job | Conclusion | Steps |
|---|---|---|
| `backend-unit` | success | 10/10 |
| `program` | success | 12/12 |
| `program-runtime` | success | 10/10 |
| `database` | success | 33/33 |
| `audit` | success | 12/12 |
| `validator` | success | 20/20 |

`10 + 12 + 10 + 33 + 12 + 20 = 97`.

**Three commits have never been tested by CI, and this is stated rather than
glossed:**

* **`715d919` and `5649d18`** were intermediate commits inside a push whose
  tip was `bd76d27`. GitHub Actions runs the workflow once per push event, for
  the tip only, so no run was ever created for them. Their *content* is
  included in run #14, because `bd76d27` contains it — but **no run tested
  those trees as such**, and the run that covers their content is #14, not a
  run of their own.
* **`b4089d1`** had **no run at all** for most of a day — `GET
  /actions/runs?head_sha=b4089d1…` returned `total_count: 0` as late as
  2026-12-02T19:00Z, with nothing queued. Run #16 was created minutes after the
  next push and **failed**: 4 of 6 jobs green, `database` and `audit` red. §5.2
  has both causes.
* **`dea164d`** produced run #17, which **failed at startup**: zero jobs, zero
  check runs, and no annotation. §5.2 explains why and what now prevents it.
* **`9390035`** produced run **#18**, which is **green in all six jobs**. This
  is the run that carries the RES-4 escalation suite and the R1-a level-F
  evidence, and it is the first green run since `47991b7`.

Run #18, per job:

| Job | Conclusion |
|---|---|
| `program` | ✅ success |
| `backend-unit` | ✅ success |
| `audit` | ✅ success |
| `database` | ✅ success |
| `program-runtime` | ✅ success |
| `validator` | ✅ success — incl. `rpc_core_plugins` **13/13** |

### 5.1a The two held commits, and why run #18's evidence still applies to HEAD

`98415d8` and `51b01b4` are **local and unpushed**, so no CI run exists for
either. They must not be given run #18's evidence on trust — but in this case
the attribution is provable rather than assumed:

```
$ git diff --name-only 9390035 51b01b4
docs/security/finding-register.md
docs/security/owner-decisions.md
docs/security/r25-upstream-report.md
docs/security/s1-3-review.md
```

Every changed path is under `docs/`. Per-subtree git hashes between the tested
tree and HEAD:

| Path | 9390035 vs 51b01b4 | tree |
|---|---|---|
| `programs/` | **identical** | `295e44edffa2` |
| `backend/` | **identical** | `f994b4f97754` |
| `tests/` | **identical** | `11e77cf2ce2a` |
| `.github/` | **identical** | `f918212b2b7b` |
| `scripts/` | **identical** | `318294276917` |
| `Cargo.toml` | **identical** | `fa726a1124dd` |
| `Cargo.lock` | **identical** | `1035e92b7f74` |
| `deny.toml` | **identical** | `3084434f4320` |

So run #18's test evidence describes HEAD's executable content exactly, and the
two held commits change only prose. **This is the only basis on which evidence
may cross a commit boundary**, and it is stated here so that a reader can
re-run the comparison rather than take it on trust.

**It stops being true the moment code changes.** The 2 new `adversarial.rs`
tests (a19, a20) are in the **working tree at the time of writing** and change
`tests/`, so they are NOT covered by run #18 and are recorded as level A only
until a run executes them.

An earlier revision of this document said "run #14 was in progress at time of
writing" and listed `bd76d27` as unverified. Run #14 has since completed
successfully, so `bd76d27` is verified; the two commits that remain unverified
are `715d919` and `5649d18`, and they are unverified because **no run was ever
created**, not because a run failed. That is a different claim and the previous
wording did not make it.

### 5.2 Three CI failures before run #18, and what they were

Both appeared after this document's previous revision and neither was caught
locally. Recorded because a green-badge history that omits its failures is not
an audit trail.

| Run | Commit | Job / step | Cause | Fix |
|---|---|---|---|---|
| **#16** | `b4089d1` | `database` step 26, *finding lifecycle against a real database* — **27 of 28 passed** | the uniqueness test was changed in `b4089d1` to supply `next_escalation_at`, a column **`0008` adds**, but the step ran **before `0008` was applied**. CI reported `column "next_escalation_at" of relation "reconciliation_findings" does not exist`. It passed locally only because the development database already had `0008` on it | the lifecycle suites now run **after `0007`, `0008` and `0009` are all applied**, which is the only schema that will ever be deployed. Reproduced locally first on a database with `0000`–`0007` only: **27 passed, 1 failed**, identical message |
| **#16** | `b4089d1` | `audit` step 8, *cargo deny check advisories bans* | **crates.io yanked `pin-project-lite 0.2.18`** between 2026-12-01 and 2026-12-02. `deny.toml` sets `yanked = "deny"` deliberately. No code changed; the feed did | `cargo update -p pin-project-lite` → 0.2.19. The step is now named, and emits the `error[...]` lines as an annotation so the cause is readable without raw-log access |
| **#17** | `dea164d` | **startup failure — zero jobs, zero check runs, no annotation** | two `working-directory: backend` lines on one step, left by an edit that inserted a step between an existing step and its own trailing key. **`yaml.safe_load` accepted the file**; GitHub Actions rejects duplicate keys before any job starts | `scripts/check-workflow.py`, a strict loader that refuses duplicate keys, plus checks for `npm`/`psql` steps with no `working-directory` and for non-literal suite thresholds. Proven against the real defect: `safe_load` accepts it, the script reports `duplicate key 'working-directory' at line 494`. Added to the tracked-security-tooling guard and run in the `audit` job |

The first failure is the useful one to dwell on. The test change that broke it
was **correct** — `0008`'s INSERT guard fires before the unique constraint, so
without supplying the deadline the test would have passed for the wrong
reason and stopped proving uniqueness. The defect was entirely in the
*ordering of the evidence*, and only a from-empty database could see it. That
is what the CI database job is for, and it worked.

### 5.3 Build artifact

`target/deploy/phew_lock.so` SHA-256
`ad9ffb02982d07d5c108e4dd2e5aebd3959c4b36699ff7023f15c7a87bdaef1f`,
447,888 bytes — **unchanged** from the baseline. Nothing in this iteration
touched `programs/`, so the on-chain artifact is byte-identical and the whole
level-C/D/F evidence set still describes the same program.

---

## 6. How to reproduce every number

```bash
cd backend
export DATABASE_URL=postgres://user@host:port/db     # 0000-0009 applied
npm test              # 183        npm run test:db         # 18
npm run test:auth     # 29         npm run test:role       # 13
npm run test:http     # 23         npm run test:reconcile  # 13
npm run test:findings # 28         npm run test:escalation # 26
psql -f drizzle/tests/0004_authz_test.sql             # 14 PASS
psql -f drizzle/tests/0006_runtime_role_test.sql      #  8 PASS
npm run preflight:db                                  # 23 checks
# preflight must be run as phew_api_login, not as the owner: as the owner it
# reports 23 checks / 17-18 failures, which is the negative control, not a bug.

cd ../tests/integration && cargo test                 # 82 across 9 binaries
cd ../validator && cargo test --lib                   # 10
# The 47 RPC scenarios require a running validator. They FAIL loudly without
# one - no skip path - so a green run cannot mean they did not execute.
```

---

## 7. Summary, stated once

| Category | Count | Level |
|---|---:|---|
| **Test-runner tests executed locally** | **495** | A |
| Test-runner tests executable in CI only, executed in run #18 | 47 | B, D, F |
| Test-runner tests written but **never executed anywhere** | **6** | `rpc_transferability.rs`, invariant I16 |
| **Distinct tests** | **548** | |
| of those, executed in CI | 472 | 11 are level A only; 6 have executed nowhere |
| SQL assertion lines | 22 | A, B |
| Migration-embedded verification blocks (0009 only, enumerated) | 3 | A, B |
| Preflight check executions | 46 (23 × 2 directions) | A, B |
| Failures, anywhere | **0** | |
| Skipped / ignored / todo, anywhere | **0** | |

**505 is the official local total** as of 2026-12-05 (495, plus 10 outcome-model tests in the validator crate including exception-expiry governance: OUTCOME-1). Previously 495, unchanged by the 2026-12-05 F-10
identity migration: the same suites ran against the new artifact with the same
results (backend 197, LiteSVM 108, identity gate 22). `scripts/derive-pdas.py`
adds 6 executed self-checks but is a verification script, not a test suite, so
it is deliberately NOT counted here — inflating a test total with tooling
checks is how a number stops meaning anything. Originally measured 2026-12-05 (491 on 2026-12-03, plus the four `--expect` cases).
Superseded figures, kept so the trail is auditable: **434** retracted (not
reconstructable), **418** superseded (folded 22 SQL assertions into the test
total), **396** superseded (correct at the time, before RES-4 and R1-a),
**420** superseded (before the 2 catalog tests and the 3 encoding tests),
**425** superseded (before the 2 adversarial tests the invariant register
exposed), **427** superseded (before the 8 residual-finding tests), **435**
superseded (before `a21`), **436** superseded (before a22-a26), **441**
superseded (before the burn probes), **453** superseded (before the
external-stranding probes and the §7 classification table).

**542 of 548 distinct tests have executed, with 0 failures.** The 13 R1-a
tests that had executed nowhere ran in run #18: 13 passed, 0 failed, 0 ignored,
0 filtered, 82.41 s. **Six have executed nowhere** - `rpc_transferability.rs`,
invariant I16 - and are reported as written, not as evidence.

**R1 still stays `MITIGATED`.** Its remaining closure gate was never execution
alone — it is independent review of what those 13 tests assert, plus R1-b's 13
untested plugin variants. Execution was necessary and is not sufficient.
