"""
Phew Run PoC-5 — deterministic generation engine.

Proves the blueprint's claims, in order:

  D.5   committed generator + batched VRF, domain-separated sub-streams
  D.6.1 financial tier and collectible rarity are independent
  D.6.2 integer-exact tables, sum == 10_000, every cell > 0
  D.6.3 open-supply CDF draw reproduces the published table exactly
  D.6.5 collision re-draw never touches the rarity band

Determinism contract: given (vrf_randomness, seq, tier, table_version,
trait_config_hash, generator_version) the output is byte-identical on any
machine. `verify_mint` in cli.py is the independent reproducer.
"""
from __future__ import annotations

import hashlib
import hmac
from dataclasses import dataclass

from .config import (
    BPS_TOTAL,
    CATEGORIES,
    RARITY_TABLE_BPS,
    RARITY_TABLE_VERSION,
    RULE_PARTICIPANTS,
    TRAIT_BY_ID,
    Band,
    Category,
    GENERATOR_VERSION,
    Tier,
    Trait,
    rarity_table_hash,
    trait_config_hash,
    validate_rarity_table,
)

# --------------------------------------------------------------------------
# DRBG — HMAC-SHA256, counter-based, domain-separated.
#
# Domain separation is load-bearing, not hygiene: it guarantees the rarity
# draw is statistically independent of the trait draw, so trait-level
# collision retries cannot shift the rarity distribution (blueprint D.6.5).
# --------------------------------------------------------------------------

DOMAIN_RARITY = "phewrun:v1:rarity"
DOMAIN_TRAITS = "phewrun:v1:traits"
DOMAIN_RETRY = "phewrun:v1:retry"


def mint_seed(vrf_randomness: bytes, seq: int) -> bytes:
    """seed_i = H(vrf_randomness || seq). Mirrors the on-chain derivation."""
    return hashlib.sha256(vrf_randomness + seq.to_bytes(8, "big")).digest()


class Drbg:
    """Counter-mode HMAC byte stream. No global state, no system entropy."""

    __slots__ = ("_seed", "_domain", "_ctr", "_buf")

    def __init__(self, seed: bytes, domain: str) -> None:
        self._seed = seed
        self._domain = domain
        self._ctr = 0
        self._buf = b""

    def take(self, n: int) -> bytes:
        while len(self._buf) < n:
            self._buf += hmac.new(
                self._seed, f"{self._domain}:{self._ctr}".encode(), hashlib.sha256
            ).digest()
            self._ctr += 1
        out, self._buf = self._buf[:n], self._buf[n:]
        return out

    def below(self, bound: int) -> int:
        """
        Uniform integer in [0, bound). 128 bits of input, so for bound <= 10_000
        the modulo bias is <= 10_000 / 2**128 ~= 3e-35. Documented, not hidden.
        """
        if bound <= 0:
            raise ValueError("bound must be positive")
        return int.from_bytes(self.take(16), "big") % bound


# --------------------------------------------------------------------------
# Rarity band draw — the part that is computed ON-CHAIN in production.
# --------------------------------------------------------------------------


def draw_band(seed: bytes, tier: Tier) -> tuple[Band, int, int]:
    """
    CDF walk over basis points using the SNAPSHOTTED tier's row.
    Returns (band, x, applicable_bps) so the UI can show the exact odds that
    applied to this specific mint (blueprint D.6 / brief §6).
    """
    row = RARITY_TABLE_BPS[tier]
    x = Drbg(seed, DOMAIN_RARITY).below(BPS_TOTAL)
    acc = 0
    for band in Band:
        acc += row[band]
        if x < acc:
            return band, x, row[band]
    raise AssertionError("unreachable: table does not sum to 10_000 (validate first)")


# --------------------------------------------------------------------------
# Trait selection — off-chain, deterministic, independently verifiable.
# --------------------------------------------------------------------------


def _band_ok(t: Trait, band: Band) -> bool:
    return not t.bands or band in t.bands


def _rules_ok(t: Trait, chosen: dict[str, str]) -> bool:
    for cat, allowed in t.requires:
        got = chosen.get(cat)
        if got is None or got not in allowed:
            return False
    for cat, forbidden in t.excludes:
        got = chosen.get(cat)
        if got is None:
            continue
        if "*" in forbidden or got in forbidden:
            return False
    return True


def eligible(cat: Category, band: Band, chosen: dict[str, str]) -> list[Trait]:
    return [t for t in cat.traits if _band_ok(t, band) and _rules_ok(t, chosen)]


class UnsatisfiableConfig(Exception):
    """A category has no eligible trait — a config bug, never a silent fallback."""


