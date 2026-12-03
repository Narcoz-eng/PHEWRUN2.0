# Upgrade Authority Policy (O-1)

**Status: DECISION REQUIRED. Nothing here has been applied, and no
irreversible option has been taken.** This document sets out who may upgrade
`phew_lock`, under what conditions, what the alternatives cost, and which
configuration is recommended. The final choice — in particular whether to
deploy `--final` — belongs to the project, not to this review, because it
cannot be undone.

Date: 2026-12-01 · Closes the analysis half of O-1, which
`final-security-validation.md` records as *"the largest residual risk in the
system"*.

---

## 1. Why this is the largest residual risk

Everything else in `docs/security/` protects the protocol from its users, its
integrations and its own operators. The upgrade authority is the one key that
protects nothing, because it can replace the protocol.

The sharpest form of the problem is specific to this codebase. `phew_lock` was
deliberately built so that **no admin can block a redemption** — invariant
SI-3.4, enforced structurally rather than by a check:

> `Redeem` and `FinalizeNft` contain no `GlobalConfig` account and no admin
> signer. There is no pause flag to read and no authority to consult.
> — `programs/phew-lock/src/lib.rs`

That is a real and unusually strong guarantee. It is also **entirely
conditional on the program bytes not changing.** A holder of the upgrade
authority can deploy a `phew_lock` in which `Redeem` does take a config
account, does read a pause flag, and does refuse. No account the user holds,
no signature they control and no on-chain state protects them from that.

So the honest statement of the control hierarchy is:

| Capability | Held by | Can it stop a redemption? |
|---|---|---|
| `set_creation_paused`, `set_lock_fee`, `set_max_positions`, `allow_mint` | `config.authority` | **No.** By construction. |
| `propose_authority` / `accept_authority` | `config.authority`, after a slot timelock | **No.** |
| **Replace the program** | **upgrade authority** | **Yes. Completely, and for every position at once.** |

The upgrade authority is strictly more powerful than every other control in
this system combined. It is also the only one with no on-chain constraint
whatsoever today.

### 1.1 What the authority can actually do

Via the BPF upgradeable loader, the holder of the upgrade authority can:

1. **Upgrade the program** — replace the executable bytes with anything,
   taking effect at the next slot, with no notice and no user action. The new
   code inherits every existing PDA and every vault, because the vault
   authority is a PDA of the program ID, not of the code.
2. **Transfer the authority** to any other key
   (`solana program set-upgrade-authority`).
3. **Relinquish the authority permanently** by setting it to none
   (`--final`), which is irreversible.
4. **Close the program**, which makes it non-executable and reclaims the
   ProgramData lamports. Solana's own documentation states a closed program's
   address cannot be reused. *Confirm this against the loader's current
   behaviour before relying on it either way — if it holds, a close is a
   permanent, total loss of every vault, because the PDAs can never be signed
   for again.*

Items 1 and 4 are both total-loss paths. Neither requires any user's
cooperation.

### 1.2 What the loader does NOT give us

| Protection people assume exists | Reality |
|---|---|
| A timelock on upgrades | **None.** The loader applies an upgrade in the next slot. Any delay must come from the layer that holds the key. |
| An on-chain announcement or event | None. An upgrade is not a protocol event and emits nothing the indexer would see. |
| A per-instruction or partial upgrade | No. It is all of the bytes or none. |
| Veto by users or by a guardian | None exists in the loader. |
| Rollback | Only by deploying the previous bytes as a new upgrade — which needs the same authority that was just abused. |

**Therefore: every delay, every approval requirement and every separation of
duties in this document is a property of the KEY HOLDER, not of Solana.**
Choosing the key holder *is* choosing the policy.

---

## 2. 🔴 BLOCKER found while writing this: the declared program ID has no key

This must be resolved before any deployment, and before the independent audit,
not after.

```
programs/phew-lock/src/lib.rs:39
  declare_id!("PhewLock11111111111111111111111111111111111");

$ solana address -k target/deploy/phew_lock-keypair.json
  2aczuNTKm5sToz7wRLVLTGuFV8PzheH66aUheTvYc9Lb
```

