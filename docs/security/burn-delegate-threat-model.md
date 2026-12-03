# PermanentBurnDelegate — Upgrade Authority Threat Model

**Design B is conditionally approved and gated on D2.** This is the Phase 1
threat model required before any program change.

**No production code has been changed.** `programs/` is untouched and the build
is still `54084ac6…` from the previous iteration.

Date: 2026-12-03 · branch `security/closure-phase` · evidence level **C**
(LiteSVM against the real mainnet mpl-core 0.12.1 binary)

---

## 1. The one sentence that matters

> **Design B does not create a new key that can burn NFTs. It converts the
> upgrade authority into a burn authority.**

The delegate's authority is `PluginAuthority::UpdateAuthority`, which for our
assets resolves to the collection, whose update authority is the `config` PDA.
**No private key can sign for a PDA.** Only program code can, via
`invoke_signed`. So:

| | |
|---|---|
| Can a stolen signer key burn an NFT? | **No.** Not the multisig, not an admin, not a backend credential, not an API key. |
| Can a backend service or operator burn an NFT? | **No.** There is no instruction that burns outside the validated redemption flow. |
| Can whoever controls the **upgrade authority** burn any NFT? | **YES.** They replace the program; the replacement signs as the PDA and does whatever it likes. |

The mandate says *"do not assume a PDA eliminates upgrade-authority risk."* It
does the opposite — the PDA is precisely the mechanism by which **code**, and
therefore whoever controls the code, holds the power. That is why Design B is
gated on D2 and not on key hygiene.

---

## 2. What a compromised upgrade authority could do — precisely

The honest starting point is that **the upgrade authority is already able to
steal every lamport in the protocol, today, with no burn delegate anywhere.**

The vault's authority is `PDA(["position", asset])`, derived from the **program
ID**. A malicious upgrade keeps the program ID and therefore inherits every
PDA. It can sign for every vault and drain them all. `r1_16`–`r1_19` do not
protect against this and never claimed to.

So the question is not "does Design B let the upgrade authority steal funds" —
it already can. The question is **what Design B adds**.

### 2.1 What Design B adds: a quiet, irreversible lockout

Measured in `p8_burning_an_active_positions_nft_strands_its_principal`:

```
P8 redeem after the NFT was burned: Err("BorshIoError")
P8 vault still holds: 300000   position status: 0 (ACTIVE)
```

`redeem` loads the asset as `Account<'info, BaseAssetV1>`. A burned account is
one zero byte (`p1`), which cannot deserialise. So **burning an unredeemed
position's NFT permanently strands its principal**: the vault stays full, the
position reads ACTIVE, and no transaction can ever reach the money. There is no
recovery instruction, and adding one would mean an admin path to principal,
which invariant **I10** forbids.

The two capabilities are therefore qualitatively different:

| | Draining (possible **today**) | Stranding (**new** with Design B) |
|---|---|---|
| Attacker gains | the funds | **nothing** |
| Victim loses | the funds | the funds |
| Vault balances | change | **unchanged** |
| `amount_received` vs vault | diverges → `VAULT_SHORTFALL` | **reconciles perfectly** |
| Reversible | no | no |
| Targetable at one holder | yes | **yes** |
| Looks like | a theft | **a healthy protocol** |

**Stranding is the more dangerous shape to detect**, because every custody
check still passes. It is pure destruction with no attacker profit, which also
makes it the natural tool for griefing, extortion or sabotage rather than
theft.

### 2.2 Why "existing positions are safe" is only half true

`p6` measured that a `PermanentBurnDelegate` **cannot be added after
creation**, even by the collection update authority (`Custom(9)`). So:

* positions minted **before** Design B activates can never be burned — the
  mandate cannot apply to them, and neither can this attack;
* positions minted **after** carry the delegate for their whole life.

A malicious upgrade cannot retrofit the delegate onto old assets. It does not
need to: it can drain their vaults instead.

---

## 3. Attacker capability matrix

Each row says what the actor can do **after** Design B activates, and whether
Design B changed it.

| Actor | Can burn an NFT? | Can take principal? | Changed by Design B? |
|---|---|---|---|
| **Upgrade authority (honest)** | only through the shipped `redeem` | no | — |
| **Upgrade authority (malicious / compromised)** | **YES, any post-B position NFT** | yes, already | **YES — this is the whole of B's marginal risk** |
| `config.authority` multisig | **no** — cannot sign for a PDA | no | no |
| Backend service / API credential | **no** | no | no |
| Individual operator / admin | **no** | no | no |
| Permissionless cranker | **no** — `finalize_nft` holds no asset and no Core program | no | no |
| Marketplace with a delegated **freeze** authority | no | no, but **can block redemption under Design A** | **B removes this** (`p7`) |
| Marketplace with a delegated **transfer** authority | no | no | no |
| Current NFT owner | yes, their own, via `BurnV1` | yes, by redeeming | no |
| Former NFT owner | no | **no** (`a19`, `a21`, `f7`) | no |
| Arbitrary third party | **no** (`p3`, `Custom(26)`) | no | no |
| Malicious token mint authority | no | no custody effect; dilution only (O-9) | no |
| Malicious RPC returning forged accounts | no | no — Anchor validates owner + discriminator | no |
| Database role compromise | no | no — I15: the chain is authoritative | no |
| Dependency / build compromise | **effectively the upgrade authority** | yes | **yes, same as above** |

