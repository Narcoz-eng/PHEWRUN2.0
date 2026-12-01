# Canonical Finding Register

**This is the single authoritative register.** Where any other document
disagrees about a finding's status, this file is current and the other is
superseded.

Date: 2026-12-01 · Branch `security/closure-phase` · HEAD `c8a670f`
Artifact `ad9ffb02982d07d5c108e4dd2e5aebd3959c4b36699ff7023f15c7a87bdaef1f`

## Status vocabulary

| Status | Means |
|---|---|
| `OPEN` | not addressed |
| `IN_PROGRESS` | being worked, not yet effective |
| `BLOCKED` | cannot proceed; the blocker is named |
| `MITIGATED` | a control exists and is executed, but closure criteria are unmet |
| `RESOLVED_PENDING_REVIEW` | believed fixed with evidence; awaiting independent review |
| `CLOSED` | closure criteria met, with executed evidence |
| `RISK_ACCEPTED_PENDING_OWNER_APPROVAL` | engineering judgement only. **Not a decision, not remediation, not mitigation.** |
| `RISK_ACCEPTED` | **owner decision**, scope and consequences recorded. Not remediation. |
| `REQUIRES_OWNER_DECISION` | stopped at a decision boundary |

**A finding is never closed because** a document was written, a test was added
but not executed, a test passed only against a mock, a CI job passed without
proving the scenario, or the work moved to another milestone.

## Evidence levels

`A` Windows local · `B` Linux CI · `C` LiteSVM (not a validator) ·
`D` genesis preload · `E` genuine upgradeable-loader deployment ·
`F` full real-validator lifecycle · `G` independent external audit

---

## 1. Blockers

### F-10 — declared program ID has no private key

| | |
|---|---|
| **Severity** | 🔴 BLOCKER |
| **Status** | `REQUIRES_OWNER_DECISION` |
| **Component** | `programs/phew-lock/src/lib.rs:39`, `Anchor.toml`, both test harnesses, CI |
| **Description** | `declare_id!("PhewLock1111…")` is a hand-written vanity literal with no corresponding keypair. The only keypair present derives `2aczuNTKm5sT…`. The program cannot be deployed at its declared address. |
| **Exploit scenario** | Not an exploit — a deployment impossibility. Deploying today's artifact under the available key would load, report executable, then fail **every instruction** with Anchor `DeclaredProgramIdMismatch` (4100), verified in `anchor-syn-0.31.3/src/codegen/program/entry.rs:51`. |
| **Blocking** | all deployment; level E evidence; the external audit (an audit of this artifact reviews bytes guaranteed to be replaced) |
| **Remediation** | owner picks one of three options, then: change `declare_id!` + `Anchor.toml` + 4 harness constants + 3 CI sites → rebuild → re-baseline artifact with written justification → re-run all 344 tests → regenerate IDL → add `security_txt` |
| **Evidence** | `docs/security/program-identity.md`, `program-identity-decision.md` |
| **Owner** | **project owner** |
| **Closure criteria** | signed decision; artifact rebuilt and re-baselined; every PDA and vault address re-derived; full suite green on the new identity; IDL `address` matches |

### R1 — `BaseAssetV1` with plugin-bearing Metaplex Core assets