`PhewLock1111…` is a hand-written vanity string. **No private key for it
exists**, and none can be produced — it was never generated from a keypair. It
works today only because LiteSVM's `add_program` installs a program at an
arbitrary address without needing to sign for it, and because the CI validator
job uses `--bpf-program`, which does the same thing.

A real deployment cannot do that. Consequences, all of which land before
launch:

1. **The program ID must change** to an address whose keypair is held (either
   the existing `2aczuNTKm5s…`, or a freshly generated or vanity-ground key).
2. Changing `declare_id!` **changes the program bytes**, so the pinned
   artifact SHA-256 `ad9ffb02982d07d5…` will change and
   `scripts/check-artifact.sh` will correctly fail until it is re-baselined.
3. It **changes every PDA**: `config`, every `position`, every `mint_allow`,
   and therefore every vault ATA. Every golden address in both test harnesses
   moves.
4. The full suite must be re-run and the artifact re-baselined **before** the
   audit, or the auditor reviews bytes that will never be deployed.

The sequencing is therefore: *set the real program ID → rebuild → re-baseline
→ re-run everything → then audit → then deploy.* Doing it in any other order
means auditing the wrong artifact.

**Also missing: `security_txt`.** There is no in-program contact for a
researcher who finds a vulnerability, which in practice means the first
notification arrives as an exploit. Add `solana-security-txt` with a contact,
a policy URL and the source repository before mainnet.

---

## 3. The options, with what each actually costs

### Option A — Single EOA (one person's keypair)

The default if nothing is decided, because `solana program deploy` assigns the
authority to the deploying wallet.

| | |
|---|---|
| Who can upgrade | whoever holds one private key |
| Delay | none |
| Failure modes | key theft, phishing, a compromised laptop, a lost key, one person being coerced, one person leaving |
| Blast radius | every vault, immediately |

**Rejected for any deployment holding user funds.** It makes the entire
protocol a single-key custody service with extra steps. It is also exactly the
configuration an auditor will flag first.

### Option B — Multisig, no timelock

| | |
|---|---|
| Who can upgrade | any *m* of *n* signers |
| Delay | none |
| Failure modes | *m* keys compromised or colluding; a malicious upgrade lands before anyone outside the signer set can react |
| Blast radius | every vault, immediately |

Removes the single point of failure. Does **not** give users or integrators any
window in which to observe a pending change and exit. For a protocol whose
positions are tradable instruments held by third parties, that window is most
of the value.

### Option C — Multisig + timelock  ← **recommended for launch**

| | |
|---|---|
| Who can upgrade | *m* of *n*, and only after the timelock elapses |
| Delay | the configured timelock (recommended **72 hours**) |
| Failure modes | *m* keys compromised AND nobody notices for the whole timelock window |
| Blast radius | every vault, but only after a publicly observable delay |

The timelock is the control that converts "trust the signers" into "verify the
change". It is only worth anything if someone is watching, which is why §6
makes monitoring part of the policy rather than an afterthought.

**Cost, stated plainly:** a critical bug cannot be hot-fixed. With a 72-hour
timelock, a live exploit must be answered with the tools the program already
has — `set_creation_paused` stops new locks immediately, and the vaults'
contents are reachable only through `redeem`, which cannot be paused by
anyone. §7 covers that case.

### Option D — Immutable (`solana program deploy --final`)

| | |
|---|---|
| Who can upgrade | **nobody, ever** |
| Delay | n/a |
| Failure modes | **any bug is permanent** |
| Blast radius | n/a for upgrades; total for an undiscovered custody bug |

This is the only configuration in which SI-3.4 is unconditionally true, and
the only one where "no admin can block your redemption" needs no footnote. It
is genuinely the strongest end state.

**It is the wrong state to launch in, and this codebase is the evidence.** In
the two most recent review cycles alone, three defects were found that would
each have been permanent under Option D:

| Finding | Effect if unfixable |
|---|---|
| **R-06** mutable transfer-fee authority | position promises 99,000, redemption *succeeds*, claimant receives **0**, NFT consumed |
| **R-06** outbound-fee shortfall | promised 95,000, delivered **90,250**, on an honest mint, with no attacker |
| **T-1b** live `freeze_authority` | lock accepted, vault frozen, redeem fails forever, **200,000 permanently inaccessible**, on a plain legacy SPL mint with no extensions |

