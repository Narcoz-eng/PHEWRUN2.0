# Phase 1 — PoC Results Board

**Date:** 2026-11-27 · **Blueprint:** v0.3 · **Status: IN PROGRESS — NOT COMPLETE**

Phase 1 exit criteria are **not met**. One PoC passed, five are blocked on a toolchain
prerequisite that needs a decision (§3). A failed or blocked PoC is a useful result and is
recorded as such; nothing below has been softened to look finished.

---

## 1. Status board

| PoC | Scope | Status | Evidence |
|---|---|---|---|
| **PoC-1** | Metaplex Core ownership verification from Anchor | 🟡 **COMPILES — runtime unproven** | Program builds against mpl-core 0.12.1; see §3a |
| **PoC-2** | Atomic token lock + Core mint | ⚪ **READY TO START** | Unblocked |
| **PoC-3** | Redemption, transfer, double-redemption prevention | ⚪ **READY TO START** | Unblocked |
| **PoC-4** | Token-2022 extension safety | 🟡 **PARTIAL** | Spec frozen (blueprint §G.2); hostile-mint harness needs the test runner |
| **PoC-5** | PFP generation, rarity, randomness | 🟢 **PASS** | [`06-pfp-engine-validation.md`](06-pfp-engine-validation.md) · runnable code in [poc/poc-05-pfp-rarity/](../../poc/poc-05-pfp-rarity/) |
| **PoC-6** | Raydium CLMM custody + fee CPI | 🔴 **BLOCKED** | Same, plus mainnet-fork fixtures |

Carried over from the blueprint's own PoC list, still open: **PoC-5 (collection re-parenting)**,
**PoC-6 (update-while-frozen)**, **PoC-7 (marketplace external-plugin handling)**,
**PoC-8 (ME/Tensor listing model)**. These are numbered in blueprint §H and are *not* the same
numbering as this board — a naming collision to fix in the next revision. **[OPEN-1]**

---

## 2. Blueprint contradiction review

Required by the Phase 1 brief before any PoC code is written. Nine checks, four contradictions
found, all resolved in blueprint v0.2/v0.3.

| # | Requirement | Verdict |
|---|---|---|
| 1 | Transferable position NFTs | ✅ Core assets, no transfer hook from us (§C.6.4) |
| 2 | Immediate redemption when unlocked | ✅ §C.6.1 derived state, §C.6.3 `redeem` |
| 3 | No early redemption while locked | ✅ `LockStillActive`, invariant I4 |
| 4 | Redemption by current NFT owner | ✅ Four-layer check, §B.4 |
| 5 | Rights follow the NFT | ✅ §C.6.4 — no field is writable post-creation |
| 6 | Double redemption impossible | ✅ Monotonic `stored_status`, account never closed, I7 |
| 7 | Collections keyed by token mint | ✅ §D.2 |
| 8 | Art/rarity never control financial rights | ✅ §D.6.6 + CI grep invariant |
| 9 | Token Lock and LP Lock separate | ✅ §C.1 — three products, `yield_bearing` on-chain |

### Contradictions found and resolved

**C-1 · Minimum lock duration vs immediate redemption.**
v0.1 proposed a 1-hour minimum lock as NFT-spam protection. That makes a position
non-redeemable for an hour, violating Rule 2 directly. **Resolved:** minimum duration deleted;
zero-duration Vault NFTs became a first-class product (§C.6.2); spam defence moved to the flat
SOL fee + minimum notional. New risk **R15** logged.

**C-2 · Global pause vs "no administrator can block redemption".**
v0.1 had a blanket pause. **Resolved:** pause is now scoped per instruction; `redeem` and
`finalize_nft` have no pause gate and no admin authority in their account lists (§C.6.5). The
cost — an exploit in the redemption path cannot be halted — is named explicitly and logged as
decision **[?D-13]** requiring sign-off.

**C-3 · Permanent freeze on redemption vs "user retains the collectible".**
v0.1 recommended permanently freezing redeemed assets. Research established that a frozen Core
asset **rejects burn**, and that `PermanentFreezeDelegate` authority is either retained (a
standing admin power over user assets) or set to `None` (irreversible, so wallet rotation after
a key compromise loses the collectible forever). **Resolved:** freeze rejected; `redeem` now
takes a user election with `Burn` as default and an unfrozen, triple-marked `Keep` option
(§C.6.7, full reasoning in §I).

**C-4 · Committed fixed-supply pool vs value-weighted rarity.**
The v0.1 randomness design pre-committed a Merkle root over `N` assets. The rarity requirement
exposed that Phew Run's supply equals the number of locks against a mint — demand-driven and
unknowable. Committing `N` would eventually force the protocol to **refuse new locks**.
**Resolved:** commit the *generator*, not the pool (§D.5); `WeightedOpenSupply` is the V1
algorithm; the committed-pool algorithm is retained but scoped to V2 limited editions
(§D.6.4). **This was a genuine design flaw in v0.1 and is recorded as such, not quietly
patched.**

### Non-contradictions worth flagging

- **Rarity farming is possible and not preventable.** Under Rule 2 a user may mint, see an
  unfavourable band, redeem, and repeat — paying a non-refundable creation fee each round. No
  holding period may be imposed. This is economically self-limiting by fee design, and it is a
  disclosed property, not a bug (§D.6.5, **[?D-15]**).
- **Tiers are not comparable across collections** without a price oracle, which V1 excludes.
  The UI must not imply otherwise (§D.6.2).

---

## 3a. Blocker RESOLVED — and the WSL premise was wrong

**Resolved 2026-11-27.** `avm install 0.31.2` → `anchor-cli 0.31.2` active globally.

