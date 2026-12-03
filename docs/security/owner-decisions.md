# Owner Decision Packages

**Five decisions are waiting. Nothing proceeds past them.** This is the
sign-off surface; the detailed analysis lives in the linked documents and is
not duplicated here.

Date: 2026-12-02 · HEAD `98415d8` on `security/closure-phase`
(previous revision: 2026-12-01, `007d117`)

| # | Decision | Document | Blocks |
|---|---|---|---|
| **D1** | Program identity | [`program-identity-decision.md`](program-identity-decision.md) | all deployment, the external audit, loader-deployment evidence |
| **D2** | Upgrade authority | [`upgrade-authority-policy.md`](upgrade-authority-policy.md) §8a | mainnet **and now also the mandatory-atomic-burn mandate** — Design B's activation is gated on D2 being signed |
| **D3** | Transfer-fee token policy | [`token-2022-policy.md`](token-2022-policy.md) | immutability (`--final` closes the door permanently) |
| **D4** | Two risk acceptances (R13, O-9) | §4 below | nothing technically; they are currently **unowned** |
| **D5** | **Third-party disclosure of R25 to Metaplex** | [`r25-upstream-report.md`](r25-upstream-report.md) | the report is prepared and **not sent**. Nothing technical is blocked |

**D1 and D2 are coupled** and should be signed together: the deploy and the
upgrade-authority handover must happen in one session, or the protocol runs on
a single EOA holding real funds for however long the gap lasts.

**D2 now also gates the burn mandate.** The owner conditionally approved
Design B — a mint-time `PermanentBurnDelegate` — on 2026-12-03, because the
measured mpl-core behaviour showed the alternative lets a marketplace
permanently block a withdrawal. Design B converts the **upgrade authority**
into a burn authority, so its activation is conditional on D2. The sign-off
sheet is [`upgrade-authority-policy.md`](upgrade-authority-policy.md) §8a and
the threat model is
[`burn-delegate-threat-model.md`](burn-delegate-threat-model.md).

---

## 1. D1 — Program identity (F-10)

Full analysis, ten dimensions, and the PDA derivation proof are in
[`program-identity-decision.md`](program-identity-decision.md). Summary:

- The declared ID `PhewLock1111…` is a hand-typed literal with **no private
  key**. The program cannot be deployed at it.
- Anchor compiles the ID in and checks it at entry, so deploying today's
  artifact under a different key makes **every instruction** fail with
  `DeclaredProgramIdMismatch` (4100).
- **No option preserves any PDA.** Proven by derivation: `config`, `position`
  and vault addresses all change completely.
- Recommendation: **Option 2** (fresh key) or **Option 3** (vanity grind, run
  locally). Option 1's existing build key is devnet-only — treat as
  compromised by default.

Sign-off block is in that document's §5.

---

## 2. D2 — Upgrade authority (O-1)

Full analysis: [`upgrade-authority-policy.md`](upgrade-authority-policy.md).
The specific questions, answered:

| Question | Recommended answer |
|---|---|
| **Who controls the upgrade authority?** | A Squads multisig, `3-of-5`, five distinct people on five distinct hardware wallets, no two in one household or jurisdiction. Membership published by role. |
| **Is it a multisig?** | Yes. A single EOA is rejected — it makes the protocol a single-key custody service with extra steps, and is the first thing an auditor will flag. |
| **Is there a timelock?** | Yes, **72 hours** recommended. The loader has **no native timelock**; every delay is a property of the key holder, so choosing the holder *is* choosing the policy. |
| **Who can propose?** | Any signer, with a written proposal in the repository: motivation, full diff, resulting artifact SHA-256, state-compatibility analysis, rollback plan. No rollback plan, not ready. |
| **Who approves?** | 3 of 5, after the timelock, after public announcement of the expiry. |
| **Emergency upgrades?** | **None.** The timelock is never skipped, including during an active exploit. A timelock that can be skipped under pressure is a formality. The available response is `set_creation_paused(true)` — one transaction, no timelock — plus disclosure. |
| **Can an upgrade change redemption behaviour?** | **Yes, completely.** This is the sharpest point. `redeem` deliberately has no config account and no admin signer (SI-3.4), so no admin can block a withdrawal — **but that guarantee is conditional on the bytes not changing.** An upgrade can deploy a `redeem` that does take a config account and does refuse. The upgrade authority is strictly more powerful than every other control combined. |
| **If the authority is compromised (≥3 of 5)?** | No on-chain recovery. The timelock is the only thing between the attacker and every vault, and it runs on their schedule. Response is a race: monitoring must fire on proposal creation; disclose; tell holders of unlocked positions to redeem (they can, and nobody can stop them); `set_creation_paused` via the *separate* operational multisig; cancel the proposal if an honest signer remains. **This is weak, and the signer-set rules are the actual control.** |
| **How are users informed?** | Publication at proposal time, naming the timelock expiry, **before** the timer starts. A timelock nobody was told about provides no exit window and is therefore not a control. |
| **Can users withdraw after a security-critical upgrade?** | Holders of **unlocked** positions can always redeem, because `redeem` has no pause. Holders of **still-locked** positions cannot — their exit window is the timelock, which is why 72 h rather than 24 h is recommended. |
| **Rollback limitations** | Only by deploying the previous bytes as a new upgrade — which needs the same authority that was just abused, and another full timelock. |

