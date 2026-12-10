# Canonical Finding Register

> **Status view, 2026-12-05:** [`post-f10-register.md`](post-f10-register.md) separates DESIGNED / IMPLEMENTED / COMPILED / TESTED / EXTERNALLY VERIFIED / OWNER-ACCEPTED for D2, DET-1, DET-2, EXT-1/2/3, Design B, atomic redeem, the audit and R25. It closes and downgrades nothing, and records that **no item is at level G**.

**This is the single authoritative register.** Where any other document
disagrees about a finding's status, this file is current and the other is
superseded.

Date: 2026-12-05 · Branch `security/closure-phase` · HEAD `a7e7f11`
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

### F-10 — declared program ID has no obtainable private key

> **MIGRATED 2026-12-05.** The declared identity is now
> `C1Hcck3u7xMnLQKCWBEbdURZPA6ivJXfYPw8a176Esuk`, owner-generated,
> owner-retained and owner-verified (**PASS**). The identity gate passes
> for the first time; two clean builds of the new artifact are
> byte-identical at `ec991eb9…`; all 4 PDA families were re-derived and
> all 4 moved. Full evidence:
> [`f10-migration-report.md`](f10-migration-report.md).
>
> **Still OPEN, not closed**, for three stated reasons: the new artifact
> is **unapproved** (`--approve` withheld by the authorization, so
> `check-artifact.sh` correctly fails); **level F was not
> re-established** (`solana-test-validator` cannot start on this Windows
> host — OS error 1314 — so `a1`–`a13` did NOT run and are not claimed);
> and the identity's provenance is **owner-attested**, which no check in
> this repository can independently confirm. Resolving F-10 made the
> protocol no safer against any attacker — it removed a precondition.

> **CRITICAL PATH as of 2026-12-03, by owner direction.** It blocks D2, which
> blocks Design B. The direction states: *"The immediate objective is to
> resolve F-10 and establish the final identity of Phew Run before introducing
> governance or modifying the program."*
>
> **OWNER DECISION, 2026-12-03: Option 2 APPROVED** — a fresh program keypair,
> generated and retained by the owner. The existing build key
> `2aczuNTKm5sT…` is **rejected** as the final protocol identity; vanity
> grinding is not required. The developer must not generate the keypair and
> will receive the **public address only**.
>
> **2026-12-05 — the address has arrived; the verification has not.** The owner
> supplied `C1Hcck3u7xMnLQKCWBEbdURZPA6ivJXfYPw8a176Esuk`. All seven section-2
> validation checks pass: canonical base58, exactly 32 bytes, on the ed25519
> curve, not either retired identity, not a known foreign program, absent from
> all nine scanned sources. **None of that is evidence that anyone holds the
> key** — the retired `PhewLock1111…` was on-curve too, and that is precisely
> what F-10 is about.
>
> **Still open, and still blocked on one input: the owner's local PASS.** The
> owner must run `check-program-identity.py --keypair <path> --expect C1Hcck…`
> and report the result; the developer never sees the file. Until then
> `programs/` stays untouched, `declare_id!` is unchanged, no PDA derivation is
> changed and no Squads governance is created. `program_id` in the manifest is
> deliberately **not** updated and `status` remains `PROVISIONAL`. The
> migration plan is `program-identity.md` §5, re-ordered by the decision's §3.

| | |
|---|---|
| **Severity** | 🔴 BLOCKER |
| **Status** | `OPEN` — migrated, pending artifact approval and level F |
| **Component** | `programs/phew-lock/src/lib.rs:39`, `Anchor.toml`, both test harnesses, CI |
| **Description** | `declare_id!("PhewLock1111…")` is a hand-written vanity literal with no obtainable keypair. The only keypair present derives `2aczuNTKm5sT…`. The program cannot be deployed at its declared address. |
| **Measured 2026-12-03** | `scripts/measure-program-id.py`: the declared ID is compiled into the artifact as **32 raw bytes, 1 occurrence, at offset `0x605d8`**; the deployable key's bytes appear **0 times**; neither base58 string appears as text. So the 4100 prediction is now confirmed against the binary, not only against `anchor-syn`'s source. **Do not patch those 32 bytes** — a hand-edited artifact is not reproducible by `cargo build-sbf`, which destroys the only property the artifact gate provides. |
| **Correction** | The register and `program-identity.md` previously said no private key "exists". Measured: the declared ID **is a valid ed25519 curve point**, so a scalar exists mathematically and is merely unobtainable (ed25519 discrete log) — equally so for an attacker, which is why no conclusion changes. It is **not** off-curve, so it is not and can never be a PDA. Precise statement: **unobtainable, not non-existent.** |
| **New consequence** | **An already-created collection is permanently orphaned by an identity change.** The collection is an `UncheckedAccount` with no address constraint and is not pinned in `GlobalConfig`; what makes it the protocol's is that its mpl-core update authority is the `config` PDA (`s10`: 4 mint attempts, admin and stranger, all `Custom(26)`). `config` is `["config"] + program_id`, so it moves — and **nobody** can sign for the old one, the old program least of all. Costs nothing today (no collection exists outside test runs); unrecoverable the moment one is created on a real cluster. [`f10-impact-inventory.md`](f10-impact-inventory.md) §A.5. |
| **Exploit scenario** | Not an exploit — a deployment impossibility. Deploying today's artifact under the available key would load, report executable, then fail **every instruction** with Anchor `DeclaredProgramIdMismatch` (4100), verified in `anchor-syn-0.31.3/src/codegen/program/entry.rs:51`. |
| **Blocking** | all deployment; level E evidence; the external audit (an audit of this artifact reviews bytes guaranteed to be replaced) |
| **Enforcement added 2026-12-03** | **The identity gate now exists and is executed.** `scripts/check-program-identity.py` asserts that `declare_id!`, `Anchor.toml`, both `LOCK_ID` constants, the CI workflow and the **32 raw bytes embedded in the artifact** all name the identity approved in `docs/security/program-identity.json`, and that no retired identity survives anywhere. **It currently FAILS on exactly one check — `status=PROVISIONAL`, i.e. F-10 itself.** Proven able to pass: **22 regression cases, 22 passed / 0 failed** — 1 positive control and 21 deliberate mismatches, including four added on 2026-12-05 for the `--expect` ceremony flag (one of which asserts that `--expect` does **not** loosen the artifact check). Runs in the `program` job before anything approves or deploys bytes. Evidence: [`program-identity-gate.md`](program-identity-gate.md). |
| **Remediation** | owner picks one of three options — **Option 2 chosen** — then: change `declare_id!` + `Anchor.toml` + 4 harness constants + 3 CI sites → rebuild → re-baseline artifact with written justification → re-run all 344 tests → regenerate IDL → add `security_txt` |
| **Evidence** | `program-identity.md` (§1.2a measured, §1.2b the collection), `program-identity-decision.md`, **`f10-impact-inventory.md`** (complete account inventory and the existing-state assessment), `scripts/measure-program-id.py` |
| **Run #19, 2026-12-05** | **Level F achieved — on a different artifact.** `a1`–`a13` **13/13 PASS** plus 40 further scenarios (lifecycle `v1`–`v10`, Core plugins `f1`–`f13`, Token-2022 `t1`–`t10`, transferability `t1`–`t6`, concurrency `c1`–`c3`, compute) — **63 tests, 0 failures** against a real `solana-test-validator` 3.1.14 over JSON-RPC with the new Program ID, on-chain bytes equal to the build. But they ran against CI's **`5db73c4a…`**, not `ec991eb9…` (**REPRO-1**), so by this project's own rule level F does **not** attach to the artifact in `program-identity.json`. One result does carry across: `f2` read the live `config` PDA as `2hws6GTCBkjYVk23S1VggWAd7PkL1CH8CAMoxdXqJJxz`, **exactly** what `scripts/derive-pdas.py` derives offline — closing the gap `f10-impact-inventory.md` §C.4 left open, for any artifact declaring `C1Hcck…`. **F-10 stays OPEN**, now for a sharper reason: one commit, two artifacts, and the tested one is not the recorded one. |
| **Address supplied 2026-12-05** | Owner-provided public Program ID **`C1Hcck3u7xMnLQKCWBEbdURZPA6ivJXfYPw8a176Esuk`** (`a383577f0c004cb49db616d7d06cfb5fc76ac5d6066a24347442be762522e193`). Recorded in `program-identity.json` under `decision.owner_supplied_address`; `program_id` **unchanged** and `status` **still `PROVISIONAL`**, because the owner's local keypair verification has not been reported. The gate gained `--expect` so that verification can be performed *before* the source change it gates — without it the ceremony could only pass once the configuration it is meant to authorise was already in place. [`program-identity-decision.md`](program-identity-decision.md) §0. |
| **Existing state at risk** | **None.** No deployment on any cluster, no `ProgramData`, no on-chain position, no collection, **no user funds.** Verified by configuration and repository search — `f10-impact-inventory.md` §B.2. The whole migration cost today is a rebuild, a re-baseline and a re-run. |
| **Owner** | **project owner** |
| **Closure criteria** | signed decision; artifact rebuilt and re-baselined; every PDA and vault address re-derived; full suite green on the new identity; IDL `address` matches |

