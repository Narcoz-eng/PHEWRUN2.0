# Post-F-10 Security Register

**Compiled 2026-12-05** at commit `a7e7f11`, identity
`C1Hcck3u7xMnLQKCWBEbdURZPA6ivJXfYPw8a176Esuk`, artifact
`ec991eb9e4256ed2f282ffe7729df7f9d7faedf8b0fe9c89dfb75814ca5736c7` (unapproved).

This is a **status view**, not a replacement register.
[`finding-register.md`](finding-register.md) remains the single authoritative
record; where the two disagree, that one is current. **Nothing here closes or
downgrades any finding.**

---

## 1. The five states, kept separate on purpose

A single "status" column hides the distinction that matters most — whether
something was *reasoned*, *compiled*, *run*, *run by someone else*, or
*agreed to*.

| State | Means | What it is NOT |
|---|---|---|
| **DESIGNED** | A written proposal exists with exact interfaces | not code |
| **IMPLEMENTED** | Code exists in the repository | not proof it works |
| **COMPILED** | It builds | **not execution** |
| **TESTED** | Executed, with a recorded level (A–G) | not proof of absence of bugs |
| **EXTERNALLY VERIFIED** | Confirmed by someone outside this work (level **G**) | **nothing has reached this state** |
| **OWNER-ACCEPTED** | A recorded human decision | not a technical fix |

**Level G does not exist for any item in this document.** No external audit has
been performed. Every "TESTED" below is self-tested.

---

## 2. The register

### D2 — upgrade authority and timelock (`O-1`)

| | |
|---|---|
| State | **DESIGNED**, not implemented |
| Severity | 🔴 **The largest residual risk in the system** |
| Owner-accepted | **No** — `upgrade-authority-policy.md` §8a sign-off sheet **unsigned** |

A compromised upgrade authority replaces the program and drains every vault. It
defeats every control in the system, including SI-3.4. Option C (Squads, 3-of-5,
72-hour timelock) is specified and reviewed across ten items
(`d2-option-c-review.md`), with a threat model for what the burn delegate would
add (`burn-delegate-threat-model.md`).

**Newly unblocked by F-10, and deliberately not acted on.** Squads could now be
configured against a real identity — the reason it was blocked. Prohibited by
the current authorization.

**What D2 closure requires, and does not:** creating a Squads vault does **not**
close D2. Closure requires the *actual on-chain* upgrade authority verified,
every alternative authority-transfer path enumerated, and confirmation that no
individual signer or backend process can bypass the timelock. That is level-F
work at minimum.

---

### DET-1 — account ownership is not verified

| | |
|---|---|
| State | **DESIGNED** — exact proposal delivered 2026-12-03 |
| Implemented | **No** |
| Owner-accepted | **No** — awaiting approval |
| Severity | 🟡 MEDIUM; reachability **low** |

`ChainReader.account()` returns bytes and discards the owner, so 33 asset-shaped
bytes at the expected address reconcile cleanly even if mpl-core does not own
them. Reachability is low because the address comes from the program's own
position account.

Proposal: `det-1-det-2-remediation.md` §1 — `accountInfo()` returning
`{data, owner}`, a `WRONG_ACCOUNT_OWNER` CRITICAL/ALERT_ONLY divergence, 8
tests. **Breaking across 2 implementations**, which is why it was not done
silently.

**Recorded as a test, not a comment.** `reconcile.test.ts` contains
`FINDING: a wrong account owner is undetectable today` — a passing test that
asserts the *defect*. It flips to asserting the fix when the fix lands, so the
gap cannot be quietly forgotten.

---

### DET-2 — a transient RPC failure is reported as corruption

| | |
|---|---|
| State | **DESIGNED** — exact proposal delivered 2026-12-03 |
| Implemented | **No** |
| Owner-accepted | **No** |
| Severity | 🟡 MEDIUM — operational, and self-compounding |

A transient read failure is classified `UNDECODABLE`/HIGH/QUARANTINE —
indistinguishable from genuinely corrupt bytes. The per-account guard is
correct; the label is wrong. A flaky endpoint pages the operator with "this
position is corrupt" for every position it touches, which is the fastest known
way to train people to ignore a HIGH finding.