All three were in mint-validation logic, all three were found by tests written
*after* the code was believed complete, and none had been found by the reviews
before them. A protocol that discovered that much in its most recent cycle has
not yet earned irreversibility. `--final` is a reward for a track record, not
a substitute for one.

**And it must never be chosen by accident.** `--final` is a flag on an
ordinary deploy command. There is no confirmation prompt and no undo.

### Option E — Program-controlled governance

Upgrade authority held by a governance program (token or council voted).

Deferred. It moves the trust into a second upgradeable program and a voting
mechanism, neither of which exists here, and it is not better than Option C
until there is a real constituency to vote. Revisit alongside Option D.

---

## 4. Recommended configuration

A two-stage policy. Stage 1 at launch, Stage 2 on evidence — not on a date
alone.

### Stage 1 — at launch: Squads multisig, 3-of-5, 72-hour timelock

```
upgrade authority  →  Squads multisig  "phew-upgrade"
                      threshold 3 of 5
                      time lock 72 h
                      members: 5 distinct humans, 5 distinct hardware wallets,
                               no two in one household or one jurisdiction
```

Squads is the de facto standard Solana multisig and supports a configurable
time lock together with separate proposer / voter / executor roles. **Verify
the exact capabilities and the current audited program version against Squads'
own documentation before adoption** — this document should not be the source
of truth for a third party's feature set, and the whole policy rests on that
time lock actually being enforced by their program.

Non-negotiable properties of the signer set:

- **5 distinct people.** Not 5 keys one person holds. Not 3 people and 2
  backups in the same safe.
- **Hardware wallets only.** No upgrade signer key may exist on an
  internet-connected machine, in a password manager, in CI, or in any cloud
  KMS that a CI job can reach.
- **No signer key is ever used for anything else** — not for deploys, not for
  the treasury, not for `config.authority`, not as a fee payer.
- **Published membership**, by role, so an upgrade proposal can be scrutinised
  by people outside the signer set.

### Stage 2 — later: migrate toward immutability

Every one of these must hold, together, before Stage 2 is even proposed:

1. An independent external audit is **complete**, with every Critical and High
   finding remediated and re-reviewed.
2. The program has been live on mainnet for **≥ 6 months** with no critical
   incident.
3. No upgrade has been needed for **≥ 3 months**.
4. The full validator and CI evidence set is green on the exact artifact
   deployed — same SHA-256, re-verified against the chain.
5. A second, independent audit of the final bytes, or a public bug bounty that
   has run long enough to be meaningful.
6. The Token-2022 policy decision (O-8) is settled, since Approach B would
   require a program change and so must be resolved **before** immutability,
   not after.

Stage 2 then goes to `--final`, deliberately, as its own announced event.

### Separation from the operational authority

These are different keys with different thresholds, and conflating them is a
common and expensive mistake:

| Authority | What it controls | Recommended holder |
|---|---|---|
| **Upgrade authority** | the program bytes — i.e. everything | 3-of-5 multisig, 72 h timelock, hardware only |
| **`config.authority`** | lock fee (bounded by the immutable `max_lock_fee_lamports`), creation pause, position cap, `allow_mint` | 2-of-3 multisig, **no** timelock |
| **`config.treasury`** | receives protocol fees, never principal | a separate multisig; may be a different set entirely |
| **Deployer / fee payer** | pays for the deploy transaction | a hot key holding only gas; **never** an authority |

`config.authority` deliberately has **no** timelock, for two reasons.
`set_creation_paused` is the only fast incident response available (§7), and a
timelock on it would mean the protocol keeps accepting deposits for 72 hours
into a bug that is already known. And its power is bounded on chain: the fee
ceiling is immutable, and nothing it touches can reach `redeem`. The authority
*transfer* for that role already has its own on-chain timelock
(`propose_authority` / `accept_authority`), which is the part that matters.

---

## 5. The upgrade process

No upgrade is legitimate unless every step below is satisfied. Steps 1–4 happen
before the timelock starts.

