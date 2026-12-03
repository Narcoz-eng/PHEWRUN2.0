# Financial Invariant Register

Sixteen invariants, each with a formal statement, the instruction and accounts
that carry it, the mechanism that enforces it, the adversarial test that tries
to break it, the execution evidence, and the assumptions that remain
unresolved.

**I16 — unrestricted NFT transferability in every lifecycle state — is a
product invariant set by the owner on 2026-12-02**, and it carries the only
identified, unfixed conflict in this register. Its full specification is
[`nft-lifecycle-and-transferability.md`](nft-lifecycle-and-transferability.md).

**This register was built by mapping the existing 85 LiteSVM tests, 53
validator scenarios and 341 backend tests onto the invariants, and then asking
which invariants had no test.** Two did. Both are now tested (I1, I11), and
the gaps are recorded below rather than quietly filled, because *what was
untested* is the more useful fact.

Date: 2026-12-03 · branch `security/closure-phase`
Artifact `ad9ffb02982d07d5c108e4dd2e5aebd3959c4b36699ff7023f15c7a87bdaef1f`
Evidence levels: **C** LiteSVM (real mpl-core binary, in-process SVM) ·
**D/F** real `solana-test-validator` over JSON-RPC, genesis-preloaded program ·
**A** local · **B** Linux CI. Level **E** (genuine loader deployment) has never
been attempted and is blocked by F-10.

---

## 0. How to read the enforcement column

Three mechanisms recur, and they are not equally strong:

| | |
|---|---|
| **Structural** | the illegal state has no address. `["position", asset]` means a forged asset derives an *uninitialised* PDA, so substitution is not "checked and rejected" — there is nothing there to attack. Strongest, because a refactor cannot forget to check it. |
| **Checked** | an explicit `require!`. Correct while the line exists. A refactor can delete it, so each one needs a test that fails when it is gone. |
| **Absent by construction** | the capability is not in the instruction at all. `redeem` takes no config account and no admin signer, so there is nothing to pause and nobody to ask. Strong, but invisible — only an account-list test can prove it stayed absent. |

---

## I1 — Exactly one authoritative position per asset

**Formal.** For every Core asset `A`, there is at most one initialised
`LockPosition` account, and its address is `PDA(["position", A])`.

| | |
|---|---|
| **Instruction / accounts** | `create_token_lock` · `position` (`init`, `seeds = [POSITION_SEED, asset.key()]`), `asset` (signer) |
| **Enforcement** | **Structural + checked.** The seed is the asset pubkey, so the mapping is injective by construction; Anchor `init` (not `init_if_needed`) fails if the account already exists; `CreateV2` requires the asset account not to exist. Three independent reasons a second position cannot be created. |
| **Adversarial test** | `a20_one_asset_can_back_only_one_position` — relocks the **same asset keypair** with *different* terms (900,000 / 86,400s against a live 400,000 / 0s position), then a control with a fresh asset. |
| **Evidence** | **C, executed 2026-12-02.** `InstructionError(0, Custom(0))`. Par, maturity, status, vault and depositor balance all verified unchanged; the control's fresh asset got its own distinct PDA. |
| **GAP CLOSED** | **this invariant had no test before 2026-12-02.** It was argued structurally and never measured — and `init` vs `init_if_needed` is a one-word difference a refactor could make silently. An argument is not a test. |
| **Unresolved** | the refusal surfaces as mpl-core `Custom(0)` (asset already exists) rather than Anchor's own "account already in use", because Core's `CreateV2` is reached first. If the CPI order ever changes, the error code changes; the test asserts refusal and inertness rather than the specific code, deliberately. |

---

## I2 — A position is bound to the correct NFT, mint, vault and collection

**Formal.** For an initialised position `P`: `P.asset` is the seed of `P`'s own
address; `P.token_mint` is the mint `redeem` pays in; the vault is
`ATA(P, P.token_mint, P.token_program)`; and `P.collection` is the asset's
update authority.

