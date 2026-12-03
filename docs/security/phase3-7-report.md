# Phase 3–7 report — what was done, what is blocked, and what needs a decision

**Mandate:** the owner brief of 2026-12-03 (§§0–17).
**Branch:** `security/closure-phase`. **Nothing pushed. `--approve` not run. No
deployment. No key generated. Program ID unchanged. PDA derivations unchanged.
No production migration.**
**Baseline artifact:** `54084ac6dc440b53aeadd39a95b9ec78b2b175911fff2e3afe824fb367e9ecc3`
— **unapproved, unchanged, and preserved as the baseline.** `programs/` was not
touched in this phase, which is why the hash is the same one.

---

## 1. The three things worth reading first

**1. Design B's gating item is answered, and the answer is a correction.** §8a
item 9's earlier wording — "it has no custodian, and that is the design" — is
withdrawn at the owner's direction as incomplete and misleading. The accurate
statement is now in the policy: *no independent private key holds the delegate;
the program's code exercises the PDA authority, and control of the upgrade path
therefore controls the effective burn capability.* Both halves are true at once
and the first is not a defence against the second.

**2. External stranding is already open, and Design B is not why.** §9 was
measured, not reasoned. Three paths strand principal today on the unmodified
program with no delegate involved: the holder burning their own NFT before
maturity (`s1`), a marketplace holding only `BurnDelegate` (`s2`), and — the
important one — **a marketplace holding only `TransferDelegate`, which is what
an ordinary escrowless listing requires, taking the asset and burning it as
owner (`s4`)**. 400,000 base units stranded, vault untouched, position still
ACTIVE, holder having signed nothing but a listing.

**3. D2 Option C cannot be verified, and the blocker is not a decision.** It is
**F-10**: the declared program ID `PhewLock1111…` is a hand-written vanity
string with no private key. Nothing is deployed, so there is no upgrade
authority to configure and nothing on chain to verify. Creating a Squads vault
now would be configuring governance over an address that must change — and
changing it changes every PDA, every vault ATA and the artifact hash.

---

## 2. §15 deliverables

| # | Deliverable | Status | Where |
|---|---|---|---|
| 1 | Ten-item §8a review | **DONE** | [`d2-option-c-review.md`](d2-option-c-review.md) §1 |
| 2 | D2 Option C governance architecture and verification | **BLOCKED** behind F-10; plan delivered | [`d2-option-c-review.md`](d2-option-c-review.md) §2 |
| 3 | Current / A / B / B+D2 risk comparison | **DONE** | [`burn-delegate-threat-model.md`](burn-delegate-threat-model.md) §11 |
| 4 | Updated threat model, Threat A and B separated | **DONE** | same, §11 |
| 5 | Explicit external-stranding analysis | **DONE**, 10 probes executed | [`external-stranding-analysis.md`](external-stranding-analysis.md) |
| 6 | Design B implementation | **NOT STARTED** — §5 of the mandate requires explicit authorization of the implementation phase, which has not been given | — |
| 7 | Atomic redeem implementation | **NOT STARTED** — same gate | — |
| 8 | `r1_18` correction in the same commit | **NOT STARTED** — must ship with the implementation, as instructed; corrected wording drafted | threat model §8 |
| 9 | `compare.ts` classification fix and tests | **DONE**, executed | `reconcile.test.ts`, 10 new tests |
| 10 | Phase 7 adversarial matrix A1–E6 | **BLOCKED** — see §4 below, which also reports that those identifiers do not exist in this repository | — |
| 11 | mpl-core account and rent measurements | **DONE**, measured | [`external-stranding-analysis.md`](external-stranding-analysis.md) §4 |
| 12 | Compute and transaction-size measurements | **BLOCKED** — requires the implementation; estimates must not be reported as results | — |
| 13 | Updated IDL and all clients | **NOT STARTED** — nothing to update until the instruction changes; derivation in §5 below | — |
| 14 | Incident-response policy | **DONE** | [`burned-nft-incident-policy.md`](burned-nft-incident-policy.md) |
| 15 | Updated security audit document | **PARTIAL** — status, findings and inventory updated; the audit-preparation package is not rewritten for an unimplemented design | `current-security-status.md`, `finding-register.md`, `test-inventory.md` |
| 16 | New artifact SHA-256 and reproducibility evidence | **NOT STARTED** — deliberately. No new artifact exists because `programs/` was not modified. The baseline is preserved, not relabelled. | — |
| 17 | Full commit list and working-tree status | **DONE** | §6 below |
| 18 | Updated unresolved-risk register | **DONE** | `finding-register.md`, and §3 below |

