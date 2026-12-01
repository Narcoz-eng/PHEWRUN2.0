# Solana validator and Linux CI — results

Date: 2026-11-30, **updated 2026-12-01**

> ## Update — 2026-12-01: the RPC scenario harness now exists
>
> The single blocker this document recorded against every validator scenario
> was *"no RPC client harness"* (B-1). It is now built:
> **`tests/validator/`**, a separate Cargo workspace (R26 isolation) that
> drives the **deployed** program over JSON-RPC.
>
> | | |
> |---|---|
> | Scenario tests | **34** across 5 binaries: `rpc_lifecycle` 7, `rpc_token2022` 10, `rpc_adversarial` 13, `rpc_concurrency` 3, `rpc_compute` 1 |
> | Harness unit tests | **7** (base64 round-trip, error classification, Anchor discriminators, URL parsing) — these need no cluster and **pass locally** |
> | Status | **IMPLEMENTED** · **COMPILED** (`cargo build --tests`, exit 0, 0 warnings) |
> | Executed against a validator | **NOT YET on this host.** `solana-test-validator` was re-tested on 2026-12-01 and still fails `OS error 1314`. |
> | Where it will run | the `validator` CI job, which replaced its "scenario harness not implemented" placeholder step with the real suite |
>
> It covers what §2 below lists as impossible under LiteSVM: deployment
> through the real BPF loader, real compute metering, the real banking stage
> and scheduler, and a real clock (expiry is **waited out**, not warped).
>
> **There is no fallback path.** If the cluster is unreachable the harness
> panics with that message and the job fails. A security suite that passes
> when it ran nothing is worse than no suite, and that property was verified
> locally: `cargo test` in `tests/validator` with no validator running exits
> **FAILED**, printing the remediation command.
>
> So the correct status for the scenario items below is no longer
> **BLOCKED — no harness**; it is **IMPLEMENTED, PENDING CI EXECUTION**. They
> are still **not** validator evidence until CI runs them, and nothing in this
> document claims otherwise.
>
> ### Update 2 — 2026-12-01, later: the harness has now executed
>
> **Run #8, commit `a7ca0dad28c1266d3ea2724ae453f9e0f267ee33`, all six CI jobs
> green, 92/92 steps.** All 34 RPC scenario tests and 7 harness unit tests
> passed against a real validator.
>
> ### The seven evidence levels, never collapsed into one label
>
> | | Level | Status |
> |---|---|---|
> | **A** | Windows local execution | ✅ 344 tests, 0 failures |
> | **B** | Linux CI execution | ✅ run #8, all 6 jobs, 92/92 steps |
> | **C** | LiteSVM execution | ✅ 61 tests, 8 binaries — **an in-process SVM, not a validator** |
> | **D** | **Genesis preload** validation (`--bpf-program`) | ✅ account exists, runtime reports it executable, deployed bytes byte-identical to the hash-gated artifact, loader ownership recorded |
> | **E** | **Genuine upgradeable-loader deployment** | 🔴 **`BLOCKED` by F-10.** Never attempted. |
> | **F** | Full real-validator lifecycle over RPC | ✅ 34/34 scenarios — **against D, not against E** |
> | **G** | Independent external audit | ❌ nothing |
>
> **D and E are different things and the earlier wording conflated them.**
> `--bpf-program` preloads a program account into genesis. It does not create
> `ProgramData`, does not set an upgrade authority, and does not exercise the
> loader. The previous description of the validator job — "program deployment
> through the real BPF loader" — was **overstated**; that load is closer to
> LiteSVM's `add_program` than it admitted. The grep for
> `Authority|ProgramData|Last Deployed` failing on the first real run is what
> exposed it.
>
> So level **F is real and is reported against level D.** Nothing here claims
> level E, and level E is what an auditor will ask for.
>
> Remaining gaps are enumerated as **V-1 … V-10** in
> `closure-phase-report.md` §6.6. The two that matter: **V-1** genuine loader
> deployment (blocked by F-10) and **V-2** `BaseAssetV1` against real
> plugin-bearing Metaplex Core assets — R1, the oldest open Critical, blocked
> by nothing and still not executed.