**Build target: native Windows. WSL is NOT needed.** Two corrections to §3 below:

1. WSL 2.6.3 is enabled but has **no Linux distribution installed**, so that route meant a
   multi-GB distro install plus reprovisioning the whole toolchain.
2. The concern that `cargo build-sbf` is unreliable on native Windows **did not hold here**.
   The earlier probe failed because the install path was guessed wrong — the binaries are at
   `C:\solana\active_release\bin`, not `~/.local/share/solana/...`. Correctly invoked:
   `solana-cargo-build-sbf 3.1.14, platform-tools v1.52`, with 1.6 GB already cached.

**Verified build:**

```
cd poc/poc-01-core-ownership
export PATH="/c/solana/active_release/bin:$PATH"
cargo build-sbf
#  Finished `release` profile [optimized] target(s) in 1m 09s
#  target/deploy/phew_core_poc.so   227,624 bytes
```

Dependency resolution confirmed working:

| Crate | Pinned | Note |
|---|---|---|
| `anchor-lang` | 0.31.2 | anchor-lang 1.2.2 exists, but **mpl-core documents only 0.31.x / 0.32.x**, so 0.31.2 is the conservative correct pin |
| `mpl-core` | 0.12.1 | `default-features = false, features = ["anchor"]` — required, per Metaplex docs |
| rustc | 1.95.0 | ≥ 1.89.0 requirement met |

Warnings are cosmetic only (an `anchor-debug` cfg probe and a deprecated `realloc` call, both
emitted from inside Anchor's own derive macros, not from PoC source).

### What the successful build does and does NOT prove

**Proves:** the Anchor↔Core integration is real on this toolchain — `Account<'info, BaseAssetV1>`
type-checks as an Anchor account, `UpdateAuthority::Collection(..)` is matchable, and the
four-layer constraint set in blueprint §B.4 expresses correctly in Anchor 0.31 syntax.

**Does NOT prove the actual PoC-1 question.** Compilation says nothing about whether
`BaseAssetV1` *deserialises correctly and totally* for assets carrying plugins — which is the
single most security-critical behaviour in the protocol (risk R1). Core packs plugin data after
the base struct in the same account; the Anchor `Account` impl must tolerate those trailing
bytes without error and without mis-reading `owner`. **That requires runtime tests against real
Core assets**, which are the next task.

**PoC-1 therefore stays 🟡, not 🟢.** Test matrix still to run: asset with 0 plugins · Attributes ·
Royalties + PermanentFreezeDelegate · an external plugin adapter · max-size Attributes · after
transfer · a hand-rolled fake account · an account owned by the wrong program.

## 3. Original blocker analysis — Anchor version (superseded by §3a)

**Finding:** the installed Anchor is **0.30.1**. Verified Metaplex documentation requires
`mpl-core` to be built with `features = ["anchor"]` for **anchor-lang 0.31.x**, or
`["anchor", "anchor-0-32"]` for **0.32.x**, always with `default-features = false`, on Rust
≥ 1.89.0. There is no documented 0.30.x path, so PoC-1/2/3 cannot begin.

**Environment verified 2026-11-27:**

| Tool | Version | Verdict |
|---|---|---|
| rustc / cargo | 1.95.0 | ✅ ≥ 1.89.0 |
| solana-cli (Agave) | 3.1.14 | ✅ |
| **anchor-cli** | **0.30.1** | 🔴 **too old** |
| avm | 1.0.2 | ✅ offers 0.31.0 – 0.31.2 |
| node / npm | 24.12.0 / 11.6.2 | ✅ |
| python | 3.13.1 + Pillow 12.2.0, numpy 2.2.2, scipy 1.15.1 | ✅ |
| WSL | 2.6.3.0 | ✅ available |
| docker | not installed | ⚠️ only needed for mainnet-fork fixtures (PoC-6) |

**Required action — needs a decision, not yet taken:**

```
avm install 0.31.2 && avm use 0.31.2
```

This changes the machine-wide default Anchor. **Not executed**, because other projects on this
machine may be pinned to 0.30.1. Options: switch globally, or keep 0.30.1 default and pin per
project via `Anchor.toml` + `avm use` in the PoC shell.

**Second open question:** `cargo build-sbf` on native Windows is historically unreliable for
Anchor workspaces. WSL2 is present and is the safer target. **[OPEN-2]** — decide native vs WSL
before scaffolding the Anchor workspace, because it determines the whole test harness layout.

---

## 4. What is proven so far

- The PFP engine, value-weighted rarity, and randomness architecture are **implemented,
  executed, and measured**. See §5 and the detail document.
- The published rarity tables are reproduced by simulation to within chi-square p > 0.17 across
  all four tiers.
- Marginal image cost is **~94,000× cheaper than AI-per-NFT**, measured rather than estimated.

## 5. What is NOT proven

- **Everything touching the chain.** No Anchor program has been written or run. Core ownership
  verification, atomic lock+mint, the redemption state machine, Token-2022 hostile-mint
  behaviour, and Raydium CLMM custody are all unvalidated.
- **PoC-5's randomness is validated against a *stand-in* for VRF**, not against a live ORAO
  fulfilment. The derivation (`seed = H(vrf || seq)`, domain-separated sub-streams) is proven
  correct and deterministic; the ORAO integration itself is not.
- Production artwork does not exist. PoC-5 renders procedural geometric placeholders, clearly
  labelled as such in the source.

## 6. Phase 2 readiness

**NOT READY.** Gate on, in order: the Anchor decision (§3), then PoC-1 → PoC-2 → PoC-3, then
PoC-4. PoC-6 is V1.5 scope and must not block V1 per the brief.
