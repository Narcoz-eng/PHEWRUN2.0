# D2 — the ten-item review, and whether Option C can be verified

**Mandate:** §2 and §3 of the owner brief of 2026-12-03.
**Scope:** review only. **No production source was changed to produce this
document**, and the artifact is unchanged at
`54084ac6dc440b53aeadd39a95b9ec78b2b175911fff2e3afe824fb367e9ecc3`.

The ten items are read from the actual file,
[`upgrade-authority-policy.md`](upgrade-authority-policy.md) §8a, not from a
summary of it. Where this review disagrees with that file, the file has been
corrected rather than left standing — item 9 is the case, and the correction is
the owner's, not mine.

---

## 0a. Status update — 2026-12-03, second owner direction

The architecture of Option C is **conditionally accepted**: Squads multisig,
**3-of-5**, a **72-hour** upgrade timelock, no single signer able to authorise
an upgrade, no backend or deployment-automation bypass, and **no hidden
emergency bypass**.

Configuration is **deferred**, by instruction:

> *"D2 cannot be configured or declared complete until F-10 is resolved and the
> final program identity is established. Do not create a Squads vault for a
> provisional or changing program identity."*

This confirms, as an instruction, what §2 below had already concluded from the
facts. Both statements are worth keeping distinct:

| | |
|---|---|
| What §2 found | D2 **cannot** be verified — there is no deployed program, so no upgrade authority exists to configure and nothing on chain to check |
| What the direction adds | D2 **must not** be configured early even if someone found a way to, because a vault created now would govern an address that is going to change |

So the status is unchanged in substance — **BLOCKED behind F-10** — and the
reason is now twofold: it is impossible, *and* attempting it would create
governance that has to be torn down. The eight-step plan in §2 stands as
written; its step 1 is F-10, and that is the only step that can begin.

**Nothing has been created.** No vault, no signer set, no timelock, no
proposal. No signer identity or address has been invented, as §3 of the
original mandate requires.

---

## 0. The two sentences that matter before the table

**On item 9.** The earlier wording, "it has no custodian, and that is the
design", is withdrawn. It was true about keys and misleading about power. The
accurate statement is:

> **No independent private key holds the delegate. The program's code exercises
> the PDA authority, and control of the upgrade path therefore controls the
> effective burn capability.**

**On the shape of the risk.** §9 of the mandate asked whether the protocol can
prevent *external* stranding. Measured answer: **no, and it never could** —
three stranding paths are open today with no delegate, no Design B and no
upgrade authority involved ([`external-stranding-analysis.md`](external-stranding-analysis.md)).
Design B neither opens nor closes them. That does not reduce what Design B
adds; it means the owner has **two** decisions, not one.

---

## 1. The ten items

Each item carries the fields the mandate requires. "Status" uses the mandate's
own vocabulary: CLOSED / MITIGATED / OPEN / BLOCKED.

### Item 1 — Multisig threshold and signers

| Field | Content |
|---|---|
| **Existing policy** | §4 Stage 1: Squads, 3-of-5, five distinct humans, five distinct hardware wallets, no two in one household or jurisdiction, no signer key reused for anything else, published membership. |
| **Actual implementation** | **None.** No multisig exists. `Anchor.toml` has `cluster = "Localnet"` and nothing is deployed anywhere. |
| **Design B impact** | Raises the stakes, not the threshold. 3-of-5 was chosen against fund theft; it would now also govern the power to strand principal. |
| **Upgrade authority impact** | Total. The signer set *is* the upgrade authority. |
| **Exploit path** | Three colluding or compromised signers deploy a `phew_lock` that drains every vault (possible today, delegate or not) or that burns NFTs of un-redeemed positions (Design B only). |
| **Mitigation** | Threshold plus the §4 custody rules plus the 72-hour timelock plus §6 monitoring. All four are procedural. None is on-chain today. |
| **Residual risk** | Collusion at threshold is unmitigated by design — that is what a threshold means. |
| **Evidence** | Policy text only. No governance control exists to test. |
| **Status** | **BLOCKED** — cannot be implemented before the program ID is resolved (F-10). |
| **Owner decision** | **Required:** the five people and their jurisdictions. |