1. **Proposal.** A written change description, in the repository: motivation,
   full diff, the exact resulting artifact SHA-256, the migration or
   state-compatibility analysis, and the rollback plan. An upgrade with no
   written rollback plan is not ready.
2. **State compatibility review.** `GlobalConfig` and `LockPosition` are live
   accounts with existing bytes. Any field reordering, any type change, any
   use of `_reserved` must be shown to deserialise existing accounts
   correctly, including positions created under the previous version. **This
   is the single most likely way an upgrade destroys funds**, and it is more
   likely than a logic bug, because it fails silently.
3. **Full evidence set re-run on the candidate artifact**: SBF stack gate,
   `cargo deny`, both test harnesses, the validator job, and the artifact gate
   re-baselined with a documented justification in
   `docs/security/remaining-risks.md`.
4. **Independent review** by someone who did not write the change. For a
   change touching custody, redemption or mint validation, by an external
   reviewer.
5. **Publish and announce**, naming the timelock expiry, before the timer
   starts. A timelock nobody was told about provides no exit window and is
   therefore not a control.
6. **Timelock elapses.** 72 h, observable on chain.
7. **Execute**, then **verify against the chain**: `solana program dump` the
   deployed bytes and byte-compare them against the reviewed artifact. The CI
   validator job already does exactly this comparison and is the tool for it.
8. **Record** the slot, the signature, the signer set, the before and after
   hashes, and the verification output.

### What must never happen

- An upgrade signed by a key that has ever touched an internet-connected host.
- An upgrade that skips the timelock, for any reason including an active
  exploit. If the timelock can be skipped under pressure, it is not a control
   — it is a formality. §7 exists so that there is a real answer instead.
- An upgrade whose artifact differs by even one byte from the reviewed one.
- `--final` as part of any routine deploy.
- Any upgrade authority key present in CI, in a `.env`, or in any cloud secret
  store reachable by automation.

---

## 6. Monitoring — the part that makes the timelock real

A 72-hour delay protects nobody if the only people who can see a pending
upgrade are the people who proposed it. All of the following are
**prerequisites of the policy**, not nice-to-haves:

| Watch | Trigger | Action |
|---|---|---|
| `ProgramData` account for `phew_lock` | any change to `upgrade_authority` or to the deployed hash | page immediately; an unannounced change is an incident |
| Squads multisig | any proposal created | announce publicly within 1 hour |
| Deployed bytes vs. the published artifact hash | any divergence | page immediately |
| `config.authority` and `config.pending_authority` | any change | page; cross-check against an approved proposal |
| Signer set membership | any add or remove | page |

None of this is built. It is a deployment prerequisite and belongs in the same
bucket as O-2's reconciliation runner.

---

## 7. Incident response, within the timelock

The question Option C has to answer: a critical bug is found in live code and
an upgrade is 72 hours away. What actually happens?

**Immediately available, no timelock, already implemented:**

1. **`set_creation_paused(true)`** — stops all new locks in one transaction.
   The exposure stops growing instantly. This is the single most valuable
   incident control the protocol has, and it is deliberately not timelocked.
2. **Public disclosure to holders**, with specific guidance. Because `redeem`
   cannot be paused by anybody, holders of unlocked positions can always
   withdraw, and telling them to do so is a real mitigation rather than
   advice to wait.
3. **Stop the indexer and the API** if the bug is reachable through them. This
   does not affect anyone's ability to redeem — redemption signs against the
   program directly, which is the point of the design.

**Not available, and the policy must say so:**

- There is no circuit breaker on redemption. By design. A protocol that could
  freeze withdrawals in an emergency is a protocol that can freeze
  withdrawals, and that trade was made deliberately (SI-3.4).
- There is no way to migrate positions out of a buggy program faster than the
  timelock. A migration is itself an upgrade.

**The uncomfortable case**, named rather than hidden: a bug that lets an
attacker drain vaults *and* cannot be mitigated by pausing creation. In that
scenario a 72-hour timelock is a 72-hour exploitation window, and the only
honest answers are (a) accept it as the cost of not holding a key that can
seize funds, or (b) hold an emergency-override key, which reintroduces exactly
the single point of failure the multisig exists to remove. **This policy
recommends (a).** That is a real risk acceptance and should be a conscious,
recorded decision by the project rather than an inherited default.

