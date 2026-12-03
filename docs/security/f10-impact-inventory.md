# F-10 — complete account impact inventory, and the existing-state assessment

**Status: analysis only. Nothing changed, generated, deployed or migrated.**

Date: 2026-12-03 · Deliverables **3** and **4** of the owner direction of the
same date. Kept in one document because the second is only meaningful against
the first, but they are separated as **Part A** (what a program-ID change
moves) and **Part B** (whether anything depends on the current identity).

Root cause and the measured identity evidence:
[`program-identity.md`](program-identity.md) §1. The decision itself:
[`program-identity-decision.md`](program-identity-decision.md).

---

## Part A — every account in every instruction, classified

Enumerated from `programs/phew-lock/src/lib.rs:414-545`, not from memory. The
program has **10 instructions** and **three PDA families**:

```rust
// state.rs:167-169
pub const CONFIG_SEED:     &[u8] = b"config";
pub const POSITION_SEED:   &[u8] = b"position";
pub const MINT_ALLOW_SEED: &[u8] = b"mint_allow";
```

### A.1 The rule that decides every row

An address moves with the program ID **iff the program ID is one of its
derivation inputs**. That is exactly:

* a PDA of this program — `find_program_address(seeds, program_id)`;
* anything *derived from* such a PDA — which is why the vault moves, since it
  is an ATA whose authority seed is the `position` PDA;
* accounts the loader derives from the program ID — the program account itself
  and its `ProgramData`.

Nothing else. A keypair address, an external program's fixed address and a
user's own ATA are all independent of our program ID.

### A.2 Addresses that MOVE

| Address | Derivation | Appears in |
|---|---|---|
| `config` | `["config"] + program_id` | all 10 instructions except `redeem` and `finalize_nft` |
| `position` | `["position", asset] + program_id` | `create_token_lock`, `redeem`, `finalize_nft` |
| `mint_allow` | `["mint_allow", mint] + program_id` | `allow_mint`, `create_token_lock` (optional) |
| **`vault`** | `ATA(owner = position, mint, token_program)` — **moves because `position` moves** | `create_token_lock`, `redeem` |
| the program account | the declared ID itself | — |
| `ProgramData` | `[program_id] + BPFLoaderUpgradeab1e…` | created by a real loader deploy; does not exist today |
| the IDL account | Anchor derives it from the program ID (`idl-build` is enabled, `Cargo.toml:17`) | tooling only |

Four PDA/derived addresses, plus three loader- and tooling-level addresses.
**The vault is the financially significant one**: it holds user principal, and
it moves even though no seed of it mentions the program ID.

### A.3 Addresses that DO NOT move

| Address | Why it is independent |
|---|---|
| `asset` | a fresh keypair, signed at creation |
| **`collection`** | a keypair — **but see §A.5, its authority breaks** |
| `mint` | external, user- or admin-supplied |
| `depositor_ata`, `claimant_ata` | ATAs of a *user* wallet, not of a PDA |
| `treasury` | stored in `config.treasury`, address-constrained |
| `authority`, `next_authority`, `depositor`, `claimant`, `cranker` | signers; wallets |
| `mpl_core_program` | `address = mpl_core::ID`, fixed |
| `token_program`, `associated_token_program`, `system_program` | fixed |

### A.4 What is byte-identical across any identity change

This is the reason the migration is mechanical rather than semantic, and it is
worth stating precisely so no one plans a data migration that is not needed:

| Thing | Derivation | Moves? |
|---|---|---|
| Instruction discriminators | `sha256("global:<handler>")[..8]` | **No** |
| Account discriminators | `sha256("account:<Name>")[..8]` | **No** |
| `GlobalConfig` / `LockPosition` / `MintAllow` layouts | `#[account]` + `InitSpace` | **No** |
| Error codes (6000–6022) | `#[error_code]` ordering | **No** |
| Event layouts | `#[event]` | **No** |

None of these takes the program ID as an input. So **no account data needs
rewriting** — the accounts simply live at different addresses, and since no
account exists yet (Part B), nothing needs moving at all.

There is **no event-authority PDA**: the program uses `emit!`, not
`emit_cpi!` (verified — no occurrence of either `emit_cpi` or
`event_authority` in `programs/`). Anchor's CPI-event mechanism would have
added a fourth PDA family; it does not apply here.

### A.5 The collection — not a PDA, and still broken by the change

Recorded in full at [`program-identity.md`](program-identity.md) §1.2b. In
summary, because it is the one row in §A.3 that is misleading on its own:

The collection's *address* is a keypair and does not move. Its mpl-core
**update authority is the `config` PDA**, which does. Nothing pins the
collection in configuration — `create_token_lock` takes it as an
`UncheckedAccount` with no address constraint (`lib.rs:468-470`), and
`GlobalConfig` has no `collection` field. Being under the `config` PDA's
authority is the *only* thing that makes a collection the protocol's, which is
what probe `s10` measured (four mint attempts, admin and stranger, all
`Custom(26)`).

So a collection created under the old identity is **permanently orphaned**: its
update authority is a PDA of a program that cannot be deployed, so no new
position can be minted into it and its authority can never be reassigned. No
party can repair this, the owner included.

### A.6 Client and configuration surface

