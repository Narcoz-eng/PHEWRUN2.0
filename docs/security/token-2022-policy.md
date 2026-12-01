# Token-2022 Acceptance Policy — Approach A vs Approach B (O-8)

**Status: NO CHANGE MADE. Approach A remains in force.** This document is the
written comparison the closure brief requires, plus the set of proof
obligations Approach B must discharge *before* it may be implemented. It
deliberately changes no code and relaxes no restriction.

Date: 2026-12-01 · Companion to `token-2022-validation.md`, which holds the
executed evidence (§1.3 compares A/B/C and carries the Approach-B code
sketch). This document supplies the part that was missing: the invariant
stated formally, the demonstration that A satisfies it, and exactly what B
would have to prove.

---

## 1. The invariant

The brief states it as:

> The amount promised to the rightful claimant must be safely redeemable under
> the supported token configuration.

Stated precisely enough to be checked:

> **I-PAR.** For every accepted position *p*, let `promised(p)` be the value
> the protocol records and displays as redeemable, and let `delivered(p, t)`
> be the number of base units credited to the rightful claimant's token
> account by a successful `redeem` at any time *t* ≥ `p.unlock_ts`.
>
> Then for all accepted mint configurations and for all *t*:
>
> **(1) Sufficiency** `delivered(p, t) ≥ promised(p)`
> **(2) Liveness** a `redeem` by the rightful claimant must be *able* to
> succeed — no party may be able to make it fail permanently
> **(3) Stability** `promised(p)` is fixed at creation and no third party may
> change it, or change the value of satisfying it, afterwards

Three clauses, because the three failures are different and this codebase has
produced all three:

| Clause | Violated by | Observed |
|---|---|---|
| (1) Sufficiency | outbound fee on an honest 5 % mint | promised 95,000, **delivered 90,250** |
| (3) Stability | mutable `transfer_fee_config_authority` | promised 99,000, redeem *succeeded*, **delivered 0** |
| (2) Liveness | live `freeze_authority` | redeem → `Custom(17) AccountFrozen` forever, **200,000 stranded** |

A policy that satisfies (1) and (3) but not (2) is not safe: a position whose
funds can be frozen is worth nothing, however correct its arithmetic.

---

## 2. Approach A — the implemented policy

### 2.1 What it accepts

| Property | Requirement |
|---|---|
| `freeze_authority` (base mint, both token programs) | **must be `None`** |
| Extensions | only `TransferFeeConfig`, `MetadataPointer`, `TokenMetadata`, `InterestBearingConfig`, `ScaledUiAmount` |
| `NEVER_ALLOWED` extensions | refused unconditionally, including under the admin override |
| If `TransferFeeConfig` is present | `transfer_fee_config_authority == None` **and** `older.bps == 0` **and** `newer.bps == 0` |

Implemented in `programs/phew-lock/src/token22.rs`, called from both
`validate_mint` (at lock) and `validate_redeemable` (at redemption), and in
neither case gated on the admin override.

### 2.2 Why A satisfies I-PAR

**(1) Sufficiency.** `promised(p) = p.amount_received`, which is the measured
vault delta after the deposit, not the amount sent. At redemption the program
transfers exactly that figure. The only mechanism that could make the
outbound transfer deliver less is a transfer fee, and an accepted mint's fee
is 0 in both the older and newer entries. Therefore `delivered = promised`,
exactly, with shortfall 0. **Executed: `transferfee.rs` f6 — promised 100,000,
delivered 100,000.**

**(2) Liveness.** The mechanisms that can make a transfer fail are
`TransferHook` (arbitrary code), `Pausable`, `NonTransferable`,
`DefaultAccountState = Frozen`, and a live `freeze_authority`. The first three
are in `NEVER_ALLOWED`; `DefaultAccountState` cannot be set to Frozen on a
mint with no freeze authority, which Token-2022 itself enforces; and
`freeze_authority` must be `None`. A `None` freeze authority is permanent —
`SetAuthority` cannot install one where none exists — so the check at lock
time holds for the life of the position. **Executed: `freeze.rs`, 5 tests,
with `z2` as the negative control.**

