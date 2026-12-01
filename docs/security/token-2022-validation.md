# Token-2022 validation and transfer-fee integrity (R-06)

Date: 2026-11-30
Commands:
`cargo test --test token2022 -- --nocapture` → **13 tests, 13 passed, exit 0**
`cargo test --test transferfee -- --nocapture` → **7 tests, 7 passed, exit 0**

Every mint is created through the **real mainnet Token-2022 program**, and
every test asserts by TLV parsing that the extension is genuinely present
before exercising `phew_lock`. Nothing here is concluded from source
inspection.

---

# Part 1 — R-06: transfer-fee integrity

**Status: MITIGATED → VERIFIED for the implemented policy.** The invariant
*Phew Run must never promise a redeemable amount its actual redemption path
cannot safely deliver* now holds for every accepted mint, proven by execution.

## 1.1 Severity: CRITICAL (was filed as High)

Two defects, both **executed against the pre-fix program**, not hypothesised.

### Defect 1 — outbound-fee shortfall on ANY fee-bearing mint

No attacker, no authority action, an honest static 5% mint:

```
depositor sent             100000
vault holds / promised      95000
claimant actually received  90250
SHORTFALL                    4750
```

**Root cause.** `amount_received` is recorded as the vault balance *after* the
inbound transfer — correct as far as it goes. But redemption transfers exactly
that amount back out, and the **outbound** transfer is taxed too. Par was
measured on one leg of a two-leg journey.

**Exploit scenario.** None needed. Every user of every fee-bearing mint is
shortchanged by the outbound fee, silently, on the happy path.

### Defect 2 — total confiscation with a mutable fee authority

```
position promised           99000
redeem result               Ok(())     <- it SUCCEEDS
vault after                     0
claimant received               0
SHORTFALL                   99000 (100%)
```

**Root cause.** `transfer_fee_config_authority` may call `SetTransferFee` with
`MAX_FEE_BASIS_POINTS` (10_000 = 100%) and an unbounded `maximum_fee`. From
the spl-token-2022 processor:

```rust
// set two epochs ahead to avoid rug pulls at the end of an epoch
let newer_fee_start_epoch = epoch.saturating_add(2);
```

So a change activates at `current_epoch + 2`. Any lock longer than two epochs
is re-priceable. `calculate_fee` is
`min(ceil(amount × bps / 10_000), maximum_fee)`, so 10_000 bps with a large
`maximum_fee` takes everything.

**Exploit scenario.** A token team lists a fee mint with a modest fee, users
lock principal for 30 days, the team raises the fee to 100%, and at redemption
the vault drains to the withheld-fee pool — which
`withdraw_withheld_authority` can harvest. **The redemption succeeds**: the
position is marked REDEEMED, the NFT is consumed, and the user receives
nothing. There is no error for them to retry.

## 1.2 Implemented mitigation

`validate_transfer_fee()` in `programs/phew-lock/src/token22.rs`, called from
**both** `validate_mint` and `validate_redeemable`, and deliberately **not**
gated on `override_present` — an admin must not be able to admit a mint that
can confiscate principal, exactly as with `NEVER_ALLOWED`.

A `TransferFeeConfig` mint is accepted only when:

1. `transfer_fee_config_authority` is **None** — `SetTransferFee` then fails
   with `NoAuthorityExists`, so the configuration is immutable forever; **and**
2. **both** `older_transfer_fee` and `newer_transfer_fee` are **0 bps** — both,
   because a change scheduled before the authority was dropped would still
   activate at its epoch.

New errors: **6020 `MutableTransferFee`**, **6021 `NonZeroTransferFee`**.

## 1.3 The three approaches, as requested

