# PoC-5 — PFP Engine, Value-Weighted Rarity and Randomness

**Status: 🟢 PASS** (with four stated limitations in §7)
**Code:** [poc/poc-05-pfp-rarity/](../../poc/poc-05-pfp-rarity/) · **Run:** 2026-11-27
**Validates:** blueprint §D.1, §D.3, §D.5, §D.6

```
python -m phewrun_pfp.cli commit        # frozen generation commitment + exact combination count
python -m phewrun_pfp.cli simulate --per-tier 40000
python -m phewrun_pfp.cli generate --count 1200 --render 200
python -m phewrun_pfp.cli adversarial
```

Deterministic throughout. The only input is `--vrf`, a hex stand-in for an ORAO fulfilment.
Pinned: Python 3.13.1, Pillow 12.2.0, numpy 2.2.2, scipy 1.15.1.

---

## 1. Generation commitment

What the on-chain `GenerationCommitment` freezes before minting opens:

```
trait_config_hash     a98763b74d638003b5a71d998e33b7143be89774386d0380b9b767fe0d761c67
rarity_table_hash     8045086c0df71292bf180571c7048a941dd999a0b2c76bcf2067a63d60505b1d
rarity_table_version  1
generator_version     1
algorithm             WeightedOpenSupply
```

## 2. Real valid combinations — exact, post-constraint

The blueprint forbids publishing the naive product of category sizes. Exact DFS count with
memoisation on rule-participating traits:

| Band | Valid combinations |
|---|---|
| Common | 828,000 |
| Rare | 828,000 |
| Epic | 2,894,400 |
| Legendary | 6,235,200 |
| Mythic | 3,117,600 |
| **Total** | **13,903,200** |

Naive product across all categories: **27,216,000**. Constraints remove **49 %** of the
nominal space. Publishing 27.2 M would have been a 2× overstatement — exactly the failure mode
blueprint §D.3 exists to prevent.

Note the shape: higher bands have *more* valid combinations because band-gated traits
(`body_chrome`, `hw_halo`, `eyes_laser`, `frame_prism`, signature sets) enlarge the eligible
pool. Mythic is lower than Legendary only because its signature category has a single member.
This is a design property to review, not a defect — **[OPEN-3]**.

## 3. Distribution — 160,000 draws, 40,000 per tier

| Tier | Common | Rare | Epic | Legendary | Mythic |
|---|---|---|---|---|---|
| Bronze | 68.21 % *(68.00)* | 23.65 % *(24.00)* | 6.65 % *(6.50)* | 1.24 % *(1.25)* | **0.24 % *(0.25)*** |
| Silver | 60.24 % *(60.00)* | 26.83 % *(27.00)* | 9.03 % *(9.00)* | 3.31 % *(3.40)* | 0.60 % *(0.60)* |
| Gold | 51.90 % *(52.00)* | 29.13 % *(29.00)* | 11.72 % *(12.00)* | 6.23 % *(6.00)* | 1.01 % *(1.00)* |
| Diamond | 43.93 % *(44.00)* | 30.04 % *(30.00)* | 14.93 % *(15.00)* | 9.64 % *(9.50)* | **1.47 % *(1.50)*** |

*(published value in italics)*

**Chi-square goodness of fit:**

| Tier | χ² | p | Verdict |
|---|---|---|---|
| Bronze | 3.7994 | 0.4338 | PASS |
| Silver | 1.8665 | 0.7603 | PASS |
| Gold | 6.3803 | 0.1725 | PASS |
| Diamond | 1.2371 | 0.8720 | PASS |

All p ≫ 0.01. **The realised distribution is the published table.** This is the empirical
proof of blueprint §D.6.3: with `WeightedOpenSupply` there is no pool and no index, so the CDF
draw *is* the distribution — no inventory depletion, no arrival-order dependence.

**Floor guarantee observed, not just asserted:** Bronze drew Mythic **98 times in 40,000**
(0.24 % against a published 0.25 %), and **497 times in 200,000** in the adversarial run. The
smallest positions have real, measurable access to the top band.