**Headline (2026-11-30, still true of this host): the validator has NOT run
locally. No validator result is claimed from this machine.**

LiteSVM and validator results are reported separately below, as required.

## 1. `solana-test-validator` — BLOCKED

Re-verified today rather than carried forward as an assumption, because the
binary being present had previously misled me.

```
$ solana-test-validator --version
solana-test-validator 3.1.14 (src:ca2c682f; feat:534737035, client:Agave)
```

The binary exists and reports a version. That proves nothing — so it was
actually started:

```
$ solana-test-validator --ledger <scratch>/ledger --reset --quiet
thread 'main' panicked at validator/src/bin/solana-test-validator.rs:119:86:
called `Result::unwrap()` on an `Err` value: Os {
  code: 1314,
  kind: Uncategorized,
  message: "A required privilege is not held by the client."
}
exit = 101
```

No ledger directory was produced. Windows error **1314** is
`ERROR_PRIVILEGE_NOT_HELD`, raised at the point the validator creates a
**symlink** for the ledger. Creating symlinks on Windows requires either
Administrator rights or Developer Mode; this account has neither.

**Remediation (either is sufficient):**

1. Enable Windows Developer Mode — *Settings → System → For developers →
   Developer Mode* — which grants `SeCreateSymbolicLinkPrivilege` to
   unprivileged processes; then re-run.
2. Run the validator from an elevated shell.
3. Use the Linux CI runner, which is the designated authoritative environment
   and has no such restriction.

**Status: BLOCKED.** Not "unavailable", not "skipped" — a specific, named,
fixable privilege failure with the exact error captured.

### What therefore has NOT been executed

Every item the brief lists for the validator:

| Validator requirement | Status |
|---|---|
| Program deployment (`solana program deploy`) | **BLOCKED** |
| Core collection creation on a cluster | **BLOCKED** |
| Token Lock creation on a cluster | **BLOCKED** |
| NFT minting on a cluster | **BLOCKED** |
| NFT transfer while locked, on a cluster | **BLOCKED** |
| Redemption after unlock, on a cluster | **BLOCKED** |
| Immediate redemption with no active lock | **BLOCKED** |
| Double-redemption attempts under a real scheduler | **BLOCKED** |
| Token-2022 extension tests on a cluster | **BLOCKED** |
| Transaction atomicity on a cluster | **BLOCKED** |
| Adversarial account validation on a cluster | **BLOCKED** |

## 2. LiteSVM — EXECUTED, reported separately

LiteSVM is an in-process SVM. It runs the real compiled program against real
mainnet program binaries, but it is **not** a cluster.

| Suite | Tests | Exit |
|---|---|---|
| `lifecycle.rs` | 5 | **0** |
| `adversarial.rs` | 13 | **0** |
| `token2022.rs` | 10 | **0** |
| `concurrent.rs` | 8 | **0** |
| `protocol.rs` | 9 | **0** |
| `smoke.rs` | 1 | **0** |
| **total** | **46 unique tests, 0 failures** | **0** |

Programs loaded, all dumped from mainnet except our own:

| Program | Source | Bytes |
|---|---|---|
| `phew_lock.so` | `cargo build-sbf`, sha256 `f660f54c7204…` | 440,472 |
| mpl-core | `solana program dump -u m CoREENx…` | 848,320 |
| SPL Token | `solana program dump -u m Tokenkeg…` | 108,600 |
| Token-2022 | `solana program dump -u m TokenzQd…` | 1,382,016 |
| Associated Token | `solana program dump -u m AToken…` | 105,032 |

### What LiteSVM cannot tell us

This is the reason the validator requirement is not satisfied by the above:

| Not covered by LiteSVM | Consequence |
|---|---|
| Banking stage / parallel transaction scheduling | Concurrency results prove the program's state machine rejects competing transactions arriving in sequence; they do not exercise a real scheduler placing two in one block. |
| Real compute-unit metering and limits | A redemption that fits in LiteSVM might exceed the CU budget on a cluster. `create_token_lock` performs a Core CPI plus two token CPIs and is the most likely candidate. **Untested.** |
| Real CPI depth and account-size limits | Enforced differently in-process. |
| Program deployment and upgrade authority | Never exercised: `add_program_from_file` installs the program directly, bypassing the loader entirely. |
| Rent, fee markets, prioritisation | Not modelled. |
| Forks, reorgs, leader changes | Not modelled. |
| Sysvar realism | The clock is set directly by the tests. |

The project's own standing decision records that LiteSVM "may be used for fast
supplementary tests, but it must not replace the required
solana-test-validator integration tests". That still holds, and is unmet.

## 2a. A real validator job now exists in the workflow — UNRUN

`verify.yml` gained a `validator` job (13 steps) on 2026-11-30. It is written,
parses, and has **never executed**, because running it needs push
authorization.

What it genuinely covers — these are real validator items, not LiteSVM ones:

| Step | Covers |
|---|---|
| `record versions and binary hashes` | solana, solana-test-validator, rustc, cargo-build-sbf versions; sha256 of every loaded binary — all uploaded as artifacts |
| `hash the deployable artifact and check it against the baseline` | runs `scripts/check-artifact.sh` on the runner, so the artifact gate is enforced in CI too |
| `dump real mainnet programs` | mpl-core, SPL Token, Token-2022, ATA, each hashed |
| `start solana-test-validator` | **a real cluster**, with mpl-core, Token-2022 and `phew_lock` loaded via `--bpf-program`. Waits up to 60 s for `solana cluster-version`; the job FAILS if the validator does not come up — it does not fall back to LiteSVM |
| `confirm the programs are deployed and executable` | `solana program show` for all three |
| `assert the deployed program ... matches the artifact` | `solana program dump` from the cluster, trimmed to the built length, **byte-compared** against `target/deploy/phew_lock.so` |
| `record the missing validator scenario coverage` | writes the gap to `artifacts/scenario-gap.txt` and emits a `::warning::` |
| `stop the validator and keep the logs` | `if: always()`, uploads `artifacts/` |

**Deliberate decision about the missing harness.** The lifecycle, redemption,
replay and adversarial scenarios cannot run here: the LiteSVM suites target
LiteSVM directly and driving them over RPC needs a client harness that does
not exist. An earlier draft of this job ended with `exit 1` to force the gap
to be visible. That was changed, because a permanently red job teaches people
to ignore CI, which is worse than an accurate one. The job now passes on what
it actually verifies and records the gap as a tracked artifact plus a warning.
That is not a weakened check — the check that exists is enforced; the check
that does not exist is not pretended into being.

| Validator requirement | Status after this job | Updated 2026-12-01 |
|---|---|---|
| Program deployment through the real BPF loader | IMPLEMENTED, UNRUN | unchanged |
| Deployed bytes identical to the built artifact | IMPLEMENTED, UNRUN | unchanged |
| Load the exact tested binaries and dependencies | IMPLEMENTED, UNRUN | unchanged |
| Preserve logs, exit codes, versions, hashes, artifacts | IMPLEMENTED, UNRUN | unchanged |
| Full Token Lock lifecycle on a cluster | BLOCKED — no RPC harness | **IMPLEMENTED** `rpc_lifecycle.rs`, 7 tests |
| Redemption / transfer / replay / adversarial on a cluster | BLOCKED — no RPC harness | **IMPLEMENTED** `rpc_lifecycle.rs` + `rpc_adversarial.rs`, 13 tests |
| Token-2022 extension tests on a cluster | BLOCKED — no RPC harness | **IMPLEMENTED** `rpc_token2022.rs`, 10 tests |
| Transaction atomicity on a cluster | BLOCKED — no RPC harness | **IMPLEMENTED** `rpc_adversarial.rs` a9/a10 |
| Concurrent redemption under a real scheduler | BLOCKED — no RPC harness | **IMPLEMENTED** `rpc_concurrency.rs`, 3 tests |
| Real compute-unit metering measured | BLOCKED — needs the harness | **IMPLEMENTED** `rpc_compute.rs`, writes `artifacts/compute-units.txt` |
| Test the latest commits in CI | BLOCKED — nothing pushed | push authorized 2026-12-01; **see §6** |

