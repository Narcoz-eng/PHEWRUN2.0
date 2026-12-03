# EXT-1 / EXT-2 / EXT-3 — external stranding: risk disclosure

**Status: `RISK_ACCEPTED_PENDING_OWNER_APPROVAL`.** The owner direction of
2026-12-03 states acceptance *"subject to complete documentation and explicit
risk disclosure."* This document is that documentation. The recorded
acceptance signature is §6 and is **not yet signed**.

Date: 2026-12-03 · Deliverable **7**. Measurement detail and the seven
mandate questions:
[`external-stranding-analysis.md`](external-stranding-analysis.md). Integration
rules that follow from this document:
[`marketplace-integration-policy.md`](marketplace-integration-policy.md).
Operational response: [`burned-nft-incident-policy.md`](burned-nft-incident-policy.md).

---

## 0. The disclosure, in four sentences

A Phew Run position NFT is the **only** credential that can withdraw that
position's principal. If the NFT is destroyed, the principal stays in the vault
and becomes permanently unreachable — by the holder, by the protocol, and by
the owner. Four separate paths lead there, three of which involve a party other
than the protocol, and **none of them is prevented by anything the protocol can
do without breaking invariant I16** (unrestricted transferability).

**Design B does not solve this.** Its only purpose is to let the protocol's own
validated `redeem` burn an eligible NFT when third-party freezing would
otherwise prevent it. It closes none of the four paths below, and must not be
described as a mitigation for them.

---

## 1. Why destruction is irreversible

Measured in `p8`, re-measured in `s7`:

```
redeem, after the NFT was burned: Err("InstructionError(0, BorshIoError)")
vault 500000 unchanged · position status ACTIVE
```

`redeem` declares the asset as `Account<'info, BaseAssetV1>`. A burned account
is one zero byte, so Anchor cannot deserialise it and the instruction fails
before any logic runs. There is no other instruction that can reach the vault:
the vault is an ATA owned by the `position` PDA, and **only `redeem` signs for
that PDA**.

It is irreversible by design, not by oversight:

* **I10** — no administrative authority may affect redemption, and there is no
  admin route to user principal.
* **SI-3.4** — no third party can block a redemption.

A recovery instruction would be an administrative path to principal, which I10
forbids, and the direction of 2026-12-03 forbids again explicitly: *"Do not
introduce an administrative principal-recovery instruction. Do not introduce a
hidden recovery path."* **None has been introduced.**

---

## 2. The four paths

Each path is stated with the four fields the direction requires. All results
are from `tests/integration/tests/strandprobe.rs`, executed against the pinned
mpl-core 0.12.1 mainnet binary, level **C** (LiteSVM).

### Path 1 — the holder burns their own immature NFT (`s1`, EXT-3)

| Field | Finding |
|---|---|
| **Required user authorization** | The holder's own signature, as asset owner. One `BurnV1` instruction. No delegation, no plugin, no counterparty, no protocol interaction. |
| **Actual mpl-core behavior** | `Ok("OK")`. The asset account is **not closed** — it is truncated to `len=1`, all-zero, still owned by `CoREENxT6tW…`, retaining `lamports=2155320`. |
| **Principal consequences** | `vault 250000 unchanged · position status ACTIVE`. The 250,000 base units are permanently unreachable. The program never saw the transaction and nothing in its state records that anything went wrong. |
| **Detection outcome** | Detected. `assetOwner` resolves to `null` via `decodeAssetOwnerOrBurned`, reaching `CHAIN_SELF_INCONSISTENT` at severity **CRITICAL**, action **ALERT_ONLY**, within the 15-minute reconciliation window. **No repair is planned, because none exists.** Before the `compare.ts` fix this was misreported as `UNDECODABLE`/HIGH. |
| **Prevention** | None possible. Forbidding an owner to burn their own asset is not within the protocol's power, and `AddBlocker` does not prevent it. Mitigation is a **warning before the irreversible action**, §4. |

### Path 2 — a marketplace holds `BurnDelegate` and burns as owner (`s2`, EXT-2)

