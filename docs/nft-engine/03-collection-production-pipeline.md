# Collection Production Pipeline — Art Bible, character, trait library

**Status: `DESIGNED, NOT IMPLEMENTED`.** This is the upstream half of the NFT
engine and it comes **before** compositing. Nothing here is built.

Date: 2026-12-01 · Replaces compositing as the first NFT workstream deliverable,
on owner direction.

---

## 1. Why this is first

My earlier sequencing put the compositor first. That was wrong. The owner's
correction:

> "we gonna need to generate collection bible, character, traits, not svg
> images"

The compositor answers *"where does this hat go"*. That question only arises
once a hat exists. Today there is no Art Bible, no original character, and no
trait library — `poc-05`'s assets are procedural geometric placeholders by
their own docstring, and validating a compositor against them would prove the
maths while proving nothing about the product.

**Correct order:** identity → character → traits → positioning data →
composition. Positioning is the *last* step, and it is cheap once the steps
before it produce the right metadata (§6).

---

## 2. What "not SVG images" rules out

Explicitly, so it is not re-proposed:

| Rejected | Why |
|---|---|
| Vector/SVG trait art | forces every trait into geometric shapes; rules out painterly, textured and rendered styles, which is most premium PFP work |
| Procedural placeholder art (`poc-05/art.py`) | proves composition, not identity. Already done, already insufficient. |
| Generic AI output with no committed identity | every trait drifts in style, lighting and line weight; the collection reads as a bag of unrelated images |

What is wanted is **original, project-specific artwork with a consistent visual
identity**, produced once per collection, then composed deterministically at
mint. The cost model from `01-compositing-architecture.md` §6 is unchanged and
is the reason: expensive creative work once, $0.000000213 per mint.

---

## 3. Stage 1 — Collection identity brief (owner-driven)

Before any image is generated. This is a conversation, not a form, but it must
produce a recorded artefact because everything downstream is derived from it.

The creator confirms:

| Field | Note |
|---|---|
| Project identity | what the token/project *is* |
| Character family | what kind of being inhabits the collection |
| Art style | rendering approach, line treatment, level of detail |
| Colour palette | committed, with hex values |
| Mood | and what it must never read as |
| Collection concept | the idea a holder can state in one sentence |
| Symbols / themes | motifs that recur |
| **Explicit exclusions** | what must be avoided — usually the most useful field |
| Archetype count | how many distinct body/head families (drives cost directly) |

**On-chain token metadata may be offered as initial context and must not
dictate the outcome.** A token called "DogeMoon" does not mean the collection
is dogs. The creator decides; the metadata is a prompt, not an instruction.

**Deliverable:** a signed-off identity brief. Not generated art.

---

## 4. Stage 2 — Art Bible

The Art Bible is the collection's committed visual contract. It is what makes
trait #400 look like it belongs with trait #1.

| Section | Contents |
|---|---|
| Canon character | the approved base character, multiple views |
| Archetypes | each body/head family, approved individually |
| Palette | exact values, with usage rules |
| Line and shading rules | weight, light direction, shadow treatment |
| Proportion system | head-widths, where the eye line sits — **this is what becomes the anchor rig** |
| Do / do not | with rejected examples, which are as informative as accepted ones |
| Trait category definitions | what belongs in each slot, and the silhouette budget for each |
| Naming and versioning | |

**AI's role here is concept exploration and iteration**, under a human art
director: many candidates fast, a human chooses, the chosen direction is
documented. The Art Bible itself is a *human-approved* document; it is not an
AI output.

**Deliverable:** the Art Bible, versioned and hashed. It is the input to every
later stage and to the on-chain `GenerationCommitment`.

---

## 5. Stage 3 — Character and trait library production

| Step | Output |
|---|---|
| 5.1 Base character per archetype | the canon body/head, at production resolution |
| 5.2 Proportion rig per archetype | anchors and reference lengths, measured from the approved art — **not invented by an engineer** |
| 5.3 Trait production, category by category | each trait drawn for the archetypes it applies to |
| 5.4 Per-trait positioning metadata | §6 — captured during production |
| 5.5 Review pass | every trait rendered on every compatible archetype before acceptance |