Proposal: §2 — `TransientChainError`, `CHAIN_READ_FAILED`/MEDIUM/RETRY,
run-level `CHAIN_UNAVAILABLE` aggregation, 3 bounded retries, 10 tests.
**Non-breaking.** Carries the invariant *a sweep that did not read every
position is never `clean`*.

Also recorded as a passing test asserting today's wrong behaviour:
`FINDING: a transient RPC failure is reported as a corrupt account`.

**Of the two, DET-2 is the one I would do first:** non-breaking, and it
protects the usefulness of every other finding the reconciler emits.

---

### EXT-1 — `TransferDelegate` → self-transfer → burn

| | |
|---|---|
| State | **TESTED** (level C, probe `s4`) — the risk is *confirmed real* |
| Fix | **None exists that is compatible with I16** |
| Owner-accepted | **Conditionally, 2026-12-03 — signature still outstanding** |
| Severity | 🔴 HIGH — live today |

A `TransferDelegate` holder can take a position NFT, become its owner, and burn
it — stranding the principal permanently. `TransferDelegate` is exactly what an
ordinary escrowless marketplace listing requires. Measured: **400,000 base units
stranded, vault untouched, position still ACTIVE**, the holder having signed
nothing but a listing.

**This is the most serious unresolved finding in the protocol**, and unlike D2 it
has no fix. `AddBlocker` would close it and would also block escrowless
listings, violating **I16** — the owner's own invariant. The acceptance is
therefore a genuine product trade-off, not a deferral.

Documentation delivered: `external-stranding-disclosure.md` Path 3,
`marketplace-integration-policy.md`. **The acceptance signature itself is
unsigned** (disclosure §6).

---

### EXT-2 — `BurnDelegate` granted to a marketplace

| | |
|---|---|
| State | **TESTED** (level C, probe `s2`) |
| Mitigation | **Policy only — not enforced** |
| Owner-accepted | Conditionally; signature outstanding |
| Severity | 🔴 HIGH — live today |

`BurnDelegate` is an **owner-managed** plugin, so a holder can grant it. A
marketplace holding it destroys the credential and strands the principal.

The mitigation is `marketplace-integration-policy.md` §1.1: never ask a holder
to grant `BurnDelegate`. **That is a document, not a control.** No on-chain
enforcement is available. A third party who ignores the policy is unaffected by
it.

---

### EXT-3 — a holder burns their own immature NFT

| | |
|---|---|
| State | **TESTED** (level C, probes `s1` and `s7`) |
| Register status | `OPEN` |
| Owner-accepted | **No** |
| Severity | 🟡 MEDIUM — self-inflicted, silent, irreversible |

A holder can burn their own position NFT before maturity, stranding their
principal. `s7` proves **maturity does not heal it** (`BorshIoError` — the
burned account cannot be loaded). The protocol gives no warning and offers no
recovery.

Note it is tracked separately from EXT-1/EXT-2 and has **not** been conditionally
accepted — the 2026-12-03 acceptance covered EXT-1 and EXT-2. Its remedy is a UI
confirmation stating that the principal becomes permanently unreachable, which
is **not implemented** because no frontend exists (R18).

---

### Design B — `PermanentBurnDelegate`

| | |
|---|---|
| State | **DESIGNED**, with a threat model. **Not authorized, not implemented.** |
| Owner-accepted | **No** — blocked on the D2 §8a signature |

Gives the `config` PDA a `PermanentBurnDelegate` on every position NFT minted
after it ships, letting validated redeem burn an eligible NFT atomically with
payout.

**The honest accounting**, from `burn-delegate-threat-model.md`:

* **What it buys:** redeem can burn an eligible NFT where third-party freezing
  would otherwise block redemption.
* **What it costs:** it converts the upgrade authority into a **burn
  authority** over every holder's NFT. No key can sign for the PDA — but
  whoever controls the code controls the delegate. That is why Design B is
  gated on D2 rather than the reverse.
* **What it does NOT do:** it does **not** solve EXT-1, EXT-2 or EXT-3. Stated
  because the owner direction specifically prohibited claiming otherwise.

Two conditions attach to any approval: the delegate and the atomic burn ship in
the **same** release, and `r1_18` is corrected in the **same commit** —
currently it asserts nobody can attach a `PermanentBurnDelegate`, which Design B
makes true only *after creation*. `r1_16`, `r1_17` and `r1_19` are unaffected.

