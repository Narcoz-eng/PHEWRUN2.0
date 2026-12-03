# Marketplace integration policy — Phew Run position NFTs

**Status: policy, not enforcement.** Every rule here is a requirement on
software and agreements that **do not exist yet**. Nothing in this document is
enforced on chain today, and it must not be reported as a control that is in
place. A written policy is not enforcement.

Date: 2026-12-03 · Deliverable **8** of the owner direction of the same date.
Risk basis: [`external-stranding-disclosure.md`](external-stranding-disclosure.md).
Invariant at stake: **I16**, unrestricted transferability.

---

## 0. The one fact every integrator must be told

> A Phew Run position NFT is not a collectible that represents a deposit. It
> **is** the deposit's only key. Destroy it and the deposit is permanently
> unrecoverable by everyone, including Phew Run.

Standard NFT marketplace behaviour is safe for ordinary collectibles and is
**not** safe here, because the failure mode is not "the user loses an image",
it is "the user loses their principal, permanently, with the money still
visibly sitting in the vault."

---

## 1. Prohibited

### 1.1 `BurnDelegate` — prohibited

No integration may request, accept or hold `BurnDelegate` (mpl-core plugin
variant **2**) on a Phew Run position NFT.

| | |
|---|---|
| **Why** | Measured in `s2`: the holder grants it, the delegate burns, `vault 150000 unchanged`. The holder authorised a delegation and lost their principal. |
| **Enforceable on chain?** | **No.** `BurnDelegate` is owner-managed, so the holder can grant it and the protocol has no veto. `AddBlocker` would prevent it and would break **I16**. **Rejected.** |
| **How it is enforced** | Integration agreement, documentation, and the acknowledgement gate in §3. Detection, not prevention. |

An integration that requires `BurnDelegate` to function is **not compatible
with Phew Run positions** and must not be listed as supported.

### 1.2 Claims that must never be made

| Must not say | Because |
|---|---|
| "Escrowless listing preserves guaranteed redeemability." | **It does not.** `s4` measures the opposite. |
| "Your deposit is safe because the vault balance is unchanged." | The unchanged balance *is* the symptom. §5 of the disclosure. |
| "Design B prevents marketplace stranding." | It prevents none of the four paths. |
| "Monitoring protects your position." | Monitoring is **detection**. It cannot recover a destroyed credential. |
| "Phew Run can restore a burned position." | It cannot. **I10** forbids the mechanism, and none exists. |

---

## 2. The `TransferDelegate` risk — documented explicitly, not implied

This is the rule the direction singles out, and it must be stated in integrator
documentation in substantially this form:

> **Granting a transfer permission is sufficient to lose your deposit.**
>
> Escrowless listing works by granting the marketplace `TransferDelegate`. A
> party holding `TransferDelegate` can transfer the NFT **to itself**. It is
> then the owner. An owner can burn the NFT. At no point does it need, or ask
> for, permission to burn.
>
> Measured (`s4`): grant → self-transfer → burn, all succeed, `vault 400000`
> unchanged, position still ACTIVE, principal unreachable forever.

| | |
|---|---|
| **Enforceable on chain?** | **No**, and it must not be. Blocking `TransferDelegate` makes positions non-listable and contradicts **I16**. |
| **Status** | **Accepted residual risk**, pending the owner signature at disclosure §6. |

Integrator documentation must **not** soften this to "only grant permissions to
marketplaces you trust". That is the mitigation, but stated alone it implies
the risk is exotic. It is not exotic: it is the normal listing flow.

---

## 3. Required before any delegation

### 3.1 Warning

The warning at [`external-stranding-disclosure.md`](external-stranding-disclosure.md) §4
is shown in full. Not a tooltip, not a link, not a collapsed disclosure.

### 3.2 Explicit acknowledgement

Granting **any** plugin authority on a position NFT requires an explicit,
affirmative acknowledgement that is:

| Requirement | Detail |
|---|---|
| Specific | names the delegation being granted, the party receiving it, and the position's exact principal amount |
| Affirmative | an action taken, not a pre-checked box or an implied consent |
| Non-bypassable | no "don't show again", no remembered consent across positions |
| Recorded | the acknowledgement, its timestamp and the exact text shown are stored, so that after a stranding event it can be established what the user was told |

The last row matters for the incident response: §4 of
[`burned-nft-incident-policy.md`](burned-nft-incident-policy.md) requires
telling the user what happened, and that conversation is materially different
depending on whether they were warned.

### 3.3 Before listing

In addition to the warning: a statement that escrowless listing requires a
transfer permission, and that redeemability is **not guaranteed while listed**.

### 3.4 Before burning one's own NFT

An explicit confirmation naming the exact amount that becomes permanently
unreachable. A generic "are you sure?" does not satisfy this. `s1` and EXT-3
are self-inflicted losses that the protocol currently permits in silence.

---

## 4. Vault solvency vs position redeemability

Any surface showing protocol health — dashboard, status page, report, API
response, investor update — must present these as **two** figures:

| Figure | Meaning |
|---|---|
| **Vault solvency** | every vault holds what the protocol recorded. Unaffected by stranding. |
| **Position redeemability** | every ACTIVE position can actually be withdrawn by someone. **This** is the one stranding breaks. |

Publishing solvency alone is prohibited. It reads as a safety claim and is not
one.

---

## 5. Integration review checklist

Before any marketplace or wallet integration is listed as supported:

| # | Check | Pass condition |
|---|---|---|
| 1 | Does it request `BurnDelegate`? | **No.** A yes is disqualifying (§1.1). |
| 2 | Does it request `TransferDelegate`? | Permitted, and §2's documentation is in force. |
| 3 | Does it request `PermanentBurnDelegate` / `PermanentTransferDelegate` / `PermanentFreezeDelegate`? | Measured impossible for a third party today (`R1-b`: owner and stranger both `Custom(9)`). Re-verify if mpl-core is unpinned. |
| 4 | Can it take ownership of the asset? | If yes — including by self-transfer — it is disclosed as able to destroy the position. |
| 5 | Does it freeze listed assets? | Disclosed. Freezing does **not** strand principal (`R1`: a frozen asset still redeemed 200,000/200,000), and this is the one case Design B is intended to address. Do not conflate freezing with burning. |
| 6 | Does it display the position's principal and unlock time? | Should, so a buyer is not bidding blind. Not a security requirement. |
| 7 | Is the warning (§3.1) and the acknowledgement gate (§3.2) implemented? | **Yes**, for the integration to ship. |
| 8 | Are any prohibited claims (§1.2) made in its copy? | **None.** |

---

## 6. What this policy does not do

Stated plainly, because the gap is the point:

* It does not **prevent** any of the four stranding paths. Not one.
* It does not bind a marketplace that never agreed to it. A third party can
  integrate with a public, permissionless NFT without asking, and **I16**
  guarantees they can.
* It does not help a user who grants a delegation outside a Phew Run interface.
* It is not on chain, and the only on-chain mechanism that would enforce it
  (`AddBlocker`) is rejected for breaking **I16**.

What it does: ensure that when a user loses their principal this way, they were
told clearly beforehand, the loss is detected within 15 minutes, and nobody
inside the project is confused about whether it can be fixed.

---

## 7. Status

| Item | Status |
|---|---|
| This policy | **DRAFT, unsigned.** Gated on the disclosure's §6 acceptance. |
| `BurnDelegate` prohibition | **NOT ENFORCED** — no integration exists, no agreement exists |
| `TransferDelegate` documentation | **NOT WRITTEN** — no integrator documentation exists |
| Warnings and acknowledgement gate | **NOT IMPLEMENTED** — no frontend exists (**R18**) |
| Solvency/redeemability separation | **NOT IMPLEMENTED** on any surface; the metrics are defined in `burned-nft-incident-policy.md` §6 |
| Detection | **IMPLEMENTED and tested** — the one row here that is real. CRITICAL / ALERT_ONLY, ≤15 min, 10 backend tests. |

**One row of seven is implemented, and it is the one that detects the loss
rather than preventing it.**
