# Compute Unit Measurements

**EXECUTED AGAINST A REAL VALIDATOR.** Figures are read from
`meta.computeUnitsConsumed` — the cluster's own metering — not estimated.

Date: 2026-12-01 · Closes **O-6** and **B-2** for the measured paths.

| | |
|---|---|
| Source run | CI run **#9**, commit **`6c7a41a`** |
| Validator | `solana-test-validator` **3.1.14** (Agave) |
| Program artifact | `ad9ffb02982d07d5c108e4dd2e5aebd3959c4b36699ff7023f15c7a87bdaef1f` |
| Program ID (as deployed in CI) | `PhewLock11111111111111111111111111111111111` |
| Deployment path | **genesis preload** (`--bpf-program`), **not** an upgradeable-loader deployment |
| Default per-instruction budget | 200,000 CU |
| Max per-transaction budget | 1,400,000 CU |

---

## 1. Measurements, separated by token standard

**SPL Token and Token-2022 figures are never combined.**

### 1.1 Legacy SPL Token

| Instruction | CU | % of default budget | Sample | Signature |
|---|---:|---:|---|---|
| `create_token_lock` (new vault) | **82,386** | 41.2% | single, run #9 | `xTLJAof4Bp7tXAhvkkzq9cLjJYxh7dEb3Q2DSatxn1BhmvwcnuuGJBqrs672FzYgv5pYemog9WRKf1xiGNSBNRa` |
| `redeem` | **18,680** | 9.3% | single, run #9 | `5K4Vzjyf2cRcVBE2oQCTAUesnBBY44u6LiFMdDBVvmyKNJnzWG3kL7RR2pUmfHuUrPiXtbFT9rUXwwym8FybBuzZ` |
| `finalize_nft` | **3,567** | 1.8% | single, run #9 | `kfZhcUWBYrEqu6uP2wjVjN14nAoNotEDdiAiUyXVifjRywMHYuCNmMe6nHWq7Y5j7FQ7Dbdujf2iRG6skPU7EvP` |

### 1.2 Token-2022

| Instruction | CU | % of default budget | Sample | Signature |
|---|---:|---:|---|---|
| `create_token_lock` (new vault) | **91,616** | 45.8% | single, run #9 | `3fVe9UYwpfQrX9maRPJTn3sVt8vghXXLkuC2Jdu8diyB1rUaetgtCLKY7R5P2ABr7KDpLu85QtyZG4Qnrt3hdqHF` |
| `redeem` | **20,792** | 10.4% | single, run #9 | `3hZBnEUtSxbJC15r5byYxko5WTUBAdSmF2prkJ5ykTiz2GJmCZM6N5FvzhQSio7cAVTwCPcq74v9bY7J1Xft7tBu` |
| `finalize_nft` | — | — | **`NOT MEASURED`** | `finalize_nft` touches no token program, so it has no Token-2022 variant. Recorded as not applicable rather than copied from §1.1. |

### 1.3 Rejection path

Worth measuring separately: validation runs *before* a refusal, so if
validation alone approached the budget, a legitimate lock on a heavier mint
could fail.

| Instruction | CU | % | Signature |
|---|---:|---:|---|
| `create_token_lock` **REJECTED** `6022` (live freeze authority) | **42,904** | 21.5% | `2cncfYeHe2GyWtwN1Fse2UnFJTzYacB3ysWpUzYe4zmk5xHhDycRRqqzCQonHSiJxudYfPqBLdw7jPeqjyqGcJKh` |

Validation and rollback cost about half of a successful lock. Comfortable.

---

## 2. What this settles

**Clients do NOT need to request additional compute.** The highest measured
instruction, Token-2022 `create_token_lock` at 91,616 CU, sits at 45.8% of the
default 200,000 per-instruction budget — roughly 2.2× headroom.

This was the open question in O-6 and it could not be answered by LiteSVM,
which does not meter realistically. `create_token_lock` performs a Metaplex
Core `CreateV2` CPI, an `init_if_needed` ATA creation and a `transfer_checked`.
Had it exceeded 200,000 CU, every client would have needed
`set_compute_unit_limit` or **every lock would fail on mainnet**.

`redeem` at 18,680 / 20,792 CU matters more than the create cost: a redemption
that needed a raised budget would be a *withdrawal* that fails for naive
clients. It does not.

Token-2022 costs **~11% more on create** and **~11% more on redeem** than
legacy SPL, which is consistent with `validate_mint` / `validate_redeemable`
walking the mint's TLV extension entries.

