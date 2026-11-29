"""
Phew Run PoC-5 — layer rendering and composition.

IMPORTANT SCOPE NOTE
--------------------
The layer art here is generated PROCEDURALLY as geometric placeholders. It is
NOT the production artwork and makes no claim to be. Production uses
commissioned, original, work-for-hire layers at 2048px (blueprint D.3).

What this module genuinely proves:
  * layered composition in the committed paint order works
  * marginal cost per image is compute-only (blueprint D.1), measured by cli.py
  * the same trait set always composes to the same bytes (determinism)
"""
from __future__ import annotations

import hashlib
from pathlib import Path

from PIL import Image, ImageDraw

from .config import CATEGORIES, CATEGORY_BY_NAME, TRAIT_BY_ID

SIZE = 512
_CACHE: dict[str, Image.Image] = {}


def _rgba(rgb: tuple[int, int, int], a: int = 255) -> tuple[int, int, int, int]:
    return (*rgb, a)


def _jitter(trait_id: str, lo: int, hi: int) -> int:
    """Deterministic per-trait variation so placeholders are visually distinct."""
    h = int.from_bytes(hashlib.sha256(trait_id.encode()).digest()[:4], "big")
    return lo + h % max(1, hi - lo)


def render_layer(trait_id: str) -> Image.Image:
    """One transparent RGBA layer for one trait. Cached in-process."""
    if trait_id in _CACHE:
        return _CACHE[trait_id]

    t = TRAIT_BY_ID[trait_id]
    img = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)
    c = _rgba(t.palette)
    S = SIZE

    if t.id.endswith("_none"):
        pass  # intentionally empty layer

    elif t.category == "background":
        d.rectangle([0, 0, S, S], fill=c)
        for i in range(0, S, 4):  # cheap vertical gradient
            a = int(60 * (i / S))
            d.line([(0, i), (S, i)], fill=(255, 255, 255, a))

    elif t.category == "base":
        w = _jitter(t.id, 250, 310)
        d.ellipse([(S - w) // 2, S // 2 - w // 2, (S + w) // 2, S // 2 + w // 2 + 60], fill=c)
        d.ellipse([S // 2 - 30, S - 110, S // 2 + 30, S - 40], fill=c)

    elif t.category == "body":
        w = 240
        d.ellipse([(S - w) // 2, S // 2 - w // 2, (S + w) // 2, S // 2 + w // 2],
                  fill=_rgba(t.palette, 150))

    elif t.category == "eyes":
        r = _jitter(t.id, 14, 26)
        for x in (S // 2 - 52, S // 2 + 52):
            d.ellipse([x - r, S // 2 - 30 - r, x + r, S // 2 - 30 + r], fill=c)

    elif t.category == "mouth":
        w = _jitter(t.id, 50, 90)
        d.rounded_rectangle([S // 2 - w // 2, S // 2 + 40, S // 2 + w // 2, S // 2 + 66],
                            radius=12, fill=c)

    elif t.category == "clothing":
        d.rounded_rectangle([S // 2 - 130, S - 170, S // 2 + 130, S - 20], radius=28, fill=c)

    elif t.category == "headwear":
        h = _jitter(t.id, 40, 90)
        d.rounded_rectangle([S // 2 - 110, S // 2 - 150 - h, S // 2 + 110, S // 2 - 120],
                            radius=20, fill=c)

    elif t.category == "accessory":
        d.ellipse([S - 150, S // 2 - 20, S - 70, S // 2 + 60], fill=c)

    elif t.category == "signature":
        for i, a in enumerate((70, 110, 170)):
            pad = 40 + i * 22
            d.ellipse([pad, pad, S - pad, S - pad], outline=_rgba(t.palette, a), width=9)

    elif t.category == "effect":
        for i in range(26):
            px = _jitter(f"{t.id}:{i}:x", 20, S - 20)
            py = _jitter(f"{t.id}:{i}:y", 20, S - 20)
            d.ellipse([px, py, px + 7, py + 7], fill=_rgba(t.palette, 190))

    elif t.category == "frame":
        d.rectangle([0, 0, S - 1, S - 1], outline=c, width=18)

    _CACHE[trait_id] = img
    return img


def compose(traits: dict[str, str]) -> Image.Image:
    """Flatten layers in committed paint order. Deterministic for a given trait set."""
    out = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 255))
    for cat in sorted(CATEGORIES, key=lambda c: c.layer):
        tid = traits.get(cat.name)
        if tid is None:
            continue
        out.alpha_composite(render_layer(tid))
    return out


def ensure_layer_dump(out_dir: Path) -> int:
    """Write every trait layer once — the permanent, hash-committed asset set."""
    out_dir.mkdir(parents=True, exist_ok=True)
    n = 0
    for cat in CATEGORIES:
        for t in cat.traits:
            render_layer(t.id).save(out_dir / f"{cat.layer:02d}_{t.id}.png")
            n += 1
    return n
