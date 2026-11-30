# Solana validator and Linux CI — results

Date: 2026-11-30

**Headline: the validator has NOT run. Status BLOCKED. No validator result is
claimed anywhere in this engagement.**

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
