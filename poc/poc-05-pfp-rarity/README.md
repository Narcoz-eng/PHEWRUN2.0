# PoC-5 — PFP Engine, Value-Weighted Rarity, Randomness

Isolated proof of concept for the Phew Run PFP Collection Engine.
Validates blueprint §D.1, §D.3, §D.5, §D.6. Results:
[`docs/phase-1/06-pfp-engine-validation.md`](../../docs/phase-1/06-pfp-engine-validation.md).

**Status: PASS**, with limitations listed in the results document.

## Requirements

| | Pinned version used |
|---|---|
| Python | 3.13.1 |
| Pillow | 12.2.0 |
| numpy | 2.2.2 |
| scipy | 1.15.1 |

```
pip install -r requirements.txt
```

No Solana toolchain needed — this PoC is deliberately chain-free.

## Run

```bash
cd poc/poc-05-pfp-rarity

python -m phewrun_pfp.cli commit                      # frozen commitment + exact combination count
python -m phewrun_pfp.cli simulate --per-tier 40000   # distribution + chi-square per tier
python -m phewrun_pfp.cli generate --count 1200 --render 200
python -m phewrun_pfp.cli adversarial                 # 10 invariant / manipulation checks
```

All commands exit non-zero on failure, so they drop straight into CI.
Output lands in `out/` (git-ignored): `commitment.json`, `distribution.json`,
`layers/`, `images/`, `metadata/`.

## Determinism

Output is a pure function of `(--vrf, seq, amount_received)` plus the frozen config.
Same inputs → byte-identical results on any machine. There is **no** use of
`random`, `time`, `os.urandom`, `secrets`, or `datetime` anywhere in the draw
path; check A10 scans the source to keep it that way.

`--vrf` is a hex **stand-in** for an ORAO VRF fulfilment. Integrating live ORAO
is a separate, unstarted PoC.

## Layout

| File | Role |
|---|---|
| `phewrun_pfp/config.py` | The committed config: tiers, rarity tables (integer bps), trait library, compatibility rules, commitment hashes |
| `phewrun_pfp/engine.py` | HMAC DRBG with domain separation, band CDF draw, weighted trait selection, duplicate handling, exact valid-combination counting |
| `phewrun_pfp/art.py` | Layer rendering and composition (**placeholder geometric art — not production**) |
| `phewrun_pfp/cli.py` | The four commands above |

## What this proves

- The published per-tier probability tables are reproduced exactly (χ² p > 0.17, all tiers).
- Every tier reaches every band; **Bronze drew Mythic 497 times in 200,000** at a published 0.25 %.
- Constraints remove 49 % of the nominal combination space — 13,903,200 valid, not 27,216,000.
- Marginal image cost is **$0.000000213**, ~94,000× cheaper than AI-per-NFT.
- Collision re-draws vary traits only; the rarity band is immutable once drawn.

## What this does NOT prove

- Anything on-chain. No Anchor program exists yet.
- Live ORAO VRF behaviour.
- Production artwork, or scaling past 54 traits / 512 px.

## Scope warning

`art.py` generates **procedural geometric placeholders**. They exist to prove the
composition pipeline and measure cost. They are not, and do not claim to be, the
Phew Run visual identity.
