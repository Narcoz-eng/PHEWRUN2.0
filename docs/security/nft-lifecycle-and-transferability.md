# NFT Lifecycle, Transferability and Marketplace Compatibility

**Unrestricted NFT transferability throughout the entire lifecycle is a product
invariant** (owner requirement, 2026-12-02). It is not an optional feature, and
it must never be traded away to obtain vault security.

This document records four things that are routinely conflated, the measured
behaviour in each of the three lifecycle states, **one real architectural
conflict that would break the requirement if built as currently designed**, and
what marketplaces can rely on.

Date: 2026-12-03 · branch `security/closure-phase`
Artifact `ad9ffb02982d07d5c108e4dd2e5aebd3959c4b36699ff7023f15c7a87bdaef1f`

---

## 1. Four separate concerns

| Concern | Authoritative source | Changed by an NFT transfer? |
|---|---|---|
| **NFT transferability** | mpl-core, and the asset's own plugins | **No.** This protocol never restricts it, in any state. |
| **Position ownership** | `asset.owner`, read **live** by `redeem` | **Yes.** That is what a transfer is for. |
| **Principal custody** | the vault ATA, whose authority is the `["position", asset]` PDA | **No.** |
| **Redemption eligibility** | `position.stored_status` and `position.unlock_ts` | **No.** |

A sale therefore moves the claim and changes nothing else. The seller loses the
right to redeem the instant ownership moves on chain; the buyer acquires
**exactly the terms that already existed**, never better ones.

`original_depositor` is recorded on the position and is **history, not
authority**. No instruction reads it to decide anything.

### Why the protocol could not restrict a transfer even if it wanted to

Two facts, both measured rather than asserted:

1. **`create_token_lock` attaches exactly one plugin**: `Plugin::Attributes`,
   with `PluginAuthority::UpdateAuthority`. No `FreezeDelegate`, no
   `PermanentFreezeDelegate`, no `PermanentTransferDelegate`. The attribute
   authority is the collection, whose update authority is the `config` PDA —
   so a *holder* cannot forge their own status, and the *protocol* cannot
   freeze their asset, because it never took the power to.
2. **`redeem` performs no Core CPI at all.** It reads `asset.owner` and
   `asset.update_authority` and touches nothing. Redemption cannot freeze,
   burn, or alter the asset. This is invariant **I8**, and it exists so that a
   metadata failure can never revert a withdrawal.

---

## 2. Measured behaviour, by lifecycle state

### State 1 — active, still locked

| Requirement | Result | Test | Level |
|---|---|---|---|
| NFT transfer and sale work at any time | ✅ | `l2`, `t1` | C executed · F written |
| Buyer becomes the legitimate owner | ✅ | `l2`, `t1`, `v3_v4_v5` | C, F executed |
| Principal remains in the vault | ✅ 500,000 before and after | `l2`, `t1` | C executed |
| Maturity unchanged | ✅ `unlock_ts` asserted equal | `l2`, `t1` | C executed |
| Seller immediately loses the right to redeem | ✅ refused, nothing moved | `l2`, `t1` | C executed |
| Buyer cannot redeem before maturity | ✅ `6004` `LockStillActive` | `l2`, `t1` | C executed |

`l2_full_lifecycle_transfer_then_redeem_once` uses a real **86,400-second**
lock, not a zero-duration one, and asserts `unlock_ts`, `amount_received`,
`created_ts` and `original_depositor` are all identical across the transfer.
A matured position cannot demonstrate that a transfer leaves maturity alone,
because there is nothing left to shorten — which is why the level-F `t1` also
uses a 24-hour lock, where the pre-existing `v3_v4_v5` uses zero.

### State 2 — matured, unredeemed

| Requirement | Result | Test | Level |
|---|---|---|---|
| NFT remains freely transferable | ✅ | `v3_v4_v5`, `t3` | **F executed** · F written |
| Buyer becomes the redemption claimant | ✅ paid 300,000/300,000 | `v3_v4_v5` | **F executed** |
| Buyer can redeem after acquiring ownership | ✅ | `v3_v4_v5`, `t3` | **F executed** |
| Seller cannot redeem after transfer | ✅ `6000` `NotAssetOwner` | `v3_v4_v5`, `f7`, `t3` | **F executed** |
| No protocol approval required | ✅ — the transfer is a plain mpl-core `TransferV1`; this program is not in the account list | `v3_v4_v5`, `t3` | **F executed** |