### Item 2 — Timelock duration

| Field | Content |
|---|---|
| **Existing policy** | 72 hours at launch. |
| **Actual implementation** | None. The BPF loader provides **no** timelock (§1.2); every delay is a property of the key holder. |
| **Design B impact** | None directly. See item 4: the burn power raises the pressure to ship fast, and 72h must not be shortened to relieve it. |
| **Upgrade authority impact** | The timelock *is* a property of the authority, so an authority configured without one has none. |
| **Exploit path** | A governance configuration that keeps the threshold but drops the timelock removes the entire detection window, and nothing on chain would show the difference. |
| **Mitigation** | Squads' own timelock, **verified against Squads' audited program**, plus §6 monitoring of the authority's configuration, not only of upgrades. |
| **Residual risk** | A third party's feature set is a dependency. If Squads' timelock semantics differ from this document's assumption, the policy is wrong and silently so. |
| **Evidence** | None. Not verified against Squads' documentation or program; §4 already flags this as required before adoption. |
| **Status** | **OPEN** — pending that verification. |
| **Owner decision** | **Required:** 72h vs 24h, accepting §7's no-emergency-override trade. |

### Item 3 — Upgrade proposal and approval procedure

| Field | Content |
|---|---|
| **Existing policy** | §5: written proposal → published diff and artifact hash → `scripts/check-artifact.sh` green on the exact commit → CI green on that SHA → 2 signer reviews → queue → 72h → execute. |
| **Actual implementation** | The *technical* half exists and works: `scripts/check-artifact.sh`, the pinned baseline in `artifact-baseline.json`, and the CI `program` job. The *governance* half does not exist. |
| **Design B impact** | **Yes.** Any upgrade touching `redeem`, `create_token_lock`, the `config` PDA seeds or the `CreateV2` plugin list is burn-power-relevant and needs that stated in the proposal plus a third reviewer. |
| **Upgrade authority impact** | The authority can execute an upgrade without following any of this. The procedure binds people, not the loader. |
| **Exploit path** | A proposal whose published diff does not correspond to the deployed bytes. The defence is byte verification, not review. |
| **Mitigation** | Reproducible build + SHA-256 comparison of on-chain ProgramData against the reviewed artifact, as a required post-execution step. |
| **Residual risk** | Reproducibility is asserted by our own build, not independently reproduced by a third party. |
| **Evidence** | `scripts/check-artifact.sh`; artifact `54084ac6…` **unapproved**; CI `program` job fails until it is approved, deliberately. |
| **Status** | **MITIGATED** technically, **BLOCKED** procedurally. |
| **Owner decision** | Not required for the procedure; required for the artifact. |

### Item 4 — Emergency security response

| Field | Content |
|---|---|
| **Existing policy** | §7: within the timelock, pause creation, publish, queue the fix. The timelock is never bypassed. |
| **Actual implementation** | `set_creation_paused` exists and **provably cannot affect redemption** — `redeem` takes no config account and no admin signer. |
| **Design B impact** | **Yes, and the honest consequence: there is no emergency response to a burned-NFT lockout.** It is irreversible. |
| **Upgrade authority impact** | The only actor that *could* build a recovery path is the upgrade authority, which is precisely why no recovery path may exist. |
| **Exploit path** | A recovery instruction, however well guarded, is an administrative route to user principal. Adding one defeats **I10** and converts a stranding incident into a theft capability. |
| **Mitigation** | Prevention (no reachable burn path in our own code outside redeem) and detection (`CHAIN_SELF_INCONSISTENT`, CRITICAL, 15-minute objective). **Monitoring is detection, not recovery, and must never be described as prevention.** |
| **Residual risk** | A stranded position stays stranded. Permanently. For everyone. |
| **Evidence** | `a13`, `a17` (no admin gate in redeem); `a24`–`a26` (`finalize_nft` cannot reach the asset); `s7` (maturity does not heal a burn); the §7 classification suite for detection. |
| **Status** | **OPEN** — an accepted-risk decision, not a control. |
| **Owner decision** | **Required:** explicit acceptance that there is no recovery. |