### R1 — `BaseAssetV1` with plugin-bearing Metaplex Core assets

| | |
|---|---|
| **Severity** | 🔴 Critical |
| **Status** | **`MITIGATED`** (was `OPEN` since M1). Level-F evidence complete as of run #18; held open by **independent review**, not by missing tests. |
| **Component** | `redeem`'s `Account<'info, BaseAssetV1>`; mpl-core 0.12.1 |
| **Description** | If `BaseAssetV1` mis-deserialised a plugin-bearing asset, `asset.owner` would be read from the wrong offset and the program would pay the wrong party. |
| **Exploit scenario** | Attacker crafts or mutates a plugin set that shifts the owner field; `redeem` reads an attacker-controlled value as the owner → total vault loss. |
| **Evidence** | **21 tests, 21 passed**, level **C** — `tests/integration/tests/coreplugins.rs`, `docs/security/r1-core-plugins-report.md`. Production asset measured at **289 bytes** (plugin-bearing); owner read unchanged at 289→301→312 bytes as plugins were added; a **frozen** asset still redeemed 200,000/200,000. **R1-b now addressed:** no permanent delegate (`PermanentTransferDelegate` 7, `PermanentBurnDelegate` 8, `PermanentFreezeDelegate` 5) can be attached - owner and stranger both refused `Custom(9)`, with a same-caller control (owner-managed ACCEPTED vs authority-managed REFUSED) proving it is the plugin's authority class. The structural reason is asserted at runtime: the asset's update authority is the collection, whose update authority is the `config` PDA. |
| **Key new fact** | `create_token_lock` attaches `Plugin::Attributes` itself, so every production asset is already plugin-bearing — the risk's likelihood is far lower than recorded, and prior suites had been exercising it unknowingly. |
| **R1-a status** | **MET.** The 13-test level-F suite executed on a real cluster: run **#18**, id **46949977675**, commit **`9390035`**, job `validator` success — **13 passed, 0 failed, 0 ignored, 0 measured, 0 filtered out, 82.41 s**. The same run proves the cluster was real and running the hashed artifact: separate green steps for the artifact-hash gate, the mainnet program dumps, validator startup, and `assert the deployed program is executable and matches the artifact`. Scenario-to-test-to-evidence matrix: [`r1-core-plugins-report.md`](r1-core-plugins-report.md) §0.1. Local execution remains impossible (`OS error 1314`), so R1-a is level **B+D+F**, not A. |
| **R1-b disclosure** | corrected. The register previously implied broad plugin coverage; [`r1-core-plugins-report.md`](r1-core-plugins-report.md) §4.1 now names **all 19 `Plugin` variants** with **6 marked exercised and 13 marked untested**, plus the 4 external plugin adapters as R1-c. |
| **Closure criteria** | **(1)** ~~the level-F suite executes and is green on Linux CI, with the run id recorded~~ — **MET, run #18**. **(2)** independent review of what those 13 tests assert — **NOT MET.** **R1-b is met** for the permanent delegates, now at level C **and** F. R1 stays `MITIGATED` on (2) alone, plus R1-b's 13 untested variants. |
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
| **EXT-1** | `RISK_ACCEPTED_PENDING_OWNER_APPROVAL` — **conditionally accepted 2026-12-03**, subject to complete documentation and explicit disclosure. Documentation delivered ([`external-stranding-disclosure.md`](external-stranding-disclosure.md) Path 3, [`marketplace-integration-policy.md`](marketplace-integration-policy.md)). **The acceptance signature itself is still unsigned** — disclosure §6. | **A `TransferDelegate` holder can take a position NFT and burn it as its owner, permanently stranding the principal.** `TransferDelegate` is what an ordinary escrowless marketplace listing requires. Measured `s4`: 400,000 base units stranded, vault untouched, position still ACTIVE, holder having signed nothing but a listing. | nothing technically — it is live today | Owner acceptance with disclosure, a UI warning before any delegation, and an integration prohibition. **No fix exists that is compatible with I16**, and I16 is the owner's own invariant. `AddBlocker` would close it and would also block escrowless listings. |
| **EXT-2** | `RISK_ACCEPTED_PENDING_OWNER_APPROVAL` — conditionally accepted 2026-12-03 as above. Disclosure Path 2; the `BurnDelegate` prohibition is [`marketplace-integration-policy.md`](marketplace-integration-policy.md) §1.1, **policy only, not enforced**. | A marketplace granted `BurnDelegate` (an **owner-managed** plugin, so a holder can grant it) destroys the credential and strands the principal. Measured `s2`. | live today | Documented integration prohibition on ever asking a holder to grant `BurnDelegate`; no on-chain enforcement is available |
| **O-2a** | `OPEN` | Reconciliation has no runner, scheduler or `updated_slot` cursor. The comparison core exists; nothing calls it. | operational readiness | scheduled sweep running, paged `getProgramAccounts`, incremental cursor |
| **O-2d** | `OPEN` | No escalation. `custodyAlert` is returned and logged; nothing pages. | operational readiness | injected divergence pages a human, tested |
| **S1-3** | **`RESOLVED_PENDING_REVIEW`** | Finding state machine. **Implemented**: `drizzle/0007_reconciliation_findings.sql` + `findings.ts` / `findings-store.ts`. 5 states, transitions enforced in the DB (trigger) **and** the application; recurrence reopens with `reopen_count`; append-only; `finding_key`, `first_detected_at` and `is_financial` immutable; **a financial finding can never be suppressed** (CHECK + trigger + app). **25 pure + 28 real-Postgres tests, 0 failures.** | - | met at level A; needs level B confirmation and independent review |
| **O-2g / O-3b** | `OPEN` | Indexer/reconciler DB credential does not exist. `phew_api` has SELECT only, correctly. | S1 | provisioned, passes its own preflight |
| **O-3a** | `OPEN` | No deployment pipeline, so the preflight gate guards nothing. The gate itself is implemented and verified both directions. | deployment | gate blocking in a real pipeline |
| **O-4** | **`CLOSED`** | Nothing had executed on Linux or in CI. | — | **met:** run #9, all 6 jobs, commit `6c7a41a` |
| **LOADER-1** | `OPEN` — **advanced 2026-12-05; classification unchanged at level F** | **The program account is 36 bytes.** That is exactly `UpgradeableLoaderState::Program { programdata_address: Pubkey }` — a u32 bincode discriminant plus a 32-byte pubkey — so the account is a genuine **loader-v3 `Program`** account and **not** a loader-v2 executable, which would carry the ELF and be ~448 KB. A programdata pointer therefore exists **by construction**, which is strictly stronger than the `Owner:` field the earlier `deployment-path=` label rested on. **ProgramData derived offline:** `APuAYnkC7w3RVwapgaiREPsZsCLV5nxnPSX5n3y2jvuZ` (bump 253, off-curve) via `find_program_address([program_id], BPFLoaderUpgradeab1e1111…)`. **Root cause of the two-iteration evidence gap found:** the inspection emitted `Error: Dynamic program error: No default signer found` — `solana program show` resolves a default signer even for a read, a clean runner has no `~/.config/solana/id.json`, and the workflow's `|| true` captured the error into `phew-deployed.txt` where nothing noticed. | **Still NOT level E, and not claimed.** A genesis preload can write loader-v3 state directly; 36 bytes proves the state **shape**, not that the loader's write/finalize path ran. `--bpf-program` was used, `solana program deploy` was not. **Sections 2–6 of the direction remain BLOCKED on an environment, not effort:** no cluster is reachable here (`solana-test-validator` cannot start on Windows, OS error 1314) and run #19's validator was ephemeral. **Fixed for the next run:** a read-only step derives the address and reads it with `solana account` (**no signer, no deploy, no key**), then `scripts/decode-programdata.py` reports NONE → immutable, or the authority's public key. Decoder rebuilt 2026-12-05 to the owner's eight-state model — IMMUTABLE, UPGRADEABLE, PROGRAMDATA_NOT_FOUND, RPC_UNAVAILABLE, RPC_INCOMPLETE, WRONG_ACCOUNT_OWNER, INVALID_PROGRAMDATA_STATE, TRUNCATED_PROGRAMDATA — with **distinct exit codes** (1 malformed/wrong-owner fails the job, 3 not-found and 4 RPC are recorded and warned, never converted to IMMUTABLE). A `None` tag on a short account reports TRUNCATED, not IMMUTABLE. Self-test **29 checks**, states A-I. **One D2 input:** if an authority does exist there it is most likely the validator's own faucet key, so the test cluster is not a model of an immutable deployment and any D2 procedure reading an upgrade authority must distinguish the two. [`repro-1-diagnosis.md`](repro-1-diagnosis.md) §4, `artifacts/phew-account.txt`, `artifacts/phew-deployed.txt`. |
| **O-5** | `MITIGATED` | Validator never run; no RPC harness. | — | harness built, 34 scenarios pass at level D/F. **Level E blocked by F-10.** |
| **O-6** | **`CLOSED`** | `create_token_lock` compute cost unmeasured. | — | **met:** measured at level F — see `compute-units-report.md`. **Re-measured after F-10 in run #19** against the new Program ID: `create_token_lock` **83,852 CU** (41.9% of the 200k default), Token-2022 76,619, `redeem` 18,680 / 14,792, `finalize_nft` 3,571. No additional compute request needed. Measured on `5db73c4a…` (**REPRO-1**). The headroom here is what `anchor-debug` would erode — F-15 §2.4b. |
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
| **EXT-3** | `OPEN` | A holder can burn their own position NFT **before maturity**, stranding their principal irreversibly and silently. Measured `s1`, and `s7` proves maturity does not heal it. Self-inflicted, but the protocol gives no warning and offers no recovery. | Disclosure, and a UI confirmation that says the principal becomes permanently unreachable |
| **EXT-4** | `RECORDED` | `PermanentBurnDelegate` **is removable** by the update authority (`RemovePluginV1`, discriminator 4), and after removal that authority can no longer burn. Measured `s5`. My earlier assertion that it could not be removed was wrong. Harm direction is benign — it gives burn power up, not away — but §8a item 9 must not imply the delegate is immutable once minted. | None; §8a item 9 corrected. Re-measure if mpl-core is ever unpinned |
| **DET-1** | `OPEN` | A wrong program **owner** on an asset account is undetectable: `ChainReader.account()` returns bytes and discards the owner, so an asset-shaped 33 bytes at the expected address reconciles cleanly even if mpl-core does not own it. Reachability is low — the address comes from the program's own position account. Found by writing §7's table. **Not fixed silently:** the fix is a production interface change across every `ChainReader` implementation. | An `owner` field on the reader, with its own approval. **Exact proposal delivered 2026-12-03**: [`det-1-det-2-remediation.md`](det-1-det-2-remediation.md) §1 — `accountInfo()` returning `{data, owner}`, a `WRONG_ACCOUNT_OWNER` CRITICAL/ALERT_ONLY divergence, 8 tests, breaking across 2 implementations. **Awaiting approval; not implemented.** |
| **DET-2** | `OPEN` | A transient RPC failure is classified `UNDECODABLE`/HIGH/QUARANTINE — identical to genuinely corrupt bytes. The per-account guard is right; the label is wrong. A flaky endpoint pages the operator with "this position is corrupt" for every position it touches, which is the fastest way to train people to ignore a HIGH finding. | A distinct transient classification with retry; current behaviour is asserted by test so the fix is deliberate. **Exact proposal delivered 2026-12-03**: [`det-1-det-2-remediation.md`](det-1-det-2-remediation.md) §2 — `TransientChainError`, `CHAIN_READ_FAILED`/MEDIUM/RETRY, run-level `CHAIN_UNAVAILABLE` aggregation, 3 bounded retries, 10 tests, **non-breaking**. Carries the invariant *a sweep that did not read every position is never `clean`*. **Awaiting approval; not implemented.** |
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
| **F-15** | `OPEN` | **Inventoried 2026-12-05: [`f15-warning-inventory.md`](f15-warning-inventory.md).** Measured **13 displayed warnings + 5 suppressed duplicates = 18**, collapsing to **5 distinct causes** — not "12 unique", which was inferred rather than counted. **Also corrected: only ONE deprecation is first-party** (`system_instruction`, `lib.rs:21`); `AccountInfo::realloc` is inside Anchor 0.31.2's `#[program]` expansion and `grep` finds no `realloc` in our source at all. 11 of 13 are `unexpected_cfgs` from undeclared Anchor features, which evaluate **false** — the warning reports that debug instrumentation is definitively absent. **Deliberately not fixed** — touching `lib.rs` changes the artifact hash for no security gain. | **The F-10 rebuild happened on 2026-12-05 and these were NOT fixed with it**, because the authorization was identity-only. Still 18 warnings. Now an ordinary deferred item needing its own decision, no longer waiting on anything. |
| **REPRO-1** | `OPEN` — **diagnosed, cause NOT resolved** | **The build is not reproducible across hosts.** `20c1f61` builds `ec991eb9…` on Windows, `5db73c4a…` in Linux CI. **The CI binary cannot be recovered from run #19 by anyone — it was never uploaded** (`validator-evidence` is 12,567 bytes of logs; the binary is 448,160), so the byte comparison is impossible for that run; the `program` job now publishes it. **CONFIRMED contributor:** 40 separator bytes in `.rodata` panic-location strings. **Insufficient** — flipping them gives a third hash. **LEADING HYPOTHESIS:** platform-tools ships a *prebuilt* std carrying its own build host's paths — 5 occurrences of `D:\a\platform-tools\…` (Azure **Windows** runner) are in our artifact; the Linux toolchain's std would carry Linux paths of **different length**, shifting the whole merge-strings `.rodata`. If so, **no change to our build config can make the two platforms agree**, because `trim-paths` cannot rewrite strings already inside a shipped `.rlib`. **RULED OUT by measurement:** absolute workspace path (a build at a different absolute path is byte-identical), `-C metadata`/unit hashes (no symbol table), any other absolute path (0 occurrences), dependency resolution (same lock, `--locked`). | **Decisive next test, one line:** count `D:\a\platform-tools` vs `/home/runner` in the CI binary. Then `trim-paths = "all"` — **proposed, NOT applied**, and `--remap-path-prefix` rejected because `check-crypto-backend.sh` asserts `RUSTFLAGS` is unset. Recommendation the evidence points to: designate **Linux CI** the build platform of record rather than chase a hash the toolchain may not offer — an owner policy decision. **Status of each part, kept separate because they are different claims:** **instrumentation — IMPLEMENTED LOCALLY** (`dist/embedded-paths.txt` counts the path strings, `dist/toolchain-manifest.txt` records commit, image, rustc, solana `src:` revision, LLVM, lock hash, source-tree hash and env); **CI measurement — NOT EXECUTED** (no GitHub Actions run has run any of it); **standard-library path hypothesis — UNCONFIRMED**; **independent reproduction — NOT DEMONSTRATED** on any platform by anyone. An earlier report of mine said the hypothesis was "measured in CI"; it is instrumented, not measured, and that is the same category of overstatement as calling four same-host builds reproducible. Policy proposal written and **NOT approved**: [`build-platform-of-record-proposal.md`](build-platform-of-record-proposal.md) — which also records that `ubuntu-latest` and `stable` are moving targets and must be pinned before any reproducibility claim. [`repro-1-diagnosis.md`](repro-1-diagnosis.md). |
| **OUTCOME-1** | `IMPLEMENTED`, locally `TESTED`, **not CI-tested** | **A test reported PASS without exercising its subject.** Run #19's `t10` printed *"override path not exercised"* and reported `ok`; the run-level `>= 63 passed` gate counted it. Rust's harness has only pass/fail/ignore, so there was no way to say *preconditions not met*. **Same shape as CI-1:** a check that reported correctly and whose verdict the counter discarded. | **Fixed 2026-12-05.** `tests/validator/src/outcome.rs` adds PASS/FAIL/INCONCLUSIVE/NOT_EXECUTED/BLOCKED with `is_coverage()` — only PASS counts. `t10` now records INCONCLUSIVE when `allow_mint` is refused and PASS only when the override really was present. `outcome-audit` is a **separate binary, not a `#[test]`**, because cargo orders test binaries arbitrarily and an audit written as a test could run first and pass on an empty file. An undeclared INCONCLUSIVE fails the job; a **declared gap that starts passing also fails it**, so the allowance cannot outlive its cause; a missing record is exit 2, not a pass. **Exception governance added 2026-12-05** (Phase F 6.1): each declared gap now carries test id, reason, missing precondition, owner, date introduced, **expiry**, remediation plan, security-critical flag and finding id, and `expired()` fails the run once an allowance passes its date — so a gap cannot become permanent by default. 10 unit tests (19 total in the crate, was 10), including the owner-required regression that removes the prerequisite and proves PASS is unreachable. Audit binary verified against three fixtures: missing file → 2, declared → 0, undeclared → 1. **Not yet run in CI.** |
| **CI-2** | `IMPLEMENTED`, **CI-EXECUTED in run #21**, evidence partially unverifiable | 🔴 **HIGH — the pipeline published a binary built from deliberately defective source.** Found in run #20. The negative SBF test un-boxes six accounts in `CreateTokenLock`; `check-sbf.sh` runs `cargo build-sbf` as part of its own operation, so `target/deploy/phew_lock.so` was overwritten; the **source** was restored and the artifact was not; `git diff --exit-code` passed and said nothing about the binary. **Both consumers then verified the contaminated artifact correctly** — `dist/phew_lock.so.sha256` is computed *from* `dist/phew_lock.so`, so the comparison is circular. **A checksum proves file identity, not source provenance.** Evidence: `program-runtime` reported *expected >=108 passing tests, got 2*, 19 failed, 8 of 11 binaries never ran. **Ruled out by measurement:** mainnet dump drift (my 2026-11-29 dumps are byte-identical to run #19's across all four programs) and any protocol regression (`git diff -- programs/` empty; LiteSVM **108/108** locally against `ec991eb9…`). Introduced by `7ed8d327`. | **Fixed 2026-12-05.** The negative test now runs in an isolated `git worktree` under `$RUNNER_TEMP` with its own `target/`, so `check-sbf.sh` needs no change and cannot reach the production artifact; the production source is never modified, so there is nothing to restore. A fingerprint (sha256 + size + commit) is taken immediately after the production build, and a **fail-closed provenance gate** before publication **re-computes** the hash and asserts it, the size, that HEAD did not move, that the built commit **is** `$GITHUB_SHA`, that `programs/`+`Anchor.toml`+`Cargo.lock` are clean, that the artifact is **not** the negative build, and that it declares the approved identity. The worktree's isolation is **proved** — its binary's hash is asserted different from production, so a fixture that failed to apply fails the job. **Build isolation is STATED, not inferred** (added after review): `export CARGO_TARGET_DIR="$NEG/target"` with a `pwd -P` comparison proving it differs from, and is not inside, the production target — because cwd isolation worked only through the ABSENCE of a `target-dir` setting, and relying on that is how CI-2 happened. `scripts/test-artifact-provenance.py` **20/20**: 13 injected structural defects + positive control, 3 behavioural (a binary replaced after its fingerprint is caught), 3 fixture refusals. **The suite found five defects, four in my own checks** — a `$GITHUB_SHA` check its own negative test could not break (the error message mentioned the string), the same mistake on the publish fingerprint, and the suite's own `sha256sum` call returning a backslash-prefixed hash for a native Windows path (GNU escaping) — the **fifth** member of the mechanism-defeats-a-comparison family. `CRITICAL_GATES` now 12. **Closure requires a real Actions run** showing the gate pass, the negative test still fail the SBF gate from its worktree, and `program-runtime` complete 11 binaries against the published artifact. [`ci-2-artifact-provenance.md`](ci-2-artifact-provenance.md). | **Run #21 evidence** (`47561481314`, head `e2a30f4cae616761c293a3c3f49a3a2a35217eb0`): the `program` job ran all 13 steps green — fingerprint, negative SBF test **in its isolated worktree**, and the fail-closed provenance gate — and **`program-runtime` passed**, where run #20 reported *2 passed, 19 failed, 8 binaries never ran* against the contaminated binary. The contamination is gone. **But five results were unreadable**: Actions logs return 403 and artifact downloads 401 without credentials, so the strongest claim was “the step exited 0” and the POSIX symlink cases, the production hash, the published identity, the approval gate's reason and the runtime test counts all had to be reported **INCONCLUSIVE**. Classified as **missing evidence**, not a control defect. **Remediated the same day:** every finding now also goes into a check-run annotation, which is publicly readable — that is how run #20's decisive evidence was obtained. `scripts/ci_annotate.py` plus `scripts/test-ci-evidence-channel.py` (**20 checks**) which proves each suite still emits one, on one line, at the right level, carrying per-case results and the commit, and that **nothing is emitted outside Actions**. No verdict, exit code or control changed; each added `set +e` re-raises `PIPESTATUS`. **CI-2 is not closed**: run #22 must show the annotations actually carry the per-case symlink results. |
| **CI-1** | `IMPLEMENTED`, locally `TESTED`, **not accepted** | **The artifact integrity gate could not fail CI.** `verify.yml:833` piped `check-artifact.sh` into `tee`, and Actions' default shell has `set -e` without `pipefail`, so the exit code was discarded. Confirmed live: run #19 step 7 = **success** while the gate must fail. | **Fixed 2026-12-05.** Workflow-level `defaults.run.shell: bash --noprofile --norc -eo pipefail {0}`; verified no step or job overrides `shell:`. **Ten steps that relied on the masking got an explicit `|| true`** — 7 npm suites and 2 psql suites that assert on parsed counts afterwards, plus the aftermath query — so the net behavioural change is **exactly one step, the defect**. One knock-on declared: the harness build now fails fast. Structural test: `check-workflow.py` gained `check_fail_closed()`, which **parses the YAML** and resolves the effective shell (step > job > workflow) rather than grepping for `pipefail`; it rejects a weaker override at any level and refuses `|| true` on 7 named critical gates. Behavioural test: `scripts/test-ci-fail-closed.py`, **17/17**, which reproduces the unsafe `bash -e` case on purpose so the suite fails if `pipefail` is removed. Wired into the `audit` job (now 6 jobs / 87 steps) and added to the tracked-tooling guard. **Acceptance blocked on criterion 3 of 5: a real Actions run executing the corrected workflow, which needs a push.** When it runs, the artifact gate **will** fail the validator job because `ec991eb9…` is unapproved — that is the fix working, not a broken workflow. [`ci-1-artifact-gate-nonblocking.md`](ci-1-artifact-gate-nonblocking.md). |
| **F-17** | `OPEN` | No `security_txt`: no in-program contact for a researcher. **Assessed and prepared 2026-12-05: [`f17-security-txt-proposal.md`](f17-security-txt-proposal.md).** `solana-security-txt` **1.1.3 is already in `Cargo.lock`** via `spl-token-2022`, so this adds **no new supply-chain surface**. | **Blocked on four owner-supplied values** (`project_url`, `contacts`, `policy`, `source_code`) — not on effort. I will not invent a security contact, and the only address available to me is the owner's private git identity, which must not be embedded permanently in a deployed binary. `auditors` stays empty: no audit exists. Recommend bundling with F-15 §2.2 after level F and artifact approval, so the binary is re-opened once. |
| **R22** | `OPEN` | Value-weighted rarity may read as a loot box. | **counsel review is a launch blocker for that feature** |
| **R23** | `OPEN` | Transferable locked-position NFT may be a security in some jurisdictions. | counsel before mainnet |