### State 3 — already redeemed

| Requirement | Result | Test | Level |
|---|---|---|---|
| NFT remains freely transferable and sellable | ✅ the transfer **succeeds** | `a19`, `a21`, `t4` | C executed · F written |
| Subsequent owners receive no principal | ✅ paid **0** | `a19`, `a21`, `t4` | C executed |
| The on-chain redeemed state stays authoritative | ✅ `stored_status` REDEEMED, par unchanged | `a19`, `a21` | C executed |
| No transfer or resale restores eligibility | ✅ **five hops, five refusals, zero paid** | `a21`, `t5` | C executed |

**The refusal code is the result, not a detail.** The buyer of a redeemed
position is refused with **`6005` `AlreadyRedeemed`**, never `6000`
`NotAssetOwner`:

```
A21 hop 1   REJECTED InstructionError(0, Custom(6005))  | state unchanged
A21 hop 2   REJECTED InstructionError(0, Custom(6005))  | state unchanged
A21 hop 3   REJECTED InstructionError(0, Custom(6005))  | state unchanged
A21 hop 4   REJECTED InstructionError(0, Custom(6005))  | state unchanged
A21 hop 5   REJECTED InstructionError(0, Custom(6005))  | state unchanged
```

`6005` means *this position is spent*. `6000` would mean *you are not the
owner*, which is **false** — each holder genuinely is the owner — and a UI
shown that code could not distinguish an emptied position from a stolen one.
The program's ordering makes this correct by construction: the `is_redeemed`
check precedes the owner check.

### Vault security is independent of all of the above

| Requirement | Result | Test | Level |
|---|---|---|---|
| Unauthorized direct vault withdrawals impossible | ✅ refused by the **token program**, for a bad authority | `a2`, `a5`, `t6` | C executed · F written |

`t6` is deliberately constructed as the hardest case: the signer is the
**legitimate current owner of a matured position**, so the refusal cannot be
dismissed as "they were not entitled". The direct `TransferChecked` out of the
vault is refused because the vault's authority is the position PDA, and only
`redeem` constructs those seeds. The same signer then redeems successfully in
the same test, which proves the refusal is about the **route**, not the person.

---

## 3. The conflict: `Disposition::Burn`

**This is the one place the current design conflicts with the owner
requirement, and it is latent rather than live.**

### The exact conflict

`redeem` takes a `disposition: Disposition` argument, chosen by the claimant,
and stores it on the position:

```rust
pub enum Disposition { Burn, Keep }   // Burn = 0, Keep = 1
```

`finalize_nft` then reads it:

```rust
pub fn finalize_nft(ctx: Context<FinalizeNft>) -> Result<()> {
    let p = &ctx.accounts.position;
    require!(p.is_redeemed(), PhewError::BadState);
    // The Core-side effects (burn or attribute flip) are applied by the
    // caller's follow-up CPI in a later milestone; this instruction exists
    // now so the event and the permissionless entry point are fixed.
    emit!(NftFinalized { ..., disposition: p.disposition.ok_or(...)? });
    Ok(())
}
```

Today it **emits an event and does nothing on chain** — which is why state 3
works and the requirement is currently satisfied. The conflict is in what the
comment promises for "a later milestone" (tracked as **O-15**).

**If the burn is implemented as designed, requirement 8 — "already redeemed NFT
remains freely transferable and sellable" — becomes impossible**, because the
asset will not exist.

### The sharper problem, which is not just transferability

`finalize_nft` is **permissionless by design**: *"the user, our crank, or any
third party may land it."* Its only signer is `cranker`, which is unconstrained.

So the disposition is chosen by **the redeemer**, stored on the position, and
executable by **anyone, at any later time**. Combine that with state 3, which
the owner requirement mandates:

1. Alice locks, matures, and redeems with `Disposition::Burn`.
2. Alice sells the emptied NFT to Bob. This must be allowed, and today it is.
3. **Any stranger** lands `finalize_nft` and burns **Bob's** asset, executing a
   choice Bob never made, on property Bob now owns.

That is not a transferability problem alone — it is a third party destroying a
current owner's asset on a predecessor's instruction. It would also break
requirement 10, since there would be nothing left to transfer.

### Evidence that the choice is already being recorded

Not hypothetical. Level F asserts it today:

```rust
// tests/validator/tests/rpc_lifecycle.rs:199
assert_eq!(p.disposition, Some(0), "disposition BURN was recorded");
```

`Some(0)` is `Disposition::Burn`. Every redemption in every suite passes
`disposition = 0`, so **every position redeemed so far carries a stored
instruction to burn its NFT**, waiting for an implementation that must not be
written as specified.

### Metaplex Core behaviour, for completeness

`BurnV1` requires the **asset's owner** (or a `PermanentBurnDelegate`) to
authorise it. So a burn CPI from `finalize_nft` could only succeed if either:

* the current owner signs — in which case `finalize_nft` is no longer
  permissionless, and the stored disposition is redundant because the owner is
  present to state their wish; or
* the protocol holds a `PermanentBurnDelegate` on the asset — which it
  **cannot**, and this is measured: `f9` and `r1_18` show `AddPluginV1` for
  `PermanentBurnDelegate` is refused with mpl-core `9` `Invalid Authority` for
  the owner **and** for a stranger, because the asset's update authority is the
  collection and the collection's is the `config` PDA.

**The structural protection that prevents a hostile seizure also prevents our
own burn.** That is a good outcome, and it means the conflict can only be
resolved in the program's design, not worked around with a delegate.

### Smallest secure correction — PROPOSAL, not applied

This changes production behaviour, so it is **not implemented** and needs your
approval.

| # | Change | Why it is the smallest |
|---|---|---|
| 1 | **`finalize_nft` never burns.** Its Core-side effect is restricted to the attribute flip (`status: ACTIVE → REDEEMED`), signed by the `config` PDA as collection update authority. | Cosmetic, idempotent, retryable, preserves the asset, and keeps `finalize_nft` permissionless — which is its whole value, since a stalled crank must never strand anything. |
| 2 | **Drop `Disposition` from the redemption path**, or keep the argument and ignore it, documenting it as a display preference with no on-chain effect. | A stored instruction that a stranger may execute against a later owner should not exist. Removing the *mechanism* is stronger than constraining who may fire it. |
| 3 | **If burning is wanted as a courtesy**, make it a separate instruction requiring the **current** owner's signature, taken at the moment of burning. | Then it is the owner destroying their own asset, which is their right and is not a protocol restriction. |

Item 1 alone resolves the conflict. Items 2 and 3 remove the class.

**Backward compatibility:** the stored `disposition` on existing positions
becomes inert, which is the desired outcome. No migration is required, because
nothing has ever read it on chain.

**What must not be done instead:** adding a check to `redeem` or to transfers
that blocks a sale while locked or after redemption. That would trade the
product invariant for a problem the vault's PDA authority already solves.

---

## 4. Marketplace compatibility

What a marketplace or aggregator can rely on:

| | |
|---|---|
| **Transfer path** | a plain mpl-core `TransferV1`. **This program does not appear in the account list**, so no protocol call, approval, allow-list or hook is involved in a sale. |
| **Listing path** | an owner-managed `TransferDelegate` works (`r1_7`, `f7`, `t2`) and so does a custodial escrow transfer. Neither is restricted at any point in the lifecycle. |
| **Royalties** | the `Royalties` plugin (variant 0) is **not attached** by this protocol and is **untested** (R1-b). No royalty enforcement is claimed either way. |
| **Freeze** | the protocol attaches no freeze plugin. An **owner** may attach `FreezeDelegate` themselves (`f3`, `f4`), which blocks transfers until they thaw it — their choice, on their own asset. **A frozen asset is still redeemable** (`f4`, measured on a real validator: a frozen NFT redeemed 200,000/200,000), because `redeem` performs no Core CPI. |
| **Determining real state** | read the on-chain `LockPosition` at `PDA(["position", asset])`, or `GET /verify/:asset`. **Do not trust the NFT's attributes for financial decisions:** they are written at creation and are updated by a separate, permissionless instruction, so `status` can lag. They are presentation. |
| **A redeemed position is still a valid, tradeable NFT** | it simply carries no claim. A marketplace showing these must surface "already redeemed" from chain state, not from metadata — this is risk **R13**, and the protocol's position is disclosure rather than restriction. |

### The R13 hazard, stated plainly for integrators