| | **A. Reject all mutable-fee tokens (IMPLEMENTED)** | **B. Allow fee tokens, record par net of the fee** | **C. Require a protocol-enforced maximum** |
|---|---|---|---|
| Authority privileges | Must be `None`. No key can re-price | May exist; bounded | Must be `None` or bounded |
| Max fee basis points | Must be 0 | Any, fixed at lock time | Capped (e.g. ≤ 100 bps) |
| Max fee amount | Must be 0 | Any, fixed | Capped |
| Config change after lock | **Impossible** (`NoAuthorityExists`) | Possible unless authority is None | Possible within the cap |
| Epoch-based change | N/A — no authority to schedule one | **Breaks it**: a change at `epoch+2` invalidates par computed at lock | Bounded by the cap |
| Redemption behaviour | Transfers par; no fee taken | Transfers gross, delivers net par | Transfers gross, delivers ≥ par − cap |
| Received vs recorded | **Equal, exactly** | Equal by construction (par = net) | Within the cap |
| Can the user receive less than promised? | **No** | No, if the fee cannot change | Yes, up to the cap |
| Can a token trap funds? | No | No | No, but value is lost to fees |
| Cost | Excludes all fee-on-transfer tokens | Excludes only mutable-fee tokens | Admits more tokens, accepts bounded loss |

**Why A was implemented.** It is the only option that cannot lose user funds
under any authority behaviour, and it required no change to par semantics.
**B is the recommended V2** — it admits the legitimate fee-on-transfer market
and is still provably safe *provided the authority is None*.

**This is a policy choice, stated explicitly rather than taken silently.**
Switching to B is a bounded change:

```rust
// token22.rs — replace the zero-fee requirement with a net-par computation.
// Still REQUIRE transfer_fee_config_authority == None: without it, no par
// computed at lock time survives an epoch+2 re-pricing.
pub fn deliverable_par(cfg: &TransferFeeConfig, gross: u64, epoch: u64) -> Result<u64> {
    let fee = cfg.calculate_epoch_fee(epoch, gross).ok_or(PhewError::MathOverflow)?;
    gross.checked_sub(fee).ok_or(PhewError::MathOverflow.into())
}

// lib.rs, create_token_lock, replacing `p.amount_received = received;`
p.amount_received = match ctx.accounts.token_program.key() {
    k if k == spl_token_2022::ID =>
        token22::deliverable_par_for_mint(&ctx.accounts.mint.to_account_info(), received)?,
    _ => received,
};
```

Plus: a `gross_deposited` column so the UI can show the fee, a database
migration for it, and an update to `redemption-e2e-results.md`. Not done —
it changes par semantics and the deployed artifact, and that is the user's
decision, not mine.

## 1.4 Executed results — R-06

| # | Case | Mint TLV verified | authority None | older/newer bps | Lock | Vault Δ | Promised | Delivered | Status |
|---|---|---|---|---|---|---|---|---|---|
| f1 | mutable authority, 100 bps | ✓ | no | 100/100 | **6020** | 0 | — | — | **PASSED** |
| f2 | mutable authority, **0 bps today** | ✓ | no | 0/0 | **6020** | 0 | — | — | **PASSED** |
| f3 | mutable + **admin override** | ✓ | no | 100/100 | **6020** | 0 | — | — | **PASSED** |
| f4 | immutable, 500 bps | ✓ | **yes** | 500/500 | **6021** | 0 | — | — | **PASSED** |
| f5 | immutable, 500 bps + **override** | ✓ | yes | 500/500 | **6021** | 0 | — | — | **PASSED** |
| f6 | **immutable, 0 bps** | ✓ | yes | 0/0 | **Ok** | +100,000 | 100,000 | **100,000** | **PASSED** |
| f7 | `SetTransferFee` **after** lock | ✓ | yes | 0/0 | Ok | — | 100,000 | **100,000** after 3 epochs | **PASSED** |

**f6 is the control**: it proves f1–f5 are the fee logic working and not a
blanket refusal of `TransferFeeConfig`. **Shortfall 0.**

**f7** proves the post-lock attack is closed *by construction*:
`SetTransferFee` returns `Custom(29)` `NoAuthorityExists` — there is no key
that can perform it. Three epochs later, full par is still delivered.

`f2` is worth noting: a 0 bps fee **today** is still refused if the authority
exists, because the authority is the risk, not the current rate.

## 1.5 R-06 remaining limitations

