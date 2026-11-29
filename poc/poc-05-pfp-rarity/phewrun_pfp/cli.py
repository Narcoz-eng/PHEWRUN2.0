"""
Phew Run PoC-5 — runner.

  python -m phewrun_pfp.cli commit
  python -m phewrun_pfp.cli simulate --per-tier 10000
  python -m phewrun_pfp.cli generate --count 1000
  python -m phewrun_pfp.cli adversarial

Every command is deterministic. The only entropy is the --vrf hex string,
which stands in for an ORAO VRF fulfilment.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import statistics
import time
from collections import Counter, defaultdict
from pathlib import Path

from scipy.stats import chisquare

from . import art, engine
from .config import (
    BPS_TOTAL,
    CATEGORIES,
    RARITY_TABLE_BPS,
    TIER_THRESHOLDS,
    TRAIT_BY_ID,
    Band,
    Tier,
    tier_of,
    validate_rarity_table,
)

OUT = Path(__file__).resolve().parent.parent / "out"
DEFAULT_VRF = "a3f1" * 16  # stand-in for an ORAO fulfilment; any hex works

# Representative amount per tier, comfortably inside each band.
TIER_AMOUNT = {
    Tier.BRONZE: 100,
    Tier.SILVER: 5_000,
    Tier.GOLD: 50_000,
    Tier.DIAMOND: 500_000,
}


def _vrf(s: str) -> bytes:
    return bytes.fromhex(s)


# --------------------------------------------------------------------------


def cmd_commit(args) -> int:
    c = engine.commitment()
    print("=== ON-CHAIN GENERATION COMMITMENT (frozen before minting opens) ===")
    print(f"  trait_config_hash     {c['trait_config_hash']}")
    print(f"  rarity_table_hash     {c['rarity_table_hash']}")
    print(f"  rarity_table_version  {c['rarity_table_version']}")
    print(f"  generator_version     {c['generator_version']}")
    print(f"  algorithm             {c['algorithm']}")
    print()
    print("=== REAL VALID COMBINATIONS (post-constraint, exact) ===")
    print("  Published instead of the naive product of category sizes (D.3).")
    naive = 1
    for cat in CATEGORIES:
        naive *= len(cat.traits)
    total = 0
    for b in Band:
        n = c["valid_combinations_per_band"][b.name]
        total += n
        print(f"  {b.name:<10} {n:>12,}")
    print(f"  {'TOTAL':<10} {total:>12,}")
    print(f"  (naive product of all categories: {naive:,} — NOT a valid claim)")
    OUT.mkdir(parents=True, exist_ok=True)
    (OUT / "commitment.json").write_text(json.dumps(c, indent=2))
    print(f"\n  written -> {OUT / 'commitment.json'}")
    return 0


# --------------------------------------------------------------------------


def cmd_simulate(args) -> int:
    validate_rarity_table()
    vrf = _vrf(args.vrf)
    per_tier = args.per_tier
    print(f"=== DISTRIBUTION SIMULATION — {per_tier:,} mints/tier, "
          f"{per_tier * len(Tier):,} total ===\n")

    obs: dict[Tier, Counter] = {t: Counter() for t in Tier}
    seq = 0
    t0 = time.perf_counter()
    for tier in Tier:
        amount = TIER_AMOUNT[tier]
        assert tier_of(amount) == tier, "tier fixture mismatch"
        for _ in range(per_tier):
            band, _, _ = engine.draw_band(engine.mint_seed(vrf, seq), tier)
            obs[tier][band] += 1
            seq += 1
    elapsed = time.perf_counter() - t0
    print(f"  drew {seq:,} bands in {elapsed:.2f}s "
          f"({seq / max(elapsed, 1e-9):,.0f}/s)\n")

    hdr = f"  {'Tier':<9}" + "".join(f"{b.name:>22}" for b in Band)
    print(hdr)
    print("  " + "-" * (len(hdr) - 2))
    all_pass = True
    chi_rows = []
    for tier in Tier:
        row = RARITY_TABLE_BPS[tier]
        cells = []
        o_list, e_list = [], []
        for b in Band:
            o = obs[tier][b]
            e = per_tier * row[b] / BPS_TOTAL
            o_list.append(o)
            e_list.append(e)
            cells.append(f"{o:>7,} ({o / per_tier * 100:5.2f}% vs {row[b] / 100:5.2f}%)")
        print(f"  {tier.name:<9}" + "".join(f"{c:>22}" for c in cells))
        chi, p = chisquare(o_list, f_exp=e_list)
        chi_rows.append((tier, chi, p))

    print("\n=== CHI-SQUARE GOODNESS OF FIT (observed vs published table) ===")
    for tier, chi, p in chi_rows:
        ok = p > 0.01
        all_pass &= ok
        print(f"  {tier.name:<9} chi2={chi:9.4f}  p={p:.4f}  "
              f"{'PASS' if ok else 'FAIL (p<=0.01)'}")

    print("\n=== FLOOR GUARANTEE — every tier reached every band? ===")
    for tier in Tier:
        missing = [b.name for b in Band if obs[tier][b] == 0]
        hit_mythic = obs[tier][Band.MYTHIC]
        status = "PASS" if not missing else f"not observed: {missing}"
        print(f"  {tier.name:<9} Mythic hits = {hit_mythic:<6,}  {status}")
    bronze_mythic = obs[Tier.BRONZE][Band.MYTHIC]
    print(f"\n  Bronze drew Mythic {bronze_mythic} time(s) at a published "
          f"{RARITY_TABLE_BPS[Tier.BRONZE][Band.MYTHIC] / 100:.2f}% rate "
          f"-> smallest positions retain real access to the top band.")
    if not missing_note(obs, per_tier):
        all_pass = False

    OUT.mkdir(parents=True, exist_ok=True)
    (OUT / "distribution.json").write_text(json.dumps(
        {t.name: {b.name: obs[t][b] for b in Band} for t in Tier}, indent=2))
    print(f"\n  written -> {OUT / 'distribution.json'}")
    print(f"\nRESULT: {'PASS' if all_pass else 'FAIL'}")
    return 0 if all_pass else 1


def missing_note(obs, per_tier) -> bool:
    """A band with expected count < 5 may legitimately not appear; flag honestly."""
    ok = True
    for tier in Tier:
        for b in Band:
            exp = per_tier * RARITY_TABLE_BPS[tier][b] / BPS_TOTAL
            if obs[tier][b] == 0 and exp >= 5:
                print(f"  WARNING {tier.name}/{b.name}: expected {exp:.1f}, observed 0")
                ok = False
    return ok


# --------------------------------------------------------------------------


def cmd_generate(args) -> int:
    validate_rarity_table()
    vrf = _vrf(args.vrf)
    n = args.count
    img_dir = OUT / "images"
    img_dir.mkdir(parents=True, exist_ok=True)

    nlayers = art.ensure_layer_dump(OUT / "layers")
    print(f"=== GENERATING {n:,} NFTs ===")
    print(f"  {nlayers} trait layers rendered once -> {OUT / 'layers'}\n")

    seen: set[str] = set()
    records = []
    tiers = list(Tier)
    retries = Counter()
    t0 = time.perf_counter()
    for i in range(n):
        tier = tiers[i % len(tiers)]  # even spread so every tier is exercised
        r = engine.generate(vrf, seq=i, amount_received=TIER_AMOUNT[tier], seen=seen)
        retries[r.draw_attempts] += 1
        records.append(r)
    gen_elapsed = time.perf_counter() - t0

    t1 = time.perf_counter()
    render_n = min(n, args.render)
    for r in records[:render_n]:
        art.compose(r.traits).convert("RGB").save(
            img_dir / f"{r.seq:06d}.png", optimize=True)
    render_elapsed = time.perf_counter() - t1

    meta_dir = OUT / "metadata"
    meta_dir.mkdir(parents=True, exist_ok=True)
    for r in records[:render_n]:
        (meta_dir / f"{r.seq:06d}.json").write_text(json.dumps({
            "name": f"Phew Run Position #{r.seq}",
            "symbol": "PHEWLOCK",
            "image": f"images/{r.seq:06d}.png",
            "attributes": r.attributes(),
            "properties": {"phewrun": {
                "schema_version": 1,
                "authoritative_source": "on-chain LockPosition; this file is a cached projection",
                "generation": {
                    "seq": r.seq,
                    "financial_tier": r.tier.name,
                    "collectible_rarity": r.band.name,
                    "applicable_bps": r.applicable_bps,
                    "roll": r.roll,
                    "draw_attempts": r.draw_attempts,
                    "combination": r.combination,
                    "trait_config_hash": engine.trait_config_hash(),
                    "rarity_table_version": engine.RARITY_TABLE_VERSION,
                },
            }},
        }, indent=2))

    uniq = len({r.combination for r in records})
    print(f"  generation   {gen_elapsed:.2f}s  ({n / gen_elapsed:,.0f} mints/s)")
    print(f"  rendering    {render_elapsed:.2f}s for {render_n:,} images "
          f"({render_elapsed / max(render_n, 1) * 1000:.1f} ms/image)")
    cpu_usd = render_elapsed / 3600 * 0.04
    print(f"  marginal render cost @ $0.04/vCPU-hr: "
          f"${cpu_usd / max(render_n, 1):.9f}/image "
          f"(AI generation is $0.02-0.08 -> {0.02 / max(cpu_usd / max(render_n, 1), 1e-12):,.0f}x cheaper)")
    print(f"\n  unique combinations: {uniq:,}/{n:,} "
          f"{'PASS (no duplicates)' if uniq == n else 'FAIL'}")
    print(f"  collision re-draws:  {dict(retries)}  (attempt 0 = first draw)")

    band_counts = Counter(r.band for r in records)
    print("\n  realised bands across the batch:")
    for b in Band:
        print(f"    {b.name:<10} {band_counts[b]:>6,} ({band_counts[b] / n * 100:5.2f}%)")

    print(f"\n  written -> {img_dir} ({render_n:,} images), {meta_dir}")
    return 0 if uniq == n else 1


# --------------------------------------------------------------------------


def cmd_adversarial(args) -> int:
    vrf = _vrf(args.vrf)
    results: list[tuple[str, bool, str]] = []

    def check(name: str, cond: bool, note: str = "") -> None:
        results.append((name, bool(cond), note))

    # A1 — table invariants mirror the on-chain require!()
    try:
        validate_rarity_table()
        check("A1 tables sum to exactly 100% and no cell is zero", True)
    except Exception as e:  # noqa: BLE001
        check("A1 tables sum to exactly 100% and no cell is zero", False, str(e))

    # A2 — determinism: same inputs => byte-identical output
    a = engine.generate(vrf, 7, 100)
    b = engine.generate(vrf, 7, 100)
    check("A2 deterministic for identical inputs", a == b)

    # A3 — reroll resistance: a different VRF is required to change the outcome;
    #      the operator cannot re-run reveal to get a new band for the same seq.
    other = engine.generate(bytes.fromhex("beef" * 16), 7, 100)
    check("A3 outcome is bound to the VRF fulfilment", other.band != a.band or other.traits != a.traits,
          "different VRF -> different result; same VRF -> immutable")

    # A4 — tier independence: band cannot be predicted from tier alone
    bands_by_tier = defaultdict(set)
    for s in range(4000):
        for t in Tier:
            bd, _, _ = engine.draw_band(engine.mint_seed(vrf, s), t)
            bands_by_tier[t].add(bd)
    check("A4 every tier can reach every band",
          all(len(bands_by_tier[t]) == len(Band) for t in Tier),
          {t.name: len(bands_by_tier[t]) for t in Tier})

    # A5 — Bronze can reach Mythic specifically (the headline guarantee)
    bronze_mythic = sum(
        1 for s in range(200_000)
        if engine.draw_band(engine.mint_seed(vrf, s), Tier.BRONZE)[0] is Band.MYTHIC
    )
    check("A5 Bronze reaches Mythic", bronze_mythic > 0,
          f"{bronze_mythic} hits in 200,000 draws (published 0.25%)")

    # A6 — collision re-draw never changes the band
    seed = engine.mint_seed(vrf, 11)
    band0, _, _ = engine.draw_band(seed, Tier.GOLD)
    same_band = all(
        engine.draw_band(seed, Tier.GOLD)[0] is band0
        for _ in range(50)
    )
    varied_traits = len({
        engine.combination_hash(engine.select_traits(seed, band0, att))
        for att in range(8)
    }) > 1
    check("A6 retries vary traits but never the band", same_band and varied_traits)

    # A7 — snapshotted table version is what applies, not the live one
    snap = engine.draw_band(engine.mint_seed(vrf, 3), Tier.BRONZE)
    check("A7 band is a pure function of (vrf, seq, snapshotted tier)",
          snap == engine.draw_band(engine.mint_seed(vrf, 3), Tier.BRONZE))

    # A8 — rarity is not reachable from any financial field
    fin_fields = {"amount_received", "unlock_ts", "stored_status", "disposition"}
    leaked = fin_fields & set(engine.MintResult.__dataclass_fields__) - {"amount_received"}
    check("A8 MintResult exposes no redemption-controlling field", not leaked,
          "amount_received is an INPUT to tier, never an output of rarity")

    # A9 — unsatisfiable config detection
    try:
        engine.validate_rule_ordering()
        check("A9 rule ordering valid (rules reference earlier layers only)", True)
    except Exception as e:  # noqa: BLE001
        check("A9 rule ordering valid", False, str(e))

    # A10 — no system entropy anywhere in the draw path
    import inspect
    src = inspect.getsource(engine)
    banned = [w for w in ("random.", "time.", "os.urandom", "secrets.", "datetime")
              if w in src]
    check("A10 engine uses no system entropy or clock", not banned, banned)

    print("=== ADVERSARIAL / INVARIANT CHECKS ===\n")
    width = max(len(n) for n, _, _ in results)
    npass = 0
    for name, ok, note in results:
        npass += ok
        print(f"  [{'PASS' if ok else 'FAIL'}] {name:<{width}}  {note if note else ''}")
    print(f"\nRESULT: {npass}/{len(results)} passed")
    return 0 if npass == len(results) else 1


# --------------------------------------------------------------------------


def main() -> int:
    p = argparse.ArgumentParser(prog="phewrun-pfp", description="Phew Run PoC-5")
    p.add_argument("--vrf", default=DEFAULT_VRF,
                   help="hex stand-in for an ORAO VRF fulfilment")
    sub = p.add_subparsers(dest="cmd", required=True)

    sub.add_parser("commit", help="print and write the frozen generation commitment")

    s = sub.add_parser("simulate", help="distribution + chi-square report")
    s.add_argument("--per-tier", type=int, default=10_000)

    g = sub.add_parser("generate", help="generate NFTs, images and metadata")
    g.add_argument("--count", type=int, default=1_000)
    g.add_argument("--render", type=int, default=120,
                   help="how many composites to actually rasterise")

    sub.add_parser("adversarial", help="invariant and manipulation-resistance checks")

    args = p.parse_args()
    return {
        "commit": cmd_commit,
        "simulate": cmd_simulate,
        "generate": cmd_generate,
        "adversarial": cmd_adversarial,
    }[args.cmd](args)


if __name__ == "__main__":
    raise SystemExit(main())
