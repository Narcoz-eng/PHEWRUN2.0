# Current System State

**What actually exists, as distinct from what is documented.** Written from the
repository, not from summaries.

Date: 2026-12-01 · Branch `security/closure-phase` · `main` untouched
Artifact: `ad9ffb02982d07d5c108e4dd2e5aebd3959c4b36699ff7023f15c7a87bdaef1f`

> **Phew Run is not secure, not production-ready, and cannot currently be
> deployed at all** — see F-10 in
> [`security/program-identity.md`](security/program-identity.md).

**Status vocabulary** (never conflated):
`IMPLEMENTED` · `TESTED LOCALLY` · `TESTED IN CI` · `VALIDATED ON SOLANA VALIDATOR` ·
`DESIGNED, NOT IMPLEMENTED` · `BLOCKED` · `REQUIRES OWNER DECISION`

Two labels are deliberately *not* used as synonyms for the validator one:

| Label | Means |
|---|---|
| `TESTED LOCALLY` | executed on the Windows development host |
| `TESTED IN CI` | executed on a Linux GitHub Actions runner |
| LiteSVM execution | an in-process SVM. **Not** a validator. No banking stage, no loader, no real compute metering, no scheduler. |
| genesis preload | `solana-test-validator --bpf-program`. Preloads the account. **Not** a loader deployment. |
| `VALIDATED ON SOLANA VALIDATOR` | a real cluster, program deployed through the upgradeable BPF loader, scenarios executed over RPC |

---

## 1. Programs

| Component | Status | Evidence |
|---|---|---|
| `phew_lock` — 9 instructions, 3 account types, 4 events | `IMPLEMENTED` · `TESTED LOCALLY` | `programs/phew-lock/` 987 lines; 61 LiteSVM tests |
| Token custody, vaults, `create_token_lock`, `redeem` | `IMPLEMENTED` · `TESTED LOCALLY` | `lifecycle.rs`, `adversarial.rs` |
| `["position", asset]` PDA binding | `IMPLEMENTED` · `TESTED LOCALLY` | verified at runtime; a forged asset derives an uninitialised PDA (`3012`) |
| No-admin-can-block-redemption (SI-3.4) | `IMPLEMENTED` · `TESTED LOCALLY` | `Redeem` has no config account and no admin signer; asserted structurally |
| Token-2022 gating (allow-list, `NEVER_ALLOWED`, transfer fee, freeze authority) | `IMPLEMENTED` · `TESTED LOCALLY` | `token22.rs`; 13 + 7 + 5 tests |
| `finalize_nft` | `IMPLEMENTED` (event only) | **the Core burn / attribute flip is not implemented** |
| **Deployability** | 🔴 **`BLOCKED`** | **F-10: the declared program ID has no private key** |
| `phew_registry` | `DESIGNED, NOT IMPLEMENTED` | no crate exists |
| `phew_market` | `DESIGNED, NOT IMPLEMENTED` | no crate exists |
| LP / AMM adapters | `DESIGNED, NOT IMPLEMENTED` | deliberately absent from the code, not stubbed |

### 1.1 Architecture decisions — verified against code, not documentation

| Documented decision | Verified? |
|---|---|
| `LockPosition` PDA is `["position", core_asset_pubkey]` | ✅ `state.rs` + runtime test |
| Metaplex Core is the asset standard | ✅ real mainnet mpl-core binary used in tests |
| The NFT is the credential; the PDA is authoritative | ✅ `redeem` reads ownership live from the Core account |
| Art/rarity/metadata cannot alter financial rights | ✅ **structurally** — `redeem` performs zero Core CPI, and no rarity field exists in `LockPosition` |
| Redemption safe regardless of marketplace history | ✅ for on-platform cases. R13 (seller redeems while listed off-platform) is **irreducible** and disclosed |
| Three-program separation | ⚠️ **only `phew_lock` exists.** The separation is a plan |

---

## 2. Backend

