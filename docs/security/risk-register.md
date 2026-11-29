# Risk Register

**Updated:** 2026-11-29 · Scored **before** mitigation. Severity = impact if it occurs.
Owner column is a role, not a person, until the team is named.

**S** = Severity · **L** = Likelihood · **State**: 🔴 open · 🟡 mitigated-untested · 🟢 closed-with-test

---

## Critical

| ID | Risk | S | L | Impact | Mitigation | State |
|---|---|---|---|---|---|---|
| **R1** | `BaseAssetV1` mis-deserialises for plugin-bearing Core assets → ownership read wrong | Critical | Med | **Total vault loss** | PDA-by-asset binding makes substitution non-exploitable; typed Anchor account. **Runtime PoC never executed.** | 🔴 |
| **R2** | Malicious Token-2022 extension — `PermanentDelegate` drains vault; `TransferHook`/`Pausable` makes redemption permanently fail | Critical | **High** | Vault loss or permanent lockout | 5-extension allow-list; **re-validate at redeem, not only at lock** | 🔴 no code |
| **R6** | Admin or upgrade-authority abuse | Critical | Low | Total loss | Squads multisig + timelock; negative sweep over all admin ix; published "admin cannot" list | 🔴 |
| **R16** | **`phew_lock` does not exist** — the product has no custody program | Critical | Certain | No product | Milestone 2 | 🔴 |
| **R17** | `0002_hardening.sql` never executed — partitioning, triggers, `INCLUDE` index unverified | Critical | Med | First migration fails; or triggers silently absent, removing D2/D4 enforcement | Apply to real Postgres. **Blocked: no Postgres/Docker available.** | 🔴 |
| **R25** | **`mpl-core` 0.12.1 plugin deserialisation overflows the SBF stack.** Three functions in `mpl_core::hooked` exceed the 4,096-byte frame: `registry_records_to_plugin_list` (+144 B), `Asset::deserialize` (+8 B), `Collection::deserialize` (+48 B). The toolchain reports these as `Error:` but **still emits a `.so`** — a program calling them has undefined behaviour in production. | **Critical** | Certain (present today) | Stack corruption during asset deserialisation — in the exact code path that decides who owns a position | Our design uses **`BaseAssetV1`** (base struct only), which does not route through `hooked`. That choice was previously a convenience; it is now **load-bearing and must not be changed**. Needs: (a) confirm the symbols are unreachable from our entrypoints, (b) runtime proof on a validator, (c) report upstream. **Never use `mpl_core::Asset` / `Collection` advanced types on-chain.** | 🔴 |

## High

| ID | Risk | S | L | Impact | Mitigation | State |
|---|---|---|---|---|---|---|
| **R3** | Raydium program upgrade breaks CPI | High | Med | LP outage, fees unclaimable | `AmmAdapter` isolation; IDL diffed daily in CI; per-adapter pause | 🔴 |
| **R4** | Redeemed NFT resold as live | High | High | Buyer loses purchase price | Default **Burn**; opt-in Keep is triple-marked | 🔴 |
| **R7** | CLMM position out of range → advertised coupon is zero | High | High | Buyer harmed | Full-range only in V1.5; show realised fees, never projected APR | 🔴 |
| **R9** | Position replay via account re-initialisation | High | Low | Double redemption | Positions never closed; `stored_status` monotonic | 🟡 TS+SQL guards, no program |
| **R13** | Seller redeems an unlocked position **while listed** on a third-party marketplace | High | Med | Buyer gets an emptied NFT | **Irreducible off-platform** — blocking it would let a delegate lock users out (violates SI-3.4). Native marketplace is escrow-based so it cannot happen there. Disclosed + `/verify/:asset` | 🔴 |
| **R18** | Frontend is a static HTML prototype, not the approved Next.js app | High | Certain | Cannot ship; contradicts §F.4 | Port required (M4). Prototype demoted to visual reference | 🔴 |
| **R19** | No wallet integration anywhere — signing path entirely unbuilt | High | Certain | No user can transact | M4 | 🔴 |

## Medium

| ID | Risk | S | L | Impact | Mitigation | State |
|---|---|---|---|---|---|---|
| **R5** | Royalties unenforceable on third-party venues | Med | Certain | Revenue shortfall | Model third-party royalty at **zero**; enforce only on our own rails | 🟡 accepted |
| **R8** | Indexer drift from chain | Med | High | Wrong display, bad trades | Reconciler + `last_verified_slot`; settlement reads chain | 🟡 pure core tested, no runner |
| **R10** | Rarity grinding by operator or minter | Med | Med | Fairness collapse | Batched VRF, frozen tables, on-chain draw | 🟡 offline χ² validated; no VRF |
| **R11** | Core protocol fee or program changes | Med | Low | Cost/compat drift | Isolate all Core calls in one module | 🔴 |
| **R12** | `ProgramAllowList` royalty ruleset misbehaves | Med | Med | Collections untradeable | PoC-4 before any `GATED` collection | 🔴 |
| **R14** | `finalize_nft` lags → chain says REDEEMED, metadata says ACTIVE | Med | Med | Short-lived display inconsistency; feeds R4 | Permissionless + idempotent; alert >60 s | 🟡 designed |
| **R15** | Zero-duration Vault NFTs spam collection supply | Med | Med | Floors diluted | Flat SOL fee + minimum notional **only** — no time restriction (would violate SI-3.4) | 🔴 |
| **R20** | No `.env.example`, no local compose — new engineer cannot start | Med | Certain | Onboarding blocked | M5 | 🔴 |
| **R21** | Capacity targets (p95 8 ms, 2k req/s) documented but unmeasured | Med | High | False confidence | Relabel as targets; k6 suite in M9 | 🟡 relabelled |

## Legal / non-technical

| ID | Risk | S | L | Mitigation | State |
|---|---|---|---|---|---|
| **R22** | Value-weighted rarity reads as a loot box: prize + chance + consideration, odds improving with payment | High | Med | Principal always returned in full (nothing staked); odds published on-chain; **no paid rerolls ever**; marketing-language ban. **Counsel review is a launch blocker for this feature.** `DeterministicByTier` fallback flag designed | 🔴 |
| **R23** | Transferable locked-position NFT may be a security or deposit receipt in some jurisdictions | High | Unknown | Counsel before mainnet | 🔴 |
| **R24** | Art IP not assigned in writing | Med | Med | Work-for-hire assignment **before** any art is produced | 🔴 |

---

## Movement since the last review

| Change | Why |
|---|---|
| **R16, R17, R18, R19, R20, R21 added** | The file-by-file audit found the gap between documented and actual state was far larger than previous summaries implied |
| **R1 severity held at Critical, state stays 🔴** | A successful *compile* was previously treated as progress. It is not — the deserialisation question is untouched |
| **R13 reclassified** "irreducible" | Any fix violates SI-3.4. Accepted and disclosed rather than mitigated |

## Gate for independent audit

No external review is worth commissioning until **R1, R2, R6, R16, R17** are
closed with executed tests. An auditor handed the current tree would report
that there is nothing to audit.