A seller can list a matured position and redeem it before the sale settles,
leaving the buyer with an emptied NFT. The protocol permits this **on purpose**:
blocking redemption while a delegate exists would let any marketplace — or
anyone who tricked a user into granting a delegate — lock that user out of
their own funds, violating SI-3.4.

`t2` measures the trade-off directly: a listed position is still redeemable by
its owner, and the emptied NFT is still sellable afterwards.

R13 is `RISK_ACCEPTED_PENDING_OWNER_APPROVAL` (decision **D4**) and is
**unowned** until signed. Mitigation is disclosure plus trivial state
verification, not a transfer restriction.

---

## 5. Test status, stated exactly

| Suite | Tests | Level | Executed? |
|---|---:|---|---|
| `tests/integration/tests/lifecycle.rs` `l2` | 1 | C | ✅ |
| `tests/integration/tests/adversarial.rs` `a19`, `a21` | 2 | C | ✅ **2026-12-02/03** |
| `tests/integration/tests/coreplugins.rs` `r1_7`, `r1_5`, `r1_14`, `r1_18` | 4 | C | ✅ |
| `tests/validator/tests/rpc_lifecycle.rs` `v3_v4_v5` | 1 | **F** | ✅ **run #18** |
| `tests/validator/tests/rpc_core_plugins.rs` `f4`, `f5`, `f7`, `f9` | 4 | **F** | ✅ **run #18**, 13/13 |
| **`tests/validator/tests/rpc_transferability.rs`** `t1`–`t6` | **6** | **F** | 🔴 **written and compiling; NOT executed** |

**The 6 new level-F tests have not run.** `solana-test-validator` cannot start
on the development host (`OS error 1314`, `ERROR_PRIVILEGE_NOT_HELD`), so they
need a CI run, and the commit carrying them has not been pushed.

Per the owner requirement — *"do not claim completion until the required
behavior is demonstrated by executed tests"* — **this document does not claim
completion.** The state of each of the twelve mandatory regression
requirements:

| # | Requirement | Executed evidence today | Level F |
|---|---|---|---|
| 1 | Active locked NFT can transfer | ✅ `l2` | ⏳ `t1` |
| 2 | Sellable through an ordinary marketplace path | ✅ `l2`, `r1_7` | ✅ `f7`, `v3_v4_v5` |
| 3 | New owner receives the claim | ✅ `l2` | ✅ `v3_v4_v5` |
| 4 | Original owner loses the claim immediately | ✅ `l2` | ✅ `v3_v4_v5`, `f7` |
| 5 | Transfer does not change maturity | ✅ `l2` (`unlock_ts` asserted) | ⏳ `t1` |
| 6 | Matured unredeemed NFT can transfer | ✅ `l2` | ✅ `v3_v4_v5` |
| 7 | New owner can redeem after maturity | ✅ `l2` | ✅ `v3_v4_v5` |
| 8 | Already redeemed NFT can transfer | ✅ `a19`, `a21` | ⏳ `t4` |
| 9 | New owner cannot redeem a redeemed position | ✅ `a19`, `a21` | ⏳ `t4` |
| 10 | Repeated transfers do not restore rights | ✅ `a21`, 5 hops | ⏳ `t5` |
| 11 | Transfers do not change vault balances | ✅ `l2`, `a19`, `a21` | ✅ `f7`, `v3_v4_v5` |
| 12 | Unauthorized direct vault withdrawals impossible | ✅ `a2`, `a5` | ⏳ `t6` |

**All twelve have executed evidence at level C or F. Five have level-F
evidence pending a CI run.** Nothing is claimed as validator-executed that has
not run.

---

## 6. What this document does not establish

* **The `Disposition::Burn` conflict is identified, not fixed.** The correction
  in §3 changes production behaviour and needs owner approval. Until then the
  requirement holds only because `finalize_nft`'s Core effects are
  unimplemented — which is a reason to decide, not a reason to relax.
* **13 of mpl-core's 19 plugin variants remain untested**, including
  `Royalties` and `UpdateDelegate`, and all four external plugin adapters
  (R1-c). An Oracle adapter can reject lifecycle events, which would be a
  third-party transfer restriction this protocol cannot prevent. See
  `r1-core-plugins-report.md` §4.1.
* **No real marketplace integration has been tested.** `TransferV1` and
  `TransferDelegate` are tested; Tensor, Magic Eden and their program-specific
  flows are not.
* **No independent review.** Every test above was written by the same author as
  the claim it supports.