| ID | Severity | Limitation |
|---|---|---|
| F-1 | Medium | The accepted shape excludes the entire legitimate fee-on-transfer market. A product decision, not a security one — Approach B is the path. |
| F-2 | Medium | `withdraw_withheld_authority` is **not** checked. It cannot change fee rates, so it cannot shortchange a zero-fee mint, but it is unvalidated and would matter under Approach B. |
| F-3 | Low | `validate_redeemable` re-reads the fee config, which with a None authority cannot have changed. Defence in depth with no demonstrated failure mode. |
| F-4 | Low | A mint that drops its authority *after* a lock was refused would then be lockable — correct, but it means refusal is not permanent and the UI should not cache it. |

---

# Part 2 — complete extension coverage

## 2.1 Classification

| Extension | Classification | Verified by execution | Code |
|---|---|---|---|
| *(none — bare T2022 mint)* | **explicitly supported** | **PASSED** — locked + redeemed 70,000 | — |
| `TransferFeeConfig` | **supported with restrictions** — authority must be None **and** fee 0/0 | **PASSED** — 7 tests | 6020 / 6021 |
| `MetadataPointer` | **explicitly supported** | **PASSED** — locked + redeemed 40,000 | — |
| `TokenMetadata` | **explicitly supported** | **PASSED** — locked + redeemed 50,000, TLV `[18,19]` | — |
| `InterestBearingConfig` | **explicitly supported** | **PASSED** — locked + redeemed 50,000 | — |
| `ScaledUiAmount` | **explicitly supported** | **PASSED** — locked + redeemed 45,000 | — |
| `TransferHook` | **rejected** | **PASSED** — incl. admin override | 6012 |
| `PermanentDelegate` | **rejected** | **PASSED** — incl. override | 6012 |
| `NonTransferable` | **rejected** | **PASSED** — incl. override | 6012 |
| `MintCloseAuthority` | **rejected** | **PASSED** — incl. override | 6012 |
| `Pausable` | **rejected** | **PASSED** — incl. override | 6012 |
| `ConfidentialTransferMint` | **rejected** | **PASSED** — incl. override | 6012 |
| `DefaultAccountState` | **rejected by default, admitted by admin review** | **PASSED** — both branches | 6012 / Ok |
| Account-level (`MemoTransfer`, `CpiGuard`, `ImmutableOwner`) | **not yet tested** | **NOT TESTED** — `validate_mint` inspects mint extensions only | — |
| `GroupPointer`, `TokenGroup`, `GroupMemberPointer`, `TokenGroupMember`, `ConfidentialMintBurn` | **rejected by default** (not allow-listed) | **NOT TESTED** individually | 6012 expected |

All six `NEVER_ALLOWED` extensions are now executed. Previously one was.

## 2.2 Why each rejection

| Extension | Custody consequence |
|---|---|
| `TransferHook` | Arbitrary program code runs on every transfer, so a hostile hook can make **redemption** fail permanently and strand principal. A swap can tolerate this; a vault cannot. |
| `PermanentDelegate` | The delegate can move tokens out of the vault at will. |
| `NonTransferable` | Tokens can never leave the vault — the position is permanently unredeemable. |
| `MintCloseAuthority` | The mint can be closed and re-created at the same address with different extensions, invalidating every check made at lock time. |
| `Pausable` | Transfers can be frozen at will, which freezes redemption. |
| `ConfidentialTransferMint` | Vault holdings are not publicly verifiable, so `amount_received` is unauditable. |

## 2.3 Encoding defects found by testing

1. **Over-allocated mints.** A generous 700 bytes failed `InitializeMint2` with
   `InvalidAccountData` for all ten tests including the zero-extension control.
   Correct is **82** for a bare mint and `166 + Σ(4 + tlv_len)` with
   extensions.
2. **`TransferHook` sized 65 instead of 64** — I had counted a `transferring`
   field that belongs to `TransferHookAccount`, not the mint extension.
   Determined empirically: Token-2022 accepts exactly 234 bytes.
3. **`TokenMetadata` discriminator wrong.** I used
   `sha256("spl_token_metadata_interface:initialize_account_data")`; the actual
   `#[discriminator_hash_input]` is
   `"spl_token_metadata_interface:initialize_account"`. The wrong value gave
   `Custom(12)` `InvalidInstruction`. Correct: `d2e11ea258b84d8d`.

