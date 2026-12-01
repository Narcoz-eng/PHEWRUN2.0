# NFT Creation Engine — compositing architecture

**Status: `DESIGNED, NOT IMPLEMENTED`.** This is the research deliverable. No
engine code has been written against it. The prototype that must validate it
before implementation is specified in
[`02-poc-proposal.md`](02-poc-proposal.md).

Date: 2026-12-01

---

## 1. The problem, diagnosed from the actual prior attempt

The brief describes the earlier failure as: eyes misaligned, hats too high or
too low, accessories floating, different head shapes breaking positioning,
combinations that looked fine individually but failed composited.

That attempt is in the repository — `poc/poc-05-pfp-rarity/` — and the cause is
visible in the code rather than a matter of recollection.

### 1.1 What the existing PoC does

`poc/poc-05-pfp-rarity/phewrun_pfp/art.py`:

```python
SIZE = 512

elif t.category == "eyes":
    r = _jitter(t.id, 14, 26)
    for x in (S // 2 - 52, S // 2 + 52):
        d.ellipse([x - r, S // 2 - 30 - r, x + r, S // 2 - 30 + r], fill=c)

elif t.category == "headwear":
    h = _jitter(t.id, 40, 90)
    d.rounded_rectangle([S // 2 - 110, S // 2 - 150 - h, S // 2 + 110, S // 2 - 120], ...)
```

and composition:

```python
def compose(traits):
    out = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 255))
    for cat in sorted(CATEGORIES, key=lambda c: c.layer):
        out.alpha_composite(render_layer(tid))
```

The trait model in `config.py` carries `id`, `name`, `category`, `weight`,
`requires`, `excludes`, `bands`, `palette`.

**It carries no geometry whatsoever.** No canvas, no anchor, no bounding box,
no transform, no archetype. Every eye pair in the collection is drawn at
`S//2 ± 52, S//2 - 30` because that constant is written into the *compositor*,
once, for the whole category.

### 1.2 Why that architecture cannot be made to work

The failure is structural, not a matter of tuning the numbers:

| Symptom reported | Mechanism |
|---|---|
| hats too high / too low | the hat's vertical position is a constant in the compositor, so it is correct for exactly one head and wrong for every other |
| eyes misaligned | same — `S//2 - 30` is one head's eye line |
| different head shapes break positioning | nothing in the data says where *this* head's eye line or crown is, so there is nothing to adapt to |
| traits with different dimensions are inconsistent | a full-canvas PNG has no declared origin, so "where is this trait's attachment point" is unanswerable |
| fine alone, broken composited | each layer is validated against the canvas, never against the others |

The root cause in one sentence: **position is implicit — baked into layer
pixels and into compositor constants — so it cannot vary with the body it is
attaching to.**

Adding more constants does not fix it. With *A* archetypes and *T* traits you
need *A × T* hand-tuned positions, every one of which silently rots when an
artist redraws an asset. That is the trap the previous attempt fell into, and
scaling it is what makes it unrecoverable.

### 1.3 What the existing PoC got right, and must be kept

The rarity and randomness half of that PoC is sound and should not be rebuilt:

- integer basis points, never floats, with `sum == 10_000` enforced;
- HMAC-DRBG with domain separation, no `random`/`time`/`urandom` in the draw
  path, enforced by a source scan (check A10);
- a frozen, hash-committed config;
- exact valid-combination counting under constraints (13,903,200 of a nominal
  27,216,000);
- measured marginal cost of **$0.000000213** per image.

**Only the compositor is being replaced.** `engine.py` and `config.py`'s rarity
machinery carry forward.

---

## 2. The core decision: position becomes derived data

> **A trait must not store where it goes on the canvas. It must store how it
> attaches.**

Three pieces of data replace the hardcoded constant:

1. the **archetype** publishes named anchor points (where its crown, eye line,
   neck and hands actually are) and reference lengths;
2. the **trait** declares which anchor it binds to, where its own **origin**
   is within its own image, and how it scales relative to a reference length;
3. the **compositor** derives the transform.

The hat is then correct on a new head automatically, because the new head
publishes a different `head_top` and `head_width` and the hat's transform
recomputes. Authoring effort becomes *A + T*, not *A × T*.