| Field | Finding |
|---|---|
| **Required user authorization** | The holder grants `BurnDelegate` (plugin variant **2**, **owner-managed**) to a third party. One deliberate approval, which an integration can legitimately request and which many wallets present as routine. |
| **Actual mpl-core behavior** | `Ok("OK")` for the grant, `Ok("OK")` for the burn. Because `BurnDelegate` is owner-managed, the holder *can* grant it — there is no protocol veto. |
| **Principal consequences** | `vault 150000 unchanged`. The holder consented to a listing; the counterparty destroyed the claim. The holder authorised a delegation, not a destruction. |
| **Detection outcome** | Identical to Path 1: CRITICAL / ALERT_ONLY, ≤15 minutes, no repair. Detection cannot distinguish a malicious burn from a voluntary one. |
| **Prevention** | `AddBlocker` (plugin variant 11) would prevent the grant — and would also block escrowless listings, breaking **I16**. **Rejected.** Mitigation is the integration prohibition in §3 plus explicit acknowledgement, §4. |

### Path 3 — a marketplace holds only `TransferDelegate`, self-transfers, then burns (`s4`, EXT-1)

**This is the path to read twice.**

| Field | Finding |
|---|---|
| **Required user authorization** | `TransferDelegate` only — **what every escrowless listing requires.** The holder grants the ordinary, expected permission for the ordinary, expected purpose of listing an NFT for sale. **No burn permission is granted at any point.** |
| **Actual mpl-core behavior** | Three steps, all `Ok("OK")`: grant `TransferDelegate`; the delegate transfers the asset **to itself**; now being the owner, it burns it (which `p1` establishes an owner may always do). mpl-core is behaving correctly at every step — this is not a bug in mpl-core. |
| **Principal consequences** | `vault 400000 unchanged · position status ACTIVE`. 400,000 base units unreachable, with the holder having signed nothing but a listing. |
| **Detection outcome** | Identical: CRITICAL / ALERT_ONLY, ≤15 minutes, no repair. |
| **Prevention** | None that preserves **I16**. Blocking `TransferDelegate` makes the position NFT non-listable, which contradicts the owner's own product invariant. This is the residual risk in its sharpest form: **an ordinary, well-behaved escrowless listing is sufficient to strand a position.** |

### Path 4 — maturity does not restore a destroyed credential (`s7`)

| Field | Finding |
|---|---|
| **Required user authorization** | Whatever Path 1, 2 or 3 required. This path adds nothing; it tests whether *time* repairs the damage. |
| **Actual mpl-core behavior** | Burn at T, clock warped past `unlock_ts`, then `redeem`: `Err("InstructionError(0, BorshIoError)")`. |
| **Principal consequences** | `vault 500000 unchanged · position status ACTIVE`. The position is unlocked, mature and payable in every respect except that the credential required to claim it no longer exists. |
| **Detection outcome** | Detected continuously and indefinitely. The finding does not age out and must not be suppressed: `0008`'s escalation invariant keeps an unresolved financial finding permanently re-armed. |
| **Prevention** | Not applicable. This path exists to close off the hope that the loss is temporary. **It is not.** |

### 2.1 What is *not* a path

Stated so the disclosure is not read as broader than the measurements support:

| Attempt | Result | Probe |
|---|---|---|
| `config.authority` (the human admin) burns a position NFT | `Err(Custom(26))` | `s3` |
| A stranger burns a position NFT | `Err(Custom(26))` | `s9` |
| Anyone mints into the production collection — admin or stranger, 4 attempts | all `Err(Custom(26))` | `s10` |
| The asset owner removes a `PermanentBurnDelegate` | `Err(Custom(26))` | `s5` |

**No human key can burn a position NFT it does not own**, and no party other
than `create_token_lock` can mint into the collection. The exposure is
confined to the owner and to parties the owner has delegated to.

---

## 3. Integration policy

The rules are specified in full in
[`marketplace-integration-policy.md`](marketplace-integration-policy.md).
Summary, as the direction enumerates them:

1. `BurnDelegate` integrations for Phew Run positions are **prohibited**.
2. The `TransferDelegate`-to-self ownership-and-burn risk is **documented
   explicitly**, not implied.
3. Users are **warned before marketplace listing**.
4. **Explicit acknowledgement is required** before granting any relevant
   delegation.
5. **No claim is made that escrowless listings preserve guaranteed
   redeemability.** They do not.
6. **Vault solvency and position redeemability are stated as separate
   properties** and never conflated.

---

## 4. The user-facing warning