A shorter timelock (24 h) narrows that window at the cost of narrowing the
users' exit window by the same amount. The two are the same number pointing in
opposite directions, which is why 72 h is a recommendation and not a
calculation.

---

## 8. Key compromise and recovery

### If an upgrade signer key is compromised (below threshold)

1. Remove the member from the multisig — itself a multisig action, subject to
   the timelock unless Squads' configuration-change path is separate.
   **Verify which it is before an incident, not during one.**
2. Rotate to a new hardware key from a clean device.
3. Audit every proposal created since the suspected compromise.
4. Publish what happened.

### If the threshold is compromised (≥ 3 of 5)

The attacker can upgrade the program. There is no on-chain recovery: the
timelock is the only thing between them and every vault, and it runs on their
schedule.

The response is a race, and it is the reason §6 is mandatory:

1. The monitoring must fire the moment the proposal exists.
2. Disclose immediately and tell every holder of an unlocked position to
   redeem. They can, and nobody can stop them.
3. `set_creation_paused(true)` with the operational multisig — a different
   key set, which is the entire reason it is separate.
4. If any honest signer remains and the timelock has not elapsed, attempt to
   cancel the proposal.

**This is weak, and saying so is the point.** The probability of compromising
3 of 5 geographically separated hardware wallets must be kept low, because the
consequence cannot be made small. The signer-set rules in §4 are not
bureaucracy; they are the actual control.

### If keys are LOST (fewer than threshold remain)

The program becomes effectively immutable without having been declared so —
the worst of both worlds, since the guarantee is unverifiable by outsiders. It
argues for *n* = 5 rather than 3, and for documented, tested recovery
procedures per signer. Each signer must have a tested recovery path, and
"tested" means someone has actually restored from it.

---

## 8a. D2 sign-off sheet — the ten items, and what the burn delegate changes

Added 2026-12-03, because **Design B's activation is gated on this document
being signed**. Design B gives the `config` PDA a `PermanentBurnDelegate` on
every position NFT minted after it ships, which converts the upgrade authority
into a burn authority. Threat model:
[`burn-delegate-threat-model.md`](burn-delegate-threat-model.md).

Each item below states the recommendation, and — separately — whether the burn
delegate changes it. Most it does not; the ones it does are marked.

