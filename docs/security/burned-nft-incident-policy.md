# Incident policy: a burned but un-redeemed position

**Mandate:** §12 of the owner brief of 2026-12-03.
**Status:** policy. Nothing here is automated, and the one thing it forbids
most firmly is the thing an operator under pressure will most want to do.

---

## 1. What has happened

A position's Core asset has been burned while the position is still ACTIVE and
un-redeemed. Measured shape (`p1`, `s1`, `s8`): the asset account is **not
closed** — it survives at 1 byte, zeroed, still owned by mpl-core, holding
2,155,320 lamports.

## 2. Why the principal is still in the vault

Burning the NFT and moving the principal are operations on different accounts
under different programs. The burn happens entirely inside mpl-core;
`phew_lock` is not a party to it and has no hook that could refuse. Nothing
debits the vault, so the vault still holds the full amount and the position
still reads ACTIVE.

## 3. Why the position cannot be redeemed

`redeem` loads the asset as `Account<'info, BaseAssetV1>`, which requires a
well-formed Core asset. A 1-byte account cannot deserialise, so the instruction
fails with `BorshIoError` before any check runs (`p8`, `s7`). There is no path
around it: ownership of the position NFT **is** the redemption credential, and
the credential no longer exists.

Maturity does not help. `s7` burns before unlock, warps past it, and still
fails.

## 4. Why there is no automatic recovery, and why admins cannot act

Any instruction capable of releasing this vault without the asset would be an
instruction capable of releasing **any** vault without the asset. That is an
administrative route to user principal, and it is forbidden by **I10** and by
**SI-3.4**'s structural guarantee that no authority can affect a redemption.

The protocol's strongest property is that `redeem` takes no admin account and
reads no pause flag (`a13`, `a17`). An exception for this case would delete
that property for every position, in order to help one.

**So the correct response to a stranding incident is not to fix it.** It is to
detect it, explain it, prove nothing else is wrong, and not make it worse. That
is an uncomfortable sentence and it is the policy.

## 5. What evidence is retained

Captured at detection and never mutated:

- the position PDA, asset address, vault ATA, token mint and par amount;
- the raw asset account bytes, length, lamports and program owner;
- the vault balance at detection, and the position's stored status;
- the observed slot;
- the burn transaction signature and its signer, where the indexer can find
  it — **this is the attribution evidence** and it distinguishes a holder's own
  burn (`s1`) from a delegate's (`s2`, `s4`) from a protocol-initiated one;
- the finding row, with `first_detail` preserved by the immutability trigger in
  migration 0010 so a later re-detection cannot overwrite the original
  observation.

## 6. How it is detected and escalated

| | |
|---|---|
| **Finding** | `CHAIN_SELF_INCONSISTENT`, field `assetOwner` |
| **Severity** | **CRITICAL** |
| **Action** | **ALERT_ONLY.** No repair is planned, because no database edit can bring a burned NFT back. |
| **Objective** | surfaced within **15 minutes** |
| **Tests** | the §7 classification suite in `reconcile.test.ts` — 4 CRITICAL rows, 2 rows that must stay UNDECODABLE, the 33-byte normal row |

The detection branch was **unreachable for a real burn** until 2026-12-03. It
keyed off an *absent* account; mpl-core leaves a 1-byte one. A burn was filed
as `UNDECODABLE`/HIGH — one severity band low, and pointing the operator at a
corrupt position account rather than a destroyed credential. Fixed narrowly:
present, under 33 bytes, **and entirely zero**.

**Monitoring is detection, not prevention.** This fix does not stop
unauthorized burns and must never be described as doing so.

## 7. What users are told

Plainly, quickly, and without implying a remedy that does not exist:

1. what happened to the specific position, with the burn transaction if known;
2. that the locked tokens remain in the vault and were not taken by anyone;
3. that the credential required to withdraw them has been destroyed and
   **cannot be reissued**;
4. who destroyed it, if attribution is available;
5. that no administrator can release the funds, and that this is a deliberate
   property of the protocol, not an outage;
6. whether any other position is affected, stated only after the sweep has
   confirmed it.

If the cause was a protocol defect or a protocol-initiated burn, that is said
first and in those words.

## 8. What is prohibited during the incident

- Adding or deploying a recovery instruction. Not as a hotfix, not "once, under
  multisig", not behind a timelock.
- Moving tokens out of the vault by any other route.
- Re-minting a replacement NFT and treating it as the credential. The position
  PDA is derived from the asset address; a new asset is a different position,
  and a program change that accepted a substitute asset would accept a
  **forged** one.
- Editing the position row to REDEEMED to clear the alert. The on-chain state
  is the truth and the finding is correct.
- Marking the finding resolved without a stated cause.
- Describing the funds as safe because the vault balance is unchanged.

## 9. Four metrics, deliberately separate

The last line of §12 is the point of this whole document: a protocol must not
report a position as healthy because its vault balance matches par.

| Metric | Question | Burned-credential incident |
|---|---|---|
| **Vault solvency** | Do vault balances cover recorded par? | **Still green.** Nothing moved. |
| **Position redeemability** | Can the current holder actually withdraw? | **RED.** This is the metric that catches it. |
| **NFT credential integrity** | Does a well-formed Core asset exist for every ACTIVE position? | **RED** |
| **Reconciliation consistency** | Do chain and index agree? | **Green**, apart from the one CRITICAL finding — which is why consistency alone is not an assurance. |

Redeemability and credential integrity do not exist as standing metrics today;
they exist as a per-sweep finding. Promoting them to dashboard metrics is
recommended and **not implemented**.