---

### RES-4 — an escalation deadline that was never re-armed

| | |
|---|---|
| **Severity** | 🟠 High |
| **Status** | **`RESOLVED_PENDING_REVIEW`** (was the most consequential residual finding of the S1-3 self-review) |
| **Component** | `0007`'s `escalation_due_at` / `findings_overdue`; now `0008` |
| **Description** | `0007` gave each finding **one** deadline, set at detection and never re-armed, and an `escalated_at` column nothing ever wrote. `findings_overdue` included `ACKNOWLEDGED` and `INVESTIGATING`, so a finding somebody was actively working stayed overdue forever and a pager would fire on every poll. That is the alert-fatigue problem S1-3 exists to prevent, one level up: `0007` deduplicated **findings** but not **escalations**. |
| **The invariant** | enforced by trigger, not by application code: *an unresolved finding always has a future deadline, and that deadline can never be pushed beyond a bounded 7-day horizon.* So "make the overdue list empty" cannot be achieved by nulling a timestamp or deferring to next year. The only exit is a terminal state — `RESOLVED` with evidence, or `SUPPRESSED`, which a financial finding can never be. |
| **Evidence** | `0008`: leased claims via `FOR UPDATE SKIP LOCKED`, doubling back-off capped at 16×, re-arming on state change, a monotonic lifetime `escalation_count` that acknowledgement cannot erase, four real roles, three RLS policies, and a health sentinel. **26 tests executed as `phew_reconciler` and `phew_escalator`**, both `NOSUPERUSER` and `NOBYPASSRLS`. Clean database `0000`–`0009` from empty, then 28 + 26 + 13 pass. |
| **Found by the fix** | two latent `0007` defects, both the RLS-1 family — a control that only worked for an identity nothing in production uses. (a) `record_finding` predated `next_escalation_at`, so every newly created finding had a NULL deadline and could never page: **9 of 201** unresolved findings were affected. (b) `findings_guard` wrote `audit_log` as SECURITY INVOKER, so any non-superuser transition got `permission denied` — the lifecycle was unusable by the exact roles it was built for. |
| **Not resolved** | **RES-2** — the lifecycle records *who* acted but does not verify they were *entitled* to. Attribution is not authorisation. Blocked on O-2g. |
| **Closure criteria** | independent review. Not closed by its own tests. |
| **Owner** | protocol engineering |

