# PoC-6 — trait positioning reference (SCOPE REDUCED, NOT COMPLETED)

**Status: `DESIGNED, PARTIALLY IMPLEMENTED`. Deliberately stopped early.**

## Why this stopped

Work began on a full compositing prototype with synthetic geometric assets.
The owner redirected mid-build:

> "don't work too much on that engine because we gonna need to generate
> collection bible, character, traits, not svg images"

That is correct, and it corrects a mistake in my own sequencing. I had treated
**positioning** as the first problem to solve. The actual bottleneck is
upstream: there is no Art Bible, no original character, and no trait library.
A compositor validated against flat geometric placeholders proves the maths and
proves nothing about the product — which is exactly the trap `poc-05`'s
`art.py` fell into, and repeating it with better maths would still be repeating
it.

So the production pipeline comes first. See
[`../../docs/nft-engine/03-collection-production-pipeline.md`](../../docs/nft-engine/03-collection-production-pipeline.md).

## What exists here, and what it is for

| File | State | Purpose |
|---|---|---|
| `manifest.json` | complete | A worked, concrete example of the positioning data model: 3 archetypes with **genuinely different head widths** (160000 / 200000 / 280000 units) and one with a **tilted eye line**, plus 15 traits covering single-anchor, span, canvas and occlusion cases. |
| `phewrun_compose/geom.py` | complete | Transform resolution: single-anchor, two-anchor span (scale **and** rotation solved from the segment), fit against a reference length, and Pillow affine coefficients. |
| renderer, validators, contact sheet, asset generator | **not written** | stopped on redirect |

## What it is still worth

Two things survive the scope cut and should not be rediscovered later:

**1. The data model.** `manifest.json` is the answer to "what must a trait
record so it can be placed on a head it was not drawn for". The span case
(`glasses_round`, `eyes_round`, `necklace`) is the one that matters: one asset,
three head widths, one of them tilted, no per-archetype tuning.

**2. The negative control.** `hat_top_ABSOLUTE_BROKEN` uses the same asset as
`hat_top` but places it at a hardcoded canvas position — which is precisely
what `poc-05/art.py` did. It exists so the alignment validator can be *shown*
to fail it. A validator that has never failed anything is not evidence. That
test was not run before the redirect, so the claim is **unproven**.

## The one hard requirement this imposes on art production

Stated here because it is cheap now and expensive later:

> **Anchor and origin data must be a deliverable of the artwork, captured when
> each asset is produced — not reverse-engineered afterwards.**

If a trait library arrives as flat PNGs with no declared attachment point, no
bounding box and no archetype association, then the positioning problem comes
back in full, and the only remedy is an artist manually placing every trait on
every archetype. That is the *A × T* trap. The manifest format above is what
the art process should be asked to fill in.

## Not run, not claimed

No images were rendered. No acceptance criterion from
[`02-poc-proposal.md`](../../docs/nft-engine/02-poc-proposal.md) has been
evaluated. `geom.py` has no tests. Nothing here should be cited as working.
