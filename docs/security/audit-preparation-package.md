# Audit Preparation Package

**This is a preparation package for an independent audit. It is NOT an audit
report, and it does not claim audit readiness.** One prerequisite is unmet and
it is the most important one — see §12.

Date: 2026-12-01 · Prepared for an independent Solana security auditor

---

## 1. Source commit and branch

| | |
|---|---|
| Repository | `github.com/Narcoz-eng/PHEWRUN2.0` |
| Branch | `security/closure-phase` (`main` is behind and untouched) |
| HEAD at packaging | `5649d18` |
| Last independently verified green CI | run **#10**, commit **`a7ca0da`**, 6 jobs, 92/92 steps |
| Commits pushed but **not** CI-verified | `b4fe531`, `cfabdba`, `007d117`, `c8a670f`, `715d919`, `5649d18` |

**The commit an auditor should review is not yet determined**, because the
program identity must change first (§12). Reviewing `5649d18` means reviewing
bytes that will be replaced.

## 2. Approved artifact

| | |
|---|---|
| SHA-256 | `ad9ffb02982d07d5c108e4dd2e5aebd3959c4b36699ff7023f15c7a87bdaef1f` |
| Baselined at | commit `0071369`, clean tree |
| Gate | `scripts/check-artifact.sh`, enforced locally and in CI |
| Size (stripped) | 447,888 bytes |
| Unstripped | `target/sbpf-solana-solana/release/phew_lock.so`, 564,904 bytes, 1,296 symbols |
| Reproducible | ✅ two clean rebuilds identical; unchanged across a host `rustc` upgrade (1.95.0 → 1.100.1) and across pinning `mpl-core` |

## 3. Reproducible build

```bash
# Toolchain
rustup default stable                       # host rustc 1.100.1
# Solana platform-tools v1.52 supplies the SBF rustc 1.89.0-dev under
# ~/.cache/solana/ and is independent of the host toolchain.
solana --version                            # 3.1.14 (Agave)

cargo build-sbf                             # -> target/deploy/phew_lock.so
sha256sum target/deploy/phew_lock.so        # must equal §2
bash scripts/check-artifact.sh              # ARTIFACT INTEGRITY OK
bash scripts/check-sbf.sh                   # SBF CHECKS PASS
bash scripts/check-crypto-backend.sh
cargo deny check advisories bans
```

### 3.1 Versions

| Component | Version | Pinned how |
|---|---|---|
| `anchor-lang` / `anchor-spl` | 0.31.2 | caret |
| **`mpl-core`** | **`=0.12.1`** | **exact** (R25) |
| `spl-token` / `spl-token-2022` | 7 | caret |
| platform-tools | v1.52 (`rustc 1.89.0-dev`) | toolchain |
| `litesvm` | `=0.18.2` | exact, test workspace only |
| Node | 24.12.0 | `engines` |
| PostgreSQL | 17.6 local; `postgres:16` in CI | both tested |

### 3.2 Three isolated Cargo workspaces — deliberate

`Cargo.lock` unification across a workspace includes dev-dependencies, and
adding `litesvm` as a dev-dependency of the program **changed the deployable
artifact's hash** (R26). So:

| Workspace | Contains |
|---|---|
| root | `programs/phew-lock` only |
| `tests/integration` | LiteSVM suite, own `[workspace]`, own lock |
| `tests/validator` | RPC harness, own `[workspace]`, own lock, **no litesvm** |

`check-artifact.sh` is the tripwire proving the isolation holds.

## 4. Threat model and invariants

| Document | Contents |
|---|---|
| [`security-invariants.md`](security-invariants.md) | 29 invariants across 5 families, each mapped to an enforcement point and a test |
| [`risk-register.md`](risk-register.md) | risks scored before mitigation |
| [`finding-register.md`](finding-register.md) | **canonical** findings with explicit closure criteria |
| [`implementation-audit.md`](implementation-audit.md) | component-by-component classification |

### 4.1 The invariants an auditor should attack first

| ID | Claim | Where it is enforced |
|---|---|---|
| **SI-3.4 / I9** | **No admin can block a redemption.** | *Structurally*: `Redeem` has no `GlobalConfig` account and no admin signer. There is no pause flag to read. Asserted at runtime — the instruction takes exactly 7 accounts, 1 signer, and none is the config PDA. |
| **SI-4.1** | One position per asset. | The position PDA is seeded `["position", asset]`, so the address **is** the binding proof. |
| **SI-4.2** | A forged asset is non-exploitable. | It derives an uninitialised PDA; Anchor refuses (`2006`/`3012`). |
| **SI-2.1** | Par is what arrived, not what was sent. | `amount_received` = vault balance **after** the transfer. |
| **SI-2.3** | No re-entry window. | Terminal status is written **before** value moves. |
| **SI-2.4 / I8** | Metadata cannot block redemption. | `redeem` performs **zero Core CPI**. Measured: a **frozen** NFT still redeemed in full. |
| **SI-5.2** | Fees cannot become confiscation. | `max_lock_fee_lamports` set at initialise, immutable. |