| # | Item | Recommendation | Changed by the burn delegate? |
|---|---|---|---|
| 1 | **Multisig threshold and signers** | **3-of-5**, Squads. Five distinct humans, five distinct hardware wallets, no two in one household or one jurisdiction. No signer may also hold a backend credential. | **Yes — it raises the stakes.** 3-of-5 was recommended against fund theft; it now also governs the power to strand principal. The threshold does not need to change, but the *custody diligence* does: see item 8. |
| 2 | **Timelock duration** | **72 hours** at launch. Long enough for a weekend, short enough to ship a security fix inside one incident window. | **No**, but see item 4: the burn power makes the "ship a fix fast" pressure higher, and 72h must not be shortened to relieve it. |
| 3 | **Upgrade proposal and approval procedure** | Written proposal → published diff and reproducible artifact hash → `scripts/check-artifact.sh` green on the exact commit → CI green on that exact SHA → 2 signer reviews → multisig queue → 72h → execute. | **Yes.** Any upgrade touching `redeem`, `create_token_lock`, the `config` PDA seeds, or the `CreateV2` plugin list is **burn-power-relevant** and needs an explicit line in the proposal saying so, plus a third reviewer. |
| 4 | **Emergency security response** | Within the timelock: pause creation (`set_creation_paused`, which **cannot** affect redemption — `a17`, `a13`), publish, queue the fix. The timelock is never bypassed. | **Yes, and the honest consequence:** there is **no** emergency response to a burned-NFT lockout. It is irreversible and unrecoverable by design (**I10** forbids an admin path to principal). Prevention and detection are the entire mitigation. |
| 5 | **Key rotation and signer compromise** | §8 of this document, unchanged. Below threshold: rotate the one signer. At or above threshold: assume total compromise. | **No.** A stolen signer key cannot burn anything — **no key can sign for a PDA.** This is the one place the PDA genuinely helps. |
| 6 | **Upgrade audit trail** | Every executed upgrade recorded with: proposal, diff, artifact SHA-256 before and after, CI run id, the exact tested commit, signer set, queue and execution timestamps. Published, not internal. | **Yes.** The record must also state, per upgrade, whether burn power was affected, so a future reader can tell which release first held it. |
| 7 | **Program immutability trade-offs** | Not before an external audit (level **G**, which does not exist). §3 Option D. | **Yes, and it cuts both ways.** Immutability would permanently remove the upgrade-authority burn risk — and permanently freeze any `redeem` bug, leaving every position unredeemable and unfixable. **Do not use immutability as a substitute for D2.** |
| 8 | **Upgrade authority custody** | Squads multisig; hardware wallets only; no key on any machine that touches production infrastructure; documented recovery for each signer. | **Yes.** Custody diligence must be completed **before** Design B activates, not alongside it. This is the item that gates the release. |
| 9 | **`PermanentBurnDelegate` authority custody** | **Corrected 2026-12-03 at the owner's direction; the earlier wording — "it has no custodian" — was incomplete and misleading, and is withdrawn.** The accurate statement: **no independent private key holds the delegate. The program's code exercises the PDA authority, and control of the upgrade path therefore controls the effective burn capability.** Mechanically: the authority is `PluginAuthority::UpdateAuthority` → the collection → the `config` PDA; a PDA has no private key and cannot independently sign; the program must `invoke_signed` under its validated seeds inside the redemption flow. So no backend API key, admin EOA, multisig signer or cranker independently possesses a burn capability — which is what the mandate requires — **and** a malicious or compromised upgrade can introduce unauthorized burn behaviour, which is what the mandate warns against. Both are true at once; the first is not a defence against the second. Measured: `s3` (no human key can burn), `s10` (nothing can even be minted into the collection without the program), `s5` (the delegate is removable by that same update authority, so it is not immutable either). | **This item exists because of it.** |
| 10 | **Preventing a single operator from exercising destructive power** | Four independent layers, three of which exist today: **(a)** no key can sign for the PDA (item 9); **(b)** `redeem` requires the asset owner's own signature and takes no admin account — measured by `a13`, `a17`, `t_redeem_account_list_contains_no_admin_gate`; **(c)** no permissionless or administrator burn path exists — `finalize_nft` holds no asset and no Core program, measured by `a24`, `a25`, `a26`; **(d)** changing any of that requires an upgrade, which requires 3 of 5 signers and 72 hours. | **Yes — (d) becomes load-bearing.** Layers (a)–(c) are properties of the shipped binary; only (d) stops the binary being replaced. |

### Added 2026-12-03: what §9 of the mandate turned up, and why it changes
### the shape of this decision

The ten items above are about *our* destructive power. Measuring §9 of the
mandate ("can the protocol prevent external stranding?") established that the
larger exposure is not ours at all:

| Measured | Who | Needs Design B? | Result |
|---|---|---|---|
| `s1` | the holder | no | burns an **immature** position's NFT; 250,000 stranded |
| `s2` | a marketplace with `BurnDelegate` | no | burns it; 150,000 stranded |
| `s4` | a marketplace with **`TransferDelegate`** | no | takes the asset, burns it as owner; 400,000 stranded |
| `s7` | the holder | no | pre-maturity burn; maturity does not heal it |

`s4` is the one to read twice. `TransferDelegate` is what an ordinary
escrowless listing requires, and the holder who grants it has consented to a
listing, not to the destruction of their claim.

**None of this is caused by Design B, and none of it is fixed by Design B.**
It is reachable today, on the current unmodified program, at evidence level C
against the real mpl-core binary. Full analysis:
[`external-stranding-analysis.md`](external-stranding-analysis.md).

The consequence for D2 is not that the decision gets easier. It is that the
stranding risk the delegate adds — upgrade-authority-initiated, affecting
holders who did nothing — sits on top of a stranding surface that is already
open to holders and their counterparties. Both need an owner decision, and
they are **separate** decisions.