### Item 5 — Key rotation and signer compromise

| Field | Content |
|---|---|
| **Existing policy** | §8. Below threshold: rotate the one signer. At or above: assume total compromise. |
| **Actual implementation** | None; no keys exist. |
| **Design B impact** | **None.** A stolen signer key cannot burn anything by itself — no key can sign for a PDA. Measured: `s3`, where `config.authority` is refused `Custom(26)`. |
| **Upgrade authority impact** | A stolen key below threshold is contained; at threshold it is the item 1 scenario. |
| **Exploit path** | Silent accumulation: three keys compromised over months, used once. |
| **Mitigation** | Hardware-only, single-purpose keys, periodic proof-of-possession, published membership so an unexpected signer is visible. |
| **Residual risk** | Compromise is not detectable until use. |
| **Evidence** | `s3`. |
| **Status** | **BLOCKED** (no keys yet). |
| **Owner decision** | Not required. |

### Item 6 — Upgrade audit trail

| Field | Content |
|---|---|
| **Existing policy** | Proposal, diff, artifact SHA-256 before and after, CI run id, exact tested commit, signer set, queue and execution timestamps. Published. |
| **Actual implementation** | Partially, as repository practice: `artifact-baseline.json`, the finding register, the test inventory, and commit-accurate evidence attribution. Nothing for upgrades, because there have been none. |
| **Design B impact** | **Yes.** Each record must state whether burn power was affected, so a later reader can tell which release first held it. |
| **Upgrade authority impact** | An upgrade emits **no on-chain event** (§1.2) — the trail is entirely a thing we choose to write. |
| **Exploit path** | An unlogged upgrade. The chain will not tell you; only ProgramData's hash and slot will. |
| **Mitigation** | §6 monitoring of ProgramData itself — hash and last-modified slot — alerting on any change whether or not it was announced. |
| **Residual risk** | Monitoring that is not yet built detects nothing. |
| **Evidence** | §6 of the policy; not implemented. |
| **Status** | **OPEN**. |
| **Owner decision** | Not required. |

### Item 7 — Program immutability trade-offs

