"""
PoC-6 — transform resolution.

The whole point of the architecture: a trait does NOT store where it goes on
the canvas. It stores how it attaches. This module turns "how it attaches"
into a concrete affine transform, given the archetype's published rig.

Everything arrives as INTEGER MILLIONTHS. Floats appear only inside the
transform maths, derived deterministically from those integers.
"""
from __future__ import annotations

import math
from dataclasses import dataclass

UNITS = 1_000_000


@dataclass(frozen=True)
class Placement:
    """A resolved transform: scale, rotation, and the mapping anchor<-origin.

    `origin_px` is a point in the ASSET's own pixel space that must land on
    `anchor_px` in canvas pixel space.
    """
    anchor_px: tuple[float, float]
    origin_px: tuple[float, float]
    scale: float
    theta: float  # radians, canvas-space rotation

    def affine_inverse(self) -> tuple[float, float, float, float, float, float]:
        """Pillow's AFFINE coefficients.

        `Image.transform` maps an OUTPUT pixel (X, Y) to an INPUT pixel via
        (a X + b Y + c, d X + e Y + f), so it needs the inverse of the forward
        placement:

            forward:  P = A + s * R(θ) * (p - O)
            inverse:  p = O + (1/s) * R(-θ) * (P - A)
        """
        s = self.scale
        ct, st = math.cos(self.theta), math.sin(self.theta)
        ax, ay = self.anchor_px
        ox, oy = self.origin_px
        a = ct / s
        b = st / s
        c = ox - (ct * ax + st * ay) / s
        d = -st / s
        e = ct / s
        f = oy - (-st * ax + ct * ay) / s
        return (a, b, c, d, e, f)

    def forward(self, p: tuple[float, float]) -> tuple[float, float]:
        """Map an asset-space pixel to canvas-space pixels."""
        s = self.scale
        ct, st = math.cos(self.theta), math.sin(self.theta)
        dx, dy = p[0] - self.origin_px[0], p[1] - self.origin_px[1]
        return (
            self.anchor_px[0] + s * (ct * dx - st * dy),
            self.anchor_px[1] + s * (st * dx + ct * dy),
        )


def units_to_px(u: int, render_px: int) -> float:
    return u * render_px / UNITS


def asset_point_px(origin_units: dict, asset_w: int, asset_h: int) -> tuple[float, float]:
    """Asset-local millionths -> that asset's own pixel coordinates."""
    return (origin_units["x"] * asset_w / UNITS, origin_units["y"] * asset_h / UNITS)


def resolve(
    trait: dict,
    archetype: dict,
    asset_size: tuple[int, int],
    render_px: int,
) -> Placement | None:
    """Resolve a trait's placement against one archetype's rig.

    Returns None for a full-canvas trait (background), which needs no transform.
    Raises KeyError if the archetype does not publish a required anchor — the
    validator checks that up front so this is a backstop, not the diagnostic.
    """
    bind = trait["bind"]
    mode = bind["mode"]
    aw, ah = asset_size

    if mode == "canvas":
        return None

    def anchor(name: str) -> tuple[float, float]:
        a = archetype["anchors"][name]
        return (units_to_px(a["x"], render_px), units_to_px(a["y"], render_px))

    # ── span: scale AND rotation are SOLVED from the anchor segment ─────────
    #
    # This is what makes one glasses asset correct on a 160000-wide head and a
    # 280000-wide tilted one without per-archetype tuning.
    if mode == "span":
        a_from = anchor(bind["from"])
        a_to = anchor(bind["to"])
        o_from = asset_point_px(bind["origin_from"], aw, ah)
        o_to = asset_point_px(bind["origin_to"], aw, ah)

        d_anchor = math.hypot(a_to[0] - a_from[0], a_to[1] - a_from[1])
        d_origin = math.hypot(o_to[0] - o_from[0], o_to[1] - o_from[1])
        if d_origin <= 1e-9:
            raise ValueError(f"{trait['id']}: span origins coincide")
        if d_anchor <= 1e-9:
            raise ValueError(f"{trait['id']}: span anchors coincide on this archetype")

        scale = d_anchor / d_origin
        theta = math.atan2(a_to[1] - a_from[1], a_to[0] - a_from[0]) - math.atan2(
            o_to[1] - o_from[1], o_to[0] - o_from[0]
        )
        return Placement(a_from, o_from, scale, theta)

    # ── single anchor: position from the anchor, size from a reference length ─
    if mode == "single":
        a = anchor(bind["anchor"])
        o = asset_point_px(bind["origin"], aw, ah)
        scale = _fit_scale(trait, archetype, aw, render_px)
        theta = math.radians(trait.get("rotation", 0) / UNITS) if isinstance(
            trait.get("rotation", 0), int
        ) and abs(trait.get("rotation", 0)) > 360 else math.radians(trait.get("rotation", 0))
        return Placement(a, o, scale, theta)

    # ── absolute: the LEGACY mode, kept only as a negative control ──────────
    #
    # A hardcoded canvas position, which is what poc-05's art.py did. It is
    # here so the alignment-invariance validator can be shown to fail it.
    if mode == "absolute":
        at = bind["at"]
        a = (units_to_px(at["x"], render_px), units_to_px(at["y"], render_px))
        o = asset_point_px(bind["origin"], aw, ah)
        scale = _fit_scale(trait, archetype, aw, render_px)
        return Placement(a, o, scale, 0.0)

    raise ValueError(f"{trait['id']}: unknown bind mode {mode!r}")


def _fit_scale(trait: dict, archetype: dict, asset_w: int, render_px: int) -> float:
    fit = trait.get("fit")
    if fit is None:
        return 1.0
    if fit["mode"] == "ref_width":
        ref_units = archetype["refs"][fit["ref"]]
        want_px = units_to_px(ref_units, render_px) * fit["factor"] / UNITS
        return want_px / asset_w
    if fit["mode"] == "fixed_width":
        # Archetype-independent, which is precisely why it cannot adapt.
        return units_to_px(fit["width"], render_px) / asset_w
    raise ValueError(f"{trait['id']}: unknown fit mode {fit['mode']!r}")