---

### What signing this authorises, stated without ambiguity

1. The upgrade-authority configuration in §4 (Squads 3-of-5, 72-hour timelock),
   with custody diligence completed before the release.
2. **Design B's activation**: `create_token_lock` attaches a
   `PermanentBurnDelegate` at mint with authority `UpdateAuthority`, and
   `redeem` uses it to burn the asset atomically with the payout.

### What signing this does NOT authorise

* Generating or replacing any key.
* Changing the program ID (**F-10** is still an open blocker).
* Deploying anywhere, including devnet.
* Approving any artifact hash — that is a separate approval, and the current
  candidate `54084ac6…` is **still unapproved**.
* Pushing or merging anything.

### Two conditions I am asking you to attach to the approval

**(i) The delegate and the atomic burn must ship in the same release.**
Attaching the delegate first would create a window in which the protocol holds
destructive power over holders' NFTs and gains nothing from it. Threat model
§7, last row.

**(ii) `r1_18` must be corrected in the same commit as the program change.**
It currently asserts that nobody can attach a `PermanentBurnDelegate`. After
Design B that is true only *after creation*. Leaving a test asserting the old
conclusion would be worse than either outcome. Threat model §8 has the
corrected wording, and `r1_16`, `r1_17` and `r1_19` are unaffected — **no party
can move or freeze a holder's position NFT.**

```
D2 - UPGRADE AUTHORITY POLICY, AND DESIGN B ACTIVATION

  [ ] APPROVED as written: Squads 3-of-5, 72-hour timelock, custody
      diligence completed before release, AND Design B activated under
      conditions (i) and (ii) above.

  [ ] APPROVED with changes: ______________________________________

  [ ] POLICY APPROVED, DESIGN B WITHHELD -> the upgrade configuration
      stands; the burn delegate is not attached and the mandatory atomic
      burn is not implemented.

  [ ] DECLINED

  Authorised by: ____________________   Date: __________
```

**Nothing in Phases 3-10 of the burn mandate proceeds until this is signed.**

---

## 9. What is decided, and what is not

**Analysed and recommended here (not yet applied):**

- Stage 1: Squads 3-of-5, 72-hour timelock, hardware-only, published members.
- `config.authority` as a separate 2-of-3 with no timelock, and why.
- The upgrade process, the monitoring requirements, and the incident plan.
- Stage 2 criteria for eventual immutability.

**Requires a decision by the project:**

| # | Decision | Default if not decided |
|---|---|---|
| 1 | Stage 1 configuration (Option C) and the timelock duration | **Option A by accident** — the deploying wallet becomes the authority |
| 2 | The five people, and their jurisdictions | — |
| 3 | 72 h vs 24 h, accepting the trade in §7 | — |
| 4 | The §7 risk acceptance: no emergency override | — |
| 5 | The real program ID (§2) and when it is set | **blocks deployment and invalidates the audit target** |
| 6 | Whether Stage 2 / `--final` is the intended end state | — |

**Explicitly NOT done here:** no key generated, no multisig created, no
authority transferred, no deploy, and **no `--final`**. Option D is
irreversible, so it is presented and recommended against *for now*, and left
to the project.

---

## 10. Deployment prerequisites arising from this document

Blocking, in order:

1. Set the real program ID; rebuild; re-baseline the artifact; re-run
   everything. (§2)
2. Add `security_txt` with a real contact. (§2)
3. Create the upgrade multisig and transfer the authority **in the same
   session as the deploy**, so the authority is never a single EOA even
   briefly. A deploy followed by "we'll move it to the multisig tomorrow" is
   Option A for a day, holding real funds.
4. Create the separate `config.authority` multisig and call
   `propose_authority` / `accept_authority` to hand over from the deployer.
5. Stand up the §6 monitoring before accepting the first deposit.
6. Publish the policy, the signer roles and the "admin cannot" list.
7. Verify the deployed bytes against the audited artifact on chain and publish
   the hash.

Non-blocking but expected before launch: a documented and *rehearsed* upgrade
dry-run on devnet, end to end, including the timelock and the byte
verification. An upgrade process that has never been executed is a plan, not a
capability.