Each was caught by the TLV assertion or by the real program refusing the
instruction, which is precisely why the fixtures assert extension presence
before testing our program.

## 2.4 Post-lock hostile state

| Scenario | Status |
|---|---|
| Fee raised after lock | **PASSED** — impossible on an accepted mint (`f7`, `Custom(29)`) |
| Mint acquires a `NEVER_ALLOWED` extension after lock | **NOT TESTED** — not reachable through the standard Token-2022 instruction set; extensions cannot be added to an initialized mint. `validate_redeemable` re-checks anyway |
| `DefaultAccountState` flipped to Frozen after lock | **NOT TESTED** — **and a real gap.** `DefaultAccountState` can be admitted by admin override, its authority can later set the default to Frozen, and `validate_redeemable` does not inspect it. New accounts would be frozen on creation; whether an *existing* vault/claimant ATA is affected is unverified. Recorded as finding **T-1** |
| `InterestBearingConfig` rate changed after lock | **NOT TESTED** — display multiplier only; raw amounts unaffected, so no par impact |
| `ScaledUiAmount` multiplier changed after lock | **NOT TESTED** — same reasoning |

## 2.5 Part 2 limitations

| ID | Severity | Limitation |
|---|---|---|
| **T-1** | **Medium** | `DefaultAccountState` is admissible by admin override and its authority can later set the default to Frozen. `validate_redeemable` does not check it. Needs either removal from the override-admissible set or a redemption-time check. |
| T-2 | Low | Account-level extensions are never validated; `validate_mint` inspects the mint only. |
| T-3 | Low | Only single-extension mints are tested. A mint combining an allowed and a forbidden extension is **NOT TESTED**, though the loop checks every TLV entry. |
| T-4 | Low | Group/member and `ConfidentialMintBurn` extensions fall through to the not-allow-listed branch and are **NOT TESTED** individually. |

## 2.6 Status

| Claim | Level |
|---|---|
| Fix implemented | **IMPLEMENTED** |
| Program compiles for SBF | **COMPILED** — `cargo build-sbf` exit 0, SBF stack gate PASS (1293 symbols) |
| Tests executed | **EXECUTED** — 13 + 7 |
| Tests pass | **PASSED** — 20/20, exit 0 |
| Artifact re-baselined with a documented reason | **DONE** — `74cc7c6552511f49…` at commit `ef1fb4b`, clean tree |
| Executed on Linux | **NOT TESTED** |
| Executed against a full validator | **NOT TESTED** |
| Independently audited | **NOT DONE** |
| **R-06** | **VERIFIED for the implemented policy (A)**; the Approach-B decision is **OPEN** |

---

# Part 3 — the exact V1 supported-token policy

Updated 2026-11-30 after T-1b. This is the authoritative statement of what
Phew Run accepts in V1 and why.

**The governing invariant:** Phew Run must never accept a position whose
principal can later become inaccessible, or whose promised redeemable amount
its redemption path cannot deliver.

## 3.1 Base mint requirements — apply to BOTH SPL Token and Token-2022

| Property | V1 policy | Authority can change it after lock? | Redemption guaranteed? | Error |
|---|---|---|---|---|
| `freeze_authority` | **must be `None`** | No — `SetAuthority` cannot install one where none exists, so `None` is permanent | **Yes** | `6022` |
| `mint_authority` | unconstrained | Yes (can mint more supply) | Yes — supply inflation dilutes value but cannot touch the vault balance | — |
| `decimals` | unconstrained | No | Yes | — |

`freeze_authority` is the most important line in this table and was missing
until T-1b. It is a **base** field, so it applies to plain SPL Token mints with
no extensions at all — which is the common case, not an edge case.

## 3.2 Token-2022 extensions