### 2.1 Evaluation of the ten approaches in the brief

| Approach | Verdict for Phew Run |
|---|---|
| 1. Fixed-canvas layered PNG | **Keep as the raster substrate.** It is what makes minting free. But it is the *output* format, and on its own it is exactly what failed. |
| 2. SVG trait composition | **Reject as the asset format.** Attractive for transforms, but it forces every trait to be vector art, which rules out painterly/premium styles and most AI-generated assets. Keep SVG only as an optional source for geometric traits that are rasterised at build time. |
| 3. Normalized coordinates + anchors | **Adopt. This is the core.** See §3. |
| 4. Skeleton-based templates | **Adopt, in a weak form.** A full bone hierarchy with inverse kinematics is for animation. A PFP needs a flat, named anchor set — a *rig*, not a skeleton. §3.2. |
| 5. Bounding boxes and masks | **Adopt both**, for different jobs: bbox for validation and fit, masks for occlusion. §3.5. |
| 6. Layer ordering and occlusion rules | **Adopt, but layer index alone is insufficient.** §3.5 explains why. |
| 7. Multiple body/head archetypes | **Adopt as a first-class axis.** The feature that broke the old approach becomes the thing the new one is designed around. |
| 8. Trait compatibility constraints | **Adopt and extend** the PoC's existing `requires`/`excludes` with archetype and anchor requirements. §3.6. |
| 9. Automated image segmentation | **Adopt as an authoring aid only.** Useful to *propose* a bbox and origin for a new asset; never trusted as the committed value. An artist confirms. §5. |
| 10. AI generation + deterministic composition | **Adopt. This is the cost model.** AI at collection creation; pure composition at mint. §6. |

No single technique is sufficient. The hybrid is: **normalized anchor-based
composition (3) over archetype rigs (4,7), with bbox-driven fit and
mask-driven occlusion (5,6), constrained declaratively (8), on raster assets
(1) that AI helped create and segmentation helped calibrate (9,10).**

---

## 3. The architecture

### 3.1 Canvas contract

| Property | Value | Why |
|---|---|---|
| Logical canvas | square, `1.0 × 1.0` in normalized units | resolution-independent manifests |
| Render resolution | 2048 px for mint output; any power-of-two for previews | the blueprint already specifies 2048 for production assets |
| Coordinate origin | top-left, `x` right, `y` down | matches every raster library, avoids a sign-flip bug class |
| Numeric representation | **integers in millionths** (`500_000` == 0.5) | see §3.7 |
| Asset storage | RGBA PNG, premultiplied alpha off | lossless, alpha-correct |

Normalized units are what let the same manifest render a 512 px preview in the
artist tool and a 2048 px mint image, with no second set of numbers to keep in
sync. The previous attempt hardcoded `SIZE = 512` and would have needed every
constant rewritten for 2048.

### 3.2 Archetype rig

An archetype is a base body/head family. It publishes anchors and reference
lengths. It is the *only* place canvas coordinates are authored.

```
archetype: "humanoid_round_v1"
anchors:
  head_top:    { x: 500000, y: 180000 }
  eye_l:       { x: 432000, y: 352000 }
  eye_r:       { x: 568000, y: 352000 }
  nose:        { x: 500000, y: 404000 }
  mouth:       { x: 500000, y: 452000 }
  ear_l:       { x: 395000, y: 360000 }
  ear_r:       { x: 605000, y: 360000 }
  neck:        { x: 500000, y: 560000 }
  shoulder_l:  { x: 372000, y: 640000 }
  shoulder_r:  { x: 628000, y: 640000 }
  hand_l:      { x: 300000, y: 820000 }
  hand_r:      { x: 700000, y: 820000 }
refs:
  head_width:  136000        # eye_r.x - eye_l.x, published explicitly
  head_height: 250000
  shoulder_span: 256000
```

A second archetype (`humanoid_tall_v1`, `humanoid_wide_v1`) publishes the same
anchor *names* at different coordinates. **The anchor name set is a contract.**
A trait that binds to `head_top` works on every archetype that publishes it.

Anchor names above are illustrative, as the brief notes. What matters is that
the set is fixed, versioned, and validated — §4 asserts that every archetype
publishes every anchor its compatible traits require.