| Component | Status | Tests |
|---|---|---|
| Domain core (state, money, xp) | `IMPLEMENTED` · `TESTED LOCALLY` · `TESTED IN CI` | part of 158 |
| Ingest projection + watermark/gap logic | `IMPLEMENTED` · `TESTED LOCALLY` · `TESTED IN CI` | part of 158 |
| **Reconciliation comparison core** | `IMPLEMENTED` · `TESTED LOCALLY` · `TESTED IN CI` | 47 |
| **Reconciliation Postgres store** | `IMPLEMENTED` · `TESTED LOCALLY` | 13 (real PG 17.6) |
| Reconciliation **runner / scheduler / escalation** | `DESIGNED, NOT IMPLEMENTED` | O-2a, O-2d |
| Ed25519 wallet auth, nonces, sessions | `IMPLEMENTED` · `TESTED LOCALLY` | 29 e2e + 17 unit |
| HTTP layer (Fastify, origin checks, rate limits) | `IMPLEMENTED` · `TESTED LOCALLY` | 23 |
| Runtime role isolation | `IMPLEMENTED` · `TESTED LOCALLY` | 13 from the restricted connection |
| **Deployment credential preflight** | `IMPLEMENTED` · `TESTED LOCALLY` | 23 checks, both directions |
| Indexer runtime (Geyser/WS consumer) | `DESIGNED, NOT IMPLEMENTED` | pure core only; no process |
| Frontend | `DESIGNED, NOT IMPLEMENTED` | `design/` holds static HTML prototypes only (R18) |

### 2.1 Database

Migrations `0000`–`0006` exist. All seven applied to a real PostgreSQL 17.6 and
re-applied for idempotency. **None applied to the Supabase project** (N-3).

| Item | Status |
|---|---|
| Schema, constraints, partitioning, `positions_guard` (D2/D4) | `TESTED LOCALLY` · `TESTED IN CI` |
| RLS deny-all | `TESTED LOCALLY` |
| `phew_api` / `phew_api_login` / `phew_migrator` roles | `TESTED LOCALLY` |
| Supabase application | 🔴 `BLOCKED` — no staging environment (O-12) |
| Indexer/reconciler credential | `DESIGNED, NOT IMPLEMENTED` (O-2g / O-3b) |

---

## 3. NFT / art pipeline

| Component | Status | Evidence |
|---|---|---|
| Rarity tables, integer bps, per-tier CDF | `IMPLEMENTED` · `TESTED LOCALLY` | `poc-05`; χ² p > 0.17 all tiers |
| HMAC-DRBG draw, domain separation, no ambient entropy | `IMPLEMENTED` · `TESTED LOCALLY` | source-scan check A10 |
| Exact valid-combination counting | `IMPLEMENTED` · `TESTED LOCALLY` | 13,903,200 of 27,216,000 |
| Marginal cost measurement | `IMPLEMENTED` · `TESTED LOCALLY` | $0.000000213 per image |
| **Trait compositing / positioning** | `DESIGNED, PARTIALLY IMPLEMENTED`, **stopped early** | `poc-06`: data model + transform resolver written, renderer/validators not, **nothing run** |
| **Collection identity brief, Art Bible, character, trait library** | 🔴 **`DESIGNED, NOT IMPLEMENTED`** | the actual bottleneck — `nft-engine/03-collection-production-pipeline.md` |
| ORAO VRF integration | `DESIGNED, NOT IMPLEMENTED` | `--vrf` is a hex stand-in |
| On-chain rarity commitment | `DESIGNED, NOT IMPLEMENTED` | no registry program |
| Artist calibration tool | `DESIGNED, NOT IMPLEMENTED` | — |

### 3.1 The compositor is the known gap

`poc/poc-05-pfp-rarity/phewrun_pfp/art.py` renders **procedural geometric
placeholders** and says so in its own docstring. Positioning is hardcoded per
category in the compositor (`S//2 - 52`, `S//2 - 30`, …), and the trait model in
`config.py` carries **no geometry at all** — no canvas, anchor, bbox or
archetype.

That is the direct cause of the misalignment problems reported from the earlier
attempt, and it is architectural rather than a tuning error. Diagnosis and the
replacement design:
[`nft-engine/01-compositing-architecture.md`](nft-engine/01-compositing-architecture.md).
Nothing is implemented against that design yet.

---

## 4. Test inventory

| Suite | Count | Local (Windows) | CI (Linux) |
|---|---|---|---|
| backend unit (domain, ingest, auth, reconciliation core) | 158 | ✅ | ✅ |
| database invariants | 18 | ✅ | ✅ |
| auth end-to-end | 29 | ✅ | ✅ |
| runtime role escape | 13 | ✅ | ✅ |
| HTTP integration | 23 | ✅ | ✅ |
| reconciliation vs real Postgres | 13 | ✅ | ✅ |
| authorization model (SQL) | 14 | ✅ | ✅ |
| runtime role + SECDEF audit (SQL) | 8 | ✅ | ✅ |
| LiteSVM integration, 8 binaries | 61 | ✅ | ✅ (see §6) |
| validator harness unit | 7 | ✅ | ✅ |
| **validator RPC scenarios** | **34** | ❌ cannot run locally | ✅ **34/34 at `a7ca0da`** |
| **Total written** | **378** | | |
| **Total executed locally** | **344** | 0 failures | |