The direction requires that the warning *"explain that an NFT can be destroyed
while the principal remains locked and inaccessible."* Required substance —
wording is a product decision, but **no shorter version is acceptable**:

> **This NFT is the only way to withdraw your deposit.**
>
> If it is destroyed, your deposit stays locked in the vault and **nobody can
> recover it** — not you, not Phew Run. There is no support request, no admin
> override and no waiting period that reverses this. It is permanent.
>
> Granting a marketplace permission to transfer this NFT lets that marketplace
> take ownership of it, and an owner can destroy it. Only grant permissions to
> parties you trust with your entire deposit.

Required placements:

| Moment | Requirement |
|---|---|
| Before burning one's own position NFT | Explicit confirmation naming the exact amount that becomes unreachable. Not a generic "are you sure". |
| Before granting **any** delegation on a position NFT | The warning above, plus explicit acknowledgement (§3.4). |
| Before listing on a marketplace | The warning, plus a statement that escrowless listing requires a transfer permission and that redeemability is therefore not guaranteed while listed. |
| In position detail, at all times | That the NFT is the sole redemption credential. |

No frontend exists today (**R18**), so **none of this is implemented.** It is a
requirement on the frontend, recorded before the frontend is built, and it must
not be reported as a control that exists.

---

## 5. Vault solvency is not position redeemability

The direction requires these be clearly distinguished. They are separate
metrics and are tracked separately in
[`burned-nft-incident-policy.md`](burned-nft-incident-policy.md) §6:

| Metric | After a stranding event | Reads |
|---|---|---|
| Vault solvency — does every vault hold what the protocol recorded? | **Unaffected.** Every balance is exactly correct. | 🟢 |
| Accounting consistency — do the books balance? | **Unaffected.** | 🟢 |
| Position redeemability — can every ACTIVE position actually be withdrawn? | **Violated, permanently, for the affected position.** | 🔴 |
| User principal at risk | **The full position amount.** | 🔴 |

**A green vault-solvency figure is not evidence that user funds are safe.** The
vault holding the money is precisely the symptom: the money is there and cannot
be taken out. Any dashboard, report or status page showing solvency without
redeemability beside it is misleading, and the direction's wording —
*"Do not claim funds are safe merely because the vault balance is unchanged"* —
forbids it.

---

## 6. Owner acceptance

Accepting this risk is accepting that **some users may permanently lose their
deposits through actions they authorised without understanding the
consequence**, and that the protocol will detect this, be unable to fix it, and
have to tell them so.

The alternative is breaking **I16** — the owner's own product invariant — by
attaching `AddBlocker`, which would make position NFTs non-listable on
escrowless marketplaces. That trade is the owner's to make and is not made
here.

```
EXT-1 / EXT-2 / EXT-3 - EXTERNAL STRANDING

  [ ] ACCEPTED as residual risk, conditional on:
        (a) the integration policy in marketplace-integration-policy.md
            being in force before any marketplace integration ships;
        (b) the warnings in §4 being implemented before any frontend
            ships, with the acknowledgement gate on delegation;
        (c) solvency never being published without redeemability
            beside it.

  [ ] ACCEPTED with changes: _______________________________________

  [ ] NOT ACCEPTED -> I16 is reopened, and AddBlocker is reconsidered
      with the consequence that positions cannot be listed escrowlessly.

  Authorised by: ____________________   Date: __________
```

---

## 7. Evidence level, stated exactly

| Claim | Level | Note |
|---|---|---|
| All four paths, as measured | **C** | LiteSVM 0.18.2, in-process SVM, real pinned mpl-core binary. **Not a validator.** |
| `s1`, `s4`, `s7` | **C**, should be **F** | The three load-bearing results. They should be re-run against a real cluster before §6 is signed. Blocked by **F-10**. |
| Detection behaviour | **C** | 10 backend tests through `runReconciliation`; `compare.ts` fix asserted end to end. |
| Rent and lamport figures | **C**, arithmetic on measured values | ≈2.155 SOL per 1,000 redemptions. Labelled an estimate derived from measurement, not an independent measurement. |
| The warnings in §4 | **not implemented** | Requirement only. No frontend exists. |

No independent audit (**G**) exists. No genuine loader deployment (**E**) has
been performed. The highest level reached anywhere in this project is **F**.