### 3.3 Trait asset descriptor

```
trait: "headwear_tophat_a"
category: "headwear"
asset: "assets/headwear/tophat_a@2048.png"
asset_sha256: "…"
bind:
  mode: "single"
  anchor: "head_top"
  origin: { x: 512000, y: 880000 }   # point in the TRAIT's own image that lands on the anchor
fit:
  mode: "ref_width"
  ref: "head_width"
  factor: 1_240_000                  # trait width = 1.24 x head_width
rotation: 0
layer: 60
archetypes: ["humanoid_round_v1", "humanoid_tall_v1", "humanoid_wide_v1"]
bbox: { x0: 180000, y0: 60000, x1: 844000, y1: 900000 }
occlusion: { behind: [], in_front_of: ["hair"] }
```

The two fields that did not exist before and that fix the reported bug:

- **`bind.origin`** — "the centre of the hat's brim", expressed in the trait
  image's own normalized space. Answers *"where on this asset is the
  attachment point"*, which a full-canvas PNG cannot.
- **`fit`** — "as wide as 1.24 head widths". Answers *"how big should this be
  on a head it was not drawn for"*.

### 3.4 Two-anchor binding — the thing that actually solves variable head widths

Single-anchor binding positions a trait but cannot stretch it. Glasses must
span both eyes; a necklace must span the neck; a belt must span the waist. On a
wide head, single-anchor glasses sit correctly and are *too narrow*.

```
bind:
  mode: "span"
  from: "eye_l"
  to:   "eye_r"
  origin_from: { x: 120000, y: 500000 }   # where the left lens centre is in the asset
  origin_to:   { x: 880000, y: 500000 }   # where the right lens centre is
```

Scale and rotation are then **solved**, not authored:

```
s = |anchor_to - anchor_from| / |origin_to - origin_from|
θ = atan2(anchor_to - anchor_from) - atan2(origin_to - origin_from)
T = translate(anchor_from) ∘ rotate(θ) ∘ scale(s) ∘ translate(-origin_from)
```

This is the single highest-value element of the design. It makes one glasses
asset correct on every head archetype, including ones drawn later, with no
per-archetype tuning. Uniform scale only — non-uniform scale distorts line
weight and looks wrong immediately.

### 3.5 Occlusion: why layer order is not enough

The old compositor sorted by a single `layer` integer. That cannot express
the common cases:

- long hair goes **behind** the body but **in front of** the neck;
- ears go **in front of** hair but **behind** a hat;
- a scarf goes in front of the body and behind the chin.

A total order over categories has no way to put one trait on both sides of
another. Two mechanisms are needed:

1. **Layer index** for the global stack (background → body → clothing → head →
   face → headwear → effects → frame).
2. **Archetype-published occlusion masks** for the split cases. The archetype
   ships `mask_behind_body.png` and `mask_behind_head.png`; a trait declaring
   `occlusion.behind: ["body"]` has the body mask subtracted from its alpha.

A trait can then be drawn once, as a whole object, and be correctly split by
the body it attaches to — which again varies per archetype, which is again why
it must be the archetype's data and not the trait's pixels.

### 3.6 Compatibility, extended from what already exists

The PoC already has `requires` / `excludes` over trait ids, and already counts
the valid combination space exactly. Three additions:

| Rule | Purpose |
|---|---|
| `archetypes: [...]` | a trait is only drawn for archetypes it was designed for |
| required anchors (derived from `bind`) | a trait binding `tail_base` is invalid on an archetype without one — caught at validation, not at render |
| geometric exclusions | a tall hat and a halo both occupy the crown; declared mutually exclusive |

The existing exact-count machinery must be re-run after these are added,
because the valid space shrinks again and the published combination count is a
committed number.

### 3.7 Determinism

Mint output must be byte-identical across machines, or the committed hash is
meaningless. The existing PoC already achieves this and the rules carry over:

| Hazard | Rule |
|---|---|
| float drift across platforms | **integers in millionths everywhere.** Transforms resolve to integer device pixels before resampling. Matches the existing `bps`-integer discipline for rarity. |
| resampling differences | one pinned filter (Lanczos), pinned Pillow version, asserted in a test |
| iteration order | layers sorted by `(layer, trait_id)` — total and explicit |
| asset drift | every asset pinned by `asset_sha256`; the manifest hash covers them |
| library upgrade | golden-image hashes in CI; a Pillow bump that changes one pixel fails the build |

---

## 4. Validation and QA

The test that would have caught the original bug, stated first because it is
the point of the whole design:

> **Alignment invariance.** For every trait and every compatible archetype,
> render the trait alone and measure its alpha bounding box relative to the
> anchor it binds to. The anchor-relative offset must be identical across all
> archetypes, within 1 px at 2048.

That is a numeric assertion, not a visual review. "The hat looks right" is not
testable; "the hat's brim centre is within 1 px of `head_top` on all three
archetypes" is.

| Test | Asserts | Failure it catches |
|---|---|---|
| anchor coverage | every archetype publishes every anchor its compatible traits bind to | a trait silently unrenderable on one archetype |
| **alignment invariance** | as above | **the original reported bug** |
| canvas bounds | rendered trait stays inside the canvas | clipped hats |
| declared bbox accuracy | alpha bbox matches declared bbox within tolerance | stale manifest after an artist redraws an asset |
| transparent padding | no asset has >N% fully transparent margin | silent misalignment from padding drift |
| fit sanity | scaled trait width within [0.5, 3.0] × reference | a factor typo producing a giant hat |
| occlusion | masked regions are fully transparent after compositing | hair in front of the face |
| pairwise collision | declared-incompatible pairs overlap; compatible pairs do not overlap in forbidden zones | the "fine alone, broken together" class |
| duplicate output | no two distinct trait sets render to the same hash | a trait that renders nothing |
| golden images | a fixed matrix renders to committed hashes | any non-determinism |
| metadata | every output's attributes match the trait set that produced it | metadata/art divergence |
| **manifest-only change** | an artist's reposition changes only manifest files, no source | regression of the original architecture |

The last one is a guard on the architecture itself: if adjusting a hat ever
requires editing Python again, the design has been violated and CI says so.

---

## 5. Artist calibration interface

The brief's requirement — "should not require an engineer to manually edit code
every time an artist changes a hat position" — is satisfied structurally:
positions live in manifests, not code. A tool makes that usable.

**Recommendation: a local single-page web tool, not a desktop app and not a
cloud service.** It reads and writes the manifest JSON on disk, renders
previews through the *same* compositor the mint path uses (via a thin local
server), and its output is a git diff an engineer can review.

Minimum capability set:

| Capability | Note |
|---|---|
| pick archetype + trait | shows the rig's anchors as draggable markers |
| drag the trait's `origin` | writes `bind.origin`; the anchor itself is archetype data and is edited separately |
| adjust `fit.factor` and `rotation` | numeric fields with live preview |
| toggle layer / occlusion | preview updates |
| **render across all compatible archetypes at once** | the single most useful view — it is where misalignment becomes obvious |
| random combination sheet | N random valid combinations as a contact sheet |
| flag invalid combinations | runs the §4 validators and lists failures |
| save | writes the manifest and bumps `asset_version` |

Non-negotiable: the preview must use the production compositor. A tool with its
own renderer eventually disagrees with the mint path, and the artist calibrates
against the wrong thing.

Segmentation (brief item 9) belongs here: on asset import, propose `bbox` and a
candidate `origin` from the alpha channel and a trained segmenter, and let the
artist accept or adjust. Proposed, never committed automatically.

---

## 6. Cost model

The brief's model — expensive creative work once per collection, cheap
deterministic composition per mint — is correct and is already measured.

| Stage | Cost | Frequency |
|---|---|---|
| concept exploration, base character, trait design | AI + artist time, real money | once per collection |
| anchor calibration | artist time | once per collection, plus per new archetype |
| **per-NFT composition** | **$0.000000213 measured** in the existing PoC | every mint |

~94,000× cheaper than per-NFT AI generation, and — more importantly —
*reproducible*. An AI call per mint cannot be re-derived from a seed, so it
cannot be committed to on-chain, which breaks the frozen-commitment model the
rarity design depends on.