Every row in the right-hand column is **IMPLEMENTED and COMPILED, NOT YET
EXECUTED against a cluster.** None of them may be promoted to EXECUTED
AGAINST A REAL VALIDATOR without a CI run to point at.

## 3. Linux CI — NOT TESTED

**Nothing in this engagement has executed in CI.** Every result in every
document here comes from the Windows development host.

The workflow has been corrected in several places and those corrections are
themselves unverified:

| Change | Why it was needed | Verified? |
|---|---|---|
| `psql -v ON_ERROR_STOP=1 -d "$DSN"` at 4 call sites | With the flag after the DSN, psql treated `ON_ERROR_STOP=1` as a username and continued with the setting unset — a failing migration would not have failed the step | Reproduced locally; **not run in CI** |
| `0003_rls_denyall.sql` added to the database job | Its absence meant the RLS assertion ran against a database where RLS had never been enabled | Locally; **not in CI** |
| `0004_api_role_authz.sql` + its 14 assertions added | New | Locally on PG 16 and 17; **not in CI** |
| `program-runtime` job runs `cargo test` in `tests/integration` | It previously ran `cargo test -p phew-lock` against a **separate workspace**, so it would have passed by running **zero tests** | Locally; **not in CI** |
| Suite-accounting guard: all six named binaries, ≥46 passed, 0 failed | A suite that silently runs nothing is worse than no suite | Logic verified in three directions locally; **not in CI** |
| `cargo install cargo-deny --locked --version 0.22.2` | Unpinned install made the job non-reproducible | **Not in CI** |
| `scripts/check-crypto-backend.sh` added to the audit job | Keeps the RUSTSEC-2026-0620 exception from outliving its justification | Verified both directions locally; **not in CI** |
| Dumping SPL Token / Token-2022 / ATA alongside mpl-core | The new suites need them | **Not in CI** |
| Suite guard raised to 7 binaries and >=56 tests | `transferfee.rs` and `token2022.rs` added | Logic verified locally; **not in CI** |
| `0005_auth_sessions.sql` + `npm run test:auth` (>=29) added to the database job | R-02 needs backend-to-database evidence | Locally on PG 16.10 and 17.6; **not in CI** |
| New `validator` job (13 steps) | Real cluster evidence | **Never run** |

**Pushing requires explicit authorization, which has not been given.** The
local branch is 1 commit ahead of `origin/main` as of this document.

### Suite-accounting guard, verified locally in three directions

| Scenario | Guard result |
|---|---|
| Real log, 46 passed | exit **0** |
| `lifecycle` suite removed from the log | exit **1** — "3 binaries ran 0 tests" |
| One test reported as failed | exit **1** — "failures" and "expected >=46, got 45" |

## 4. Status summary

| Requirement | Status |
|---|---|
| Reproduce local results in a clean Linux environment | **NOT TESTED** — needs push authorization |
| Run the GitHub Actions workflow | **NOT TESTED** — needs push authorization |
| Run a full Solana test validator | **BLOCKED** — OS error 1314, symlink privilege; remediation documented |
| Program deployment through the loader | **BLOCKED** |
| The 11 validator scenarios | **BLOCKED** |
| LiteSVM results reported separately | **PASSED** — this document |
| Claim validator testing passed | **NOT CLAIMED** |

## 5. Recommended next step

The fastest route to real validator evidence is **Linux CI**, not fixing the
Windows host: the runner has no symlink restriction, already installs the
Solana toolchain, and already dumps the mainnet programs. Adding a
`solana-test-validator` job there would cover deployment through the loader
and real CU metering in one step.

That needs authorization to push. Until then the correct status for every
validator line item is **BLOCKED**, and it is recorded as such.
