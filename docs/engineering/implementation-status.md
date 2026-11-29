# Implementation Status

**Updated:** 2026-11-29 · Single source of truth for what is real.

**Status ladder** (never conflated):
`DESIGNED` → `IMPLEMENTED` → `LOCALLY TESTED` → `DEVNET VERIFIED` → `INDEPENDENTLY REVIEWED` → `PRODUCTION APPROVED`

---

## Milestone tracker

| M | Scope | Status | Gate to next |
|---|---|---|---|
| **M1** | Codebase audit + threat model | ✅ **COMPLETE** | — |
| **M2** | Smart contract correctness + financial invariants | 🟠 **IN PROGRESS** | `phew_lock` compiles, then T1–T18 pass on a local validator |
| M3 | Token Lock + redemption E2E | ⬜ blocked on M2 | |
| M4 | NFT ownership, transfer, collection | ⬜ blocked on M2 + PoC-1 runtime | |
| M5 | Backend, auth, DB, indexer | ⬜ blocked on M2 (needs IDL) | |
| M6 | Randomness + rarity on-chain | ⬜ | |
| M7 | LP adapters | ⬜ blocked on PoC-3 | |
| M8 | Marketplace settlement | ⬜ | |
| M9 | Infra hardening | ⬜ | |
| M10 | Regression + audit prep | ⬜ | |

---

## M1 — Audit and threat model · COMPLETE

**Delivered**

| File | Contents |
|---|---|
| `docs/security/implementation-audit.md` | Six-level classification of 33 components, evidence-backed |
| `docs/security/security-invariants.md` | 29 invariants across 5 families, each mapped to enforcement point + test |
| `docs/security/risk-register.md` | 24 risks scored; 5 Critical, 7 High |

**Headline finding:** nothing in the repository is above level 4, and only five
modules reach it. There was no program able to custody a token, no backend
process able to serve a request, and no frontend code able to reach a wallet.
Six new risks (R16–R21) were opened as a direct result of the file-by-file
inspection — the gap between documented and actual state was materially larger
than previous summaries implied.

---

## M2 — Smart contract · IN PROGRESS

### Written this milestone

| File | Lines | Purpose |
|---|---|---|
| `programs/phew-lock/src/lib.rs` | ~520 | 9 instructions, 5 account structs, 4 events |
| `programs/phew-lock/src/state.rs` | ~150 | `GlobalConfig`, `LockPosition`, `MintAllow`, tier fn |
| `programs/phew-lock/src/token22.rs` | ~110 | Extension allow-list + redeem-time revalidation |
| `programs/phew-lock/src/errors.rs` | ~55 | 20 typed errors |
| `Cargo.toml`, `Anchor.toml` | — | Workspace, anchor 0.31.2, mpl-core 0.12.1 |

### Instructions

| Instruction | Purpose | Admin-gated | Pausable |
|---|---|---|---|
| `initialize` | Create `GlobalConfig` | — (one-shot) | n/a |
| `set_lock_fee` | Within an immutable ceiling | ✅ | n/a |
| `set_creation_paused` | **Creation only** | ✅ | n/a |
| `set_max_positions` | Launch TVL guard | ✅ | n/a |
| `allow_mint` | Admit a reviewed mint | ✅ | n/a |
| `propose_authority` / `accept_authority` | Timelocked handover | ✅ | n/a |
| `create_token_lock` | Fee → transfer → position → Core mint, **atomic** | — | ✅ |
| **`redeem`** | Release principal to current asset owner | **none** | **never** |
| **`finalize_nft`** | Apply recorded disposition | **none, permissionless** | **never** |

### Security properties built in by construction

| Property | Mechanism | Invariant |
|---|---|---|
| One position per asset | PDA seeded `["position", asset]` — the address is the binding proof | SI-4.1 |
| Forged NFTs non-exploitable | A fake asset derives an uninitialised PDA holding nothing | SI-4.2 |
| **No admin can block redemption** | `Redeem` accounts contain **no config, no authority, no pause flag** | SI-3.4 |
| Metadata cannot block redemption | `redeem` performs **zero Core CPI**; collectible handled by separate `finalize_nft` | SI-2.4 |
| Principal honestly recorded | `amount_received` = vault balance **after** transfer, not amount sent | SI-2.1 |
| No re-entry window | Terminal status written **before** tokens move | SI-2.3 |
| Hostile mints rejected | `NEVER_ALLOWED` cannot be admitted even by admin override | SI-2.2 |
| Mint can't turn hostile post-lock | Extensions re-validated inside `redeem` | SI-2.2 |
| Fee can't become confiscation | `max_lock_fee_lamports` set at init, immutable | SI-5.2 |
| Authority handover is timelocked | `pending_authority` + `timelock_slot` | SI-5.3 |

### NOT yet done in M2

Stated plainly so nothing reads as finished:

- ⬜ **Does not compile yet** — first build in flight at time of writing
- ⬜ **Zero tests executed.** T1–T18 matrix unwritten
- ⬜ `finalize_nft` emits its event but does **not** yet perform the Core burn / attribute flip
- ⬜ Tier thresholds are a program constant, not per-collection from a registry
- ⬜ No `phew_registry`, no `phew_market`
- ⬜ Program ID is a placeholder; never deployed anywhere
- ⬜ Compute units unmeasured; the one-tx atomicity claim is **unproven**
- ⬜ PoC-1 runtime (R1) still open — `BaseAssetV1` deserialisation for plugin-bearing assets remains the largest unverified assumption

**M2 is not complete and must not be reported as complete until the T1–T18
matrix runs green on a local validator.**

---

## Environment

| Tool | Version | Note |
|---|---|---|
| rustc / cargo | 1.95.0 | ✅ |
| solana-cli (Agave) | 3.1.14 | ✅ |
| **solana-test-validator** | 3.1.14 | ✅ **works on Windows** — runtime testing unblocked |
| anchor-cli | 0.31.2 | Held deliberately; see C-2 below |
| node | 24.12.0 | Native TS type-stripping |
| **PostgreSQL** | — | ❌ **absent**, no Docker → R17 cannot be closed |

**C-2 decision (Anchor version):** staying on **0.31.2**. mpl-core 0.12.1
documents support for both 0.31.x and 0.32.x, and 0.31.2 already builds
against it. Anchor 1.x is **not** documented as mpl-core-compatible. Churning
the toolchain before the program has a single test buys nothing and costs a
re-verify. Revisit after M3.

---

## Blocked, with reasons

| Item | Blocked by | Consequence |
|---|---|---|
| R17 — verify `0002_hardening.sql` | No Postgres, no Docker on this machine | Partitioning, `positions_guard` trigger and the `INCLUDE` index remain **unexecuted**. The D2/D4 database guards may not exist at runtime. |
| M5 backend IO | M2 IDL | Apply layer has no event types to decode |
| M4 frontend | M2 + Next.js port (R18) | Wallet integration would wire buttons to instructions that do not exist |

---

## Standing rules observed this phase

- No UI work was performed.
- No feature was marked complete on the basis of compiling.
- No mock data was introduced anywhere in the program.
- Unsupported AMMs remain absent from the code entirely, not merely hidden.