### RES-1, RES-3, RES-5, RES-6 — the remaining S1-3 residual findings

| ID | Severity | Status | What was done |
|---|---|---|---|
| **RES-1** | 🟠 Medium | **`RESOLVED_PENDING_REVIEW`** | `record_finding` did `INSERT … ON CONFLICT` → `SELECT state` → `UPDATE` with **no row lock**, so two concurrent detections could both branch on a stale state. The outcome was already benign — but only because `findings_guard` skips same-state transitions, which is **incidental correctness**, and a later change making `OPEN → OPEN` meaningful would have broken it silently. `0010` adds `FOR UPDATE` to the read the branch depends on. 2 tests: one behavioural, with **two separate connections** so the sessions genuinely compete (`reopen_count` advances by exactly one); one asserting `FOR UPDATE` is in `pg_proc.prosrc`, **because the behavioural test would still pass with the lock removed**. CI asserts the source too. |
| **RES-2** | 🔴 High | **OPEN — blocked on O-2g** | **Deliberately untouched.** The lifecycle records *who* acted (`acknowledged_by`, `resolved_by`); it does not verify the actor was *entitled* to act. Attribution is not authorisation. No partial fix was attempted: something that looked like authorisation without being it would be worse than an open finding. |
| **RES-3** | 🟠 Medium | **OPEN — scope reduced** | Denied transitions left no trace, so an operator repeatedly trying to suppress a financial finding was invisible. `0010` adds `record_denied_transition()`, an append-only SECURITY DEFINER sink callable only by the reconciler and escalator. **It cannot be fully fixed in-database and the migration says so:** a denial aborts its own transaction, PostgreSQL has no autonomous transactions, and `dblink`/`pg_background` would mean a new extension and an outbound connection from the database — more attack surface than the finding justifies. So the record comes from the application in a **new** transaction. Two consequences are documented rather than hidden: a caller that crashes records nothing (the denial still happened and was still refused — the control is intact, only the trace is lost), and the function cannot verify the denial occurred, so it can only ever append. 4 tests, incl. that **no role can write `audit_log` directly**, so the sink did not become a hole. **Still unrecorded:** who *read* the table, and notes-at-resolution. |
| **RES-5** | 🟠 Medium | **`RESOLVED_PENDING_REVIEW`** | Every DB suite connected as `postgres`, a superuser, for whom RLS is not enforced — which is why **RLS-1 survived 28 passing tests**. Now 34 tests connect as `phew_reconciler`, `phew_escalator` and `phew_api_login`, all `NOSUPERUSER`/`NOBYPASSRLS`, and the S1-3 lifecycle itself is exercised by a policy-governed role. [`role-access-matrix.md`](role-access-matrix.md) measures every privilege per role per statement. **Two latent `0007` defects were found by this change alone**, which is the argument for it. `findings-db.test.ts` still runs as owner, now as a deliberate division: it tests constraint semantics, where RLS is noise. |
| **RES-6** | 🟡 Low | **`RESOLVED_PENDING_REVIEW`** | `detail` was overwritten on every detection, so the **first** observed divergence was lost once a finding recurred — and for a vault shortfall that grows, the original is what says when it started and how large it was before anybody looked. `0010` adds `first_detail`, written once, immutable by trigger (`NULL → value` once; never `value → other`, never `value → NULL`). 2 tests, including that the reconciler — the role that owns these rows — is refused when it tries to rewrite *or* erase it. **Backfill was deliberately partial:** rows already recurred keep `NULL`, because the original is gone and cannot be invented, and the NULL is the honest record of that. |

