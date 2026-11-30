# Adversarial results — security invariants against the real binary

Date: 2026-11-30
Command: `cd tests/integration && cargo test --test adversarial -- --nocapture`
**Result: 13 tests, 13 passed, 0 failed, exit 0.**

Every rejection case asserts **both** that the attempt failed **and** that
nothing changed: vault balance, claimant balance, `stored_status` and
`unlock_ts` are snapshotted before and after and compared. A rejection that
silently moved funds would pass a naive `expect_err`; these cannot.

## Error code reference

Anchor custom codes start at 6000. Codes below 3000 are Anchor's own
constraint errors.

| Code | Name |
|---|---|
| 6000 | NotAssetOwner |
| 6001 | WrongCollection |
| 6004 | LockStillActive |
| 6005 | AlreadyRedeemed |
| 6012 | UnsupportedMintExtension |
| 6016 | CreationPaused |
| 2006 | ConstraintSeeds (Anchor) |
| 2012 | ConstraintAddress (Anchor) |
| 2015 | ConstraintAssociated (Anchor) |
| 2023 | ConstraintTokenTokenProgram (Anchor) |
| 3012 | AccountNotInitialized (Anchor) |
| Custom(1) | SPL Token `InsufficientFunds` |

## The matrix

| Case | Expected | Actual | Code | Balances before → after | Position before → after | Atomic? |
|---|---|---|---|---|---|---|
| Fake Core asset | reject | rejected | `3012` | vault n/a, claimant 0 → 0 | no position (never existed) | yes |
| Wrong collection | reject | rejected | `2006` | vault 200,000 → 200,000 | ACTIVE → ACTIVE | yes |
| Wrong asset owner (former owner) | reject | rejected | `6000` | vault 500,000 → 500,000 | ACTIVE → ACTIVE | yes |
| Wrong position PDA | reject | rejected | `2006` | vault 200,000 → 200,000 | ACTIVE → ACTIVE | yes |
| Wrong vault authority | reject | rejected | `2015` | vault 200,000 → 200,000 | ACTIVE → ACTIVE | yes |
| Insufficient token balance | reject | rejected | `Custom(1)` | depositor 1,000 → 1,000; vault absent | position **never created** | yes |
| Wrong token mint | reject | rejected | `2012` | vault 200,000 → 200,000 | ACTIVE → ACTIVE | yes |
| Wrong token program | reject | rejected | `2023` | vault 200,000 → 200,000 | ACTIVE → ACTIVE | yes |
| Unsupported T2022 extension | reject | rejected | `6012` | depositor 500,000 → 500,000 | no position created | yes |
| …same, **with admin override** | reject | rejected | `6012` | depositor 500,000 → 500,000 | no position created | yes |
| Redemption before unlock | reject | rejected | `6004` | vault 400,000 → 400,000 | ACTIVE → ACTIVE | yes |
| Redemption at/after unlock | **succeed** | succeeded | — | claimant +400,000; vault → 0 | ACTIVE → REDEEMED | n/a |
| Immediate redemption, no active lock | **succeed** | succeeded | — | claimant +250,000; vault → 0 | ACTIVE → REDEEMED | n/a |
| NFT transfer while locked | **succeed** | succeeded | — | vault 500,000 → 500,000 | ACTIVE → ACTIVE, `unlock_ts` unchanged | n/a |
| Former owner redemption | reject | rejected | `6000` | vault 500,000 → 500,000 | ACTIVE → ACTIVE | yes |
| Duplicate redemption | reject | rejected | `6005` | claimant +300,000 **once**; vault 0 → 0 | REDEEMED → REDEEMED | yes |
| Two redemptions in ONE transaction | reject | rejected | `InstructionError(1, 6005)` | vault 300,000 → **300,000**; claimant **unchanged** | ACTIVE → **ACTIVE** | **yes — whole tx rolled back** |
| Creation paused, redemption open | create reject / redeem succeed | as expected | create `6016`, redeem ok | claimant +200,000 | ACTIVE → REDEEMED | n/a |
| Metadata state blocking redemption | must NOT block | did not block | — | claimant +350,000 | ACTIVE → REDEEMED | n/a |

## Findings worth calling out

### 1. `WrongCollection` (6001) is unreachable, and that is correct