Production method is open: commissioned artists, AI-assisted with human
finishing, or a mix. What is not open is the **acceptance gate** — a trait is
not in the library until 5.4 and 5.5 are satisfied.

### 5.1 Where AI genuinely helps, and where it does not

| Helps | Does not help |
|---|---|
| concept exploration, dozens of directions cheaply | consistency across hundreds of traits without a committed Bible |
| trait variation once a style is locked | per-mint generation — breaks determinism, cost predictability and the frozen commitment |
| upscaling, cleanup, background removal | deciding the identity |
| proposing anchor/bbox candidates from alpha (then artist-confirmed) | being trusted with those values unreviewed |

---

## 6. The one hard requirement — anchors are an art deliverable

This is the single most important line in this document, and it is the lesson
from the failed earlier attempt.

> **Every asset must arrive with its attachment metadata: which anchor it binds
> to, where its own origin is, how it scales against a reference length, which
> archetypes it applies to, and its layer and occlusion behaviour.**

If a trait library arrives as flat PNGs with none of that, the positioning
problem returns in full and the only remedy is manually placing every trait on
every archetype — *A × T* hand-tuned positions that silently rot whenever an
asset is redrawn. That is exactly what happened before.

The format is already specified and worked through:
[`01-compositing-architecture.md`](01-compositing-architecture.md) §3, with a
concrete 3-archetype / 15-trait example in
[`../../poc/poc-06-compositing/manifest.json`](../../poc/poc-06-compositing/manifest.json).
**Hand that manifest to whoever produces the art as the required delivery
format.**

Capturing it during production costs minutes per asset. Reconstructing it
afterwards costs the library.

---

## 7. Stage 4 — composition and minting

Unchanged from `01-compositing-architecture.md`, and now correctly positioned
as the *last* stage rather than the first. Once §6 is satisfied it is
mechanical: resolve transforms, composite, hash, commit.

`poc/poc-06-compositing/` holds the data model and the transform resolver.
Scope was reduced on redirect; its renderer and validators are unwritten and
nothing there has been run.

---

## 8. Sequencing against the security workstream

**These are separate workstreams and this one must not displace the other.**

| | Core protocol | NFT engine |
|---|---|---|
| Blocked by | F-10 owner decision; R1 | nothing technical |
| Blocks | deployment, audit, launch | art spending |
| Current state | 344 tests, CI green, validator evidence | identity brief not started |

The NFT engine can proceed in parallel. It must not consume attention while
F-10 is undecided, because F-10 blocks the protocol's entire release path and a
collection with no deployable protocol is worth nothing.

**Recommended order within this workstream:** Stage 1 (identity brief) first.
It is the cheapest stage, it is pure owner input, and every later stage is
derived from it — including the cost of the whole collection, since archetype
count drives trait count multiplicatively.

---

## 9. Open questions for the owner

| # | Question | Why it matters now |
|---|---|---|
| 1 | How many archetypes in the first collection? | drives trait count, and therefore cost, more than any other decision |
| 2 | Production method — commissioned, AI-assisted, or hybrid? | determines the acceptance gate and the IP assignment path (R24: art IP is not assigned in writing) |
| 3 | Target collection size? | drives the valid-combination requirement |
| 4 | Is the first collection a Phew Run house collection or a launch partner's? | a partner's identity brief is their decision, not ours |
| 5 | Who is the art director with final say? | the Art Bible needs one named approver |

Question 2 carries a live risk: **R24 — art IP is not assigned in writing.**
Work-for-hire assignment must be in place *before* any art is produced, not
after.

---

## 10. Status

| Item | Status |
|---|---|
| Pipeline stages defined | ✅ this document |
| Anchor-as-art-deliverable requirement defined | ✅ §6, with a concrete format |
| Identity brief | ❌ not started — **the next action in this workstream** |
| Art Bible | ❌ not started |
| Base character, archetype rigs | ❌ not started |
| Trait library | ❌ not started |
| Compositor | partially built, scope reduced, **nothing run** |
| Rarity / randomness / determinism | ✅ implemented and tested in `poc-05` — carried forward unchanged |