**(3) Stability.** `amount_received` and `unlock_ts` are written once and no
instruction writes them again. The fee configuration cannot change because
`transfer_fee_config_authority == None` makes `SetTransferFee` fail
`NoAuthorityExists` — there is no key that can perform it. **Executed:
`transferfee.rs` f7 — `SetTransferFee` after lock returns `Custom(29)`, and
full par is still delivered three epochs later.**

A satisfies all three clauses, and each is backed by an executed test rather
than an argument alone. **This is why A is in force and stays in force until B
can show the same.**

### 2.3 What A costs

| Excluded | Why | Scale |
|---|---|---|
| Every fee-on-transfer token | clause (1) and (3) | the entire fee-on-transfer market |
| Every mint with a live `freeze_authority` | clause (2) | **large.** Most stablecoins — USDC and USDT among them — have a freeze authority by regulatory design |
| Every mint with a `PermanentDelegate`, `TransferHook` or `Pausable` | clause (1)/(2) | growing share of new Token-2022 issuance |

The freeze-authority exclusion is the expensive one, and it is worth being
blunt: **under Approach A, Phew Run cannot accept USDC.** That is a product
consequence of a security requirement, and §5 explains why there is no
Approach B for it.

---

## 3. Approach B — admit fee-bearing mints by recording par net of the fee

### 3.1 The idea

Instead of requiring the fee to be zero, compute what the claimant will
actually receive and promise *that*:

```
promised(p) = received − outbound_fee(received)
```

Then sufficiency holds by construction: the protocol never promises the gross.
The user sees a smaller number, the fee is disclosed, and the fee-on-transfer
market becomes lockable.

### 3.2 Why it is not simply the zero-fee rule with different arithmetic

Four things have to be true at once, and three of them are not in the sketch
in `token-2022-validation.md` §1.3.

**B-1 · The authority must still be `None`.** This does not change. If a key
can re-price the fee, no par computed at lock time survives, and clause (3) is
violated exactly as it was in the demonstrated total-confiscation case. **B
admits fee-bearing mints; it does not admit mutable-fee mints.**

**B-2 · `older` and `newer` must be equal.** This is missing from the sketch
and it is a real hole. Dropping the authority does not cancel a change already
scheduled: Token-2022 activates a new fee at `current_epoch + 2`, and a mint
can have its authority set to `None` *after* a change is scheduled but
*before* it takes effect. The `TransferFeeConfig` then has
`older ≠ newer`, no key can alter it further — and the effective fee still
changes at a known future epoch. Par computed at lock from the older entry
would be wrong from that epoch onward.

So B must require **both** entries to match, in basis points *and* in
`maximum_fee`:

```
authority == None
  AND older.transfer_fee_basis_points == newer.transfer_fee_basis_points
  AND older.maximum_fee               == newer.maximum_fee
```

Only then is the fee epoch-invariant, and only then is a figure computed at
lock time valid at redemption. Note that A does not need this refinement,
because A requires both entries to be 0 — which already makes them equal.

**B-3 · The fee is charged twice and both must be disclosed.** The deposit
transfer is taxed on the way in and the redemption transfer is taxed on the
way out. `received` is already net of the inbound fee; `promised` is then net
of the outbound fee as well. A user depositing 100,000 into a 5 % mint has
`received = 95,000` and `promised ≈ 90,250`. That is correct, and it is a
~9.75 % haircut that the UI must show *before* the user signs, as two separate
lines. A product that displays "deposit 100,000" and later "redeemable 90,250"
without having said so up front will be read as theft, whatever the code does.

**B-4 · The redemption must transfer the gross, not the net.** To deliver
`promised`, the program must transfer an amount whose post-fee value is at
least `promised`. The clean form is to transfer the vault's entire balance:
since `balance == received` and `promised == received − fee(received)`, the
claimant receives exactly `promised`. Solving for a transfer amount from the
net is the wrong direction — the fee function is a ceiling-rounded step
function with a cap, so its inverse is not unique and an off-by-one lands on
the wrong side of clause (1).

### 3.3 The rounding direction has to be verified, not assumed

Token-2022 computes the fee as `amount × bps / 10_000`, **rounded up**, then
capped at `maximum_fee`. If the implementation rounds up, then computing
`promised = received − fee(received)` with the same rounding is exact and
sufficiency holds with equality. If it rounds *down* anywhere, or if the
protocol's own computation rounds in the other direction, `promised` can
exceed `delivered` by one base unit — which is a clause (1) violation, small
in value and total in principle.