| | |
|---|---|
| **Instruction / accounts** | `redeem` · `position`, `asset`, `mint` (`address = position.token_mint`), `vault` (`associated_token::{mint, authority = position, token_program}`) |
| **Enforcement** | **Structural** for position↔asset and vault; **checked** for mint (`address =`), token program (`require_keys_eq!`) and collection (`UpdateAuthority::Collection(c) == p.collection`, and `AssetHasNoCollection` otherwise). |
| **Adversarial test** | `f11_crossed_asset_and_position_are_refused`, `r1_10_asset_a_with_position_b_is_refused`, `a3_a_mint_that_is_not_the_positions_mint_is_refused`, `a2_another_positions_vault_cannot_be_drained`, `a4_wrong_position_pda_rejected`, `a5_wrong_vault_authority_rejected`, `a7_wrong_token_mint_rejected`, `a2_wrong_collection_is_unreachable_by_construction`, `a6_an_account_that_is_not_a_core_asset_is_refused`, `a8_a_fake_mpl_core_program_is_refused` |
| **Evidence** | **C and F, executed.** Level F in run #18 (`rpc_adversarial` 13/13, `rpc_core_plugins` 13/13). Crossed accounts give `Custom(2006)` `ConstraintSeeds`; a forged asset gives `BorshIoError` / an uninitialised position. |
| **Unresolved** | none identified. This is the best-covered invariant in the register. |

---

## I3 — No position can redeem more than once

**Formal.** The sum of all tokens leaving a position's vault, over the account's
whole lifetime, is exactly `amount_received`, once.

| | |
|---|---|
| **Instruction / accounts** | `redeem` · `require!(!p.is_redeemed(), AlreadyRedeemed)`; terminal state written **before** the transfer CPI |
| **Enforcement** | **Checked**, plus an ordering property: `stored_status = Redeemed` is written before value moves, so no re-entry can observe an ACTIVE position with an in-flight payout. `StoredStatus` has no transition back to `Active` in any instruction. |
| **Adversarial test** | `a15_duplicate_redemption_rejected`, `a16_two_redemptions_in_one_transaction_rolls_back_entirely`, `f8`, `f13`, `r1_8`, `r1_13`, `v8_v9_duplicate_redemption_and_replay_are_different_rejections`, `c1`/`c2`/`c3` (2 and 4 simultaneous redemptions, and two different claimants racing), `c0`–`c7` at level C |
| **Evidence** | **C and F, executed.** Run #18 `rpc_concurrency` 3/3 in 21.34s against a real banking stage. `Custom(6005)`. v8_v9 separates a *program* rejection from the runtime's own signature dedup — a distinction that matters, because only one of them is the program's doing. |
| **Unresolved** | none identified. |

---

## I4 — Only the legitimate current owner can redeem

**Formal.** `redeem` succeeds only if `asset.owner == claimant` at the moment
of execution, read from the Core account and not from any cached or indexed
copy.

| | |
|---|---|
| **Instruction / accounts** | `redeem` · `require_keys_eq!(ctx.accounts.asset.owner, ctx.accounts.claimant.key(), NotAssetOwner)`; `claimant: Signer`; `claimant_ata.owner == claimant` |
| **Enforcement** | **Checked**, against live on-chain state. `asset` is `Account<BaseAssetV1>`, so Anchor enforces `owner == mpl_core::ID` and the Asset discriminator before the field is read — a hand-rolled fake does not deserialise. |
| **Adversarial test** | `v3_v4_v5_transfer_then_only_the_new_owner_can_redeem`, `f7`, `r1_7`, `a1_fake_core_asset_fails_closed`, `t_redeem_against_forged_asset_fails_closed`, `a5_a_destination_owned_by_someone_else_is_refused` |
| **Evidence** | **C and F, executed.** Run #18 `rpc_lifecycle` 7/7, `rpc_core_plugins` 13/13. |
| **Unresolved** | **the claimant need not be the owner's *delegate*-free self.** A marketplace listing grants a delegate without transferring ownership, so a listed position is still redeemable by its owner — this is **R13**, an accepted-pending-approval risk, not a defect. Fixing it would let any delegate lock a user out of their own funds, violating SI-3.4. |

