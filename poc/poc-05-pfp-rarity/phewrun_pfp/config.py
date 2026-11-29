"""
Phew Run PoC-5 — COMMITTED GENERATION CONFIG.

Everything in this module is what the on-chain `GenerationCommitment` hashes and
freezes (blueprint D.5 step 1). Changing any value here changes the published
hashes, which is exactly the point: after `frozen = true` the chain rejects a
different config, so a post-hoc edit is detectable by anyone.

NOTHING in this file may influence a financial field. Rarity and traits are
presentation only (blueprint D.6.6).
"""
from __future__ import annotations

import hashlib
import json
from dataclasses import dataclass, field
from enum import IntEnum

# --------------------------------------------------------------------------
# Financial tier — derived from on-chain amount_received. Deterministic.
# Thresholds are in THIS TOKEN'S units. No oracle, so tiers are NOT
# comparable across collections (blueprint D.6.2).
# --------------------------------------------------------------------------


class Tier(IntEnum):
    BRONZE = 0
    SILVER = 1
    GOLD = 2
    DIAMOND = 3


TIER_THRESHOLDS: tuple[int, int, int, int] = (0, 1_000, 10_000, 100_000)


def tier_of(amount_received: int) -> Tier:
    """Lowest tier whose threshold the amount meets. Monotonic, total, no randomness."""
    t = Tier.BRONZE
    for i, lo in enumerate(TIER_THRESHOLDS):
        if amount_received >= lo:
            t = Tier(i)
    return t


# --------------------------------------------------------------------------
# Collectible rarity — VRF-drawn from the tier's CDF.
# Basis points as ints. NEVER floats: the on-chain program enforces
# sum == 10_000 exactly and every cell > 0 (blueprint D.6.2).
# --------------------------------------------------------------------------


class Band(IntEnum):
    COMMON = 0
    RARE = 1
    EPIC = 2
    LEGENDARY = 3
    MYTHIC = 4


BPS_TOTAL = 10_000

#                     Common  Rare  Epic  Legend  Mythic
RARITY_TABLE_BPS: dict[Tier, tuple[int, ...]] = {
    Tier.BRONZE:  (6800, 2400,  650,  125,   25),
    Tier.SILVER:  (6000, 2700,  900,  340,   60),
    Tier.GOLD:    (5200, 2900, 1200,  600,  100),
    Tier.DIAMOND: (4400, 3000, 1500,  950,  150),
}

RARITY_TABLE_VERSION = 1
GENERATOR_VERSION = 1


class RarityTableError(Exception):
    pass


def validate_rarity_table() -> None:
    """
    Mirrors the on-chain invariant in `commit_rarity_table`. Two checks:

      SumNot100         -> every row sums to exactly 10_000 bps
      ZeroProbabilityCell -> every cell > 0, which IS the floor guarantee:
                           a Bronze position can always draw Mythic.
    """
    for tier, row in RARITY_TABLE_BPS.items():
        if len(row) != len(Band):
            raise RarityTableError(f"{tier.name}: expected {len(Band)} bands, got {len(row)}")
        total = sum(row)
        if total != BPS_TOTAL:
            raise RarityTableError(f"SumNot100: {tier.name} sums to {total}, expected {BPS_TOTAL}")
        for band, bps in zip(Band, row):
            if bps <= 0:
                raise RarityTableError(
                    f"ZeroProbabilityCell: {tier.name}/{band.name} is {bps}; "
                    "every tier must retain non-zero probability of every band"
                )


# --------------------------------------------------------------------------
# Trait library.
#
# `requires` whitelists: category -> allowed trait ids already chosen.
# `excludes` blacklists: category -> forbidden trait ids ("*" = whole category).
# Layer = paint order, ascending.
# --------------------------------------------------------------------------


@dataclass(frozen=True)
class Trait:
    id: str
    name: str
    category: str
    weight: int
    requires: tuple[tuple[str, tuple[str, ...]], ...] = ()
    excludes: tuple[tuple[str, tuple[str, ...]], ...] = ()
    # Bands that may receive this trait. Empty = any band.
    bands: tuple[Band, ...] = ()
    palette: tuple[int, int, int] = (128, 128, 128)


@dataclass(frozen=True)
class Category:
    name: str
    layer: int
    optional: bool = False
    # If set, exactly one trait from this category is forced for these bands.
    signature_for: tuple[Band, ...] = ()
    traits: tuple[Trait, ...] = field(default=())