## 5. Account and PDA derivation

```
config      = PDA(["config"],                  program_id)
position    = PDA(["position", asset_pubkey],   program_id)
mint_allow  = PDA(["mint_allow", mint_pubkey],  program_id)
vault       = ATA(owner = position, mint, token_program)
```

Seeds in `programs/phew-lock/src/state.rs`. **Every one of these moves when
the program ID changes** — derivation proof in
[`program-identity-decision.md`](program-identity-decision.md) §2.5.

| Account | Owner | Mutability |
|---|---|---|
| `GlobalConfig` | program | fee (bounded), pause, caps, authority (timelocked) |
| `LockPosition` | program | `stored_status` monotonic ACTIVE→REDEEMED; terms immutable |
| `MintAllow` | program | existence is the permission |
| vault | token program | authority is the position PDA; only `redeem` signs |

## 6. Custody and redemption lifecycle

```
create_token_lock   fee (SOL, never principal) -> transfer_checked into vault
                    -> measure arrival -> write position -> CPI Core CreateV2
                    ALL IN ONE TRANSACTION. Any failure leaves no debit, no
                    position, no NFT, no vault.

transfer            mpl-core TransferV1. Moves the claim. Does NOT touch the
                    vault, the maturity or the recorded par.

redeem              requires now >= unlock_ts AND asset.owner == signer.
                    No config account. No admin. No Core CPI.
                    Writes terminal status BEFORE moving value.

finalize_nft        permissionless, idempotent, cosmetic.
                    ⚠️ Core-side effects are EVENT-ONLY, not implemented.
```

## 7. Token-2022 support matrix

Policy: [`token-2022-policy.md`](token-2022-policy.md) ·
Evidence: [`token-2022-validation.md`](token-2022-validation.md)

| Extension | Status | Note |
|---|---|---|
| `TransferFeeConfig` | **`SUPPORTED_WITH_RESTRICTIONS`** | only if authority is `None` **and** both fee entries are 0 |
| `MetadataPointer` | `SUPPORTED` | decorative |
| `TokenMetadata` | `SUPPORTED` | decorative |
| `InterestBearingConfig` | `SUPPORTED` | display multiplier only |
| `ScaledUiAmount` | `SUPPORTED` | display multiplier only |
| `TransferHook` | **`REJECTED`** | arbitrary code can block redemption forever |
| `NonTransferable` | **`REJECTED`** | tokens cannot leave the vault |
| `PermanentDelegate` | **`REJECTED`** | could drain the vault |
| `Pausable` | **`REJECTED`** | transfers freezable at will |
| `ConfidentialTransferMint` | **`REJECTED`** | vault balance unverifiable |
| `MintCloseAuthority` | **`REJECTED`** | mint re-creatable with new extensions |
| `DefaultAccountState` | **`REJECTED` in effect** | Token-2022 refuses `Frozen` on a mint with no freeze authority |
| `ConfidentialMintBurn` | **`NOT_TESTED`** | individually untested |
| Group / member | **`NOT_TESTED`** | individually untested |
| Account-level extensions | **`NOT_TESTED`** | `validate_mint` reads *mint* extensions only (O-14) |
| **base `freeze_authority`** | **`REJECTED`** | not an extension; applies to **legacy SPL too**. Means **USDC and USDT are not acceptable.** |

`NEVER_ALLOWED` extensions cannot be admitted even by the admin override.

## 8. Metaplex Core plugin configuration

**Determined from the implementation, not the blueprint.**
`create_token_lock` attaches exactly one plugin:

```rust
Plugin::Attributes(Attributes { attribute_list: [ position, product,
    yield_bearing, status, unlock_ts, schema ] })     // variant index 6
authority: Some(PluginAuthority::UpdateAuthority)
```

So **every production asset is plugin-bearing** (measured: 289 bytes vs ~100
for a bare `BaseAssetV1`).

| Property | Evidence |
|---|---|
| Owner read correct with plugin data | 289 → 301 → 312-byte layouts, unchanged |
| A **frozen** asset still redeems | `FreezeDelegate{frozen:true}` blocks `TransferV1`; redemption paid 200,000/200,000 |
| **No permanent delegate can be attached** | `PermanentTransferDelegate`/`BurnDelegate`/`FreezeDelegate` refused for owner **and** stranger (`Custom(9)`), because the asset's update authority is the collection whose update authority is the `config` PDA |
| Control for the above | same caller: owner-managed plugin **accepted**, authority-managed **refused** |

Report: [`r1-core-plugins-report.md`](r1-core-plugins-report.md).
**Only 3 of 19 plugin variants are exercised.**

## 9. Test inventory

Canonical: [`test-inventory.md`](test-inventory.md).

| Category | Count |
|---|---|
| Test-runner tests executed **locally** | **396** (0 fail, 0 skip) |
| Test-runner tests executed in **CI only** | 34 (validator RPC) |
| **Distinct tests** | **430** |
| SQL assertion lines (separate) | 22 |
| Preflight check executions (separate) | 46 (23 × 2 directions) |