Preflight credential gate: 23 checks, executed in both directions
(`phew_api_login` → 0 failures; owner → 17 failures, `DO NOT DEPLOY`).

---

## 5. Environment facts

| Capability | Local (Windows 11) | CI (ubuntu-latest) |
|---|---|---|
| `cargo build-sbf` | ✅ | ✅ |
| LiteSVM | ✅ 61 tests | ✅ |
| **`solana-test-validator`** | ❌ **`OS error 1314`** — symlink privilege; re-verified 2026-12-01 | ✅ |
| PostgreSQL | ✅ 17.6, portable binaries, no admin install | ✅ `postgres:16` service |
| Docker | ❌ | n/a |
| Git remote / CI | ✅ `Narcoz-eng/PHEWRUN2.0` | ✅ |

---

## 6. Linux CI — history, honestly

| Run | Commit | Result |
|---|---|---|
| 1 | `00f35ad` | 3 of 6 jobs failed. `backend-unit`, `program`, `audit` passed. |
| 2 | `7c27e39` | same 3 failures, now with diagnostics attached |
| 3 | `8224595` | 4 of 6 green. `program-runtime` fixed. Two defects of mine remained (§6.3) |
| 4 | `a7ca0da` | ✅ **all 6 jobs green, 92/92 steps.** All 34 RPC scenarios + 7 harness unit tests passed against a real validator. |

### 6.1 The headline failure was a false alarm, and the first report of it was wrong

Runs 1 and 2 reported *"all eight LiteSVM test binaries did not run at all"*,
and that was initially written up as **"the 61-test suite does not build on
Linux"**. **That claim was wrong.**

Cargo colourises its output on GitHub Actions, so the line is
`ESC[1mESC[92m     RunningESC[0m tests/transferfee.rs`, not
`     Running tests/transferfee.rs`. The suite-accounting guard greps for
`Running tests[/\\]` — one literal space — and therefore could never match. The
diagnostic dump added in run 2 contained `test result: ok. 7 passed` from
inside the very log the guard had just declared empty.

**The suite builds and passes on Linux.** The guard produced a false negative,
in the safe direction, and the fix was to the guard:
`CARGO_TERM_COLOR=never` plus defensive ANSI stripping before every grep.

This is the **second** time terminal formatting has defeated a grep-based gate
in this project — `scripts/check-sbf.sh` first passed its own negative test
because CRLF made every `grep -F` symbol lookup miss
(`security/remaining-risks.md` §3). Grep-based guards over toolchain output are
a recurring fragility and should strip formatting by default.

### 6.2 The validator job verifies less than it claimed

`solana-test-validator --bpf-program` **preloads** the program account into
genesis. It does not create `ProgramData`, does not set an upgrade authority,
and does not go through the upgradeable BPF loader — which is why the job's
`solana program show` grep for `Authority|ProgramData|Last Deployed` failed.

So the job's previous description, "program deployment through the real BPF
loader", was **overstated**. A `--bpf-program` load is closer to LiteSVM's
`add_program` than that wording admitted.

What it genuinely verifies, and still does:

| Check | Status |
|---|---|
| the program account exists | ✅ |
| the runtime reports it executable | ✅ |
| **deployed bytes are byte-identical to the hash-gated artifact** | ✅ |
| which loader owns it, recorded explicitly | ✅ |
| genesis preload classified as such, with a warning | ✅ |
| `ProgramData`, upgrade authority, a real `solana program deploy` | 🔴 **`BLOCKED` by F-10** |

Genuine loader-deployment validation and genesis-preload validation are kept
as **separate categories** and must never be reported under one label.

---

## 7. Open blockers