def _t(cid, name, cat, w, rgb, *, requires=(), excludes=(), bands=()):
    return Trait(cid, name, cat, w, tuple(requires), tuple(excludes), tuple(bands), rgb)


# Three original archetype bases (blueprint D.3). Placeholder art is generated
# procedurally by art.py — NOT the production commissioned artwork.
CATEGORIES: tuple[Category, ...] = (
    Category("background", 10, traits=(
        _t("bg_vault_teal",   "Vault Teal",    "background", 30, (18, 78, 84)),
        _t("bg_ink",          "Ink",           "background", 25, (22, 24, 32)),
        _t("bg_sand",         "Sand",          "background", 20, (196, 170, 122)),
        _t("bg_plum",         "Plum",          "background", 14, (72, 32, 76)),
        _t("bg_aurora",       "Aurora",        "background",  8, (40, 110, 160)),
        _t("bg_molten",       "Molten",        "background",  3, (150, 48, 24),
           bands=(Band.EPIC, Band.LEGENDARY, Band.MYTHIC)),
    )),
    Category("base", 20, traits=(
        _t("base_creature_a", "Creature A",    "base", 40, (120, 150, 96)),
        _t("base_creature_b", "Creature B",    "base", 35, (156, 120, 88)),
        _t("base_humanoid_a", "Humanoid A",    "base", 25, (206, 170, 142)),
    )),
    Category("body", 30, traits=(
        _t("body_matte",      "Matte Coat",    "body", 40, (110, 120, 110)),
        _t("body_fur",        "Thick Fur",     "body", 30, (140, 104, 72),
           excludes=(("base", ("base_humanoid_a",)),)),
        _t("body_plated",     "Plated",        "body", 22, (96, 104, 128)),
        _t("body_chrome",     "Chrome",        "body",  8, (190, 196, 206),
           bands=(Band.LEGENDARY, Band.MYTHIC)),
    )),
    Category("eyes", 40, traits=(
        _t("eyes_calm",       "Calm",          "eyes", 30, (30, 30, 36)),
        _t("eyes_wide",       "Wide",          "eyes", 24, (240, 240, 240)),
        _t("eyes_visor",      "Visor",         "eyes", 18, (60, 180, 200)),
        _t("eyes_scar",       "Scarred",       "eyes", 14, (120, 40, 40)),
        _t("eyes_gold",       "Gilded",        "eyes",  9, (212, 176, 72)),
        _t("eyes_laser",      "Laser",         "eyes",  5, (230, 60, 60),
           bands=(Band.EPIC, Band.LEGENDARY, Band.MYTHIC)),
    )),
    Category("mouth", 50, traits=(
        _t("mouth_flat",      "Flat",          "mouth", 34, (60, 40, 40)),
        _t("mouth_grin",      "Grin",          "mouth", 28, (170, 90, 90)),
        _t("mouth_open",      "Open",          "mouth", 20, (120, 50, 50)),
        _t("mouth_mask",      "Respirator",    "mouth", 13, (90, 96, 104)),
        _t("mouth_fangs",     "Fangs",         "mouth",  5, (235, 235, 225),
           excludes=(("base", ("base_humanoid_a",)),)),
    )),
    Category("clothing", 60, optional=True, traits=(
        _t("cloth_none",      "None",          "clothing", 24, (0, 0, 0)),
        _t("cloth_hoodie",    "Hoodie",        "clothing", 28, (64, 72, 96)),
        _t("cloth_suit",      "Suit",          "clothing", 22, (36, 38, 48),
           requires=(("base", ("base_humanoid_a",)),)),
        _t("cloth_harness",   "Harness",       "clothing", 18, (110, 80, 50)),
        _t("cloth_robe",      "Robe",          "clothing",  8, (90, 50, 110)),
    )),
    Category("headwear", 70, optional=True, traits=(
        _t("hw_none",         "None",          "headwear", 26, (0, 0, 0)),
        _t("hw_cap",          "Cap",           "headwear", 22, (80, 100, 120)),
        _t("hw_band",         "Headband",      "headwear", 18, (170, 60, 60)),
        _t("hw_helm",         "Helm",          "headwear", 15, (120, 124, 132),
           excludes=(("eyes", ("eyes_laser",)),)),
        _t("hw_horns",        "Horns",         "headwear", 11, (88, 72, 60),
           excludes=(("base", ("base_humanoid_a",)),)),
        _t("hw_crown_gold",   "Gilded Crown",  "headwear",  6, (212, 176, 72)),
        _t("hw_halo",         "Halo",          "headwear",  2, (240, 224, 150),
           bands=(Band.LEGENDARY, Band.MYTHIC)),
    )),
    Category("accessory", 80, optional=True, traits=(
        _t("acc_none",        "None",          "accessory", 36, (0, 0, 0)),
        _t("acc_chain",       "Chain",         "accessory", 24, (190, 190, 196)),
        _t("acc_scarf",       "Scarf",         "accessory", 20, (160, 70, 70)),
        _t("acc_pack",        "Side Pack",     "accessory", 14, (110, 92, 64)),
        _t("acc_sigil",       "Floating Sigil","accessory",  6, (120, 200, 220),
           bands=(Band.EPIC, Band.LEGENDARY, Band.MYTHIC)),
    )),
    # SIGNATURE category: forced for high bands, absent for low ones.
    # This is what makes rarity visually legible (blueprint D.6.3).
    Category("signature", 85, optional=True,
             signature_for=(Band.EPIC, Band.LEGENDARY, Band.MYTHIC),
             traits=(
        _t("sig_none",        "None",          "signature", 1, (0, 0, 0),
           bands=(Band.COMMON, Band.RARE)),
        _t("sig_emberwake",   "Emberwake",     "signature", 40, (220, 110, 50),
           bands=(Band.EPIC,)),
        _t("sig_tidebound",   "Tidebound",     "signature", 40, (60, 150, 190),
           bands=(Band.EPIC,)),
        _t("sig_sunforged",   "Sunforged",     "signature", 30, (230, 190, 80),
           bands=(Band.LEGENDARY,)),
        _t("sig_voidtouched", "Voidtouched",   "signature", 30, (110, 70, 170),
           bands=(Band.LEGENDARY,)),
        _t("sig_firstlight",  "Firstlight",    "signature", 50, (250, 248, 230),
           bands=(Band.MYTHIC,)),
    )),
    Category("effect", 90, optional=True, traits=(
        _t("fx_none",         "None",          "effect", 60, (0, 0, 0)),
        _t("fx_dust",         "Dust Motes",    "effect", 26, (210, 200, 180)),
        _t("fx_sparks",       "Sparks",        "effect", 14, (240, 180, 90)),
    )),
    Category("frame", 99, traits=(
        _t("frame_steel",     "Steel",         "frame", 46, (120, 126, 134)),
        _t("frame_brass",     "Brass",         "frame", 30, (174, 138, 76)),
        _t("frame_obsidian",  "Obsidian",      "frame", 18, (34, 34, 40)),
        _t("frame_prism",     "Prism",         "frame",  6, (180, 220, 230),
           bands=(Band.LEGENDARY, Band.MYTHIC)),
    )),
)

