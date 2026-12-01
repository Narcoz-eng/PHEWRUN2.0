# Canonical Test Inventory

**This is the authoritative count.** Where any other document gives a
different total, this file is correct and the other is superseded.

Date: 2026-12-01 · HEAD `bd76d27` · Artifact
`ad9ffb02982d07d5c108e4dd2e5aebd3959c4b36699ff7023f15c7a87bdaef1f`
Host: Windows 11, Node 24.12.0, rustc 1.100.1, PostgreSQL 17.6, litesvm 0.18.2

Every number below was produced by running the suite and reading the runner's
own summary, not by adding up earlier reports.

---

## 0. Correction: the 434 figure was wrong

`current-security-status.md` claimed **434** locally executed tests. That was
an arithmetic error on my part and is **retracted**. Three figures were in
play and only one is correct:

| Figure | What it was | Verdict |
|---|---|---|
| **434** | published total | ❌ **wrong.** Not a measured number; I cannot reconstruct how it was produced. |
| **418** | sum of my own table | ⚠️ internally consistent, but it counted **22 SQL assertion lines as tests**, which conflates two different things |
| **396** | test-runner tests, measured | ✅ **canonical** |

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
| **subtotal, node:test** | | **307** | **307** | **0** | **0** | **0** |
| LiteSVM integration, 9 binaries (§1.2) | `cargo test` | 82 | 82 | 0 | 0 | 0 |
| validator harness unit (`cargo test --lib`) | `cargo test` | 7 | 7 | 0 | 0 | 0 |
| **TOTAL LOCAL** | | **396** | **396** | **0** | **0** | **0** |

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
| validator RPC scenarios (`rpc_lifecycle` 7, `rpc_token2022` 10, `rpc_adversarial` 13, `rpc_concurrency` 3, `rpc_compute` 1) | **34** | `solana-test-validator` fails on this host with `OS error 1314` (symlink privilege). Re-confirmed: `cargo test --test rpc_lifecycle` → **0 passed, 1 failed** after a 60 s connect timeout. | **Linux CI only** |

**These 34 are NOT in the local total.** Including them would claim local
execution of tests that provably cannot run here.

| | |
|---|---|
| Local tests | **396** |
| + CI-only tests | 34 |
| **Distinct tests across both environments** | **430** |

---

## 3. Category 3 — SQL assertion scripts (NOT tests)

`psql` scripts that print `PASS` lines. They are assertions inside a
transaction, not test-runner tests, and are reported separately.

| Script | PASS assertions |
|---|---:|
| `drizzle/tests/0004_authz_test.sql` | 14 |
| `drizzle/tests/0006_runtime_role_test.sql` | 8 |
| **total** | **22** |

Both exit 0 locally and in CI. **These 22 were previously folded into the test
total, which is what inflated 396 to 418.**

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
| LiteSVM 82 | ✅ | ✅ at `c8a670f` | ✅ | — | — | — |
| harness unit 7 | ✅ | ✅ | — | — | — | — |
| RPC scenarios 34 | ❌ impossible | ✅ | — | ✅ | ✅ | 🔴 **never** |

**Level E — genuine upgradeable-loader deployment — has never been attempted**
and is blocked by F-10. Level F is real and is reported against level D
(genesis preload), not E.

### 5.1 CI verification gap

Resolved once the API rate limit reset. **Runs #11 (`cfabdba`), #12
(`007d117`) and #13 (`c8a670f`) all completed successfully.** Run #13 is 6
jobs, **97/97 steps**, and verifies the S1-3 lifecycle (`database` 33/33) and
R1-b (`program-runtime`, guard requires 9 binaries and ≥82 passed).

**Still unverified:** `715d919`, `5649d18`, `bd76d27` — run **#14** was **in
progress** at time of writing and is not claimed as green. It carries the
RLS-1 fix.

---

## 6. How to reproduce every number

```bash
cd backend
export DATABASE_URL=postgres://user@host:port/db     # 0000-0007 applied
npm test              # 183        npm run test:db        # 18
npm run test:auth     # 29         npm run test:role      # 13
npm run test:http     # 23         npm run test:reconcile # 13
npm run test:findings # 28
psql -f drizzle/tests/0004_authz_test.sql             # 14 PASS
psql -f drizzle/tests/0006_runtime_role_test.sql      #  8 PASS
npm run preflight:db                                  # 23 checks

cd ../tests/integration && cargo test                 # 82 across 9 binaries
cd ../validator && cargo test --lib                   #  7
# RPC scenarios require a running validator; they FAIL loudly without one.
```

---

## 7. Summary, stated once

| Category | Count | Level |
|---|---:|---|
| **Test-runner tests executed locally** | **396** | A |
| Test-runner tests executed in CI only | 34 | B, D, F |
| **Distinct tests** | **430** | |
| SQL assertion lines | 22 | A, B |
| Preflight check executions | 46 (23 × 2) | A, B |
| Failures, anywhere | **0** | |
| Skipped / ignored / todo, anywhere | **0** | |

**396 is the official local total. 434 is retracted. 418 is superseded.**