| Surface | Hard-coded today? | Action |
|---|---|---|
| `programs/phew-lock/src/lib.rs:39` | **yes** — `declare_id!` | **the only load-bearing change** |
| `Anchor.toml` `[programs.localnet]` | yes | change with it |
| `tests/integration/src/lib.rs` `LOCK_ID` | yes | change |
| `tests/validator/src/enc.rs` `LOCK_ID` | yes (duplicated by design, R26) | change |
| `tests/integration/tests/smoke.rs` | yes — asserts the loaded id | change |
| `tests/integration/tests/protocol.rs` | yes — asserts the loaded id | change |
| `tests/validator/src/rpc.rs:454-461` | yes — **fake log fixtures in a unit test** | cosmetic; change so the fixture does not read as real output |
| `tests/validator/src/lib.rs:18` | yes — a doc-comment example command | cosmetic |
| `.github/workflows/verify.yml` | yes — 3 sites (`--bpf-program`, the `solana program show` loop, the byte comparison) | change |
| **`backend/src/`** | **no** — `programId` is a constructor argument; no literal anywhere | **no change; preserve this pattern** |
| frontend | does not exist (R18) | — |

**Eight Rust/TOML sites, three CI sites, zero backend sites.** The backend is
already correct: the program ID belongs in configuration. The four Rust
constants are the drift risk, and §4.6 of `program-identity.md` records the
recommendation to collapse them to one source with the migration.

---

## Part B — does any existing state or user money depend on the current identity?

### B.1 The answer

**No. Nothing is deployed on any cluster, and no user funds exist anywhere.**

### B.2 How that was established

| Check | Result |
|---|---|
| Any non-local cluster configured? | **No.** `Anchor.toml` is `cluster = "Localnet"`. A repository-wide search for `devnet`, `mainnet-beta`, `api.mainnet`, `api.devnet` across `*.toml`, `*.ts`, `*.rs`, `*.yml`, `*.json` returns **one** hit: `tests/validator/src/rpc.rs:444`, a negative assertion that `Rpc::parse` **rejects** a mainnet URL. |
| Any deployment ever performed? | **No**, and it is not possible: F-10 means the artifact cannot be deployed at its declared address, and both harnesses install it without the loader (LiteSVM `add_program`, validator `--bpf-program` genesis preload). |
| `ProgramData` account | does not exist — only a genuine upgradeable-loader deploy creates one. |
| Positions on chain | none. Every position in evidence is created inside a test run and discarded with it. |
| Collections on chain | none outside test harnesses, where one is created per run. |
| Vault balances | the figures throughout the security evidence (250,000, 400,000, 500,000 …) are LiteSVM and validator-harness amounts, not user money. |
| Upgrade authority | none, because there is no deployed program to hold one. This is why D2 cannot be configured — see [`d2-option-c-review.md`](d2-option-c-review.md) §2. |

### B.3 What this means for the decision

The entire migration cost of F-10 is **a rebuild, a re-baseline and a
re-run of the suites.** There is no state to migrate, no user to notify, no
vault to drain and refill, and no orphaning to repair, because there is nothing
yet to orphan.

That is a statement about **today**, and it is perishable. The cost becomes
unbounded at a specific, identifiable moment — not gradually:

| Event | What F-10 costs after it |
|---|---|
| A collection is created on a real cluster | that collection is dead; a new one must be created, and any asset already minted into the old one is stranded in a collection nothing can mint to or re-authorise |
| One position is created on a real cluster | that user's vault address is unreachable by any future program; **their principal is unrecoverable** |
| The upgrade authority is moved to a Squads vault | the vault governs an address that must change, so the governance has to be torn down and rebuilt — which is why the direction of 2026-12-03 forbids creating it first |
| An audit is commissioned | the report covers bytes guaranteed to be replaced |

### B.4 The one thing that is NOT free, even today

The artifact hash. `54084ac6…` is the current build; `ad9ffb02…` is the
approved baseline. Changing `declare_id!` changes the bytes, so the identity
migration **necessarily** produces a third hash and requires a re-baseline with
written justification. That is not a side effect to be minimised — it is the
artifact gate doing its job, and the rebuild must be allowed to fail
`scripts/check-artifact.sh` on the way through.

`54084ac6…` remains the immutable baseline for comparison, unrelabelled, as
the direction requires.

---

## Evidence levels

| Claim | Level | Basis |
|---|---|---|
| The declared ID is the one compiled into the artifact | **A** (measured) | `scripts/measure-program-id.py`, 1 occurrence at `0x605d8`; the deployable key's bytes absent |
| The declared ID is on the ed25519 curve | **A** (measured) | same script; four controls |
| Deploying at the build key yields error 4100 | **D** (reasoned from pinned source, confirmed against the binary) | `anchor-syn-0.31.3/src/codegen/program/entry.rs:46-52`; **not** executed — executing it requires the deployment F-10 blocks |
| All four PDA families move | **A** | derivations in `program-identity-decision.md` §2.5, cross-checked against the value the running program prints in R1-15 |
| Nothing can mint into the production collection but `create_token_lock` | **C** | probe `s10`, 4 attempts, all `Custom(26)` |
| No deployment and no user funds exist | **A** | repository and configuration search, §B.2 |
| Discriminators and layouts are unaffected | **D** | Anchor codegen derivation; no test exercises two program IDs side by side |