The test presents position A together with asset B — two genuinely distinct
Core collections, both with real locked positions. The rejection is `2006`
ConstraintSeeds, **not** `6001`.

Reason: the position PDA is seeded by the asset (`["position", asset]`), so a
mismatched pair fails Anchor's seed derivation before the handler body runs.
`6001` sits behind that as defence in depth, exactly as the source comment
claims. This is recorded as **unreachable by construction**, not as "passing" —
the check is real but a second line of defence.

### 2. The admin override cannot admit a fund-trapping mint

`token22.rs` documents the intent that "an admin must not be able to approve a
mint that could trap user funds". Tested both ways against a **real
Token-2022 mint carrying a real PermanentDelegate extension**:

- without `mint_allow`: `6012`
- with `allow_mint` executed and the `mint_allow` PDA passed: **still `6012`**

So `NEVER_ALLOWED` genuinely outranks the override. A `PermanentDelegate`
would let the mint authority drain the vault, so this is the single most
valuable negative result in the file.

### 3. Two redemptions in one transaction is the sharpest double-spend shape

There is no window between the attempts at all. Result:
`InstructionError(1, Custom(6005))` — the *second* instruction raised
`AlreadyRedeemed`, and the whole transaction rolled back. Not one payout
occurred, and the position remained ACTIVE.

The test then redeems legitimately and receives exactly 300,000, proving the
rollback left the position usable rather than wedged.

### 4. Metadata failure cannot block a valid redemption (invariant I8)

This was flagged for special attention. Demonstrated three ways:

1. **mpl-core is not in `redeem`'s account list at all.** 7 accounts:
   position, asset, claimant, mint, vault, claimant_ata, token_program. A
   program you cannot reach is not a check that can be bypassed — the absence
   is structural, not conditional.
2. Redemption succeeds with the Attributes plugin present and held by the
   collection update authority — the exact state `create_token_lock` leaves.
3. After redemption the NFT **still exists**, is still owned by mpl-core, has
   **identical data length**, and is still owned by the claimant. The
   financial path did not touch the collectible.

`redeem` contains no Core CPI whatsoever, so there is no metadata operation
whose failure could revert a withdrawal.

### 5. Failed creation is atomic

`create_token_lock` does four things: charge the fee, move tokens, create the
position, mint the NFT. On insufficient balance the test asserts the depositor
was **not** debited, **no** position account exists, and **no** NFT exists.
There is no state in which funds are custodied without a redeemable credential.

## Status summary

| Requirement | Status |
|---|---|
| Fake Core asset | **PASSED** |
| Wrong collection | **PASSED** (unreachable by construction, documented) |
| Wrong asset owner | **PASSED** |
| Wrong position PDA | **PASSED** |
| Wrong vault authority | **PASSED** |
| Insufficient token balance | **PASSED** |
| Wrong token mint | **PASSED** |
| Wrong token program | **PASSED** |
| Unsupported Token-2022 extension | **PASSED** (incl. admin override) |
| Redemption before unlock | **PASSED** |
| Redemption after unlock | **PASSED** |
| Immediate redemption, no active lock | **PASSED** |
| NFT transfer while locked | **PASSED** |
| Former owner attempting redemption | **PASSED** |
| Duplicate redemption | **PASSED** |
| Two attempts in one transaction | **PASSED** |
| Creation paused, redemption available | **PASSED** |
| Metadata failure must not block redemption | **PASSED** |

## Gaps

- **Competing transactions across slots** are not tested. `a16` covers two
  instructions in one transaction; genuinely concurrent submission from two
  clients is not reproducible in LiteSVM's single-threaded model and is
  **NOT TESTED**. The `AlreadyRedeemed` guard plus writing terminal state
  *before* the transfer is the argument, but it is an argument, not a result.
- **Transfer-fee Token-2022 mints** — `amount_received` < sent. **NOT TESTED**.
- The other five `NEVER_ALLOWED` extensions (TransferHook, NonTransferable,
  Pausable, ConfidentialTransferMint, MintCloseAuthority) are **NOT TESTED**
  individually; only PermanentDelegate was exercised.
- `finalize_nft` (Burn/Keep disposition) is **NOT TESTED**.