**Every row except the upgrade authority is unchanged or improved.** That is
the case for Design B, and the case against it is the one row that gets worse.

### 3.1 Capabilities Design B does NOT grant

To be explicit, because "permanent burn delegate" sounds broader than it is:

| | |
|---|---|
| Burn assets outside our collection | **No.** The delegate is per-asset, attached at mint by our program. |
| Burn without the program | **No.** The PDA signature requires `invoke_signed` from the program. |
| Transfer an NFT | **No.** `PermanentBurnDelegate` grants burn, not transfer. |
| Change maturity, principal or terms | **No.** No instruction writes them after creation (**I6**). |
| Bypass maturity on redemption | **No.** `require!(now >= p.unlock_ts)` is in `redeem` and takes no admin account (**I10**, `a13`, `a17`). |
| Redeem on someone's behalf | **No.** `require_keys_eq!(asset.owner, claimant)` and `claimant: Signer`. |

---

## 4. Account substitution and signer-seed misuse

The mandate requires proof that the burn authority cannot be pointed at an
unrelated asset. The structure already provides it, and it is worth being
precise about *why*:

```rust
#[account(mut, seeds = [POSITION_SEED, asset.key().as_ref()], bump = position.bump)]
pub position: Account<'info, LockPosition>,
```

The position's address **is** the binding. To burn asset *X* the attacker must
pass *X*, which derives `PDA(["position", X])` — a different account. If no
position exists for *X*, the account is uninitialised and Anchor refuses. The
`config` PDA's seeds are `["config"]` and are used only for the Core CPI
authority; they do not authorise anything about which asset is passed.

So, within an **honest program binary**, the burn authority can only ever reach
the asset bound to the position being redeemed. The relevant tests exist and
have executed: `f11`, `r1_10` (crossed asset/position, Anchor `ConstraintSeeds`
2006), `a1` (forged asset), `a4` (wrong position PDA), `a2`/`a5` (wrong vault
authority).

**This guarantee is a property of the binary, not of the PDA.** A malicious
upgrade rewrites the binary and the guarantee with it. Which, again, is D2.

---

## 5. Emergency recovery — and its absence

| Scenario | Recovery today | Recovery under Design B |
|---|---|---|
| Vault drained by a malicious upgrade | none on chain | none |
| NFT burned, position ACTIVE | **cannot happen** (nobody can burn) | **none. Principal is permanently unreachable.** |
| Marketplace freezes a listed asset | redemption still works (`f4`) | redemption still works (`p7`) |
| Upgrade signer key lost | `upgrade-authority-policy.md` §8 | unchanged |

**There is no emergency recovery for a burned-NFT lockout, and none should be
added.** A "recover stranded principal" instruction is an admin path to user
funds; it would violate **I10** and would be a far larger standing risk than
the one it mitigates. The mitigation has to be prevention (D2) plus detection.

---

## 6. Detection — and a defect found while writing this

Design B's stranding attack must at least be *loud*. The reconciler is the
mechanism, and measuring it exposed a real defect.

`compare.ts` already had the right finding:

```ts
if (chain.storedStatus === 'ACTIVE' && chain.assetOwner === null) {
  code: 'CHAIN_SELF_INCONSISTENT', severity: 'CRITICAL', action: 'ALERT_ONLY'
```

**But that branch was unreachable for a real burn.** It keys off
`assetOwner === null`, which `service.ts` produced only when the account was
**absent** — and `p1` measured that mpl-core 0.12.1 does **not** close a burned
account. It truncates it to one zero byte. `decodeAssetOwner` then threw
`"not a Core asset: 1 bytes"`, so a burn was filed as:

| | was | now |
|---|---|---|
| Code | `UNDECODABLE` | `CHAIN_SELF_INCONSISTENT` |
| Severity | HIGH | **CRITICAL** |
| Escalation (RES-4) | 1 hour | **15 minutes** |
| Diagnosis an operator reads | "undecodable account" | "the only credential able to redeem this position has been destroyed and the principal is unreachable" |

Detection was never silent — the sweep would have quarantined it — but it was
one severity band too low and pointed the operator at the wrong thing.

**Fixed**, in the only place it could be: `decodeAssetOwnerOrBurned` maps the
**measured** burned shape to `null`. Deliberately narrow — present, shorter
than 33 bytes, **and entirely zero**. A short account with non-zero bytes is
not a burn, it is something unexplained, and it stays `UNDECODABLE` rather than
being reclassified as an expected state.