---

## I5 — A former owner cannot redeem after transfer

**Formal.** Once `asset.owner` changes from `X` to `Y`, no transaction signed by
`X` can move the vault.

| | |
|---|---|
| **Instruction / accounts** | as I4; the check is a live read, so there is no stale-owner window |
| **Adversarial test** | `f7_transfer_of_a_plugin_bearing_asset_moves_the_claim` — asserts the former owner gets `6000` **and** the new owner is paid; `r1_7`; `v3_v4_v5` |
| **Evidence** | **C and F, executed.** `Custom(6000)` `NotAssetOwner` for the former owner; full par to the new owner. |
| **Unresolved** | none identified. |

---

## I6 — Transfer changes neither maturity nor principal

**Formal.** `P.unlock_ts`, `P.amount_received`, `P.created_ts`,
`P.financial_tier`, `P.asset`, `P.token_mint` and `P.original_depositor` are
written exactly once, in `create_token_lock`, and by no other instruction.

| | |
|---|---|
| **Instruction / accounts** | **no instruction writes them after creation.** Verified by reading every handler in `programs/phew-lock/src/lib.rs`: only `redeem` mutates a position, and it writes only `stored_status`, `disposition`, `redeemed_ts`, `redeemed_amount`. |
| **Enforcement** | **Absent by construction.** There is no setter. |
| **Adversarial test** | `f7` and `r1_7` assert `amount_received` and status across a transfer; `f7_fee_cannot_be_raised_on_an_accepted_position` asserts par survives a hostile mint change; `a20` asserts a second `create_token_lock` cannot overwrite par or maturity |
| **Evidence** | **C and F, executed.** |
| **Unresolved** | the guarantee rests on *source inspection* plus the absence of a setter, not on a test that enumerates writers. A property-style test asserting the whole position struct is byte-identical across every non-redeem instruction does not exist. Low risk, non-zero. |

---

## I7 — Locked principal cannot leave by any other route

**Formal.** The only instruction that can move tokens out of a position's vault
is `redeem`, and it can only move them to the current asset owner's ATA.

**What I7 must NOT be.** This invariant is about the *route* to the vault, never
about who may hold the NFT. **Vault protection must not be obtained by
restricting transfers**, and it is not: the vault is safe because its authority
is the position PDA, which only this program can sign for and only `redeem`
constructs. Unrestricted transferability is itself an invariant — **I16** — and
the two are independent by construction.

`t6_an_unauthorized_withdrawal_is_impossible_regardless_of_who_owns_the_nft`
is built to make that independence measurable: the signer is the **legitimate
current owner of a matured position**, so its refusal cannot be dismissed as
"they were not entitled", and the same signer then redeems successfully in the
same test. The refusal is about the route, not the person.

| | |
|---|---|
| **Instruction / accounts** | the vault's authority is the position PDA. A PDA signature requires `seeds = [POSITION_SEED, asset, bump]`, which only this program can produce, and only `redeem` builds it. |
| **Enforcement** | **Structural** (nobody else can sign for the vault) + **absent by construction** (no other handler constructs the seeds). The program's full instruction set is `initialize`, `set_lock_fee`, `set_creation_paused`, `set_max_positions`, `allow_mint`, `propose_authority`, `accept_authority`, `create_token_lock`, `redeem`, `finalize_nft` — ten, of which only `redeem` takes `vault` as writable. |
| **Adversarial test** | `a2_another_positions_vault_cannot_be_drained`, `a5_wrong_vault_authority_rejected`, `t_redeem_account_list_contains_no_admin_gate`, `a13_redeem_takes_no_admin_account_so_there_is_nothing_to_pause`, and at level F **`t6`** — a direct `TransferChecked` out of the vault signed by the NFT's legitimate owner |
| **Evidence** | **C executed; F executed for `a2`/`a5`/`a13`, `t6` written and not yet run.** |
| **Unresolved** | **no test enumerates the IDL and asserts that exactly one instruction takes the vault as a writable account.** The claim is currently maintained by reading the source. A new instruction added later with vault access would not fail any existing test. This is the weakest evidence in the register for a strong claim, and it is worth closing. |