| Field | Content |
|---|---|
| **Existing policy** | Not before an external audit. §3 Option D; Stage 2 criteria in §4. |
| **Actual implementation** | Program is upgradeable in principle and **not deployed at all** in fact. |
| **Design B impact** | **Cuts both ways.** Immutability would permanently remove the upgrade-authority burn risk *and* permanently freeze any `redeem` bug, leaving every position unredeemable and unfixable. |
| **Upgrade authority impact** | `--final` is irreversible and is itself an exercise of the authority. |
| **Exploit path** | Not an attack; a trap. `--final` on a binary with a redemption defect is a total, permanent loss with no attacker. |
| **Mitigation** | The six Stage 2 preconditions, of which "independent external audit complete" (level **G**) does not hold. |
| **Residual risk** | Staying upgradeable keeps the item 1 risk alive indefinitely. |
| **Evidence** | No audit exists. Highest evidence level reached is **F** (run #18). |
| **Status** | **OPEN**, correctly deferred. |
| **Owner decision** | **Required eventually**, not now. **Immutability must not be used as a substitute for D2.** |

### Item 8 — Upgrade authority custody

| Field | Content |
|---|---|
| **Existing policy** | Squads multisig, hardware wallets only, no key on any machine touching production infrastructure, documented recovery per signer. |
| **Actual implementation** | None. |
| **Design B impact** | **Yes — this is the item that gates the release.** Custody diligence must be complete *before* Design B activates, not alongside it. |
| **Upgrade authority impact** | Definitional. |
| **Exploit path** | A signer key on a laptop that also runs the backend; a cloud KMS a CI job can reach; two signers in one household. |
| **Mitigation** | The §4 rules, plus a written attestation per signer before the release. |
| **Residual risk** | Attestations are self-reported. |
| **Evidence** | None. |
| **Status** | **BLOCKED**. |
| **Owner decision** | **Required.** |

### Item 9 — `PermanentBurnDelegate` authority custody

| Field | Content |
|---|---|
| **Existing policy** | §8a item 9, **as corrected 2026-12-03 at the owner's direction.** The prior wording ("it has no custodian") is withdrawn as incomplete and misleading. |
| **Actual statement** | **No independent private key holds the delegate. The program's code exercises the PDA authority, and control of the upgrade path therefore controls the effective burn capability.** Mechanically: authority is `PluginAuthority::UpdateAuthority` → the collection → the `config` PDA; a PDA has no private key and cannot independently sign; the program must `invoke_signed` under validated seeds inside the redemption flow. |
| **What this does give** | No backend API key, admin EOA, multisig signer or cranker independently possesses a burn capability — the mandate's requirement. Measured: `s3` (the admin key is refused `Custom(26)`), `s10` (nothing can be minted into the production collection at all without the program — four attempts, all refused, so the delegate can never be attached to an asset the program did not create). |
| **What this does not give** | Any protection against a malicious or compromised upgrade. A replacement binary inherits the PDA and can exercise the delegate against any asset carrying it. **The first fact is not a defence against the second.** |
| **Design B impact** | This item exists because of it. |
| **Upgrade authority impact** | The upgrade authority is the effective custodian. There is no second boundary behind it. |
| **Exploit path** | Malicious upgrade → `invoke_signed` as `config` → `BurnV1` on any un-redeemed position NFT → principal permanently stranded, vault balances unchanged, reconciliation otherwise clean. |
| **Mitigation** | Items 1–3 and 8 (governance), plus the destroyed-credential detection at CRITICAL. Nothing prevents it. |
| **Residual risk** | **Permanent financial denial of service on every position minted under Design B**, exercisable by the upgrade authority alone. Also measured: the delegate is **not immutable** — `s5` shows the update authority can `RemovePluginV1` it, and after removal can no longer burn. So "Permanent" means permanent against the *owner*, not against the authority. That direction is benign (it gives power up, not away), but §8a must not imply the delegate is fixed once minted. |
| **Evidence** | `s3`, `s5`, `s9`, `s10`, `p6`, `p7`, `p8` — all evidence level **C** against the real pinned mpl-core binary. |
| **Status** | **OPEN — the gating item.** |
| **Owner decision** | **Required.** This is D2. |

### Item 10 — Preventing a single operator from exercising destructive power

| Field | Content |
|---|---|
| **Existing policy** | Four layers: (a) no key can sign for the PDA; (b) `redeem` requires the asset owner's signature and takes no admin account; (c) no permissionless or administrator burn path exists; (d) changing any of that requires 3-of-5 and 72 hours. |
| **Actual implementation** | (a), (b) and (c) are properties of the current binary and are measured. (d) does not exist. |
| **Design B impact** | **(d) becomes load-bearing.** (a)–(c) are properties of the *shipped bytes*; only (d) stops the bytes being replaced. |
| **Upgrade authority impact** | It is the only actor that can defeat (a)–(c), and it defeats all three at once. |
| **Exploit path** | One operator holding the upgrade authority — which is Option A, i.e. **the default if no decision is made** — is a single operator with every destructive power in the system. |
| **Mitigation** | Making (d) real. Nothing else in the list helps against the authority. |
| **Residual risk** | Until the multisig exists, the system is in Option A by omission. |
| **Evidence** | (b): `a13`, `a17`, `t_redeem_account_list_contains_no_admin_gate`. (c): `a24`, `a25`, `a26`. (a): `s3`, `s10`. (d): none. |
| **Status** | **OPEN**, and the most urgent of the ten. |
| **Owner decision** | **Required** — it is the same decision as item 1. |

### Summary

| Item | Status | Owner decision required |
|---|---|---|
| 1 Threshold and signers | BLOCKED | **Yes** |
| 2 Timelock duration | OPEN | **Yes** |
| 3 Proposal procedure | MITIGATED technically / BLOCKED procedurally | Artifact only |
| 4 Emergency response | OPEN (accepted risk) | **Yes** |
| 5 Key rotation | BLOCKED | No |
| 6 Audit trail | OPEN | No |
| 7 Immutability | OPEN (deferred) | Later |
| 8 Authority custody | BLOCKED | **Yes** |
| 9 Delegate custody | **OPEN — gating** | **Yes** |
| 10 Single-operator prevention | OPEN | **Yes** |

**Nothing is CLOSED.** Nine of ten items are blocked or open, and the single
root cause of most of it is that **no upgrade authority exists to configure**,
because nothing is deployed and the declared program ID has no key.

---

## 2. §3 — Can Option C be verified? No. Here is exactly why.

The mandate is explicit that a written policy is not enforcement and that D2
must not be called closed without on-chain evidence. There is no on-chain
evidence, and there cannot be yet.

| # | Required | Actual | Verifiable? |
|---|---|---|---|
| 1 | Who controls the Squads vault | No vault exists | No |
| 2 | The exact upgrade-authority address | None. Nothing is deployed. | No |
| 3 | The exact multisig threshold | None | No |
| 4 | The five signer identities | **Not in the repository.** Inventing them is forbidden and they are not invented here. | No |
| 5 | How the timelock is enforced | By Squads' program, unverified against their audited release | No |
| 6 | Whether an alternate upgrade path exists | The BPF loader honours the authority and nothing else (§1.1) — so the alternate path is "whoever holds the authority", which today is nobody | Partly, from the loader's semantics |
| 7 | Whether authority transfer can bypass the process | `set-upgrade-authority` is a single call by the authority. Under a multisig it needs the threshold; under an EOA it needs one signature. | Reasoned, not verified |
| 8 | Whether governance config can change below threshold | A Squads property; unverified | No |
| 9 | If signers become unavailable | §8 "If keys are LOST": below threshold, rotate; at threshold, the program is frozen at its current bytes forever | Policy only |
| 10 | A critical vulnerability found during the 72h delay | §7: pause creation (cannot affect redemption), publish, let the timelock run. **No override.** | Policy only |
| 11 | Detecting and challenging a malicious proposal | §5 + §6: published diff, artifact hash, CI on the exact SHA, ProgramData monitoring | Designed, not built |
| 12 | Verifying deployed bytes against reviewed source | `scripts/check-artifact.sh` + on-chain ProgramData hash comparison | Half built — the local half works |

**Conclusion: D2 Option C is BLOCKED, and it is blocked behind F-10, not
behind a decision.** The declared program ID `PhewLock1111…` is a hand-written
vanity string for which **no private key exists and none can be produced**
(policy §2). Until a real program ID is set, there is no program to deploy, no
authority to transfer, and nothing for a multisig to hold. Creating a Squads
vault before that would be configuring governance over an address that will
change — and changing the program ID changes every PDA, every vault ATA and
the artifact hash.

### The implementation and verification plan, in the only order that works

1. **Decide the program ID** (F-10) and set `declare_id!`. Rebuild.
   Re-baseline the artifact. Re-run everything. This invalidates
   `54084ac6…` by design, so approving that hash as a *deployment* candidate
   would be approving the wrong bytes.
2. Add `security_txt` with a real contact (policy §2).
3. Create the Squads vault, 3-of-5, 72-hour timelock, with the five signers
   from item 1, and record the vault address.
4. **Verify the timelock against Squads' audited program version**, in
   writing, before relying on it.
5. Deploy, and transfer the upgrade authority to the vault **in the same
   session** — a deploy followed by "we will move it tomorrow" is Option A for
   a day, holding real funds.
6. Verify on chain, and publish:
   ```
   solana program show <PROGRAM_ID>          # Authority == vault address
   solana account <PROGRAMDATA_ADDRESS>      # hash matches the audited artifact
   ```
   Record both against the exact commit and CI run.
7. Rehearse one full upgrade on devnet end to end, including waiting out the
   timelock and verifying bytes. **An upgrade process that has never been
   executed is a plan, not a capability.**
8. Only then may D2 be marked MITIGATED. It cannot be marked CLOSED while the
   program remains upgradeable, because the residual risk is the authority
   itself.

### What must not be done to make this look finished

- Do not create the multisig before the program ID is settled.
- Do not record signer identities in this repository without the owner's
  instruction.
- Do not describe the timelock as enforced before step 4.
- Do not mark D2 CLOSED on the strength of this document. It is analysis.