### The risk acceptance inside D2

A bug that drains vaults *and* cannot be mitigated by pausing creation turns a
72-hour timelock into a 72-hour exploitation window. The honest options are
(a) accept it as the cost of not holding a key that can seize funds, or
(b) hold an emergency-override key, which reintroduces the single point of
failure the multisig exists to remove.

**Recommended: (a).** That is a real risk acceptance and needs your signature,
not an inherited default.

```
D2 — UPGRADE AUTHORITY

  Stage 1 model:    [ ] Squads 3-of-5 + timelock (recommended)
                    [ ] other: ______________________
  Timelock:         [ ] 72 h (recommended)   [ ] 24 h   [ ] other: ______
  Signers named:    [ ] yes, recorded separately
  Emergency override key:   [ ] NO (recommended)   [ ] yes
  §7 risk acceptance (no circuit breaker on redemption):  [ ] accepted
  Eventual --final intended:  [ ] yes, per Stage 2 criteria   [ ] no   [ ] undecided

  Authorised by: ____________________   Date: __________
```

---

## 3. D3 — Transfer-fee token policy (O-8)

Full analysis: [`token-2022-policy.md`](token-2022-policy.md). **Approach A
remains in force and nothing has been relaxed.**

| Dimension | Approach A — in force | Approach B — proposed |
|---|---|---|
| **Vault accounting** | par = `amount_received`, the measured vault delta | par = `received − outbound_fee(received)`; vault holds the gross while par is the net |
| **Transfer-fee behaviour** | fee must be **0** in both the older and newer entries | any fixed fee; the fee is charged **twice** (in on deposit, out on redemption) |
| **Redemption semantics** | transfers exactly `amount_received`; delivered == promised, shortfall 0 | transfers the **entire vault balance**, so the post-fee amount equals the recorded net par |
| **Fee authority changes** | `transfer_fee_config_authority` must be `None`, so `SetTransferFee` fails `NoAuthorityExists` forever | **unchanged — still must be `None`.** B admits fee-bearing mints, **not** mutable-fee mints |
| **Token-2022 compatibility** | excludes the entire fee-on-transfer market | admits fixed-fee mints; still excludes mutable-fee, hostile-extension and freeze-authority mints |
| **Failure and recovery** | a mint that acquires a fee is refused at redemption with a specific error rather than silently paying less | a one-base-unit rounding error in the wrong direction means the protocol promises more than it delivers — the R-06 defect class, smaller |
| **Attack surface** | smallest. No fee arithmetic in the payout path at all. | adds rounding, epoch scheduling (a change scheduled *before* the authority was dropped still activates later — **B-2**, missing from the earlier sketch), and reconciler false alarms (**P-11**) |
| **User-facing limitation** | **cannot accept USDC or USDT**, or any mint with a live freeze authority. The freeze exclusion is the expensive one and has **no Approach B** — a freeze cannot be measured or compensated for. | a ~9.75% round-trip haircut on a 5% mint, which must be disclosed as two lines **before** the user signs |

**Recommendation: keep A.** It is the only option satisfying all three clauses
of the I-PAR invariant with executed evidence. B is sound in principle and now
fully specified — including the two holes the earlier sketch missed — but
"sound in principle" is what the pre-R-06 fee handling also was. B requires 12
proof obligations (P-1…P-12) discharged first.

**Timing constraint:** B requires a program change, so it requires an upgrade.
Once deployed `--final`, there is no path to B **ever**. If fee-on-transfer is
in scope, decide before immutability.