---

## I8 — Failed operations change no financial state

**Formal.** For any transaction that does not succeed, vault balance, claimant
ATA balance, position struct and asset account are all byte-identical to their
pre-transaction values.

| | |
|---|---|
| **Enforcement** | Solana transaction atomicity, **plus** the deliberate absence of any Core CPI in `redeem`: a metadata failure must never be able to revert a withdrawal. The collectible is handled by `finalize_nft`, which is permissionless, idempotent and cosmetic. |
| **Adversarial test** | `f12_a_failed_redemption_changes_no_state_at_all` (vault, ATA, **asset byte length**, owner, and the full position struct), `r1_12`, `a10_a_failed_lock_leaves_no_position_no_nft_and_no_debit`, `a16`/`f13`/`r1_13` (two redemptions in one transaction), and `rejected_and_inert()` — a helper applied to **every** case in `adversarial.rs`, so "it was rejected" is always backed by "and nothing moved" |
| **Evidence** | **C and F, executed.** Level F matters specifically here: `f13`'s rollback is a real transaction rollback on a real banking stage, not a VM rewind. |
| **Unresolved** | none identified. |

---

## I9 — Vault balance and recorded liability stay consistent

**Formal.** `P.amount_received` equals the number of base units the vault
actually received, not the number the depositor was debited.

| | |
|---|---|
| **Instruction / accounts** | `create_token_lock` · `vault.reload()` then `vault.amount.checked_sub(before)`, with `require!(received > 0, NothingReceived)` |
| **Enforcement** | **Checked**, and measured post-transfer. This is the only honest par for a transfer-fee mint, which delivers less than the sender is debited. |
| **Adversarial test** | `f6_immutable_zero_fee_is_accepted_and_delivers_par_exactly`, `f4`/`f5` (non-zero fee refused), `f1`/`f2`/`f3` (mutable fee authority refused), `t3`/`t6`/`t7` at level F |
| **Evidence** | **C and F, executed.** Run #18 `rpc_token2022` 10/10. Backend: the reconciler raises `VAULT_SHORTFALL` on drift and it is `ALERT_ONLY` — never auto-repaired. |
| **Unresolved** | the reconciler that would detect post-hoc drift is **implemented but not deployed or scheduled** (O-2a, O-2d). The detection logic has 13 + 28 + 26 executed tests; nothing runs it against a live cluster. |

---

## I10 — No authority can change ownership, maturity, principal or eligibility

**Formal.** No value in `GlobalConfig`, and no signature by `config.authority`,
can affect whether or how much an unlocked position pays out.

| | |
|---|---|
| **Instruction / accounts** | `redeem` takes **no config account and no admin signer**. Its seven accounts are position, asset, claimant, mint, vault, claimant_ata, token_program. |
| **Enforcement** | **Absent by construction.** `creation_paused`, `lock_fee_lamports`, `max_positions` and `max_lock_seconds` gate `create_*` only. |
| **Adversarial test** | `t_creation_pause_has_no_redemption_counterpart`, `a17_creation_paused_does_not_gate_redemption`, `t_redeem_account_list_contains_no_admin_gate`, `a13` at level F, `t_set_lock_fee_requires_authority`, `t_authority_cannot_exceed_immutable_fee_ceiling`, `t_authority_transfer_is_timelocked`, `t_unproposed_party_cannot_accept_authority`, plus `f9`/`r1_16`–`r1_19` (no permanent delegate can be attached, by owner **or** stranger) |
| **Evidence** | **C and F, executed.** `a17` pauses creation and then redeems successfully in the same test, which is the only way to prove a negative here. |
| **Unresolved** | **D2 is undecided.** The upgrade authority can replace the program, which supersedes every invariant in this register. That is not a defect, it is the nature of an upgradeable program, and it is why D2 is an owner decision. Until D2 is signed, the default outcome is the worst one: the deploying wallet silently becomes a single-EOA upgrade authority. |

---

## I11 — A redeemed position cannot be restored or duplicated

