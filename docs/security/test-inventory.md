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
| **425** | test-runner tests, measured 2026-12-02 | ✅ **canonical** |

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
| backend unit (`npm test`) | `node:test` | 183 | 183 | 0 | 0 | 0 |
| database invariants (`test:db`) | `node:test` | 18 | 18 | 0 | 0 | 0 |
| auth end-to-end (`test:auth`) | `node:test` | 29 | 29 | 0 | 0 | 0 |
| runtime role escape (`test:role`) | `node:test` | 13 | 13 | 0 | 0 | 0 |
| HTTP integration (`test:http`) | `node:test` | 23 | 23 | 0 | 0 | 0 |
| reconciliation vs Postgres (`test:reconcile`) | `node:test` | 13 | 13 | 0 | 0 | 0 |
| **S1-3 findings vs Postgres** (`test:findings`) | `node:test` | 28 | 28 | 0 | 0 | 0 |
| **RES-4 escalation vs Postgres** (`test:escalation`) | `node:test` | **26** | 26 | 0 | 0 | 0 |
| **subtotal, node:test** | | **333** | **333** | **0** | **0** | **0** |
| LiteSVM integration, 9 binaries (1.2) | `cargo test` | 82 | 82 | 0 | 0 | 0 |
| validator harness unit (`cargo test --lib`) | `cargo test` | **10** | 10 | 0 | 0 | 0 |
| **TOTAL LOCAL** | | **425** | **425** | **0** | **0** | **0** |

Arithmetic, shown: `183 + 18 + 29 + 13 + 23 + 13 + 28 + 26 = 333`; then
`333 + 82 + 10 = 425`.

Every figure above is from a runner line in a run on **2026-12-02**, on this
host, against a local PostgreSQL 17.6 with migrations `0000`-`0009` applied.
The three suite sizes that changed since the previous revision:

| Suite | was | now | why |
|---|---:|---:|---|
| `test:escalation` | 24 | **26** | +2 catalog tests that assert no SECURITY DEFINER function is PUBLIC-executable (the SDF-02 defect, below) |
| validator harness unit | 7 | **10** | +3 golden-vector tests for the mpl-core plugin encodings added for R1-a |
| **local total** | 420 | **425** | the above, and nothing else |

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
| `adversarial.rs` | 13 |
| `token2022.rs` | 13 |
| `protocol.rs` | 9 |
| `concurrent.rs` | 8 |
| `transferfee.rs` | 7 |
| `freeze.rs` | 5 |
| `lifecycle.rs` | 5 |
| `smoke.rs` | 1 |
| **total** | **82** |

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
| validator RPC scenarios - `rpc_lifecycle` 7, `rpc_token2022` 10, `rpc_adversarial` 13, `rpc_concurrency` 3, `rpc_compute` 1, **`rpc_core_plugins` 13** | **47** | `solana-test-validator` cannot start on this host. Re-confirmed 2026-12-02: panic at `solana-test-validator.rs:119` with `Os { code: 1314 }` = `ERROR_PRIVILEGE_NOT_HELD`, raised creating a symlink in the ledger directory. | **Linux CI only** |

`7 + 10 + 13 + 3 + 1 + 13 = 47`.

**These 47 are NOT in the local total.** Including them would claim local
execution of tests that provably cannot run here.

**`rpc_core_plugins` (13, R1-a) has never executed anywhere.** It is written
and compiles with no warnings; it has not run locally for the reason above, and
the CI run that would execute it has not completed at the time of writing. It
is counted here as a CI-only test because that is where it will run, **not**
because a green result exists. See `r1-core-plugins-report.md` section 0.

| | |
|---|---|
| Local tests, executed | **425** |
| + CI-only tests (34 executed in CI, 13 never executed) | 47 |
| **Distinct tests across both environments** | **472** |

`425 + 47 = 472`. Of those 472, **459 have executed at least once** and **13
have not**.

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
| escalation DB 26 | ✅ | ⏳ not yet verified | — | — | — | — |
| LiteSVM 82 | ✅ | ✅ at `c8a670f` | ✅ | — | — | — |
| harness unit 10 | ✅ | ⏳ not yet verified | — | — | — | — |
| RPC scenarios 34 | ❌ impossible | ✅ | — | ✅ | ✅ | 🔴 **never** |
| **`rpc_core_plugins` 13 (R1-a)** | ❌ impossible | ⏳ **never executed** | — | ⏳ | ⏳ | 🔴 **never** |

**Level E — genuine upgradeable-loader deployment — has never been attempted**
and is blocked by F-10. Level F is real and is reported against level D
(genesis preload), not E.

### 5.1 Exact CI state, per commit

Retrieved from the GitHub Actions API on **2026-12-02**. The repository has
**17 workflow runs in total**. Branch `security/closure-phase`, workflow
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
  The RES-4 escalation lifecycle and the R1-a suite are therefore **still
  unverified on Linux**, and every row above that says "not yet verified"
  means it.

An earlier revision of this document said "run #14 was in progress at time of
writing" and listed `bd76d27` as unverified. Run #14 has since completed
successfully, so `bd76d27` is verified; the two commits that remain unverified
are `715d919` and `5649d18`, and they are unverified because **no run was ever
created**, not because a run failed. That is a different claim and the previous
wording did not make it.

### 5.2 Two CI failures on the commits above, and what they were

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
| **Test-runner tests executed locally** | **425** | A |
| Test-runner tests executable in CI only, already executed there | 34 | B, D, F |
| Test-runner tests written but **never executed anywhere** | **13** | — |
| **Distinct tests** | **472** | |
| SQL assertion lines | 22 | A, B |
| Migration-embedded verification blocks (0009 only, enumerated) | 3 | A, B |
| Preflight check executions | 46 (23 × 2 directions) | A, B |
| Failures, anywhere | **0** | |
| Skipped / ignored / todo, anywhere | **0** | |

**425 is the official local total**, measured 2026-12-02.
Superseded figures, kept so the trail is auditable: **434** retracted (not
reconstructable), **418** superseded (folded 22 SQL assertions into the test
total), **396** superseded (correct at the time, before RES-4 and R1-a),
**420** superseded (before the 2 catalog tests and the 3 encoding tests).

**13 of the 472 distinct tests have never run.** They are the R1-a suite, and
they are the reason R1 stays `MITIGATED`.
