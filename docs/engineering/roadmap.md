# Execution Roadmap

Date: 2026-12-01 · Supersedes the M1–M10 milestone tracker in
[`implementation-status.md`](implementation-status.md), which is stale (see
[`../01-current-system-state.md`](../01-current-system-state.md) §8).

Every milestone has measurable acceptance criteria. "Tests pass" is never one
of them on its own.

**Ordering principle:** nothing that depends on the deployed artifact can
proceed before the artifact can exist. That makes S0 first by necessity, not
by preference.

---

## S0 — Program identity · 🔴 BLOCKS EVERYTHING DOWNSTREAM

**Why first:** the declared program ID has no private key, so the program
cannot be deployed anywhere, and an audit of the current artifact would review
bytes that are guaranteed to be replaced. Full analysis:
[`../security/program-identity.md`](../security/program-identity.md).

| | |
|---|---|
| Status | `REQUIRES OWNER DECISION` |
| Owner decision | which address ships (3 options, §2 of that document) |
| Effort after the decision | ~1 day of mechanical work plus a full re-verification sweep |

**Acceptance criteria**

| # | Criterion |
|---|---|
| S0-1 | Owner has confirmed the mainnet program ID **in writing**; the private key exists and is stored per §3 of the identity document |
| S0-2 | `declare_id!`, `Anchor.toml`, 4 harness constants and 3 CI occurrences all name the same address — asserted by a test, not by review |
| S0-3 | Two clean rebuilds produce an identical SHA-256 |
| S0-4 | `artifact-baseline.json` re-baselined **with a written justification** |
| S0-5 | All 344 local tests green on the new identity; every PDA moved and nothing hard-coded broke |
| S0-6 | `security_txt` present with a real contact (closes F-17) |
| S0-7 | IDL regenerated; its `address` matches |

---

## S1 — Database and reconciliation correctness

| | |
|---|---|
| Status | partially complete |
| Depends on | nothing — can run in parallel with S0 |

**Done:** comparison core (47 tests), Postgres store (13 tests against real
PG 17.6), F-11 resolved as `ALERT_ONLY`, F-12 fixed and independently
re-verified both directions with no side effects, F-14 fixed and covered by the
"clean on the second run" test.

**Remaining**

| # | Criterion |
|---|---|
| S1-1 | A **runner** exists: scheduled sweep, incremental `updated_slot` cursor, paged `getProgramAccounts` (closes O-2a, O-2e) |
| S1-2 | A custody divergence **pages a human**; the escalation path is tested with an injected divergence (closes O-2d) |
| S1-3 | Divergences have a resolution record, so the same finding cannot alert indefinitely (extends F-14 from the repair path to the alert path) |
| S1-4 | `RpcChainReader` executed against a live cluster, not only against the in-memory reader (closes O-2b) |
| S1-5 | The indexer/reconciler credential is provisioned and passes a preflight of its own (closes O-2g, O-3b) |
| S1-6 | `architecture/07` §7 amended in place with the F-11 correction |
| S1-7 | The partition scheduler exists; `chain_events` cannot run out of partitions (closes O-7) |

---

## S2 — Upgrade authority

| | |
|---|---|
| Status | `REQUIRES OWNER DECISION` ×6 |
| Analysis | [`../security/upgrade-authority-policy.md`](../security/upgrade-authority-policy.md) §9 |

**Do not** create a multisig, generate production keys or transfer authority
without explicit approval. The default if nothing is decided is the worst
option: the deploying wallet silently becomes a single-EOA upgrade authority.

| # | Criterion |
|---|---|
| S2-1 | Stage-1 configuration chosen (threshold, timelock duration, signer set) |
| S2-2 | The §7 risk acceptance — no emergency override on redemption — recorded as a conscious decision |
| S2-3 | Multisig created; **authority transferred in the same session as the deploy**, never "tomorrow" |
| S2-4 | `config.authority` is a *separate* multisig with no timelock, handed over via `propose_authority`/`accept_authority` |
| S2-5 | Monitoring live **before** the first deposit: ProgramData changes, multisig proposals, deployed-hash divergence (§6) |
| S2-6 | A devnet upgrade rehearsed end to end, including the timelock and byte verification |

