# Mandatory Atomic Burn-on-Redeem — Phase 1 Architecture and Impact Analysis

**Owner mandate, 2026-12-03:** every position NFT must be automatically and
permanently burned in the same atomic transaction in which its legitimate
current owner redeems the principal. No Keep option, no delayed permissionless
burn, no post-redemption collectible.

**Phase 1 only. No production behaviour has been changed by this analysis**, as
the mandate requires. What follows is measured, not assumed, because the
`mpl-core` crate is a *client-side* crate: the burn rules live in the on-chain
program and cannot be read from its source.

**Status: BLOCKED on an owner decision.** Two implementable designs exist.
Neither is free, and the choice between them is not an engineering call —
see §5.

Date: 2026-12-03 · branch `security/closure-phase` · evidence level **C**
(LiteSVM against the real mainnet mpl-core 0.12.1 binary, real production asset
configuration via `create_token_lock`)

---

## 1. What was measured

`tests/integration/tests/burnprobe.rs`, 7 probes, **all executed and passing**.
Measurement only — nothing in it changes production code.

| Probe | Question | Measured result |
|---|---|---|
| **P1** | Can the owner burn a production `Attributes`-bearing asset? | **YES.** `BurnV1` succeeds. |
| **P2** | Can a **frozen** production asset be burned? | **NO — `Custom(9)` Invalid Authority.** |
| **P3** | Can a stranger burn someone else's asset? | **NO — `Custom(26)`** "Neither the asset or any plugins have approved". |
| **P4** | Does the burn need the collection update authority to sign? | **NO.** The burn succeeds with only the owner's signature; the collection account is written (its `current_size` decrements) without its authority signing. |
| **P5** | Can a **third party** block redemption under the mandate? | **YES.** See §3 — this is the blocking finding. |
| **P6** | Can a `PermanentBurnDelegate` be added **after** creation? | **NO — `Custom(9)`**, even for the collection update authority. |
| **P7** | Can a **mint-time** `PermanentBurnDelegate` burn a **frozen** asset? | **YES.** Both unfrozen and frozen. |

### What "burned" actually means in 0.12.1 — the mandate's item A2

Measured, rather than assumed from documentation:

```
P1 post-burn account: len=1  lamports=2155320
                      owner=CoREENxT6tW1HoK8ypY1SxRMZTcVPm7R94rH4PZNhX7d
                      non-zero bytes=0  first8=[0]
P1 post-burn transfer refused: InstructionError(0, Custom(6))
```

The account is **not closed**. It is truncated to a single zero byte, still
owned by mpl-core, and its lamports are **not** returned to the payer. The
behavioural proof that it no longer exists as an asset is that a subsequent
`TransferV1` is refused with `Custom(6)` "Incorrect account".

Two consequences for the implementation:

* **A test must not assert `get_account(...) == None`.** The account persists.
  The correct assertions are *truncated to 1 byte*, *all-zero*, and *not
  transferable*.
* **Rent is not recovered.** Each burned position leaves ~0.00216 SOL stranded
  in a dead account. At scale that is a real cost and the mandate's economics
  should know it.

### `BurnV1` interface, from the pinned crate's own generated client

`mpl-core-0.12.1/src/generated/instructions/burn_v1.rs`, discriminator **12**,
data `[12, 0]` (`compression_proof: None`):

| # | account | writable | signer | when `None` |
|---|---|---|---|---|
| 0 | asset | **yes** | no | required |
| 1 | collection | **yes** | no | Core id, readonly |
| 2 | payer | **yes** | **yes** | required |
| 3 | authority | no | **yes** | Core id, readonly |
| 4 | system_program | no | no | Core id, readonly |
| 5 | log_wrapper | no | no | Core id, readonly |

Account 1 being **writable** matters: a burn decrements the collection's
`current_size`, so the collection must be passed mutable. P4 confirms its
authority need not sign.

---

## 2. Proposed transaction flow

Ordering is deliberate and follows the mandate's §6. Every validation precedes
any state change, and the terminal write precedes value movement so no
re-entry can observe an ACTIVE position with an in-flight payout.

```
redeem(claimant signs)
  1  position PDA derives from asset            [structural: seeds = ["position", asset]]
  2  require !position.is_redeemed()            [6005 AlreadyRedeemed]
  3  require now >= position.unlock_ts          [6004 LockStillActive]
  4  require asset.owner == claimant            [6000 NotAssetOwner]
  5  require asset.update_authority == Collection(position.collection)
  6  require token_program == position.token_program
  7  validate_redeemable(mint)                  [re-check a mint that turned hostile]
  8  WRITE position.stored_status = Redeemed    [before value moves]
  9  CPI transfer_checked  vault -> claimant_ata, signed by the position PDA
 10  CPI BurnV1            asset, signed by <<AUTHORITY: see §5>>
 11  emit PositionRedeemed
```

