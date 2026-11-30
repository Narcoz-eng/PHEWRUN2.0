# Token Lock redemption lifecycle — end-to-end results

Date: 2026-11-30 · Host: Windows 11, rustc 1.100.1, litesvm 0.18.2
Command: `cd tests/integration && cargo test --test lifecycle -- --nocapture`
**Result: 5 tests, 5 passed, 0 failed, exit 0.**

## Acceptance criterion

> demonstrate with real program execution that a legitimate user can lock
> assets, transfer the NFT without changing its terms, redeem at the correct
> time, and that nobody can redeem those assets twice or claim another user's
> principal.

**Status: PASSED.** `l2_full_lifecycle_transfer_then_redeem_once` executes that
exact sequence against the real compiled program and the real mainnet
Metaplex Core, SPL Token and ATA programs.

## What "real" means here

No mocked Core accounts, no fabricated success responses, no hand-written
stand-ins. Five binaries are loaded into LiteSVM:

| Program | Provenance | Bytes |
|---|---|---|
| `phew_lock.so` | `cargo build-sbf`, the deployable artifact (sha256 `f660f54c7204…`) | 440,472 |
| mpl-core | `solana program dump -u m CoREENx…` | 848,320 |
| SPL Token | `solana program dump -u m Tokenkeg…` | 108,600 |
| Token-2022 | `solana program dump -u m TokenzQd…` | 1,382,016 |
| Associated Token | `solana program dump -u m AToken…` | 105,032 |

Instruction encodings were read out of the mpl-core 0.12.1 and SPL sources,
not guessed: `CreateCollectionV2` = discriminator 21, `CreateV2` = 20,
`TransferV1` = 14, `InitializeMint2` = 20, `MintTo` = 7,
ATA `CreateIdempotent` = 1.

### The fixture that made this possible

`create_token_lock` mints the Core asset itself via
`CreateV2CpiBuilder(...).authority(config).invoke_signed(&[cfg_seeds])`. The
**collection's update authority must therefore be the config PDA**. The test
creates a genuine collection with `CreateCollectionV2`, passing the config PDA
as `update_authority` — Core permits an update authority that does not sign at
creation time, which is what makes an honest fixture possible without
weakening anything.

## Step-by-step results

Mapping the 15 required steps to executed assertions.

| # | Requirement | Status | Evidence |
|---|---|---|---|
| 1 | Initialize protocol configuration | **PASSED** | config PDA created, owned by `phew_lock`, 219 bytes |
| 2 | Establish a valid Core collection | **PASSED** | real `CreateCollectionV2`; account owned by mpl-core, 85 bytes |
| 3 | Test SPL mint + funded user | **PASSED** | real 82-byte mint, ATA, 1,000,000 minted |
| 4 | Create a token lock via the real instruction | **PASSED** | `create_token_lock` succeeded |
| 5 | Principal held by the PDA-controlled vault | **PASSED** | vault = 500,000; vault's SPL `owner` field == position PDA |
| 6 | Core NFT minted and in the expected collection | **PASSED** | asset owned by mpl-core; `position.collection` == collection |
| 7 | `LockPosition` stores correct mint/amount/terms | **PASSED** | see the field table below |
| 8 | NFT transferable while the position stays locked | **PASSED** | real `TransferV1`; `stored_status` still ACTIVE, vault still 500,000 |
| 9 | Previous owner cannot redeem after transfer | **PASSED** | `Custom(6000)` NotAssetOwner, vault unchanged |
| 10 | Current owner cannot redeem before unlock | **PASSED** | `Custom(6004)` LockStillActive, vault unchanged, status still ACTIVE |
| 11 | Advance the clock to unlock | **PASSED** | `Clock.unix_timestamp` set to `unlock_ts` |
| 12 | Redeem as the current owner | **PASSED** | succeeded |
| 13 | Principal reaches the legitimate current owner | **PASSED** | buyer ATA +500,000; vault 0 |
| 14 | Position marked redeemed, not re-redeemable | **PASSED** | `stored_status` = REDEEMED(1); `unlock_ts` unchanged |
| 15 | Second redemption fails, no funds move | **PASSED** | `Custom(6005)` AlreadyRedeemed; vault 0; buyer balance unchanged |

### Step 7 — position fields actually asserted

| Field | Assertion |
|---|---|
| `asset` | == the created asset |
| `collection` | == the fixture collection |
| `token_mint` | == the created mint |
| `token_program` | == SPL Token |
| `amount_received` | == 500,000 (par = what *arrived*) |
| `product` | == 0 (`ProductKind::TokenLock`) |
| `stored_status` | == 0 (ACTIVE) |
| `original_depositor` | == depositor |
| `unlock_ts` | within `[t0 + lock_seconds, now + lock_seconds]` |

## The immediate-redemption mandate

Tested separately, as required.

| Rule | Status | Evidence |
|---|---|---|
| A position with no active lock is immediately redeemable by its NFT owner | **PASSED** | `l3`: `lock_seconds = 0` → `unlock_ts == created_ts`; redeemed in the **same slot** it was created, no clock advance |
| An expired lock is immediately redeemable | **PASSED** | `l4`: clock set to `unlock_ts + 10_000`, redemption succeeded |
| No administrative approval or discretionary delay | **PASSED** | `l4` pauses creation protocol-wide first (`set_creation_paused(true)`), then redeems successfully. `Redeem` has 7 accounts and none is the config PDA, so there is nothing to consult and nobody to ask |
| A transfer never resets or extends `unlock_ts` | **PASSED** | `l2`: `unlock_ts`, `created_ts`, `amount_received` and `original_depositor` all byte-identical before and after `TransferV1` |

The boundary is inclusive: `a10_a11` proves redemption **at exactly**
`unlock_ts` succeeds while `unlock_ts - 1` fails, so the holder is not made to
wait an extra second.

## One harness defect found and fixed

The first run of `l2` failed with `"AlreadyProcessed"` rather than a program
error. Cause: a retried redemption produces a **byte-identical** transaction
message, and with the same blockhash the runtime deduplicates it before the
program ever runs.

That matters beyond this test. `AlreadyProcessed` would have *looked* like
"the second redemption was rejected" while proving nothing whatsoever about
`AlreadyRedeemed`. The fix — `svm.expire_blockhash()` before every send —
forces each attempt to be a genuinely new transaction that actually reaches
the program. Only after that fix did the real `Custom(6005)` appear.

## Status summary

| Requirement | Status |
|---|---|
| Lifecycle code exists | **IMPLEMENTED** |
| Compiles | **COMPILED** — 0 errors, 0 warnings |
| Tests ran | **EXECUTED** — 5 tests |
| Tests passed | **PASSED** — 5/5, exit 0 |
| Verified against real Core/SPL binaries | **PASSED** |
| Verified on a real validator (`solana-test-validator`) | **BLOCKED** — unavailable on this host (`OS error 1314`, symlink privilege). LiteSVM is supplementary and does not replace it |
| Verified in CI on Linux | **NOT TESTED** — not pushed |

## Not covered by this file

- CLMM/CPMM LP products (`ProductKind::LpCpmm`, `LpClmm`) — no lifecycle exists
- `finalize_nft` disposition application (Burn/Keep) after redemption
- Transfer-fee mints, where `amount_received` < amount sent — the code path
  exists (`vault.reload()` then `checked_sub`) and is **NOT TESTED**
- Rarity/VRF reveal
- Multi-position and concurrency beyond the single-transaction case in `a16`