Throughput: 305,226 band draws/second single-threaded.

## 4. Generation — 1,200 NFTs

| Metric | Result |
|---|---|
| Unique combinations | **1,200 / 1,200** — zero duplicates |
| Collision re-draws | 3 at attempt 1, 1,197 at attempt 0 |
| Generation rate | 25,483 mints/s (traits + metadata, no raster) |
| Raster rate | 19.1 ms/image at 512 px, 11 layers |
| Trait layers rendered | 54, once, reused for every mint |

The 3 collisions are the designed path working: the band is held fixed and only the trait
sub-stream advances (`DOMAIN_RETRY:{attempt}`), with `draw_attempts` recorded in metadata so
the public verifier reproduces it. A retry can never change rarity.

## 5. Cost — measured, not estimated

At **$0.04/vCPU-hour**:

| Model | Cost per image |
|---|---|
| **Trait composition (this PoC)** | **$0.000000213** |
| AI generation per NFT | $0.02 – $0.08 |

**≈ 94,000× cheaper** at the low end of AI pricing. The blueprint's §D.1 claim of
500–2,000× was conservative by a wide margin at 512 px; expect the ratio to fall at production
2048 px, but the conclusion is unaffected. The cost of this subsystem is the art commission,
not the compute.

## 6. Adversarial checks — 10/10

| # | Check | Result |
|---|---|---|
| A1 | Tables sum to exactly 10,000 bps; no cell is zero | PASS |
| A2 | Byte-identical output for identical inputs | PASS |
| A3 | Outcome bound to the VRF fulfilment | PASS |
| A4 | Every tier reaches every band | PASS — 5/5 bands for all four tiers |
| A5 | Bronze reaches Mythic | PASS — 497 / 200,000 |
| A6 | Retries vary traits, never the band | PASS |
| A7 | Band is a pure function of (vrf, seq, snapshotted tier) | PASS |
| A8 | No redemption-controlling field is an output of rarity | PASS |
| A9 | Rules reference earlier layers only (no cyclic config) | PASS |
| A10 | Engine uses no system entropy, clock, or `random` | PASS — source scanned |

A1 is the important one: `SumNot100` and `ZeroProbabilityCell` are the same two checks the
on-chain `commit_rarity_table` will enforce, so "probabilities total 100 %" and "every tier
retains non-zero probability of every band" become chain-enforced invariants rather than test
assertions.

A10 scans the engine source for `random.`, `time.`, `os.urandom`, `secrets.`, `datetime`. Keep
this check in CI — it is how the "no predictable randomness" rule stays true under maintenance.

## 7. Limitations — what this does NOT prove

1. **No live VRF.** `--vrf` is a hex stand-in. The derivation is proven; the ORAO integration,
   its batching, its fulfilment latency, and its failure modes are not. Needs a devnet PoC.
2. **No on-chain component.** The band draw is specified to run on-chain (a 5-element CDF
   walk). Here it runs in Python. CU cost and the Anchor implementation are unmeasured.
3. **Placeholder artwork.** Layers are procedural geometric shapes, labelled as such in
   `art.py`. Production needs commissioned work-for-hire layers at 2048 px. Render timings will
   rise roughly with pixel count — budget ~16× for 2048 px, so ~300 ms/image, still ~$0.000003.
4. **512 px, 11 categories, 54 traits.** A production library is several times larger; the
   exact-count DFS is memoised and should scale, but this is untested past this size.

## 8. Open items

- **[OPEN-3]** Mythic has fewer valid combinations than Legendary because its signature
  category has one member. Decide whether that is intended scarcity or needs more Mythic
  signature traits.
- **[OPEN-4]** Band-gated traits enlarge higher bands' pools. Confirm this is the desired
  relationship between band and visual variety.
- **[?D-16]** Final rarity table values need product + counsel sign-off (blueprint §D.6.7).
- Port the band draw to Anchor and measure CU once the toolchain is unblocked.