Any failure at any step reverts the whole transaction, including steps 8 and 9,
by Solana transaction atomicity.

**Why the burn goes last.** If it preceded the token transfer, a failed payout
would still roll back the burn, so ordering does not change the atomicity
guarantee. It goes last because step 9 is the step that must not be starved of
compute, and because a burn failure then leaves the clearest diagnostic.

### New accounts required on `Redeem`

`BurnV1` needs accounts `redeem` does not currently hold:

| Account | Why |
|---|---|
| `collection` (writable) | `BurnV1` account 1; `current_size` decrements |
| `mpl_core_program` | the CPI target |
| `system_program` | `BurnV1` account 4 |

`payer` and `authority` are both satisfiable by the existing `claimant`, which
is already `#[account(mut)] Signer`.

**This changes the instruction's account list, so the IDL changes and every
client must be updated.** `redeem` goes from 7 accounts to 10. The brief's §10
compatibility review is therefore not optional: this is a breaking change for
any SDK, frontend or script that builds `redeem` by hand.

---

## 3. THE BLOCKING FINDING — the mandate as specified violates SI-3.4

**SI-3.4: no third party can block a redemption.** It is the invariant that
caused R13 to be *accepted* rather than fixed, because the fix would have let a
marketplace lock a user out of their own funds.

The mandate as literally specified reintroduces exactly that. Measured, step by
step, in `p5_a_delegated_freeze_authority_and_the_redemption_path`:

```
P5 step 1: the owner delegated FreezeDelegate authority to a marketplace   OK
P5 step 2: marketplace freezes:                                            OK
P5 step 3: owner tries to thaw:        Err("InstructionError(0, Custom(26))")
P5 step 4: burn while third-party-frozen = Err("InstructionError(0, Custom(9))")
P5 step 4: redeem TODAY (no burn CPI)    = Ok("OK")
```

Read that chain carefully:

1. `AddPluginV1` accepts an `init_authority`, so an owner listing on a
   marketplace can delegate the **freeze** authority to it. This is a normal
   listing pattern, not an attack.
2. The marketplace freezes the asset.
3. **The owner cannot thaw it** — `Custom(26)`. They have irrevocably lost
   control of that plugin.
4. A frozen asset **cannot be burned** (P2, `Custom(9)`).
5. **Today the position still redeems in full**, because `redeem` performs no
   Core CPI. This is also measured at level F: `f4` redeemed a frozen asset
   200,000/200,000 on a real validator.

**Under the mandate, step 5 becomes a failure, and the principal is
inaccessible for as long as the third party keeps the asset frozen — which may
be forever.** The owner cannot fix it themselves.

This is the **T-1b family**: lock accepted, asset frozen by someone else,
redemption impossible, principal stranded. T-1b was treated as a critical
permanent-fund-loss path and closed with `validate_no_freeze_authority()`. The
mandate would open a new instance of it on the NFT side.

It also contradicts two of the mandate's own closing requirements:

> *"No loss of principal if burning fails."*
> *"Implement this exact lifecycle without weakening any existing financial or
> security invariant."*

A frozen asset's burn **always** fails, so "no loss of principal if burning
fails" cannot hold at the same time as "burn is mandatory and atomic" — unless
the burn authority outranks the freeze. Which brings us to Design B.

---

## 4. The two implementable designs

### Design A — burn authorised by the claimant's own signature

`redeem` CPIs `BurnV1` with `payer = authority = claimant`.

| | |
|---|---|
| New delegate | **none** |
| New PDA burn power | **none** — the PDA signs only the token transfer, as today |
| "Can the authority burn arbitrary assets?" | **No**, because there is no new authority; the asset's owner authorises their own burn |
| Works on a normal asset | **yes** (P1) |
| Works on a frozen asset | **NO** (P2) |
| SI-3.4 | **VIOLATED** (P5) |
| Applies to existing positions | **yes** |
| Smallest change | **yes** — 3 accounts, one CPI |

This is the smallest and cleanest authority model, and it is the one the
mandate's §4 says to prefer. **Its only defect is the one that matters most.**

### Design B — mint-time `PermanentBurnDelegate` held by the `config` PDA

`create_token_lock` attaches `PermanentBurnDelegate` with
`PluginAuthority::UpdateAuthority` in its existing `CreateV2` plugin list, and
`redeem` burns via it, `invoke_signed` with the `config` seeds.

Measured in `p7`:

```
P7 step 1: asset created WITH a mint-time PermanentBurnDelegate   OK
P7 step 2: delegate burns an UNFROZEN asset:                      OK
P7 step 3: holder freezes their own asset:                        OK
P7 step 4: delegate burns a FROZEN asset:                         OK
```