**Formal.** Once `P.stored_status == Redeemed`, no transaction by any signer —
including a **new** owner acquiring the NFT afterwards — can move value or
return the position to `Active`.

| | |
|---|---|
| **Instruction / accounts** | `redeem` · the `is_redeemed` check precedes the owner check; `finalize_nft` requires `is_redeemed()` and is cosmetic |
| **Enforcement** | **Checked** + monotonic enum (no handler writes `Active` after `Redeemed`) |
| **Adversarial test** | `a19_a_redeemed_position_cannot_be_redeemed_again_by_a_new_owner` |
| **Evidence** | **C, executed 2026-12-02.** The NFT transfer **succeeds** (it must — `redeem` does no Core CPI, so nothing marks the asset spent); the buyer is the verified current owner; redemption is refused with `Custom(6005)` `AlreadyRedeemed`, **not** `6000` `NotAssetOwner`; the buyer is paid 0; and total payout across both owners is exactly par, once. |
| **GAP CLOSED** | **this case had no test before 2026-12-02.** Every prior double-redemption test replayed against the *same* claimant. Nothing covered selling the NFT after emptying it — which is not hypothetical: it is the precise mechanic of **R13**. |
| **Why the error code is the finding** | `6005` means the program refused *because the position is spent*. `6000` would mean it refused for the wrong reason and would also refuse a legitimate first redemption by a buyer. A buyer-facing UI must surface "already redeemed", and only `6005` lets it. |
| **Unresolved** | the on-chain asset carries no indication it is spent, because `finalize_nft` is **event-only** — its Core effects are unimplemented (O-15). So a buyer's only protection is off-chain: `/verify/:asset`. That is R13's residual risk, and it is unowned until D4 is signed. |

---

## I12 — Crossed accounts are rejected

Covered by **I2**; listed separately because the brief asks for it. Tests
`f11`, `r1_10`, `a2`, `a4`, `a5`, `a3`, `a7`. **C and F, executed.**

---

## I13 — Token semantics cannot silently corrupt accounting

**Formal.** No mint extension, decimal configuration or transfer behaviour can
cause a payout that differs from `amount_received`, or a lock whose par is
unknowable.

| | |
|---|---|
| **Instruction / accounts** | `create_token_lock` · `token22::validate_mint`; `redeem` · `token22::validate_redeemable`; both transfers are `transfer_checked` with `mint.decimals` |
| **Enforcement** | **Checked**, with an allow-list posture: an unknown extension is refused rather than assumed harmless. `validate_redeemable` re-checks at redemption because a mint can turn hostile after the lock was created. |
| **Adversarial test** | `token2022.rs` 13 (transfer hook, permanent delegate, non-transferable, mint-close authority, pausable, confidential transfer all refused; interest-bearing, metadata pointer, scaled UI amount, plain accepted), `transferfee.rs` 7, `freeze.rs` 5, and at level F `rpc_token2022` 10 incl. `t9` as the negative control and `t10` (the admin override cannot admit a never-allowed extension) |
| **Evidence** | **C and F, executed.** Run #18 `rpc_token2022` 10/10 in 51.15s. |
| **Unresolved** | **O-9: `mint_authority` is unconstrained**, so supply can be inflated after a lock. This is accepted-pending-approval, not a defect: the guarantee is explicitly a *token-count* guarantee, and requiring `mint_authority == None` would exclude almost the entire addressable market. No position can be drained; every position can be diluted. |

---

## I14 — Art, rarity, royalties and metadata never change financial rights

**Formal.** Nothing in the Core asset's plugins, attributes, URI or collection
metadata can change who may redeem, when, or how much.