def select_traits(seed: bytes, band: Band, attempt: int = 0) -> dict[str, str]:
    """
    Weighted selection in layer order. Categories may only reference EARLIER
    categories in their rules (asserted by validate_rule_ordering).

    `attempt` > 0 is a COLLISION-ONLY re-draw. The band is never re-drawn, so
    this cannot be used to reroll rarity (blueprint D.6.5).
    """
    domain = DOMAIN_TRAITS if attempt == 0 else f"{DOMAIN_RETRY}:{attempt}"
    rng = Drbg(seed, domain)
    chosen: dict[str, str] = {}
    for cat in sorted(CATEGORIES, key=lambda c: c.layer):
        pool = eligible(cat, band, chosen)
        if not pool:
            raise UnsatisfiableConfig(
                f"category '{cat.name}' has no eligible trait for band {band.name} "
                f"given {chosen!r}"
            )
        total = sum(t.weight for t in pool)
        x = rng.below(total)
        acc = 0
        for t in pool:
            acc += t.weight
            if x < acc:
                chosen[cat.name] = t.id
                break
    return chosen


def combination_hash(chosen: dict[str, str]) -> str:
    return hashlib.sha256(
        "|".join(f"{k}={chosen[k]}" for k in sorted(chosen)).encode()
    ).hexdigest()


# --------------------------------------------------------------------------
# One mint, end to end.
# --------------------------------------------------------------------------


@dataclass(frozen=True)
class MintResult:
    seq: int
    amount_received: int
    tier: Tier
    band: Band
    roll: int                 # the x in [0,10_000) that produced the band
    applicable_bps: int       # odds that applied to THIS mint
    traits: dict[str, str]
    combination: str
    draw_attempts: int

    def attributes(self) -> list[dict[str, str]]:
        """Metadata attributes. Position mirrors are added by the backend."""
        out = [
            {"trait_type": cat.name.title(), "value": TRAIT_BY_ID[self.traits[cat.name]].name}
            for cat in sorted(CATEGORIES, key=lambda c: c.layer)
        ]
        out += [
            {"trait_type": "Financial Tier", "value": self.tier.name.title()},
            {"trait_type": "Collectible Rarity", "value": self.band.name.title()},
        ]
        return out


def generate(
    vrf_randomness: bytes,
    seq: int,
    amount_received: int,
    seen: set[str] | None = None,
    max_attempts: int = 64,
) -> MintResult:
    """
    Full pipeline. `tier` is derived from on-chain amount; `band` from the
    snapshotted tier's CDF; traits conditioned on the band.
    """
    from .config import tier_of

    tier = tier_of(amount_received)
    band, roll, bps = draw_band(mint_seed(vrf_randomness, seq), tier)
    seed = mint_seed(vrf_randomness, seq)

    for attempt in range(max_attempts):
        traits = select_traits(seed, band, attempt)
        comb = combination_hash(traits)
        if seen is None or comb not in seen:
            if seen is not None:
                seen.add(comb)
            return MintResult(
                seq, amount_received, tier, band, roll, bps, traits, comb, attempt
            )
    raise UnsatisfiableConfig(
        f"no unique combination after {max_attempts} attempts for band {band.name}; "
        "the valid space for this band is exhausted or too small"
    )


# --------------------------------------------------------------------------
# Config validation — run before anything is committed on-chain.
# --------------------------------------------------------------------------


def validate_rule_ordering() -> None:
    """Rules may only reference categories painted EARLIER. Catches config bugs."""
    order = {c.name: c.layer for c in CATEGORIES}
    for c in CATEGORIES:
        for t in c.traits:
            for cat, _ in (*t.requires, *t.excludes):
                if cat not in order:
                    raise UnsatisfiableConfig(f"{t.id} references unknown category '{cat}'")
                if order[cat] >= c.layer:
                    raise UnsatisfiableConfig(
                        f"{t.id} (layer {c.layer}) references '{cat}' (layer {order[cat]}); "
                        "rules may only reference earlier categories"
                    )


def count_valid(band: Band) -> int:
    """
    EXACT count of valid combinations for a band, with constraints applied.

    This is the number the blueprint says must be published instead of the
    naive product of category sizes (blueprint D.3). DFS with memoisation on
    (category index, chosen traits that participate in any rule).
    """
    cats = sorted(CATEGORIES, key=lambda c: c.layer)
    memo: dict[tuple[int, frozenset], int] = {}

    def rec(i: int, chosen: dict[str, str]) -> int:
        if i == len(cats):
            return 1
        key = (i, frozenset((k, v) for k, v in chosen.items() if v in RULE_PARTICIPANTS))
        if key in memo:
            return memo[key]
        total = 0
        for t in eligible(cats[i], band, chosen):
            chosen[cats[i].name] = t.id
            total += rec(i + 1, chosen)
            del chosen[cats[i].name]
        memo[key] = total
        return total

    return rec(0, {})


def commitment() -> dict[str, object]:
    """Exactly what gets hashed into the on-chain GenerationCommitment."""
    validate_rarity_table()
    validate_rule_ordering()
    return {
        "trait_config_hash": trait_config_hash(),
        "rarity_table_hash": rarity_table_hash(),
        "rarity_table_version": RARITY_TABLE_VERSION,
        "generator_version": GENERATOR_VERSION,
        "algorithm": "WeightedOpenSupply",
        "valid_combinations_per_band": {b.name: count_valid(b) for b in Band},
    }