| | |
|---|---|
| Works on a frozen asset | **YES** — so **SI-3.4 is preserved** |
| New delegate | **`PermanentBurnDelegate` on every position NFT** |
| Applies to existing positions | **NO.** P6 proves a permanent delegate cannot be added after creation, even by the collection authority. Every position minted before the change can **never** be burned, so the mandate cannot apply retroactively. |
| Can the authority burn arbitrary assets? | It can burn **any asset in our collection**. Bounded, but real. |

**The cost is the thing R1-b currently celebrates.** `r1_16`–`r1_19` measure
that **nobody** — owner, stranger, or us — can attach a permanent delegate, and
the R1 report cites that as the structural reason a holder's claim cannot be
seized. Design B deliberately gives the protocol that power. Three
consequences:

* a bug in `redeem` could burn an NFT that should have survived;
* **whoever controls the upgrade authority inherits the power to burn any
  position NFT**, which couples this directly to the still-undecided **D2**;
* R1-b's finding text has to be rewritten, because "no permanent delegate can
  be attached" stops being true of our own assets.

The mandate's §4 says *"do not introduce a permanent burn delegate without
proving why it is necessary."* **P2, P5 and P7 together are that proof**: it is
the only measured way to satisfy the mandate without handing a third party the
power to block a withdrawal.

---

## 5. What I need from you

This is a trade between two things you have both called non-negotiable, so it
cannot be resolved by engineering judgement.

| | Design A | Design B |
|---|---|---|
| Mandatory atomic burn | ✅ | ✅ |
| A third party cannot block redemption (SI-3.4) | ❌ **broken** | ✅ |
| No new protocol power over holders' NFTs | ✅ | ❌ **protocol gains permanent burn power** |
| Applies to existing positions | ✅ | ❌ **new positions only** |
| Couples to the undecided D2 | no | **yes** |

A third option exists and I am obliged to name it even though the mandate
excludes it:

**Design C — keep `redeem` free of Core CPI and burn in a separate instruction
that only the current owner can sign.** The NFT survives redemption until its
owner burns it. This preserves every existing invariant and adds no protocol
power, but it does **not** satisfy "automatically burned in the same atomic
transaction", so it is a counter-proposal rather than an implementation.

**My recommendation: Design B, conditional on D2 being decided first.** The
mandate's product rule is clear and Design A cannot deliver it without
reopening a permanent-fund-loss path. But Design B's cost lands squarely on the
upgrade-authority question, and granting the protocol permanent burn power over
every position NFT while a single EOA may end up holding the upgrade authority
would be the wrong order to do things in.

---

## 6. What Phase 1 did NOT do

| | |
|---|---|
| Production code changed | **none.** No change to `programs/`. |
| `Disposition` removed | **no** — the decision depends on which design is chosen. Under either, it becomes fully inert; under Design B the `Keep` value becomes meaningless rather than merely unused. |
| `finalize_nft` deprecated | **no.** Under the mandate it has no remaining purpose, since there is nothing left to finalize. Deprecation needs the §10 client review first. |
| Compute / transaction size measured | **not yet.** The mandate forbids estimates, and the real numbers require the implementation. Expect roughly +15–25k CU for the `BurnV1` CPI and +3 accounts on the transaction; **these are estimates and must not be reported as measurements.** |
| Backend / indexer / marketplace work | **not started** (mandate §9). |
| Artifact | **unchanged by this analysis.** The build is still `54084ac6…` from the previous iteration's two-line change, which is itself **not yet approved**. |
| Adversarial matrix §7 (A1–A6, B1–B10, C1–C10, D1–D9, E1–E6) | **NOT EXECUTED.** It cannot be written against an implementation that does not exist. The 7 probes are Phase 1 groundwork, not the matrix. |

---

## 7. Compatibility notes already established

* **Account layout:** neither design changes `LockPosition`. Design B changes
  what `create_token_lock` passes to `CreateV2`, which affects the *asset*, not
  our accounts. **No migration of our accounts is required under either
  design.**
* **Instruction layout:** both designs add 3 accounts to `redeem`. The IDL
  changes; hand-built `redeem` transactions break. The `disposition` argument
  can stay as an inert parameter to avoid changing the args encoding.
* **Existing positions:** Design A burns them fine. **Design B cannot**, so a
  mixed population would exist: old positions redeem without a burn, new ones
  with. That has to be visible in the backend and the API, not hidden.
* **R25:** unaffected. The burn path uses `BaseAssetV1` accounts and the
  generated `BurnV1` client; it does not touch `mpl_core::hooked`.
* **R1:** Design B **invalidates part of R1-b's current text**, which states
  that no permanent delegate can be attached. That would need rewriting with
  the new, deliberate exception.
