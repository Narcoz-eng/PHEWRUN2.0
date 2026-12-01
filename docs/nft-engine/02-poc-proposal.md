# PoC-6 — trait compositing proof of concept

**Status: `DESIGNED, NOT IMPLEMENTED`.** Proposal only. No code written.

Date: 2026-12-01 · Validates
[`01-compositing-architecture.md`](01-compositing-architecture.md) before any
collection is built.

---

## 1. The one question this must answer

> **Can the same trait be composited onto structurally different character
> archetypes with consistent position, scale, height and layering, without
> per-archetype hand-tuning?**

Everything else about the engine is downstream of that. The previous attempt
failed on exactly this, and it failed *after* assets had been produced, which
is the expensive order to find out.

**Explicit non-goals.** This PoC does not produce artwork anyone would ship, a
complete trait library, a rarity system (that already exists and passes), an
on-chain integration, or a finished artist tool. Anything beyond the question
above is scope creep and should be refused.

---

## 2. Minimum asset set

Deliberately small. Large enough to be a real test, small enough that a wrong
architecture is cheap to discard.

| Kind | Count | Notes |
|---|---|---|
| Archetypes | **3** | `round`, `tall`, `wide` — must differ in head width **and** head height, or the test proves nothing |
| Bodies | 1 per archetype | shipped with the archetype, including its occlusion masks |
| Eyes | 4 | one must be oversized, one asymmetric |
| Hats | 4 | one tall (crown clearance), one wide-brimmed (must exceed head width), one asymmetric |
| Glasses | 2 | **the two-anchor span case** — the sharpest test in the set |
| Clothing | 3 | one must cross the `neck` anchor |
| Accessories | 2 | one bound to `hand_r`, one to `neck` |
| Hair | 2 | **one long**, to exercise the `behind_body` mask |
| Backgrounds | 3 | full canvas, no binding |

The three archetypes are the whole point. Two would let a bug hide in a
coincidence; three with genuinely different proportions will not.

Assets may be crude — flat shapes are fine — but they must be **real PNGs with
real alpha and real internal padding variation**, not procedurally drawn at
composite time. Procedural placeholders are how the previous PoC avoided
discovering the problem: `art.py` draws each layer at composite time using the
compositor's own constants, so the layer and the position can never disagree.

---

## 3. What gets built

| Component | Scope |
|---|---|
| `manifest.json` | one archetype rig per archetype, one descriptor per trait, JSON Schema |
| resolver | manifest → concrete transform per trait (single-anchor and span) |
| compositor | apply transforms, apply occlusion masks, flatten, deterministic |
| validators | the §4 suite from the architecture doc |
| contact sheet | renders the full trait × archetype matrix as one reviewable image |
| calibration stub | adjust `origin` / `fit.factor` and re-render — enough to prove manifest-only editing, not a polished UI |

Language: **Python**, reusing `poc-05`'s pinned Pillow/numpy and its
determinism discipline. Not a rewrite in another stack — the rarity engine it
must eventually sit beside is Python, and its integer-only, no-ambient-entropy
rules are already proven here.

---

## 4. Acceptance criteria

Measurable, and the PoC fails if any is unmet. No criterion is "looks right".

| # | Criterion | Threshold |
|---|---|---|
| **A1** | **Alignment invariance.** For every (trait, compatible archetype), the trait's alpha bbox measured relative to its bound anchor is identical across all three archetypes. | **≤ 1 px deviation at 2048** |
| **A2** | **Span fit.** Glasses' lens centres land on `eye_l` / `eye_r` on all three archetypes. | **≤ 2 px** each |
| **A3** | **No hand-tuning.** Zero per-archetype `overrides` used for the whole set. | **exactly 0** |
| **A4** | **Canvas containment.** No trait renders outside the canvas on any archetype. | 0 violations |
| **A5** | **Occlusion.** Long hair is fully transparent inside the `behind_body` mask after compositing. | 0 stray pixels |
| **A6** | **Combination sweep.** 200 valid random combinations render with no validator failure. | 0 failures |
| **A7** | **Determinism, same machine.** Two runs byte-identical. | identical SHA-256 |
| **A8** | **Determinism, cross-platform.** Windows and Linux CI produce identical bytes. | identical SHA-256 |
| **A9** | **Manifest-only repositioning.** Moving a hat 20 px changes only `manifest.json`; the rendered result moves by exactly 20 px. | no source file changed |
| **A10** | **Cost.** Marginal composition cost per image stays in the measured order. | < $0.000001 |
| **A11** | **Human review.** The contact sheet is reviewed and signed off by whoever owns the art direction. | explicit sign-off |

A1 and A3 together are the proof. A1 says the architecture places correctly;
A3 says it does so *without* the per-archetype tuning that made the old
approach unmaintainable. Either alone is insufficient.

A8 matters more than it looks: the mint image hash is committed on chain, and a
collection generated on one OS must be reproducible on another. This is also
where a Pillow resampling difference would surface — exactly the class of
cross-platform discrepancy that has already bitten this project twice
(CRLF defeating `check-sbf.sh`, ANSI codes defeating the CI suite guard).

A11 is included because every automated criterion can pass while the output is
ugly. Numeric alignment is necessary and not sufficient.

---

## 5. Explicit failure criteria

The PoC **fails**, and the architecture is revised rather than shipped, if:

- A1 needs a tolerance above ~1 px to pass — that means position is still
  effectively hand-tuned;
- A3 is unachievable without overrides on more than ~5% of trait × archetype
  pairs — the rig is missing an anchor, or the binding model is too weak;
- the span solve produces visible distortion on the `wide` archetype — uniform
  scale may be insufficient and a two-part (stretchable-middle) asset model may
  be needed;
- masks cannot express a case the artwork actually requires;
- determinism cannot be achieved across platforms.

A failing PoC is a successful outcome at this stage. Discovering the binding
model is wrong on 20 assets costs days; discovering it on a 10,000-piece
collection costs the collection.

---

## 6. Effort and sequencing

| Phase | Work |
|---|---|
| P1 | manifest schema + 3 archetype rigs + resolver (single-anchor) |
| P2 | compositor + A1, A4, A7 |
| P3 | span binding + A2 |
| P4 | occlusion masks + A5 |
| P5 | validator suite + A6, A9 |
| P6 | contact sheet + CI (A8) + A11 review |

**Position in the roadmap: after the security blockers, not before.** F-10
blocks the audit and therefore the protocol; this PoC blocks the art pipeline.
They are independent, so this can proceed in parallel *if* capacity exists —
but if there is a choice, F-10 first. A protocol that cannot be deployed has no
use for a collection engine.

---

## 7. What this unblocks

Only after the PoC passes:

- commissioning real trait artwork (the expensive, irreversible step);
- the full artist calibration tool;
- the Art Bible process and collection specification;
- `phew_registry` trait-root and commitment integration;
- any claim that the engine works.