## 10. Validator test instructions

```bash
cargo build-sbf
solana program dump -u m CoREENxT6tW1HoK8ypY1SxRMZTcVPm7R94rH4PZNhX7d .tmp/mpl_core.so
solana program dump -u m TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb .tmp/spl_token_2022.so

solana-test-validator --reset \
  --bpf-program PhewLock11111111111111111111111111111111111 target/deploy/phew_lock.so \
  --bpf-program CoREENxT6tW1HoK8ypY1SxRMZTcVPm7R94rH4PZNhX7d .tmp/mpl_core.so \
  --bpf-program TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb .tmp/spl_token_2022.so

cd tests/validator && cargo test --locked -- --test-threads=1 --nocapture
```

`--test-threads=1` is required: `config` is a singleton PDA and
`position_count` is shared mutable state on it.

**SPL Token and the ATA program are built in** and must not be passed as
`--bpf-program`.

With no validator running the suite **fails loudly** — it never skips.

### 10.1 ⚠️ This is a genesis preload, not a loader deployment

`--bpf-program` preloads the program account into genesis. **No `ProgramData`,
no upgrade authority, no loader.** Genuine upgradeable-loader deployment has
**never been attempted** and is blocked by F-10.

## 11. Evidence levels

| | Level | State |
|---|---|---|
| A | Windows local | ✅ 396 tests |
| B | Linux CI | ✅ at `a7ca0da`; later commits unverified |
| C | LiteSVM (in-process SVM, **not a validator**) | ✅ 82 tests, 9 binaries |
| D | **Genesis preload** | ✅ executable; deployed bytes identical to the artifact |
| E | **Genuine upgradeable-loader deployment** | 🔴 **never attempted** |
| F | Full real-validator lifecycle over RPC | ✅ 34/34 — **against D, not E** |
| G | Independent external audit | ❌ **nothing** |

Compute units (level F, run #9, commit `6c7a41a`):
[`compute-units-report.md`](compute-units-report.md). **These expire when F-10
changes the program ID.**

## 12. Known findings and the unmet prerequisite

Full list: [`finding-register.md`](finding-register.md).

| ID | Severity | Status |
|---|---|---|
| **F-10** | 🔴 BLOCKER | `REQUIRES_OWNER_DECISION` |
| **R1** | 🔴 Critical | `MITIGATED` — level C only |
| **R25** | 🔴 Critical | `MITIGATED` — upstream report **prepared, not submitted** |
| S1-3 | — | `RESOLVED_PENDING_REVIEW` — 1 HIGH defect found by self-review, 6 residual findings |
| R13, O-9 | — | `RISK_ACCEPTED_PENDING_OWNER_APPROVAL` |

### The prerequisite that is not met

> **The audited artifact must be the artifact that will be deployed.**

It is not. `declare_id!("PhewLock1111…")` has **no private key**, so the
program cannot be deployed at its declared address. Fixing it changes the
bytes, the artifact hash, and **every PDA including every vault address**
(proven by derivation). An audit of `ad9ffb02…` reviews bytes that are
guaranteed to be replaced.

**Recommended sequence:** settle F-10 → rebuild → re-baseline → re-run all 430
tests → re-measure compute → **then** commission the audit.

## 13. Owner decisions pending

[`owner-decisions.md`](owner-decisions.md) — four, all unsigned: **D1**
identity, **D2** upgrade authority, **D3** transfer-fee policy, **D4** the two
risk acceptances.

## 14. Deployment and upgrade-authority design

[`upgrade-authority-policy.md`](upgrade-authority-policy.md),
[`deployment-database-security.md`](deployment-database-security.md).

| | |
|---|---|
| Upgrade authority | **none exists.** Recommended: Squads 3-of-5, 72 h timelock, hardware-only, published membership |
| Default if undecided | 🔴 the deploying wallet becomes a single-EOA authority |
| `config.authority` | separate 2-of-3, **no** timelock (so `set_creation_paused` stays fast) |
| An upgrade can change redemption behaviour | **Yes.** SI-3.4 holds only while the bytes do not change. The upgrade authority is strictly more powerful than every other control combined. |
| Runtime DB credential | `phew_api_login`, gated by a 23-check preflight run in both directions |
| Migrations | separate owner credential the service never holds |
| `security_txt` | ❌ **missing** (F-17) |

## 15. What an auditor should know this package does NOT contain

| Not included | Why |
|---|---|
| A final program ID | F-10 undecided |
| Level-E deployment evidence | blocked by F-10 |
| R1 at level F | not executed |
| An upstream-confirmed R25 fix | report not submitted |
| Plugin coverage beyond 3 of 19 variants | not written |
| `phew_registry`, `phew_market`, LP adapters | **no code exists** |
| A frontend or wallet integration | none |
| Indexer runtime | pure functions only; no process |
| Reconciliation runner, scheduler, pager | not built |
| Any claim of production readiness | deliberately absent |