```
D3 — TRANSFER-FEE TOKEN POLICY

  [ ] Keep Approach A (recommended). Fee-bearing mints stay rejected.
  [ ] Pursue Approach B, subject to P-1..P-12 being discharged and reviewed.
  [ ] Stablecoin support wanted despite the freeze-authority exclusion
      -> this needs a SEPARATE named-mint risk acceptance and a program
         change; it is NOT a relaxation of validate_mint. See §5 of
         token-2022-policy.md.

  Authorised by: ____________________   Date: __________
```

---

## 4. D4 — Two risk acceptances currently unowned

Both are presently **`RISK_ACCEPTED_PENDING_OWNER_APPROVAL`** — accepted by
engineering judgement only, which is not a decision. Risk acceptance is not
remediation and is not mitigation.

### 4.1 R13 — a seller can redeem while their NFT is listed off-platform

| | |
|---|---|
| **Exact risk** | A position NFT is listed on a third-party marketplace. Before it sells, the owner redeems the underlying. A buyer then purchases an emptied NFT. |
| **Why it exists** | Redemption requires only current NFT ownership, by design. Listing on an external venue does not transfer ownership — it grants a delegate. |
| **Exploit scenario** | Seller lists at market price, waits for a buyer, front-runs the sale with a `redeem`. The buyer receives a REDEEMED position worth nothing. Profitable and repeatable. |
| **Current mitigation** | Our own marketplace is escrow-based, so it cannot happen there. `/verify/:asset` exposes live on-chain state. Disclosed in the risk register. |
| **Why it is not fixed** | The fix would be to block redemption while a delegate exists — which would let any marketplace, or anyone who tricked a user into granting a delegate, **lock a user out of their own funds**. That violates SI-3.4, the invariant that no third party can block a redemption. **The cure is worse than the disease.** |
| **Residual risk** | Buyers on third-party venues can be defrauded. Unbounded in principle; bounded in practice by listing volume off-platform. |
| **Business consequence** | Reputational damage attaches to Phew Run even though the protocol behaved correctly. Third-party venues may delist the collection. |
| **Recommendation** | **Accept, with disclosure.** Publish the hazard prominently, make `/verify/:asset` trivial to use, and ensure collection metadata marks redeemed positions quickly (which depends on `finalize_nft`'s Core effects — **currently unimplemented, O-15**). |
| **If you reject the risk** | The only alternatives are: (a) do not allow third-party listing, which cannot be enforced on a transferable asset; or (b) add a delegate check to `redeem`, which breaks SI-3.4 and introduces a lock-out vector. Rejecting the risk therefore means **abandoning either transferability or the no-blocking guarantee.** |

### 4.2 O-9 — `mint_authority` is unconstrained, so supply can be inflated after a lock

| | |
|---|---|
| **Exact risk** | `validate_mint` does not require `mint_authority == None`. After a position is created, the mint authority can mint more supply. |
| **Why it exists** | Requiring a fixed supply would exclude most real tokens, including every project token with an active emissions schedule — which is Phew Run's core market. |
| **Exploit scenario** | A project locks tokens to signal commitment, publishes a lock ratio, then inflates supply. The locked *count* is unchanged; its share of supply, and its value, fall. A buyer of the position NFT paid for an implied share that was diluted. |
| **Current mitigation** | None in the program. The guarantee is explicitly a **token-count** guarantee: the vault holds exactly `amount_received` and redemption delivers exactly that. Nothing can touch the vault balance or the recorded par. |
| **Residual risk** | Economic, not custodial. No position can be drained; every position can be diluted. |
| **Business consequence** | The "Phew Lock Ratio" metric is only meaningful against a *verified* total supply at a point in time. Presenting it without that caveat would be misleading, and the blueprint already requires locked supply, circulating supply, tradable float and AMM liquidity to be kept distinct. |
| **Recommendation** | **Accept**, and make the semantics explicit everywhere: "redeemable" means *this many base units*, never *this much value*. Display the mint authority's status on every position, and show the supply at lock time alongside current supply so dilution is visible rather than inferred. |
| **If you reject the risk** | Require `mint_authority == None` at lock time. That is a one-line change to `validate_mint` and it **excludes almost the entire addressable market** — any token that can still mint. It would also need a redemption-time re-check, since an authority can be dropped and the check would then be inconsistent. |

```
D4 — RISK ACCEPTANCES

  R13 (off-platform redemption front-running)
    [ ] ACCEPTED, with the disclosure requirements in 4.1
    [ ] REJECTED -> I understand this means abandoning transferability
                    or the no-blocking guarantee (SI-3.4)

  O-9 (supply inflation after lock)
    [ ] ACCEPTED, with the display requirements in 4.2
    [ ] REJECTED -> require mint_authority == None, excluding most tokens

  Authorised by: ____________________   Date: __________
```

---

## 4a. D5 — Disclosing R25 to Metaplex

Added 2026-12-02. This was previously a paragraph inside the report; it is a
decision, so it belongs on the sign-off surface.

| | |
|---|---|
| **What is being asked** | permission to send [`r25-upstream-report.md`](r25-upstream-report.md) to Metaplex maintainers, and under whose name |
| **What the report contains** | that three functions in `mpl-core` 0.12.1's `hooked` module exceed Solana's 4,096-byte SBF stack frame, with exact offsets, the source locations, a probable root cause, a suggested direction, and a **25-line standalone reproduction** (`docs/security/r25-repro/`) that depends only on `mpl-core` and `solana-program` |
| **What it does NOT contain** | no Phew Run source, no program ID, no key material, no deployment detail, no business information. The reproduction was written specifically so none of that is needed. The report does name Phew Run as a custody protocol in explaining why the path matters |
| **Why it is worth doing** | the bug affects every integrator who calls `mpl_core::Asset::deserialize`. On SBF a frame overflow is not a trap, and `cargo build-sbf` **exits 0** while printing `Error:` three times, so an integrator can ship it without noticing. Phew Run avoids the path by using `BaseAssetV1`; others will not |
| **Why it is a decision and not a task** | it is an **outward-facing disclosure to a third party**. It attaches Phew Run's name to a security claim about someone else's code, before Phew Run has been audited, and it tells a third party what this protocol depends on and that it is being security-reviewed. Those are the owner's calls, not engineering's |
| **The honest downside** | the claim could be wrong in part. The report separates what was measured from what was inferred (§0), and all four inferences are flagged as hypotheses with stated confidence — but a maintainer may still disagree with the root cause, and a public disagreement would be attached to this project's name |
| **Recommendation** | **disclose, privately, under a project address rather than an individual's.** Use Metaplex's private security contact rather than a public issue. The reproduction makes the claim easy to verify in under a minute, which is the best defence against it being wrong in a costly way |
| **If you decline** | nothing breaks. R25 stays `MITIGATED` with the symbols confirmed absent from the shipped artifact and `mpl-core` pinned. The report stays in the repository, unsent. **No claim will be made anywhere that mpl-core has fixed or acknowledged anything** |

```
D5 — R25 UPSTREAM DISCLOSURE

  [ ] APPROVED — send the prepared report to Metaplex's private security
      contact, attributed to: ________________________________
      (a project address, not an individual, unless named here)

  [ ] APPROVED WITH CHANGES — changes required: ____________________

  [ ] DECLINED — the report stays unsent. R25 remains MITIGATED and no
      upstream remediation is claimed anywhere.

  Authorised by: ____________________   Date: __________
```

**Until this is signed, the report is not sent.** It has not been sent, no
draft has been shared with anyone outside this repository, and no issue,
email, or advisory has been filed.

---

## 5. What I will not do without these signatures

- Generate, handle or display any private key.
- Change `declare_id!`, rebuild the shipping artifact, or re-baseline the hash.
- Create a multisig or transfer any authority.
- Deploy anywhere, including devnet.
- Choose `--final` or any irreversible option.
- Relax `validate_mint`, the freeze-authority rejection, or the fee policy.
- Mark R13 or O-9 as accepted.
- Send the R25 report to Metaplex, or to anyone, or file any issue or advisory about it — and never under the owner's name without D5 signed.
- Push to `main` or open a pull request.

## 6. Cost of leaving these open

| Decision | What stays blocked |
|---|---|
| **D1** | every deployment; the external audit has no valid target; genuine loader-deployment evidence (V-1) is unobtainable |
| **D2** | mainnet. Also: the default if undecided is the **worst** option — the deploying wallet silently becomes a single-EOA upgrade authority |
| **D3** | nothing immediately, but it must precede any move to immutability |
| **D4** | nothing technically. The risks are live and **unowned**, which means they are being carried without anyone having agreed to carry them |
| **D5** | nothing of Phew Run's. What stays blocked is **other integrators finding out**, which is the point of disclosing rather than a cost to this project |

**Not blocked by any of these:** reconciliation runner work (S1), deployment
isolation (S3), remaining validator coverage, and the
NFT identity-brief workstream.