---

## 3. Earlier figures, and why they differ

An earlier report quoted create 86,845 / redeem 24,680 / finalize 3,568 from
run **#7** (commit `8224595`). Those are **not** the same measurement as §1.1
and the difference is not run-to-run variance:

| Figure | Run | Source test | Fixture |
|---|---|---|---|
| create 86,845 | #7 | `rpc_lifecycle` v1 | 250,000 tokens, `lock_seconds = 3600` |
| create 82,386 | #9 | `rpc_compute` | 500,000 tokens, `lock_seconds = 0` |
| redeem 24,680 | #7 | `rpc_lifecycle` v5 | redeemed by a **transferee** after a `TransferV1` |
| redeem 18,680 | #9 | `rpc_compute` | redeemed by the original depositor |
| finalize 3,568 | #7 | `rpc_lifecycle` v10 | different position PDA |
| finalize 3,567 | #9 | `rpc_compute` | **1 CU apart** |

They are **different instruction instances with different account states**, not
one number that moved. The `finalize_nft` pair — 3,568 vs 3,567, one CU apart
on the same logic — is the useful signal: it shows CU is not a constant even
for a trivial instruction, so a single sample is an observation and not a
specification.

Both sets are real measurements against a real validator. Neither is a
production guarantee.

---

## 4. `NOT MEASURED` / `NOT IMPLEMENTED`

Listed so the table above is not read as complete.

| Path | Status | Note |
|---|---|---|
| Token-2022 `finalize_nft` | **`NOT APPLICABLE`** | touches no token program |
| `create_token_lock` with an **existing** vault | **`NOT MEASURED`** | `init_if_needed` is skipped, so this should be materially cheaper. The common case after the first lock per (mint, position). |
| `create_token_lock` with an **admin override** (`MintAllow` present) | **`NOT MEASURED`** | an extra account to load |
| `create_token_lock` on a mint with **several** Token-2022 extensions | **`NOT MEASURED`** | the TLV walk is the variable cost; only a no-extension T22 mint was measured |
| `initialize`, `allow_mint`, `set_*`, `propose_authority`, `accept_authority` | **`NOT MEASURED`** | admin surface; `initialize` is skipped by `rpc_compute` when the config already exists |
| `redeem` on a plugin-bearing asset with 3+ plugins | **`NOT MEASURED`** | `Account<BaseAssetV1>` loads a larger account; R1 proved correctness, not cost |
| CU under a loaded cluster, or with priority fees | **`NOT MEASURED`** | single-node idle validator |
| min / median / max across repeated runs | **`NOT MEASURED`** | **two runs exist but of different fixtures (§3), so there is no repeated sample of one instance to summarise.** Producing a genuine distribution needs the same instruction instance run N times. |

---

## 5. Limitations

| # | Limitation |
|---|---|
| 1 | **Single samples.** No instruction has been measured twice under identical conditions, so no min/median/max is available. §3 explains why the two existing runs do not provide one. |
| 2 | **Genesis preload, not a loader deployment.** Measured against a program preloaded into genesis. CU is not expected to differ under the upgradeable loader, but that has **not been confirmed** — it is blocked by F-10. |
| 3 | **Idle single-node validator.** No contention, no priority fees, no realistic block packing. |
| 4 | Measured at the **transaction** level (`meta.computeUnitsConsumed`), which includes signature verification and loader overhead as well as the program's own execution. The harness can also read the program's own `consumed N of M` log line; that breakdown is not tabulated here. |
| 5 | Figures are tied to artifact `ad9ffb02…`. **F-10 will change the program ID, hence the artifact, hence these numbers.** They must be re-measured after the identity migration. |

Limitation 5 is the important one: **every figure in this document expires when
F-10 is resolved.**

---

## 6. Reproducing

```bash
cargo build-sbf
solana-test-validator --reset \
  --bpf-program PhewLock11111111111111111111111111111111111 target/deploy/phew_lock.so \
  --bpf-program CoREENxT6tW1HoK8ypY1SxRMZTcVPm7R94rH4PZNhX7d .tmp/mpl_core.so \
  --bpf-program TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb .tmp/spl_token_2022.so
cd tests/validator && cargo test --test rpc_compute -- --nocapture
# writes artifacts/compute-units.txt
```

In CI the same file is archived with the `validator-evidence` artifact, written
to the job summary, and emitted as a `::notice::` annotation so the numbers are
readable without an authenticated GitHub session.