| | |
|---|---|
| **Instruction / accounts** | `redeem` contains **no Core CPI** and reads only `asset.owner` and `asset.update_authority`. The URI is empty at creation and "set at reveal; never blocks redemption". `Plugin::Attributes` is created with `PluginAuthority::UpdateAuthority`, so a holder cannot rewrite their own status. |
| **Enforcement** | **Absent by construction** + **structural** (the attribute authority is the collection, whose update authority is the `config` PDA). |
| **Adversarial test** | `a18_metadata_state_cannot_block_a_valid_redemption`, `f4_a_frozen_asset_cannot_transfer_but_can_still_be_redeemed` with `f5` as the control, `f6` (freeze→thaw), `r1_11_an_unauthorized_party_cannot_add_a_plugin`, `f2`/`r1_15` (the update-authority chain ends at a PDA) |
| **Evidence** | **C and F, executed.** `f4` is the sharpest: a frozen NFT cannot transfer, and still redeems 200,000/200,000 on a real validator. |
| **Unresolved** | **13 of mpl-core's 19 `Plugin` variants are untested**, including `Royalties` (0) and `UpdateDelegate` (4), and all 4 external plugin adapters (R1-c: Oracle, AppData, LinkedAppData, DataSection). An Oracle adapter can reject lifecycle events, which is the Core-side analogue of a Token-2022 transfer hook. The structural argument (`f2`) covers the update-authority-class variants but is **measured only for the three permanent delegates**. See `r1-core-plugins-report.md` §4.1. |

---

## I15 — Backend and indexer state cannot override on-chain state

**Formal.** No database row, API response or worker action can change what the
program will pay, or authorise a payout.

| | |
|---|---|
| **Component** | `backend/src/modules/reconcile/*`; the program takes no backend input of any kind |
| **Enforcement** | **Absent by construction** on-chain — the program has no oracle, no admin payout path and no off-chain input. In the backend, every custody divergence code is declared `ALERT_ONLY` by the comparator, and `planRepairs` **throws** on a financial repair rather than skipping it. |
| **Adversarial test** | `reconcile.test.ts`: "custody divergence is an alarm, never a repair", "every custody code is declared ALERT_ONLY by the comparator", "a custody alert is recorded and, when configured, stops repairs", "the reader exposes no way to write to the chain", "a repair whose row moved under it is skipped, not clobbered", "an undecodable account is quarantined and the sweep continues". Database: `findings-db.test.ts` 28, `escalation-db.test.ts` 26, both as real `NOSUPERUSER`/`NOBYPASSRLS` roles. |
| **Evidence** | **A and B, executed.** 333 node:test, 0 failures; run #18 `database` green. |
| **Unresolved** | **RES-2: the lifecycle records *who* acted but does not verify they were *entitled* to.** Attribution is not authorisation. Blocked on O-2g. Also O-2a/O-2d: the runner and scheduler are not built, so the detection logic has never run against a live cluster. |

---

## I16 — Unrestricted NFT transferability, in every lifecycle state

**Formal.** For every position, in every state — **active and locked**,
**matured and unredeemed**, and **already redeemed** — the Core asset is
transferable by its current owner through an ordinary `TransferV1`, with no
protocol approval, no allow-list and no lifecycle condition. A transfer changes
`asset.owner` and **nothing else**.

**This is a product invariant set by the owner**, not a derived property, and it
must never be traded away to obtain vault security. Full specification:
[`nft-lifecycle-and-transferability.md`](nft-lifecycle-and-transferability.md).