**This must be verified against the exact pinned `spl-token-2022` source used
in the build, not against this document and not against the Token-2022
documentation.** A one-unit shortfall is still the protocol promising more
than it can deliver, and it is precisely the class of defect R-06 was.

### 3.4 Proof obligations — what B must demonstrate before it ships

Each of these is a test that must exist and pass, not an argument.

| # | Obligation | Shape of the evidence |
|---|---|---|
| **P-1** | `promised == delivered` exactly, on a static non-zero fee mint, for a spread of amounts including 1, the `maximum_fee` boundary, and `u64::MAX`-adjacent values | executed, shortfall asserted `== 0` |
| **P-2** | Rounding direction confirmed against the pinned source, with a test at an amount where ceiling and floor differ | executed |
| **P-3** | A mint with `older ≠ newer` and a `None` authority is **refused** (B-2) | executed, new negative test |
| **P-4** | A mint with a live fee authority is still refused `6020` | already executed (f1–f3), must remain |
| **P-5** | `maximum_fee` cap honoured: for large amounts the fee stops growing, and par reflects the cap rather than the rate | executed |
| **P-6** | `bps == 10_000` (100 %) produces `promised == 0` and the lock is **refused** rather than accepted as worthless | executed |
| **P-7** | A fee change scheduled before the authority was dropped cannot alter par after it activates — warp ≥ 2 epochs and re-verify delivery | executed, LiteSVM (epoch warping is not possible on a validator) |
| **P-8** | `withdraw_withheld_authority` cannot reduce what the claimant receives (closes F-2, which "would matter under Approach B") | analysed **and** executed |
| **P-9** | Withheld fee accounting: the fee is withheld in the *destination* account, so the claimant's own ATA accrues a `withheld_amount` only the withdraw authority can harvest. Confirm this does not reduce the claimant's spendable balance below `promised` | executed |
| **P-10** | `gross_deposited` persisted alongside `amount_received`, and the two surfaced separately in the API and the UI (B-3) | migration + test |
| **P-11** | Reconciliation updated: `compareVault` currently treats `vaultBalance < amountReceived` as a CRITICAL shortfall. Under B the vault legitimately holds the gross while par is the net, so the comparator must be made fee-aware or it will alert on every healthy fee-bearing position | `backend/src/modules/reconcile/compare.ts` + tests |
| **P-12** | The on-chain and TypeScript par computations agree exactly, tested against the same vector matrix — as `is_unlocked` and `positionState` already are | executed both sides |

P-11 is worth highlighting because it is the kind of coupling that gets
missed: Approach B changes an invariant that a component written in a
different language, by a different concern, in a different phase, depends on.
Switching the token policy without it would make the reconciler page on-call
for every legitimate position.

### 3.5 What B still does not fix

Nothing in Approach B addresses:

- `freeze_authority` — see §5.
- `TransferHook`, `Pausable`, `NonTransferable`, `PermanentDelegate`,
  `ConfidentialTransferMint`, `MintCloseAuthority`. These violate clause (1)
  or (2) and no par arithmetic reaches them. They stay in `NEVER_ALLOWED`
  under both approaches.

B widens exactly one axis: a fixed, immutable, non-zero transfer fee.

---

## 4. Side by side

| | **A — in force** | **B — proposed** |
|---|---|---|
| Fee authority | must be `None` | must be `None` (unchanged) |
| Fee rate | must be 0 | any, if **fixed** (`older == newer`) |
| `promised` | `received` | `received − fee(received)` |
| Sufficiency (1) | equality, executed | equality **by construction**, pending P-1/P-2 |
| Liveness (2) | identical | identical |
| Stability (3) | no key can re-price | no key can re-price, **and** no change is pre-scheduled (B-2) |
| Par semantics | gross received | net deliverable — **a breaking change** to a recorded financial field |
| Program change | none | `token22.rs` + `lib.rs`, new error, new artifact hash |
| Backend change | none | `gross_deposited` column, migration, API field, UI disclosure |
| Reconciliation | works today | **must be made fee-aware** (P-11) |
| Market admitted | zero-fee tokens only | + the fee-on-transfer market |
| Market still excluded | fee tokens, freeze-authority tokens, hostile extensions | freeze-authority tokens, hostile extensions |
| New risk introduced | — | rounding, epoch scheduling, double-fee disclosure, reconciler false alarms |
| Reversibility | — | **par semantics change is not reversible** for positions created under it |