| | |
|---|---|
| **Severity** | 🔴 Critical |
| **Status** | **`MITIGATED`** (was `OPEN` since M1) |
| **Component** | `redeem`'s `Account<'info, BaseAssetV1>`; mpl-core 0.12.1 |
| **Description** | If `BaseAssetV1` mis-deserialised a plugin-bearing asset, `asset.owner` would be read from the wrong offset and the program would pay the wrong party. |
| **Exploit scenario** | Attacker crafts or mutates a plugin set that shifts the owner field; `redeem` reads an attacker-controlled value as the owner → total vault loss. |
| **Evidence** | **21 tests, 21 passed**, level **C** — `tests/integration/tests/coreplugins.rs`, `docs/security/r1-core-plugins-report.md`. Production asset measured at **289 bytes** (plugin-bearing); owner read unchanged at 289→301→312 bytes as plugins were added; a **frozen** asset still redeemed 200,000/200,000. **R1-b now addressed:** no permanent delegate (`PermanentTransferDelegate` 7, `PermanentBurnDelegate` 8, `PermanentFreezeDelegate` 5) can be attached - owner and stranger both refused `Custom(9)`, with a same-caller control (owner-managed ACCEPTED vs authority-managed REFUSED) proving it is the plugin's authority class. The structural reason is asserted at runtime: the asset's update authority is the collection, whose update authority is the `config` PDA. |
| **Key new fact** | `create_token_lock` attaches `Plugin::Attributes` itself, so every production asset is already plugin-bearing — the risk's likelihood is far lower than recorded, and prior suites had been exercising it unknowingly. |
| **Closure criteria** | **R1-a** same scenarios at level F (real validator). **R1-b is now met** at level C. |
| **Owner** | protocol engineering |

### R25 — mpl-core `hooked` overflows the SBF stack

| | |
|---|---|
| **Severity** | 🔴 Critical |
| **Status** | `MITIGATED` |
| **Description** | `registry_records_to_plugin_list`, `Asset::deserialize`, `Collection::deserialize` exceed the 4,096-byte SBF frame. The toolchain reports `Error:` and still emits a `.so`. |
| **Mitigation** | the program uses `BaseAssetV1` only, which does not route through `hooked`. Load-bearing, must never change. Enforced by `scripts/check-sbf.sh` incl. its negative test. R1's tests confirm the avoidance works in practice. |
| **Evidence** | `r25-sbf-stack-overflow.md`. Offsets 4240/4104/4144 against 4096 (+144/+8/+48 B); all three symbols independently confirmed **absent** from the 1,296-symbol unstripped binary; source ban and reachability check green in CI every run. |
| **Remediation applied** | `mpl-core` pinned **`=0.12.1`** (was a caret requirement, so `cargo update` could have drifted the overflow set). **Artifact measured unchanged**: `ad9ffb02...` before and after. |
| **Remaining** | **R25-a: not reported upstream to Metaplex.** The one outstanding action, and it is free. Symbol absence after LTO is strong but static, not proof of unreachability. |
| **Closure criteria** | reported upstream **and** runtime proof at level F that the symbols are unreachable from our entrypoints |

---

## 2. Open — High

| ID | Status | Finding | Blocking | Closure criteria |
|---|---|---|---|---|
| **O-1** | `REQUIRES_OWNER_DECISION` | No upgrade-authority policy in force. A compromised authority defeats every control in the system, including SI-3.4. | mainnet | 6 decisions in `upgrade-authority-policy.md` §9; multisig created; authority transferred **in the same session as the deploy**; monitoring live before the first deposit |
| **O-2a** | `OPEN` | Reconciliation has no runner, scheduler or `updated_slot` cursor. The comparison core exists; nothing calls it. | operational readiness | scheduled sweep running, paged `getProgramAccounts`, incremental cursor |
| **O-2d** | `OPEN` | No escalation. `custodyAlert` is returned and logged; nothing pages. | operational readiness | injected divergence pages a human, tested |
| **S1-3** | **`RESOLVED_PENDING_REVIEW`** | Finding state machine. **Implemented**: `drizzle/0007_reconciliation_findings.sql` + `findings.ts` / `findings-store.ts`. 5 states, transitions enforced in the DB (trigger) **and** the application; recurrence reopens with `reopen_count`; append-only; `finding_key`, `first_detected_at` and `is_financial` immutable; **a financial finding can never be suppressed** (CHECK + trigger + app). **25 pure + 28 real-Postgres tests, 0 failures.** | - | met at level A; needs level B confirmation and independent review |
| **O-2g / O-3b** | `OPEN` | Indexer/reconciler DB credential does not exist. `phew_api` has SELECT only, correctly. | S1 | provisioned, passes its own preflight |
| **O-3a** | `OPEN` | No deployment pipeline, so the preflight gate guards nothing. The gate itself is implemented and verified both directions. | deployment | gate blocking in a real pipeline |
| **O-4** | **`CLOSED`** | Nothing had executed on Linux or in CI. | — | **met:** run #9, all 6 jobs, commit `6c7a41a` |
| **O-5** | `MITIGATED` | Validator never run; no RPC harness. | — | harness built, 34 scenarios pass at level D/F. **Level E blocked by F-10.** |
| **O-6** | **`CLOSED`** | `create_token_lock` compute cost unmeasured. | — | **met:** measured at level F — see `compute-units-report.md`. Re-measurement required after F-10. |
| **R2** | `MITIGATED` | Malicious Token-2022 extension drains or strands the vault. | — | 5-extension allow-list, `NEVER_ALLOWED` not admissible even by admin, re-validated at redeem; 13+7+5 tests at level C, 10 at level F |
| **R17** | **`CLOSED`** | `0002_hardening.sql` never executed. | — | **met:** applied and re-applied on PG 17.6 and `postgres:16` in CI |
| **R28** | **`CLOSED`** | "No version control." | — | **met:** repository with remote; CI executing |
| **R4** | `OPEN` | Redeemed NFT resold as live. | — | default Burn; `finalize_nft` Core effects are **event-only**, so the control does not yet exist |
| **R13** | **`RISK_ACCEPTED_PENDING_OWNER_APPROVAL`** | Seller redeems while listed on a third-party marketplace. | — | **irreducible**: blocking it would let a delegate lock users out (violates SI-3.4). Disclosed. **Needs a recorded owner acceptance — currently accepted by engineering judgement only.** |
| **R18 / R19** | `OPEN` | No approved frontend; no wallet integration. | V1 launch | — |
| **R24** | `OPEN` | **Art IP not assigned in writing.** | **any art production** | executed work-for-hire agreement before a single asset is commissioned |

---

## 3. Open — Medium / Low

| ID | Status | Finding | Closure criteria |
|---|---|---|---|
| **O-7** | `OPEN` | `chain_events` has 4 monthly partitions; nothing schedules more. Writes fail ~4 months out. | scheduler implemented and tested |
| **O-8** | `REQUIRES_OWNER_DECISION` | Approach A vs B for fee-bearing mints. A is in force and fail-safe. | decision; if B, all 12 proof obligations in `token-2022-policy.md` §3.4 discharged **before** immutability |
| **O-9** | **`RISK_ACCEPTED_PENDING_OWNER_APPROVAL`** | `mint_authority` unconstrained → supply inflatable after a lock. Dilutes value; cannot touch vault balance or recorded par. | owner sign-off that "redeemable" is a token-count, not a value, guarantee |
| **O-10** | `OPEN` | In-process rate limiting only; `gc_nonces`/`gc_sessions` unscheduled. | distributed limiter, or explicit acceptance |
| **O-11** | `OPEN` | No audit-log writes in the auth path. | implemented and tested |
| **O-12** | `OPEN` | One Supabase project for dev and production; no staging. | staging provisioned; migration chain rehearsed with rollback |
| **O-13** | `OPEN` | Secret-exposure safety rests on no frontend existing. | bundle check in CI |
| **O-14** | `OPEN` | Account-level Token-2022 extensions never inspected (`validate_mint` reads mint extensions only). | inspected or explicitly accepted |
| **O-15** | `OPEN` | `finalize_nft` Core-side effects unimplemented; LP, rarity/VRF lifecycles absent. | implemented with tests |
| **N-3** | `BLOCKED` | `0002`/`0004`/`0005`/`0006` unapplied to Supabase. | **blocked by O-12** — staging first |
| **R27** | `OPEN` | mpl-core is upgradeable by Metaplex; no CI job detects a hash change. | re-dump job failing on divergence |
| **F-15** | `OPEN` | `cargo build-sbf` emits 18 warnings (12 unique); 2 are deprecations in first-party code. **Deliberately not fixed** — touching `lib.rs` changes the artifact hash for no security gain. | fix **with** the F-10 rebuild |
| **F-17** | `OPEN` | No `security_txt`: no in-program contact for a researcher. | added with the F-10 rebuild |
| **R22** | `OPEN` | Value-weighted rarity may read as a loot box. | **counsel review is a launch blocker for that feature** |
| **R23** | `OPEN` | Transferable locked-position NFT may be a security in some jurisdictions. | counsel before mainnet |

---

## 4. Resolved this phase, with evidence

| ID | Status | Evidence |
|---|---|---|
| **F-1 / T-1b** | `RESOLVED_PENDING_REVIEW` | freeze-authority rejection; 5 tests level C + level F `rpc_token2022` t8 with t9 as the negative control |
| **R-06** | `RESOLVED_PENDING_REVIEW` | transfer-fee integrity; 7 tests level C + level F t6/t7 with t3 as control |
| **F-6** | `RESOLVED_PENDING_REVIEW` | runtime role isolation; 13 tests from the restricted connection |
| **F-7** | `RESOLVED_PENDING_REVIEW` | HTTP layer; 23 tests |
| **F-8** | `CLOSED` | migration chain idempotent; applied 3× in sequence, exit 0, in CI |
| **F-9** | `CLOSED` | discarded `Result` on program load |
| **F-11** | `RESOLVED_PENDING_REVIEW` | D4 makes financial auto-repair impossible → `ALERT_ONLY`, enforced by a throw in `planRepairs`; operational path in `reconciliation-architecture.md` §5. **S1-3 is now implemented** (see §2). |
| **F-12** | `CLOSED` | preflight probes always roll back; verified in CI **against the owner credential**, where every probe succeeds, with a no-damage assertion |
| **F-13** | `CLOSED` | chain collection pubkey ≠ DB `collection_id`; join via `collections.core_collection`; unknown collections reported blocked |
| **F-14** | `MITIGATED` | repair-path duplication fixed (`UPSERT_NFT_OWNER`), covered by the "clean on the second run" test. **The alert path is now covered by S1-3.** |
| **R26** | `CLOSED` | dev-dependency changed the artifact; three isolated workspaces; artifact hash unchanged across adding `tests/validator` |

### 4.1 CI defects found and fixed (not product findings)

| ID | Evidence |
|---|---|
| ANSI colour codes defeated the suite-accounting grep | reported all 8 LiteSVM binaries as "did not run" while they passed. `CARGO_TERM_COLOR=never` + defensive ANSI stripping. **Second time terminal formatting defeated a grep gate** (first: CRLF vs `check-sbf.sh`). |
| `.gitignore` `**/*credential*` excluded a security tool | preflight gate never committed; local evidence not reproducible from a clean clone. Negated explicitly; **new CI guard asserts all 7 security tools are in the git index.** |
| `--bpf-program` documented as loader deployment | overstated. It is a **genesis preload**: no `ProgramData`, no upgrade authority. Corrected in place; D and E kept separate. |

---

## 5. Counts

| | |
|---|---|
| Blockers | **3** - F-10 `REQUIRES_OWNER_DECISION`; R1 and R25 both **`MITIGATED`** |
| High open | 11 |
| Medium/Low open | 15 |
| `REQUIRES_OWNER_DECISION` | **4** (F-10, O-1, O-8, plus R13/O-9 sign-offs) |
| Closed this phase | 8 |
| `RESOLVED_PENDING_REVIEW` | 7 (+S1-3) |
| Independently audited | **0** |

**Phew Run is not secure, not production-ready and not audit-ready.** Three
blockers, four owner decisions, and zero independent review.