4 tests, executed: the burned shape maps to `null`; a non-zero short account
still throws; a well-formed asset still decodes; and an ACTIVE position with a
burned asset is CRITICAL, ALERT_ONLY, and yields **no repair** — because no
database edit can bring an NFT back.

This is the second time an assumption about burn semantics was wrong in this
codebase's favour-of-caution direction. It is the argument for Phase 7's
instruction not to assume `get_account()` returns `None`.

---

## 7. Governance failure modes specific to the burn delegate

| Failure | Consequence | Mitigation available |
|---|---|---|
| Upgrade authority is a single EOA at launch | one key can strand every post-B position's principal | **D2 Option C**: 3-of-5 multisig + 72h timelock |
| Timelock too short to react | an upgrade lands before anyone notices | monitoring (`upgrade-authority-policy.md` §6) + the 72h window |
| Signer collusion at threshold | full compromise | raise threshold, diversify custody, consider immutability later |
| Program made immutable with a `redeem` bug | positions unredeemable **and** unfixable | do not go immutable before an external audit (**G**, which does not exist) |
| Delegate attached but `redeem` never uses it | every post-B NFT carries burn power with no benefit | activate B and the atomic burn in the **same** release, never separately |

**That last row is a real deployment hazard.** Attaching the delegate in
`create_token_lock` and shipping the burn in `redeem` later would mean a window
in which the protocol holds destructive power over holders' NFTs and gains
nothing from it. If Design B is approved, both changes ship together or
neither does.

---

## 8. How this changes R1-b's conclusions

`r1_16`–`r1_19` measure that **no permanent delegate can be attached** —
`PermanentTransferDelegate`, `PermanentBurnDelegate` and
`PermanentFreezeDelegate` are all refused `Custom(9)` for the owner **and** for
a stranger. The R1 report cites this as the structural reason a holder's claim
cannot be seized.

**Design B makes that statement false of our own assets**, deliberately and in
one specific respect. The corrected statement would be:

> No permanent delegate can be attached to a position NFT **after creation**,
> by anyone, including the protocol (`p6`, `Custom(9)`). Positions minted from
> release *N* onward carry **one** permanent delegate attached at mint:
> `PermanentBurnDelegate`, authority `UpdateAuthority` → the `config` PDA,
> usable only by program code and only through the validated redemption flow.
> No `PermanentTransferDelegate` and no `PermanentFreezeDelegate` exists on any
> asset, so **no party can move or freeze a holder's position NFT** —
> `r1_16`, `r1_17`, `r1_19` are unaffected.

So R1-b's transfer-seizure conclusion survives intact. Only the burn half
changes, and `r1_18` would need rewriting from "nobody can add a permanent burn
delegate" to "nobody can add one *after creation*; the protocol adds one *at*
creation, by design, documented here."

If Design B is approved, `r1_18` must be updated in the same commit as the
program change. Leaving a test that asserts the old conclusion would be worse
than either outcome.

---

## 9. Recommendation

**Approve Design B only together with D2 Option C** (3-of-5 multisig, 72-hour
timelock), and ship the delegate and the atomic burn in one release.

The reasoning, stated plainly:

1. The product rule is clear and Design A cannot deliver it — `p5` measured a
   third party permanently blocking a withdrawal, which is SI-3.4 and the T-1b
   family.
2. Design B's marginal risk is **one row** of the capability matrix: a
   malicious upgrade authority gains the power to strand principal it could
   already steal. Every other actor is unchanged or better off.
3. That one row is entirely a governance problem, and D2 already recommends the
   configuration that addresses it.
4. Doing B **before** D2 would mean granting destructive power over holders'
   NFTs while a single key may still hold the upgrade authority. That is the
   wrong order, and it is the only reason I am not implementing today.

**What I am not recommending:** immutability as a substitute for D2. An
immutable program with a `redeem` bug would leave every position unredeemable
and unfixable, and no external audit (level **G**) has happened.

---

## 10. What this document does not establish

| | |
|---|---|
| Implementation | **none.** Phases 3–10 are BLOCKED on D2 sign-off. |
| Compute / transaction size | **not measured.** Requires the implementation; the mandate forbids reporting estimates as results. |
| The Phase 5 marketplace-freeze redemption proof | **NOT EXECUTED.** `p7` proves the delegate *can* burn a frozen asset; it does not prove our `redeem` does, because `redeem` does not do it yet. |
| The Phase 6 adversarial matrix | **NOT EXECUTED.** Cannot be written against an implementation that does not exist. |
| Rent reclamation | **no safe mechanism identified.** `p1` measured ~0.00216 SOL stranded per burn, lamports retained by the dead account. Reclaiming them would need an instruction that moves lamports out of an mpl-core-owned account, which we cannot sign for. **Treat it as a cost, not a bug.** |
| Independent review | **none.** Every probe above was written by the same author as the conclusion it supports. |