| Extension | V1 policy | Authority can change behaviour after lock? | Redemption guaranteed? | Verified |
|---|---|---|---|---|
| *(no extensions)* | **allowed by default** | n/a | yes | **PASSED** |
| `TransferFeeConfig` | **allowed only if** `transfer_fee_config_authority` is `None` **and** both older/newer fees are `0` bps | **No**, under those conditions — `SetTransferFee` fails `NoAuthorityExists` | yes, par delivered exactly | **PASSED** (7 tests) |
| `MetadataPointer` | allowed by default | yes (pointer can be repointed) — decorative only | yes | **PASSED** |
| `TokenMetadata` | allowed by default | yes (fields updatable) — decorative only | yes | **PASSED** |
| `InterestBearingConfig` | allowed by default | yes (rate changeable) — display multiplier only, raw amounts unaffected | yes | **PASSED** |
| `ScaledUiAmount` | allowed by default | yes (multiplier changeable) — display only | yes | **PASSED** |
| `TransferHook` | **rejected**, incl. admin override | n/a | **no** — arbitrary code can block redemption forever | **PASSED** |
| `PermanentDelegate` | **rejected**, incl. override | n/a | **no** — delegate can drain the vault | **PASSED** |
| `NonTransferable` | **rejected**, incl. override | n/a | **no** — tokens can never leave | **PASSED** |
| `MintCloseAuthority` | **rejected**, incl. override | n/a | **no** — mint can be re-created with different extensions | **PASSED** |
| `Pausable` | **rejected**, incl. override | n/a | **no** — transfers freezable at will | **PASSED** |
| `ConfidentialTransferMint` | **rejected**, incl. override | n/a | **no** — vault balance unverifiable | **PASSED** |
| `DefaultAccountState` | **rejected by default; admissible only by explicit admin review** | The default is changeable, but it affects **only newly created accounts** — an existing vault is unaffected. `Frozen` additionally requires a freeze authority, which §3.1 already rejects | yes, given §3.1 | **PASSED** (both branches) |
| `GroupPointer`, `TokenGroup`, `GroupMemberPointer`, `TokenGroupMember`, `ConfidentialMintBurn` | **rejected by default** (not allow-listed); admissible by override | unknown | unverified | **NOT TESTED** individually |
| Account-level: `MemoTransfer`, `CpiGuard`, `ImmutableOwner`, `NonTransferableAccount`, `TransferHookAccount`, `PausableAccount` | **not inspected at all** — `validate_mint` reads mint extensions only | n/a | unverified | **NOT TESTED** |

## 3.3 Why `DefaultAccountState` stops being dangerous

The brief said to prefer rejecting it outright unless a demonstrably safe
implementation exists. Measurement showed the danger was not where it looked:

1. `DefaultAccountState = Frozen` is refused by Token-2022 itself on a mint
   with no freeze authority (`Custom(16)`), so it cannot create a frozen
   default alone.
2. Changing the default after a lock affects **only accounts created
   afterwards**. The existing vault kept its state and redeemed in full.
3. The freeze authority it implies is now rejected outright by §3.1.

So with §3.1 in place, `DefaultAccountState` cannot render an existing position
unredeemable. It remains **rejected by default** and admissible only by
explicit admin review, which is the conservative position; the residual is
`T-2` below.

## 3.4 Residual risks in this policy

| ID | Severity | Risk |
|---|---|---|
| **T-2** | Low | `DefaultAccountState` admitted by override means new ATAs for that mint default to the configured state. If an admin admits such a mint and the default is later set to Frozen, a claimant who has **not yet created** their token account would be unable to create a usable one. The vault is unaffected and the position stays redeemable to an existing account. Mitigation if wanted: drop it from the override-admissible set. |
| T-3 | Low | Account-level extensions are never inspected. |
| T-4 | Low | Group/member and `ConfidentialMintBurn` fall through to the not-allow-listed branch and are untested individually. |
| T-5 | Medium | `mint_authority` is unconstrained, so supply can be inflated after a lock. This dilutes the token's market value but cannot alter the vault's balance or the recorded par, so redemption remains whole in token terms. Called out because "redeemable" is a token-count guarantee, not a value guarantee. |
| T-6 | Medium | The policy excludes every fee-bearing token and every mint with a freeze authority. That is a large share of real tokens. Deliberate and conservative for V1 — see §1.3 for the Approach-B path on fees; there is no safe path for a live freeze authority. |