| | |
|---|---|
| **Instruction / accounts** | **none.** A sale is a plain mpl-core `TransferV1`; this program does not appear in its account list. |
| **Enforcement** | **Absent by construction, twice over.** (1) `create_token_lock` attaches exactly one plugin, `Plugin::Attributes` — no `FreezeDelegate`, no `PermanentFreezeDelegate`, no `PermanentTransferDelegate`. (2) `redeem` performs **no Core CPI at all**, so redemption cannot freeze, burn or alter the asset. The protocol never takes the power to restrict a transfer, so it cannot lose it by accident. |
| **Adversarial test** | `l2` (sell while locked, 86,400 s, `unlock_ts` asserted unchanged), `a19` and `a21` (sell after redemption; `a21` is five hops), `r1_7`, `f7`, `v3_v4_v5`, and the dedicated level-F suite `t1`–`t6` |
| **Evidence** | **C executed**, incl. `a21`: five real `TransferV1` hops on a redeemed position, five `6005` refusals, zero paid, terms never drifted. **F executed** for states 1-partial and 2 (`v3_v4_v5`, `f7` in run #18). **F for the dedicated suite: written, NOT executed.** |
| **The refusal code is part of the invariant** | the buyer of a redeemed position must be refused `6005` `AlreadyRedeemed`, never `6000` `NotAssetOwner` — the buyer *is* the owner, and `6000` would be false. The program's ordering guarantees it: the `is_redeemed` check precedes the owner check. |
| **CONFLICT, identified and NOT fixed** | **`Disposition::Burn`.** `redeem` stores a claimant-chosen disposition and `finalize_nft` — which is **permissionless** — would act on it. Its Core effects are unimplemented (O-15), which is the only reason the invariant currently holds. If built as designed, a redeemed NFT would be burned, making state 3 impossible; worse, **any stranger could land the burn on a later buyer's asset**, executing a predecessor's choice on property that buyer now owns. Every position redeemed so far stores `Burn` — `rpc_lifecycle.rs:199` asserts `disposition == Some(0)` today. The smallest correction and the Metaplex authority analysis are in §3 of the specification. **Needs owner approval; not applied.** |
| **Unresolved** | the conflict above. Also: an **owner** may attach `FreezeDelegate` to their own asset and block their own transfers (`f3`, `f4`) — their choice, not a protocol restriction, and such an asset **is still redeemable**, measured on a real validator. And a third-party external plugin adapter (R1-c, untested) could impose a restriction this protocol cannot prevent. |

---

## LP positions

`ProductKind` declares `LpCpmm` and `LpClmm`, and **no instruction creates
either.** Every position the program can produce is `ProductKind::TokenLock`,
set unconditionally in `create_token_lock`.

**No LP functionality is implemented, and no invariant above has been extended
to it.** When LP products are built, at minimum I2, I6, I9 and I13 need
restatement, because an LP position's "principal" is a pair of balances in a
pool whose composition changes without any transaction of ours — so
`amount_received` stops being a sufficient description of the liability. That is
a design problem, not a test gap, and it is out of scope here.

---

## Summary

| | Count |
|---|---|
| Invariants with **structural** enforcement | I1, I2, I7, I14 |
| Invariants enforced by an explicit check | I2, I3, I4, I5, I9, I11, I13 |
| Invariants enforced by **absence** of a capability | I6, I7, I10, I14, I15 |
| Invariants with level-**F** execution evidence | I2, I3, I4, I5, I6, I8, I9, I10, I12, I13, I14, I16 (partial) |
| Invariants with level-**C** evidence only | **I1, I11** (both added 2026-12-02) |
| Invariants with **no** adversarial test | **none** |
| Invariants with a recorded unresolved assumption | I1, I4, I6, I7, I9, I10, I11, I13, I14, I15, **I16** |
| Invariants with an **identified, unfixed conflict** | **I16** — `Disposition::Burn`, needs owner approval |

**Two invariants had no test at all before this register was written**, and
neither needed a crafted transaction to reach — I11's case is an ordinary
secondary-market sale. That is the register's main finding: the suite was dense
where it had been attacked before and thin where nobody had looked.

**The weakest link is I7.** The claim "only `redeem` can move the vault" is
strong, load-bearing, and currently maintained by reading the source. A test
that enumerates the IDL and asserts exactly one instruction takes the vault as
writable would close it, and should be written before an external audit. `t6`
narrows the gap by attacking the vault as the NFT's legitimate owner, but it
tests one route, not the absence of all others.

**The one identified conflict is I16's.** `Disposition::Burn` is recorded on
every redeemed position today and would, if implemented as the source comment
describes, let any stranger burn a later buyer's asset. It is latent only
because `finalize_nft` does nothing on chain yet. That makes it a decision to
take now rather than a defect to fix later, and
[`nft-lifecycle-and-transferability.md`](nft-lifecycle-and-transferability.md)
§3 sets out the smallest correction.

Nothing here supports a claim that Phew Run is secure, production-ready or
audit-ready. F-10 remains a blocker, D1–D5 remain unsigned, and level E and
level G evidence do not exist.