### 4.1 The sequencing constraint

Approach B requires a program change, so it requires an upgrade. That ties it
to `upgrade-authority-policy.md`:

> **B must be decided before immutability, not after.** Once the program is
> deployed `--final` there is no path to Approach B, ever. If the
> fee-on-transfer market is part of the product's intended scope, B has to be
> implemented and audited *before* Stage 2 — this is listed as criterion 6 of
> the Stage 2 gate for exactly this reason.

---

## 5. The freeze-authority exclusion has no Approach B

Worth stating separately because it is the larger commercial cost and the
question will keep being asked.

There is no accounting trick for clause (2). A fee can be measured and
subtracted; a freeze cannot be measured, bounded, or compensated for. The
authority can freeze the *vault*, or the *claimant's destination account*, at
any moment of its choosing, with no notice, and the position becomes
unredeemable while continuing to report itself ACTIVE — so the holder retries
forever and always fails. Executed, on a plain legacy SPL mint with no
extensions at all: `delivered 0`, `200,000` permanently inaccessible.

The options that exist, none of them an Approach B:

| Option | Assessment |
|---|---|
| Accept and disclose | Transfers a total-loss risk to the user in exchange for a product feature. The position NFT is tradable, so the risk is also transferred to buyers who never saw the disclosure. **Rejected.** |
| Accept only named issuers (USDC, USDT) via `allow_mint` | Narrows the trust to "Circle will not freeze our vault". Plausible in practice, and still an unbounded dependency on a third party's discretion that the protocol cannot detect, bound, or recover from. Requires an explicit, recorded risk acceptance by the project; it is not a security argument and must not be presented as one. |
| Hold a redemption claim that survives a freeze | Does not exist. Frozen tokens cannot move. |
| Support the asset via a wrapper with no freeze authority | Moves the trust to the wrapper issuer, and the wrapper can usually be frozen upstream anyway. |

**Recommendation: keep the exclusion.** If stablecoin support is required by
the product, it is a deliberate risk acceptance at the `allow_mint` level with
named mints, named approvers and a published disclosure — not a change to
`validate_mint`, and never a silent widening of the allow-list.

Note that `allow_mint` **cannot** currently be used for this: the freeze check
is deliberately not gated on the admin override, precisely so that an admin
cannot admit a mint that can strand user funds. Admitting USDC would require a
*program change* to carve out that path, which would mean deliberately
weakening an existing security restriction. The closure brief forbids doing
that to improve token compatibility, and this document does not propose it.

---

## 6. Recommendation

1. **Approach A stays in force.** It is the only option that satisfies all
   three clauses of I-PAR with executed evidence today.
2. **Do not implement B until P-1 … P-12 are discharged.** B is sound in
   principle and the design is now specified, including the two holes (B-2,
   B-4) that the earlier sketch did not cover. "Sound in principle" is what
   the pre-R-06 fee handling also was.
3. **Decide B before Stage 2 of the upgrade policy.** `--final` closes the
   door permanently.
4. **Keep the freeze-authority exclusion.** If stablecoins are required, the
   decision is a named-mint risk acceptance with a program change to support
   it, taken explicitly and at the right level — not a relaxation of
   `validate_mint`.
5. **Close F-2 now, under A.** `withdraw_withheld_authority` is unvalidated
   today. It cannot shortchange a zero-fee mint, so it is not a live defect
   under A — but it is a prerequisite of B (P-8) and it is cheap to analyse
   while the context is loaded.

## 7. Status

| Item | State |
|---|---|
| Approach A implemented and executed | **LOCALLY EXECUTED** (LiteSVM, 7 + 13 + 5 tests) and **EXECUTED AGAINST A REAL VALIDATOR** (`rpc_token2022.rs`, 10 tests) |
| I-PAR stated formally | this document |
| A shown to satisfy I-PAR | §2.2, each clause with an executed test |
| Approach B specified, including B-1…B-4 | this document |
| Approach B proof obligations enumerated | §3.4, P-1…P-12 |
| Approach B implemented | **NO.** Not started, and must not be until §3.4 is discharged |
| Policy changed this phase | **NO** |
| Freeze-authority exclusion | **unchanged**, recommended to stay |