CATEGORY_BY_NAME = {c.name: c for c in CATEGORIES}
TRAIT_BY_ID = {t.id: t for c in CATEGORIES for t in c.traits}

# Traits that appear in any rule — used to key the exact-count memo.
RULE_PARTICIPANTS: frozenset[str] = frozenset(
    tid
    for c in CATEGORIES
    for t in c.traits
    for _cat, ids in (*t.requires, *t.excludes)
    for tid in ids
    if tid != "*"
)


# --------------------------------------------------------------------------
# Commitment hashes — these are what go on-chain and get frozen.
# --------------------------------------------------------------------------


def canonical_trait_config() -> dict:
    return {
        "generator_version": GENERATOR_VERSION,
        "categories": [
            {
                "name": c.name,
                "layer": c.layer,
                "optional": c.optional,
                "signature_for": [b.name for b in c.signature_for],
                "traits": [
                    {
                        "id": t.id,
                        "name": t.name,
                        "weight": t.weight,
                        "requires": [[k, list(v)] for k, v in t.requires],
                        "excludes": [[k, list(v)] for k, v in t.excludes],
                        "bands": [b.name for b in t.bands],
                    }
                    for t in c.traits
                ],
            }
            for c in CATEGORIES
        ],
    }


def _h(obj) -> str:
    return hashlib.sha256(
        json.dumps(obj, sort_keys=True, separators=(",", ":")).encode()
    ).hexdigest()


def trait_config_hash() -> str:
    return _h(canonical_trait_config())


def rarity_table_hash() -> str:
    return _h({
        "version": RARITY_TABLE_VERSION,
        "thresholds": list(TIER_THRESHOLDS),
        "table": {t.name: list(r) for t, r in RARITY_TABLE_BPS.items()},
    })