| ID | Severity | Item | Status |
|---|---|---|---|
| **F-10** | 🔴 BLOCKER | declared program ID has no private key; the program cannot be deployed, and the audit has no valid target | `REQUIRES OWNER DECISION` |
| **F-11** | 🔴 HIGH | `positions_guard` (D4) makes "chain wins, repair the row" impossible for financial fields | resolved as `ALERT_ONLY`; architecture doc pending |
| **O-1** | HIGH | upgrade authority | documented; `REQUIRES OWNER DECISION` ×6 |
| **O-2a/d** | HIGH | reconciliation runner, scheduler, escalation | `DESIGNED, NOT IMPLEMENTED` |
| **O-3a/b** | HIGH | no deployment pipeline; no indexer credential | `DESIGNED, NOT IMPLEMENTED` |
| **R1** | 🔴 CRITICAL | `BaseAssetV1` deserialisation for **plugin-bearing** Core assets never exercised at runtime | open since M1 |
| **R25** | 🔴 CRITICAL | `mpl-core` 0.12.1 overflows the SBF stack in `hooked`; contained by using `BaseAssetV1` only | unreported upstream |
| **R27** | MEDIUM | mpl-core is upgradeable by Metaplex; no CI job detects a change | `DESIGNED, NOT IMPLEMENTED` |
| **F-17** | LOW | no `security_txt` | — |
| O-7, O-10, O-11, O-12, O-13, O-14, O-15 | MED/LOW | partition scheduler, distributed rate limiting, auth audit log, staging, bundle check, account-level T22 extensions, LP/VRF/finalize lifecycles | all open |

---

## 8. Documentation contradictions found

Recorded rather than silently overwritten.

| Document | Contradiction | Resolution |
|---|---|---|
| `engineering/implementation-status.md` | "**solana-test-validator ✅ works on Windows** — runtime testing unblocked" | **Wrong.** `OS error 1314`, re-verified twice. `security/validator-results.md` is correct. |
| same | "Does not compile yet", "**Zero tests executed**" | Stale by three phases. 344 tests execute. |
| same | "rustc 1.95.0", "PostgreSQL ❌ absent" | Stale: 1.100.1; PG 17.6 in use. |
| same | milestone ladder `DESIGNED → … → PRODUCTION APPROVED` | A **third** status vocabulary, alongside the security docs' evidence levels and this brief's labels. Needs collapsing to one. |
| `security/remaining-risks.md` §4, R28 | "The project is not a git repository… CI cannot execute" | **Wrong.** Annotated in place as stale; R28 is closed. |
| `architecture/07-indexing-and-reconciliation.md` §7 | "the chain always wins… `db.repair(chain, diff)`" | **Not implementable** for D4 fields (F-11). |
| `security/token-2022-validation.md` §1.3 | Approach-B code sketch | Incomplete — omits the `older == newer` requirement and transfer-the-gross. Corrected in `token-2022-policy.md`. |
| `security/final-security-validation.md` §2 | "0 compiler warnings" | True of the test binaries; `cargo build-sbf` emits 18 (F-15). Superseded note added. |
| Execution counts 382 vs 344 | different scopes (382 double-counted PG 16.10) | explained in `closure-phase-report.md` §5.2 |
| `00-master-blueprint.md` §D | describes the PFP engine as designed | the **rarity** half is implemented and tested; the **compositor** is not |

### 8.1 Recommended documentation actions

| Action | Target |
|---|---|
| **Rewrite** | `engineering/implementation-status.md` — it is the most-wrong document in the repository. Replace its contents with a pointer to this file, or delete it. Keeping two "what is real" documents guarantees one is stale. |
| **Adopt one vocabulary** | three status ladders exist. Use the labels at the top of this file everywhere. |
| **Amend** | `architecture/07` §7 with the F-11 correction, in place, next to the claim it contradicts |
| **Create** | `docs/02-architecture.md` (consolidating `architecture/00`, `01`, `03`), `docs/engineering/roadmap.md`, `docs/economics/`, `docs/v2/` |
| **Keep as authoritative** | every file in `docs/security/` — they are evidence-backed and current |
| **Demote** | `design/` — static HTML prototypes, explicitly not the approved frontend (R18) |

---

## 9. What is *only* documented

Stated plainly, because the gap between documented and actual has been
materially larger than summaries implied at every previous review:

- `phew_registry`, `phew_market` — no code.
- LP / CLMM locking, fee claiming, AMM adapters — no code.
- The indexer process, Geyser consumer, backfiller — pure functions only.
- The reconciliation **runner** — the comparison logic exists; nothing runs it.
- Marketplace, escrow, OTC settlement — no code.
- Royalty configuration and splits — no code, and
  **no verified research into what Metaplex Core's royalty plugin actually
  enforces.** Not started.
- Creator Rewards, marketing budgets, media studio, Higgsfield — no code and
  **no API/licensing verification performed.** Not started.
- The trait compositor, Art Bible, calibration tool — designed this phase, not
  implemented.
- Frontend, wallet integration — nothing.