---

### Atomic redeem

| | |
|---|---|
| State | **DESIGNED**, coupled to Design B |
| Implemented | **No** |

Requirements: burn and payout succeed or fail together; no state in which the
NFT is destroyed and the principal unpaid, nor paid and the NFT alive. It must
ship with Design B, not before — attaching the delegate first creates a window
where the protocol holds destructive power over holders' NFTs and gains nothing
from it.

---

### Independent audit preparation (level **G**)

| | |
|---|---|
| State | **PREPARED**, not commissioned |
| Blocker before F-10 | an audit of the old artifact would have reviewed bytes guaranteed to be replaced |
| Blocker now | **artifact approval, and level F** |

`audit-preparation-package.md` exists and records `security_txt` as missing
(F-17). F-10's resolution removed the structural objection: the identity is now
stable, so an audit of `ec991eb9…` would review bytes that could actually ship.

**Nothing in this repository has reached level G.** Every passing test here was
written by the same process that wrote the code, which is the single largest
limitation on all of the above.

---

### R25 — upstream `mpl-core` SBF stack overflow

| | |
|---|---|
| State | **TESTED and contained**; upstream report **PREPARED, NOT SUBMITTED** |
| Owner decision | outstanding — submission is an outward-facing disclosure |

Three `mpl_core::hooked` functions exceed the 4,096-byte SBF frame; the
toolchain prints `Error:` and exits 0. **Re-verified against the new artifact on
2026-12-05**: all three symbols are absent from the linked 1,296-symbol
unstripped binary, and `scripts/check-sbf.sh` passes. Contained, not fixed —
and a future refactor reaching for `mpl_core::Asset` would hit it. The CI guard
is a reachability test, not an allow-list, so that regression would fail the
build.

---

## 3. Summary

| Finding | Designed | Implemented | Tested | Level G | Owner-accepted |
|---|---|---|---|---|---|
| **D2 / O-1** | ✅ | ❌ | ❌ | ❌ | ❌ unsigned |
| **DET-1** | ✅ | ❌ | defect asserted | ❌ | ❌ |
| **DET-2** | ✅ | ❌ | defect asserted | ❌ | ❌ |
| **EXT-1** | n/a — no fix | n/a | ✅ C (`s4`) | ❌ | ⚠️ conditional, unsigned |
| **EXT-2** | policy only | ❌ unenforceable | ✅ C (`s2`) | ❌ | ⚠️ conditional, unsigned |
| **EXT-3** | ✅ (UI) | ❌ no frontend | ✅ C (`s1`,`s7`) | ❌ | ❌ |
| **Design B** | ✅ | ❌ | ❌ | ❌ | ❌ blocked on D2 |
| **Atomic redeem** | ✅ | ❌ | ❌ | ❌ | ❌ |
| **Audit (G)** | ✅ | n/a | n/a | ❌ | ❌ |
| **R25** | contained | ✅ avoidance | ✅ re-verified | ❌ | ❌ submission |
| **F-15** | ✅ inventoried | ❌ | ✅ measured | ❌ | ❌ |
| **F-17** | ✅ proposed | ❌ | n/a | ❌ | ❌ needs contacts |

**Zero findings closed. Zero downgraded. Zero at level G.**

### 3.1 What F-10's resolution actually changed

It unblocked **D2**, **level E** and the **audit**, and it made `ec991eb9…` a
binary that could meaningfully be reviewed. It did not improve any of the rows
above. **The protocol is not production-ready**, and the two highest-severity
items — D2 and EXT-1 — are respectively unimplemented and unfixable-by-design.

### 3.2 Owner decisions outstanding

1. **Phase 1 execution route** — how to obtain level F for `ec991eb9…`.
2. **D2 §8a signature** — gates Design B and atomic redeem.
3. **EXT-1/EXT-2 acceptance signature** — disclosure §6.
4. **EXT-3 and R13** acceptance — neither is recorded.
5. **DET-1 approval** (breaking) and **DET-2 approval** (non-breaking).
6. **F-17 contact details** — four values only the owner can supply.
7. **F-15 remediation timing** — recommend after approval.
8. **R25 upstream submission** — an external disclosure.
9. **Artifact approval** for `ec991eb9…` — after level F, not before.