**None is `CLOSED`.** Every one was fixed by the person who found it.

---

### SDF-02 — a SECURITY DEFINER function left executable by PUBLIC

| | |
|---|---|
| **Severity** | 🟡 Low |
| **Status** | **`RESOLVED_PENDING_REVIEW`** |
| **Component** | `findings_guard()`; introduced by `0008 §5b`, fixed by `0009` |
| **Description** | `0008 §5b` made `findings_guard` SECURITY DEFINER so its audit write would succeed for a non-superuser role — necessary and correct. PostgreSQL had already granted `EXECUTE` on it to PUBLIC by default, and an `ALTER` revokes nothing, so the fix produced a PUBLIC-executable definer-rights function. `0008` revokes PUBLIC for `claim_escalations`, `record_escalation` and `record_finding`, which were **created**; `findings_guard` was **altered**, and kept the default ACL it acquired in `0007` as a harmless INVOKER trigger. |
| **Honest severity** | **LOW.** The function returns `trigger`, and PostgreSQL refuses to call such a function as an ordinary function (`trigger functions can only be called as triggers`) before the body runs. **No path to definer-rights code is known.** Fixed anyway: the protection is a property of the return type rather than of anything the schema asserts, so a later refactor giving the guard a non-trigger helper signature would silently become an escalation surface. |
| **Found by** | `backend/scripts/preflight-runtime-credential.mjs` check **SDF-02**, run as `phew_api_login` — not by any of the 28 findings tests or 26 escalation tests. The lifecycle behaves identically whether or not PUBLIC holds EXECUTE, so only a catalog assertion could see it. **Second defect in this area that a non-behavioural assertion caught and a behavioural test could not**; the first was `FORCE ROW LEVEL SECURITY` returning zero rows to the table's own owner, silently. |
| **Evidence** | `0009` revokes PUBLIC on every trigger function via a catalog loop, and **refuses to apply** if any other definer function is left PUBLIC-executable. Both halves verified by reintroducing the condition: the trigger case is repaired (psql exit 0, clean catalog), the non-trigger case aborts (psql exit 3, `ERROR: SDF-02 violation: ... record_finding(...)`). Two catalog tests added to the escalation suite, and they **fail when the grant is restored**. A CI step asserts the catalog independently of the migration's own verification block. |
| **Closure criteria** | independent review. |
| **Owner** | protocol engineering |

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