---

## S3 — Deployment isolation

| | |
|---|---|
| Status | gate implemented and verified; pipeline absent |

| # | Criterion |
|---|---|
| S3-1 | A deployment pipeline exists and runs `npm run preflight:db` as a **blocking** gate (closes O-3a) |
| S3-2 | Staging environment provisioned; `0000`–`0006` applied from empty, then re-applied for idempotency (closes O-12) |
| S3-3 | Rollback rehearsed on staging |
| S3-4 | Production migration executed from staging-proven scripts, with the owner password absent from the service environment |
| S3-5 | Auth-path audit logging implemented (closes O-11) |
| S3-6 | Distributed rate limiting, or the in-process limitation explicitly accepted and documented (O-10) |

---

## S4 — Real validator and CI

Five distinct categories, never collapsed into "validator tested":

| Category | Status |
|---|---|
| A. Windows local execution | ✅ 344 tests |
| B. Linux CI execution | ✅ all 6 jobs green, 92/92 steps, `a7ca0da` |
| C. LiteSVM execution | ✅ 61 tests — **not a validator** |
| D. Genesis preload validation | ✅ account exists, executable, bytes match the artifact |
| E. **Genuine upgradeable-loader deployment** | 🔴 `BLOCKED` by S0 |
| F. **Full real-validator lifecycle** | ✅ 34/34 scenarios passed — **against category D, not E** |

| # | Criterion |
|---|---|
| S4-1 | All 34 RPC scenarios pass against a real validator in CI |
| S4-2 | Compute units **measured** for `create_token_lock` (legacy + T22), `redeem`, `finalize_nft`; archived as a CI artifact (closes O-6) |
| S4-3 | Whether clients must request extra compute is recorded as a fact, not discovered in production |
| S4-4 | **Category E**: `solana program deploy` on a disposable validator; `ProgramData` exists, upgrade authority is as expected, instructions execute (proving no `DeclaredProgramIdMismatch`), an upgrade and an authority transfer both succeed |
| S4-5 | **R1 closed**: `BaseAssetV1` deserialisation exercised at runtime against a real **plugin-bearing** Core asset. This is the oldest open Critical and the harness currently creates plugin-free assets only |
| S4-6 | R25 reported upstream to Metaplex |
| S4-7 | A CI job re-dumps mainnet mpl-core and fails if its hash moves (closes O-27) |

---

## S5 — External audit readiness

Only after S0 and S4-E. Assembling an audit package against an undeployable
artifact wastes the engagement.

| # | Criterion |
|---|---|
| S5-1 | Package contains: exact commit, exact program ID, artifact SHA-256, build instructions, deployment assumptions, threat model, architecture, test evidence, open findings, accepted limitations |
| S5-2 | A third party reproduces the artifact hash from source independently |
| S5-3 | Every Critical and High finding is either fixed or explicitly accepted in writing |
| S5-4 | R1 and R25 are closed or formally accepted — an auditor will open with them |
| S5-5 | No document in the package claims production readiness |

---

## N0 — Collection identity and Art Bible ← **the actual first NFT task**

| | |
|---|---|
| Status | `DESIGNED, NOT IMPLEMENTED` |
| Plan | [`../nft-engine/03-collection-production-pipeline.md`](../nft-engine/03-collection-production-pipeline.md) |
| Depends on | **owner input only** |

Repointed on owner direction: the bottleneck is that there is no Art Bible, no
original character and no trait library — not that positioning is unsolved.
Five open questions for the owner are in §9 of that document; question 2
(production method) carries **R24, art IP not assigned in writing**, which must
be settled *before* any art is produced.

| # | Criterion |
|---|---|
| N0-1 | Signed-off collection identity brief |
| N0-2 | Art Bible, versioned and hashed, with a named art director |
| N0-3 | Base character and proportion rig per archetype, measured from the approved art |
| N0-4 | Trait library with **anchor/origin metadata captured during production** — not reconstructed afterwards |
| N0-5 | Work-for-hire IP assignment executed before production starts (R24) |