Storage: assets are content-addressed by SHA-256, manifests are versioned, and
an immutable `(manifest_hash, asset_hashes)` pair is what the on-chain
`GenerationCommitment` freezes. Re-minting a token years later reproduces the
same image from the same inputs.

---

## 7. Manifest format: JSON

Choosing JSON over YAML or TOML, for reasons specific to this system:

| Requirement | JSON | YAML |
|---|---|---|
| canonical byte form for hashing | yes — sorted keys, no insignificant whitespace | no single canonical form |
| unambiguous scalars | yes | the "Norway problem": `no` → `false`, `1.0` → float, version strings coerced |
| already the commitment format | the PoC hashes `json.dumps(..., sort_keys=True)` | — |
| schema validation | JSON Schema, mature | less mature |
| artist tooling | trivial from a browser tool | needs a YAML library |
| comments | **no** — the one real loss | yes |

The missing comments are handled by a `"_note"` convention on objects. The
determinism requirement decides it: this file is hashed and committed on
chain, and a format with multiple valid serialisations of the same document is
disqualified.

Versioning: every manifest carries `schema_version` and `collection_version`.
Changes are append-only; a published collection's manifest is immutable, and a
revision is a new version with a new hash — the same discipline
`generation_commitments` already uses in the database schema.

---

## 8. Risks and alternatives

| Risk | Mitigation | Residual |
|---|---|---|
| Anchor-based placement is still wrong for highly irregular traits (asymmetric horns, dynamic hair) | per-archetype `overrides` on a trait, used as an exception, with a test that counts them — if overrides exceed ~5% of trait×archetype pairs, the rig is wrong and should gain an anchor | real; accepted with a tripwire |
| Artists deliver assets with inconsistent internal padding | bbox + padding validators; import-time normalisation | low |
| Pillow upgrade changes one pixel | golden hashes in CI | **this will happen** and must be a deliberate re-baseline, like the SBF artifact gate |
| Two-anchor solve degenerates when anchors coincide | validator rejects `|anchor_to − anchor_from| < ε` | low |
| The rig becomes a de facto skeleton with rotation chains | explicitly out of scope for PFPs; revisit only for animation | — |
| Scope creep into a general art pipeline | V1 is **PFP only**; one canvas, one binding model | managed by scope control |

**Alternative considered and rejected: a full 2D skeletal system** (bone
hierarchies, IK, deformation, e.g. Spine/DragonBones). It solves a harder
problem than a static PFP has, costs an order of magnitude more authoring
time, and introduces non-deterministic solvers into a path that must be
byte-reproducible. Revisit only if animated collections become a product.

**Alternative considered and rejected: generate every image with AI.**
Removes the positioning problem by removing composition, and with it
determinism, cost predictability, the frozen commitment, and the ability to
reproduce a token's art from its seed. It also makes rarity unverifiable.

---

## 9. Status and what this does not claim

| Item | Status |
|---|---|
| Problem diagnosed against the actual prior code | ✅ |
| Ten approaches evaluated | ✅ §2.1 |
| Architecture specified (canvas, rig, binding, fit, occlusion, determinism) | ✅ `DESIGNED, NOT IMPLEMENTED` |
| Manifest format chosen with reasons | ✅ |
| QA suite specified, including the test that catches the original bug | ✅ `DESIGNED, NOT IMPLEMENTED` |
| Calibration tool specified | ✅ `DESIGNED, NOT IMPLEMENTED` |
| Cost model | ✅ carried from the existing PoC's measurement |
| **Any of it implemented** | ❌ **none** |
| **Any of it validated on real artwork** | ❌ **none** — the existing PoC used procedural placeholders by its own admission |

**This document is a design, and designs of this kind have been wrong before in
this project.** The two-anchor solve and the mask-based occlusion are the parts
most likely to meet reality badly. That is what
[`02-poc-proposal.md`](02-poc-proposal.md) exists to find out, on a deliberately
small asset set, before any collection is built.

### Hard constraint, restated

Nothing in this engine may touch financial state. Art, rarity, metadata and
collection status cannot alter `amount_received`, `unlock_ts`, redemption
rights or vault accounting. `redeem` performs no Core CPI at all, so the art
pipeline is not in the redemption path and must never become so.