### I16-C — `Disposition::Burn`: rejected by the owner, FIXED, artifact change pending approval

| | |
|---|---|
| **Severity** | 🟠 **High if built as designed.** Was latent; now **structurally impossible**. |
| **Status** | **`RESOLVED_PENDING_REVIEW`** — the owner rejected the design on 2026-12-03 and the fix is implemented and tested. **One approval still outstanding: the artifact hash.** |
| **Component** | `redeem`'s `disposition` argument · `LockPosition.disposition` · `finalize_nft` · O-15 |
| **The conflict** | The owner requirement of 2026-12-02 makes **unrestricted NFT transferability in every lifecycle state** a product invariant (I16), including **already-redeemed** positions. `redeem` stores a claimant-chosen `Disposition::{Burn, Keep}`, and `finalize_nft`'s source comment states the Core-side effects *"are applied by the caller's follow-up CPI in a later milestone"*. **A burn makes requirement 8 — "already redeemed NFT remains freely transferable and sellable" — impossible**, because the asset will not exist. |
| **The sharper problem** | `finalize_nft` is **permissionless by design** — *"the user, our crank, or any third party may land it"* — and its only signer, `cranker`, is unconstrained. So the disposition is chosen by the **redeemer**, stored, and executable by **anyone, later**. Since a redeemed position must remain sellable: Alice redeems with `Burn`, sells the emptied NFT to Bob, and **any stranger** then lands `finalize_nft` and burns **Bob's** asset — executing a choice Bob never made, on property Bob now owns. That is a third party destroying a current owner's asset, not merely a transferability question. |
| **Not hypothetical** | every redemption in every suite passes `disposition = 0`. Level F asserts it today: `tests/validator/tests/rpc_lifecycle.rs:199` — `assert_eq!(p.disposition, Some(0), "disposition BURN was recorded")`. **Every position redeemed so far carries a stored instruction to burn its NFT**, awaiting an implementation that must not be written as specified. |
| **Why a delegate cannot be the workaround** | mpl-core's `BurnV1` needs the asset owner or a `PermanentBurnDelegate`. The protocol **cannot hold one**, and this is measured: `f9` and `r1_18` show `AddPluginV1` for `PermanentBurnDelegate` is refused `Custom(9)` `Invalid Authority` for the owner **and** a stranger, because the asset's update authority is the collection and the collection's is the `config` PDA. **The structural protection against a hostile seizure also blocks our own burn** — a good outcome, and it means this must be resolved in the design rather than worked around. |
| **Fix, implemented 2026-12-03** | Two independent mechanisms. **(1)** `finalize_nft` cannot reach the asset: its account list is `position` (readonly) + `cranker` (signer) — no asset account, no Core program, nothing writable — so it cannot CPI to mpl-core and there is no route to `BurnV1` to forbid. `a25` asserts the account list itself, so reintroducing the rejected design fails a test. **(2)** `redeem` accepts the `disposition` argument for wire compatibility and **always stores `Keep`**, so no stored instruction exists for a later caller to execute. 4 regression tests, all executed and passing: `a23` (Alice's `Burn` request is recorded as `Keep`, asserted at the byte level), `a24` (the rejected scenario end to end — a stranger's `finalize_nft` succeeds and Bob's asset is byte-identical, same lamports, then Bob sells to Carol), `a25`, `a26` (ten landings by five callers, nothing changed; refused `6006` before redemption). |
| **No migration, proven from the schema** | `Disposition` is retained inert with variants **not reordered** (`Burn` = 0, `Keep` = 1). No field added, removed, resized or moved; `InitSpace` unchanged; existing accounts still deserialise. A migration would be *harmful*: rewriting historical `Burn` values would falsify what those redeemers asked for, for no benefit, since the value is already incapable of causing harm. Positions redeemed before the change hold `Burn`, after hold `Keep`; both inert. |
| **⚠️ ARTIFACT CHANGED** | `ad9ffb02982d07d5c108e4dd2e5aebd3959c4b36699ff7023f15c7a87bdaef1f` → **`54084ac6dc440b53aeadd39a95b9ec78b2b175911fff2e3afe824fb367e9ecc3`**. Build verified **reproducible** (built twice, same hash). `scripts/check-artifact.sh` reports **`ARTIFACT INTEGRITY FAILED`**, and `--approve` has **not** been run. The `program` CI job will fail until you approve the new hash — which is the mechanism that keeps this decision yours. |
| **Superseded proposal** | (1) **`finalize_nft` never burns** — restrict its Core effect to the attribute flip `status: ACTIVE → REDEEMED`, signed by the `config` PDA: cosmetic, idempotent, retryable, preserves the asset, keeps the instruction permissionless. (2) **Drop `Disposition` from the redemption path**, or keep the argument inert as a display preference — removing the mechanism beats constraining who may fire it. (3) If burning is wanted, make it a **separate instruction requiring the current owner's signature**, so it is the owner destroying their own asset. Item 1 alone resolves the conflict; 2 and 3 remove the class. No migration needed: nothing has ever read `disposition` on chain. |
| **What must NOT be done instead** | adding a check to `redeem` or to transfers that blocks a sale while locked or after redemption. That would trade the product invariant for a problem the vault's PDA authority already solves. |
| **Full analysis** | [`nft-lifecycle-and-transferability.md`](nft-lifecycle-and-transferability.md) §3 |
| **Owner** | **you** — this is a production behaviour change |

---

### I16 — unrestricted transferability, tested in all three lifecycle states

| | |
|---|---|
| **Status** | **partially evidenced.** All twelve mandatory regression requirements have executed evidence at level C or F; **five have level-F evidence written but not yet executed.** |
| **New tests** | `a21_repeated_transfers_never_restore_redemption_rights` (level C, **executed**): five real `TransferV1` hops on a redeemed position, five `6005` refusals, zero paid, terms never drifted at any hop. `tests/validator/tests/rpc_transferability.rs` `t1`–`t6` (level F, **written and compiling, NOT executed**) — locked / matured / redeemed states, the listed-position case, repeated transfers, and an unauthorized direct vault withdrawal signed by the NFT's legitimate owner. |
| **Already covered, and better than expected** | `l2` uses a real **86,400-second** lock and already asserted `unlock_ts`, `amount_received`, `created_ts` and `original_depositor` unchanged across a transfer, plus "the buyer cannot redeem before maturity". Requirements 1, 3, 4, 5, 7 and 11 were therefore already met at level C before this iteration. |
| **The refusal code is part of the invariant** | the buyer of a redeemed position must get `6005` `AlreadyRedeemed`, never `6000` `NotAssetOwner` — the buyer *is* the owner, so `6000` would be false, and a UI shown it could not tell an emptied position from a stolen one. Guaranteed by ordering: the `is_redeemed` check precedes the owner check. |
| **No defect found** | the protocol attaches no freeze or transfer-blocking plugin and `redeem` performs no Core CPI, so it never took the power to restrict a transfer. Transferability holds by construction, not by a check that could be deleted. |

---

### I1 / I11 — two financial invariants that had no test

| | |
|---|---|
| **Severity** | 🟡 informational — **no defect was found**; the program behaved correctly in both cases |
| **Status** | **`CLOSED`** — tested, executed, passing |
| **How they were found** | building [`invariant-register.md`](invariant-register.md): mapping the existing 82 LiteSVM tests, 47 validator scenarios and 333 backend tests onto 15 financial invariants, then asking which invariants had **no** test. Two did. |
| **I11 — a redeemed position cannot be redeemed by a NEW owner** | Every prior double-redemption test replayed against the **same** claimant. Nothing covered redeeming and then **selling the emptied NFT** — which is not hypothetical: it is the exact mechanic of risk **R13**. Now `a19_a_redeemed_position_cannot_be_redeemed_again_by_a_new_owner`. Measured: the sale **succeeds** (it must — `redeem` performs no Core CPI, so nothing marks the asset spent), the buyer is the verified current owner, and redemption is refused with **`Custom(6005)` `AlreadyRedeemed`** — *not* `6000` `NotAssetOwner`. The buyer is paid 0, the vault stays empty, and total payout across both owners is exactly par, once. |
| **Why the error code is the result** | `6005` means the program refused *because the position is spent*, which is the true reason and the one a buyer-facing UI must surface. `6000` would mean it refused for the wrong reason, and would also refuse a legitimate first redemption by a buyer. |
| **I1 — one asset backs only one position** | Argued structurally (`["position", asset]` + Anchor `init`) and never measured, though `init` vs `init_if_needed` is a one-word difference a refactor could make silently. Now `a20_one_asset_can_back_only_one_position`: relocking the same asset with *different* terms (900,000 / 86,400 s against a live 400,000 / 0 s position) is refused with `Custom(0)`, par and maturity are verified unchanged, the depositor is not debited, and a control with a fresh asset proves the refusal was the collision rather than a broken second call. |
| **Evidence** | **C, executed 2026-12-02**, `adversarial.rs` 15/15. The CI LiteSVM guard was raised from ≥82 to ≥84 so a run that silently drops them fails. **Not yet executed in CI** — level A only until a run covers them. |
| **What this says about the suite** | it was dense where it had been attacked before and thin where nobody had looked. Both gaps were reachable by an ordinary user, not by a crafted transaction. |

---

### 4.1 CI defects found and fixed (not product findings)

| ID | Evidence |
|---|---|
| ANSI colour codes defeated the suite-accounting grep | reported all 8 LiteSVM binaries as "did not run" while they passed. `CARGO_TERM_COLOR=never` + defensive ANSI stripping. **Second time terminal formatting defeated a grep gate** (first: CRLF vs `check-sbf.sh`). |
| `.gitignore` `**/*credential*` excluded a security tool | preflight gate never committed; local evidence not reproducible from a clean clone. Negated explicitly; **new CI guard asserts all 7 security tools are in the git index.** |
| `--bpf-program` documented as loader deployment | overstated. It is a **genesis preload**: no `ProgramData`, no upgrade authority. Corrected in place; D and E kept separate. |
| **A test that depended on a later migration ran before it** | run #16 (`b4089d1`): the findings suite ran right after `0007` but asserted on `next_escalation_at`, which `0008` adds. 27 of 28 passed; CI reported `column "next_escalation_at" ... does not exist`. **It passed locally only because the development database already had `0008` on it** — the works-on-my-machine failure mode, caught by the from-empty CI database exactly as intended. The lifecycle suites now run against the cumulative schema. |
| **`yaml.safe_load` is not workflow validation** | run #17 (`dea164d`) failed **at startup**: zero jobs, zero check runs, no annotation, from two `working-directory` keys on one step. PyYAML keeps the last duplicate silently; Actions rejects it before any job begins. `scripts/check-workflow.py` now refuses duplicate keys and is in the tracked-security-tooling guard. **Third time a formatting-class problem defeated a gate**, after ANSI colour and CRLF. |
| **A security check was satisfied by my own comment** | **Fifth of this family, 2026-12-10, and the clearest.** The CI-1 rule read `if "set +e" in run and not ("PIPESTATUS" in run or "$?" in run)`. A comment added to the artifact-approval step said *“read from PIPESTATUS and re-raised below”*, so when the CI-1 suite mutated the real `rc=${PIPESTATUS[0]}` assignment to `rc=0`, the word still appeared — in **prose** — and the check stayed satisfied. The suite caught it: a case that had been passing began to fail, for the right reason. Fixed by stripping comments before inspecting the code and requiring the inspection **form** (`PIPESTATUS[` or `$?`). The standing rule is now explicit: **match the construct that carries the behaviour, never the identifier** — which also appears in echoes, mkdirs, error messages and comments. |
| **`sha256sum` escaped a Windows path and broke its own comparison** | **Sixth of this family, 2026-12-05, in the CI-2 suite.** Given a native Windows path, Git's `sha256sum` prefixes its output with a **literal backslash** — GNU coreutils' escaping convention for filenames containing backslashes — so the expected hash was `\5497bd0e…` and could never equal the hash bash computed from a relative path. The behavioural test reported a contamination that had not happened. Fixed by computing with `hashlib` and no external tool. **The comparison was broken in the test, not the gate** — which is the harder direction to notice. |
| **WSL's `bash.exe` shadowed Git Bash inside the new CI-1 test** | **Fifth of this family, 2026-12-05, and found by the suite written to catch the fourth.** `scripts/test-ci-fail-closed.py` first ran 13/17 with nonsense failures including *"tee itself succeeds — exit 1"*. On Windows `subprocess` uses `CreateProcess`, which searches `System32` **before** `PATH`, and `System32\bash.exe` is the WSL launcher; with no distribution installed it printed *"Windows Subsystem for Linux has no installed distributions"* as UTF-16 and exited 1. Every probe was failing for a reason unrelated to `pipefail`. Fixed by resolving `shutil.which("bash")` and passing the absolute path. **A correct-looking check returning a wrong answer through a mechanism, again.** |
| **A pipe discarded a security gate's exit code** | **CI-1, found 2026-12-05 in run #19.** `verify.yml:833` runs `bash scripts/check-artifact.sh 2>&1 | tee artifacts/artifact-gate.log`. GitHub Actions uses `bash -e {0}` — `set -e` but **not** `pipefail` — so the step's status is `tee`'s, which succeeds. Measured: `bash -e -c 'gate | tee log'` exits **0** while the gate exits 1. In run #19 the step reported **success** although the artifact is deliberately unapproved and the gate must fail. 12 steps set `pipefail` explicitly; this is the **only** gate piped to `tee` without it, and there is no `defaults.run.shell`. **Fourth time a mechanism rather than a logic error defeated a gate**, and the second to produce a false PASS after the CRLF defect. Diagnosed and proposed, **not fixed** — the fix touches the workflow while run #19 is in flight. [`ci-1-artifact-gate-nonblocking.md`](ci-1-artifact-gate-nonblocking.md). |
| **A live supply-chain feed turned a green commit red** | run #16: crates.io yanked `pin-project-lite 0.2.18` between 2026-12-01 and 2026-12-02, and `deny.toml` sets `yanked = "deny"`. Nothing in the repository changed. Resolved with `cargo update -p pin-project-lite`, artifact hash verified unchanged **across a forced recompile** — the first rebuild was a cache hit and proved nothing. **Not a defect to fix but a property to expect:** a commit that was green can stop being green, and the gate must not be softened to prevent that. |

---

## 5. Counts

| | |
|---|---|
| Blockers | **3** - F-10 **migrated 2026-12-05** but still `OPEN` (artifact unapproved; level F not re-established); R1 and R25 both **`MITIGATED`** |
| High open | **13** — +EXT-1, EXT-2 (external stranding, live today, no technical fix compatible with I16) |
| Medium/Low open | **19** — +EXT-3, EXT-4, DET-1, DET-2 |
| `REQUIRES_OWNER_DECISION` | **3** (O-1, O-8, R13/O-9 sign-offs). F-10 left this state on 2026-12-05: the owner decided, authorized and verified, and the migration is executed — **but no finding closed.** F-10 is now `OPEN` pending artifact approval and level F. EXT-1 and EXT-2 moved to `RISK_ACCEPTED_PENDING_OWNER_APPROVAL` on 2026-12-03 — conditionally accepted, **signature outstanding** |
| Awaiting an approval signature | **5** — EXT-1/EXT-2 acceptance (disclosure §6), D2 §8a sign-off, DET-1, DET-2 |
| Closed this phase | 8 |
| `RESOLVED_PENDING_REVIEW` | **12 (+S1-3)** — RES-1, RES-4, RES-5, RES-6 and SDF-02 |
| Residual findings still open | **RES-2** (blocked on O-2g) and **RES-3** (scope reduced). Four of six resolved pending review |
| Independently audited | **0** |

**Phew Run is not secure, not production-ready and not audit-ready.** Three
blockers, six owner decisions, and zero independent review.

**Added 2026-12-03.** The six findings above came out of §9 and §7 of the
owner mandate of that date, and two of them change the shape of the register:
**EXT-1 and EXT-2 are stranding paths that are open on the current unmodified
program**, reachable by a holder's own counterparty, and **Design B neither
causes nor fixes them**. Evidence:
[`external-stranding-analysis.md`](external-stranding-analysis.md), 10 probes,
all executed at level C against the real pinned mpl-core binary.

**Updated later on 2026-12-03, after the owner direction of that date.** Three
status changes, none of them a closure:

1. **F-10 is the critical path**, by direction. It blocks D2, which blocks
   Design B. Two new facts were measured: the declared ID is embedded in the
   artifact as 32 raw bytes at `0x605d8` while the deployable key's bytes are
   absent, and **an already-created collection would be permanently orphaned**
   by an identity change. Nothing is deployed and no user funds exist, so the
   migration is free **today** and becomes unrecoverable at an identifiable
   moment — see [`f10-impact-inventory.md`](f10-impact-inventory.md) §B.3.
2. **EXT-1/EXT-2/EXT-3 are conditionally accepted**, with the documentation
   the direction required now delivered. The three conditions are in
   [`external-stranding-disclosure.md`](external-stranding-disclosure.md) §6
   and **the signature is outstanding**. Of the seven controls the policy
   specifies, **one is implemented** — detection — and it detects the loss
   rather than preventing it.
3. **D2 Option C is architecturally accepted and deferred**, by direction:
   *"Do not create a Squads vault for a provisional or changing program
   identity."* This replaces the earlier framing. D2 was already BLOCKED
   behind F-10 on the facts; it is now deferred behind it by instruction as
   well, which makes the ordering explicit rather than incidental.

**Net effect on the counts: zero findings closed.** Two moved from
`REQUIRES_OWNER_DECISION` to conditional acceptance pending signature, and two
(DET-1, DET-2) gained exact remediation proposals that are **not
implemented.**