---

## N1 — NFT engine compositing proof of concept

| | |
|---|---|
| Status | `DESIGNED, PARTIALLY IMPLEMENTED`, stopped early on redirect |
| Proposal | [`../nft-engine/02-poc-proposal.md`](../nft-engine/02-poc-proposal.md) |
| Depends on | **N0** for real assets; the data model and resolver already exist |

**Position:** if capacity is limited, S0 first. A protocol that cannot deploy
has no use for a collection engine. But N1 blocks all art spending, so starting
it early is cheap insurance against commissioning artwork the compositor cannot
place.

Acceptance: criteria A1–A11 in the proposal. The two that matter:
**A1** alignment invariance ≤ 1 px across three archetypes, and **A3** zero
per-archetype overrides.

**A failing PoC is a successful outcome here.** Discovering the binding model
is wrong on 20 assets costs days; discovering it on a 10,000-piece collection
costs the collection.

---

## N2 — NFT engine implementation

Blocked by N1 passing. Not before.

| # | Criterion |
|---|---|
| N2-1 | Art Bible process defined and one collection specification produced |
| N2-2 | Artist calibration tool usable without engineering involvement — asserted by the "manifest-only change" CI test |
| N2-3 | Full QA suite green on a real trait library |
| N2-4 | ORAO VRF (or a justified alternative) integrated; anti-reroll safeguards tested |
| N2-5 | `phew_registry` implemented with trait roots and frozen commitments |
| N2-6 | Rarity provably cannot affect redemption, lock duration, vault balances or ownership — asserted by tests, not asserted by prose |
| N2-7 | **Legal review** of paid chance-based rarity completed (R22 is a launch blocker for that feature) |

---

## V1 — Launch readiness

Gate: S0–S5 complete, N1 passed, N2 complete for the PFP path.

| # | Criterion |
|---|---|
| V1-1 | Independent audit complete; Critical/High remediated and re-reviewed |
| V1-2 | Monitoring and on-call live |
| V1-3 | Full rebuild-from-chain rehearsed, with a published wall-clock time |
| V1-4 | Fee accounting tested: no fee from principal, treasuries separated |
| V1-5 | Token-2022 policy final (Approach A or B with its 12 obligations discharged) and settled **before** any move to immutability |
| V1-6 | Frontend built as the approved stack (closes R18, R19) |
| V1-7 | Counsel review of R22, R23 complete |

**Out of V1 scope, deliberately:** LP locking, native marketplace, media
studio, additional AMM adapters.

---

## V2 — Collection Media Studio

| | |
|---|---|
| Status | **research not started** |

Required before any design work, and none of it has been done:

| # | Criterion |
|---|---|
| V2-1 | Higgsfield API availability, licensing, commercial-use terms and pricing **verified against primary sources** — not assumed |
| V2-2 | If an API does not exist for a capability, alternatives documented rather than endpoints invented |
| V2-3 | Creator Rewards accounting designed so **only realised, settled revenue** is spendable; locked principal and user deposits are structurally unreachable |
| V2-4 | Owner approval workflow, spending limits, cost estimates, audit trail |
| V2-5 | Failure handling for cancelled and partially completed generations |
| V2-6 | The media system is modular and cannot affect the core protocol |

**Not started, and should not start** while S0 and R1 are open.

---

## Dependency summary

```
S0 (identity) ──> S4-E (loader deploy) ──> S5 (audit) ──> V1
   │                                          ▲
   ├──> S4-1..3 (scenarios, CU)  ─────────────┤
S1 (reconciliation) ──────────────────────────┤
S2 (upgrade authority) ───────────────────────┤
S3 (deployment isolation) ────────────────────┘

N1 (compositing PoC) ──> N2 (engine) ──> V1
V2 ── blocked behind V1
```

**Two true blockers today:** S0 (owner decision) and R1 (never executed).
Everything else is sequenced work.