**Eight DONE, one PARTIAL, four BLOCKED, five NOT STARTED.** Everything not
done is gated on either the implementation authorization (§5 of the mandate) or
F-10, and both are the owner's.

## 3. New findings from this phase

| ID | Finding | Severity | Status |
|---|---|---|---|
| **EXT-1** | A `TransferDelegate` holder — i.e. any escrowless marketplace listing — can take the asset and burn it as owner, permanently stranding principal. `s4`. | **HIGH**, live today | **OPEN**, needs owner acceptance; no technical fix compatible with **I16** |
| **EXT-2** | A `BurnDelegate` granted to a marketplace strands principal. `s2`. | **HIGH**, live today | **OPEN**; mitigation is an integration prohibition, with no enforcement available |
| **EXT-3** | A holder can burn an **immature** position's NFT. `s1`, `s7`. | **MEDIUM** — self-inflicted, but irreversible and silent | **OPEN**, needs disclosure |
| **EXT-4** | `PermanentBurnDelegate` is removable by the update authority. `s5`. My earlier assertion that it could not be was wrong. | **LOW** — the power to give up burn capability, not to gain it | **RECORDED**; §8a item 9 corrected so it does not imply immutability |
| **DET-1** | A wrong account **owner** on the asset is undetectable: `ChainReader.account()` returns bytes and discards the program owner. | **LOW** — reachability is low, since the address comes from the program's own position account | **OPEN**; the fix is a production interface change across every implementation and was **not** made silently |
| **DET-2** | A transient RPC failure is classified `UNDECODABLE`/HIGH — the same as genuinely corrupt bytes. A flaky endpoint pages the operator with "this position is corrupt". | **MEDIUM** operational | **OPEN**; both are asserted as current behaviour so the fix changes a test deliberately |

`DET-1` and `DET-2` were found by writing the §7 table the mandate asked for.
Neither is a burn issue; both are detection-quality issues on the path the burn
work depends on.

## 4. §8 — the A1–E6 matrix

**The identifiers `A1–A6`, `B1–B10`, `C1–C10`, `D1–D9`, `E1–E6` do not exist
anywhere in this repository.** They are not in the test suites, the threat
model, the test inventory or the finding register. I will not invent a mapping
and then report it as preserved coverage.

What exists, all executed, is a differently-labelled matrix:

| Suite | Count | Level | Coverage |
|---|---|---|---|
| `adversarial.rs` `a1`–`a26` | 26 | C | the rejection matrix, maturity, ownership, replay, admin surface, `finalize_nft` safety |
| `burnprobe.rs` `p1`–`p8` | 8 | C | mpl-core burn semantics and the stranding consequence |
| `strandprobe.rs` `s1`–`s10` | 10 | C | **new** — external stranding, delegate detachment, rent |
| `rpc_core_plugins.rs` `f1`–`f13` | 13 | **F** | plugin-bearing assets on a real validator (run #18) |
| `rpc_transferability.rs` `t1`–`t6` | 6 | — | **written, compiling, EXECUTED NOWHERE** (blocked on push approval) |
| `r1_16`–`r1_19` | 4 | C | permanent-delegate conclusions, **to be re-run against the final implementation, not assumed** |

The mandate's own "mandatory additional tests" under §8 map onto this as:

| Mandate requirement | Status |
|---|---|
| Burn an un-redeemed NFT through every externally reachable path | **DONE** — `s1`, `s2`, `s4`, `s9`, `s10`, `p3` |
| Attempt redeem afterward; verify vault, position, reconciliation | **DONE** — `p8`, `s7`, and the §7 suite |
| Verify `CHAIN_SELF_INCONSISTENT` is CRITICAL | **DONE** — 4 rows executed |
| Verify no admin or cranker can restore access | **DONE** — `a13`, `a17`, `a24`–`a26`, `s3` |
| Marketplace freeze: freeze, owner thaw, Design A burn as negative control | **DONE** — `p5`, `p2`, `p7` |
| Authority abuse: wrong seeds, substituted collection, unrelated NFT, foreign PDA | **PARTIAL** — `s3`, `s9`, `s10`, `a11`; the CPI-invocation cases need the implementation |
| Maturity and ownership across every actor | **DONE** — `a1`–`a26`, `f1`–`f13` |
| **Atomicity: burn succeeds / transfer fails / position update fails / CPI error / compute exhaustion / size limit** | **BLOCKED.** Every one of these requires the atomic redeem to exist. Writing them now would be writing tests against nothing. |
| Bypass Squads approval; bypass the 72-hour timelock | **BLOCKED** — no multisig and no timelock exist to attempt a bypass against |

If the owner wants the A–E labels adopted, say so and they will be assigned to
the existing tests in one commit, with the mapping published. They will not be
back-dated onto evidence.

## 5. §11 — the account list, derived and labelled as derived

Current `redeem`: **7 accounts** — position(w), asset(ro), claimant(w,signer),
mint(ro), vault(w), claimant_ata(w), token_program(ro).

`BurnV1` needs asset(**w**), collection(**w**), payer(w,signer),
authority(ro,signer), system_program, log_wrapper. The claimant is already both
payer and authority, and `asset` only changes writability, so the new accounts
are **collection, mpl-core program, system_program**, with `log_wrapper` passed
as the Core id placeholder — the same account, which the message dedups.

**Derived total: 10 accounts.** This matches the mandate's expectation, and it
is **arithmetic on the pinned client's account list, not a measurement.** The
real count, the compute units, the serialized size and the fit against Solana's
limits will be measured from an actual transaction once the instruction exists,
and not before.

## 6. §17 — the decision gate

| Decision | Required evidence | Status |
|---|---|---|
| Design B | Full threat model and executed tests | **Threat model DONE; implementation tests impossible until implemented.** Awaiting authorization of the implementation phase. |
| D2 Option C | Verified on-chain Squads configuration and enforced timelock | **BLOCKED behind F-10.** Nothing deployed; no authority exists. |
| `PermanentBurnDelegate` | Creation and authority tests | **DONE at level C** — `p6`, `p7`, `s5`, `s6`, `s9`, `s10` |
| Atomic redemption | Failure rollback and adversarial tests | **NOT STARTED** |
| External stranding risk | Measured mpl-core capability matrix | **DONE** — and the answer requires an owner decision of its own (EXT-1/2/3) |
| `r1_18` | Corrected and executed | **NOT STARTED** — ships with the implementation, as instructed |
| `compare.ts` | Correct severity and classification tests | **DONE**, executed; 2 new detection findings raised |
| Existing positions | Compatibility and redeemability proof | **BLOCKED.** `p6` already measured that a permanent delegate **cannot** be added after creation, so Design B can never cover positions minted before it ships. That limitation is structural, not a scheduling problem. |
| Phase 7 | All A–E matrix tests executed or individually explained | **PARTIAL** — explained above, identifier by identifier |
| Artifact | Reproducible build and hash review | **Baseline preserved, unapproved.** No new artifact exists. |
| Independent audit | External audit completed | **NONE.** Level **G** does not exist. |

### The four decisions I am asking for

1. **D2**, per the §8a sign-off sheet — recommendation: approve Option C with
   the two attached conditions, **and accept that it cannot be implemented
   until F-10 is resolved.**
2. **F-10 — the real program ID.** It now blocks D2, which blocks Design B,
   which blocks the mandate. It is the critical path and has been since
   2026-12-01.
3. **EXT-1/EXT-2/EXT-3 — external stranding.** Recommendation: accept, with
   disclosure, an integration prohibition on `BurnDelegate`, and a UI warning
   before any delegation. **The alternative is breaking I16**, which is the
   owner's own product invariant and is not mine to trade.
4. **The implementation authorization** §5 of the mandate requires, which is
   separate from approving the design.

### Not asked for, and not done

The artifact is **not** submitted for approval. No commit is pushed. No audit
or production-readiness claim is made: the highest evidence level reached
anywhere in this project is **F**, no genuine upgradeable-loader deployment
(**E**) has ever been performed, and no independent audit (**G**) exists.

## 7. §14 — repository state

**10 commits held, none pushed.** Working tree clean at the time of writing.
`programs/` untouched this phase, so the artifact hash is unchanged by
construction rather than by assertion. No history was rewritten.

Local test totals after this phase: **backend unit 197** (was 187),
**LiteSVM 108 across 11 binaries** (was 98 across 10), harness unit 10. CI
guards raised to match, with the reason recorded at each guard. The workflow
validator passes.
