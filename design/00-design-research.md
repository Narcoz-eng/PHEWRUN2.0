# Design Research — references, and the gap Phew Run can own

**Date:** 2026-11-27 · Inputs: Magic Eden help docs + reviews, pump.fun reviews and teardowns, Tensor product descriptions.
**Access note:** `magiceden.io` returns **HTTP 403** to automated fetches, so its structure here is reconstructed from Magic Eden's own help documentation and current reviews rather than from live DOM inspection. Treat the ME structural claims as **well-sourced but second-hand**. pump.fun and Tensor likewise.

---

## 1. What the references actually do

### Magic Eden
- Collection page splits into two tabs: **Items** and **Activity**. Activity lists every on-chain event — listings, sales, delistings, offers placed, offers accepted.
- **Left filter rail**: price and attribute/trait filters, visual trait filtering.
- **Grid ↔ table toggle.** The table view adds *delta from floor* and *top offer*; the card view adds last-sale.
- Header stats: floor, top offer, volume, sales, listed supply.
- Components (filters, activity) are **toggleable** — the user composes their own density.

**Works:** trait filtering is the real discovery engine. *Delta from floor* is the single most useful derived number they show.
**Doesn't:** Items/Activity as separate tabs splits "what exists" from "what's happening" — you lose the live pulse the moment you browse.

### pump.fun
- **Left sidebar**: Home, Live, Support, Chat, Terminal.
- **Live feed of newly created tokens** as the primary surface, plus filter tabs — *Movers, Mayhem, Live, New, Market cap*.
- Token page fuses chart, **bonding-curve progress**, holders, trades, comments, socials in one view.

**Works:** the feed *is* the product. Velocity creates urgency. Bonding-curve progress is a brilliant single-glance primitive — one bar answers "how far along is this."
**Doesn't:** almost no persistent state. Nothing rewards returning to a position you already hold; it's pure flow.

### Tensor
- **Pro View** toggle unlocking depth charts, order books, real-time feeds.
- Candlesticks, volume histograms, **listing depth**, bulk transactions, configurable rarity algorithm, slippage, "degen mode".

**Works:** one explicit toggle between casual and pro, same product underneath. Listing-depth visualisation is the best pro primitive in Solana NFT.
**Doesn't:** Pro View is visually a different application. The seam shows.

---

## 2. The shared template — and why my first three concepts failed

Strip the branding from all three and you get the same skeleton:

```
[ top nav ] [ left filter rail ] [ grid of cards ] [ activity tab ]
```

My previous Concepts A, B and C were three paint jobs on that skeleton. The client was right to reject them. Changing palette, radius and type does not change *what the interface is*.

**To be a new category the structure has to change, not the styling.**

---

## 3. The gap: nobody in NFT renders TIME or PAR

Two facts about Phew Run that no reference product has to deal with:

**1 · Every position has a maturity.** A Phew Run NFT is not a perpetual collectible — it matures on a fixed date that can never move. ME, pump.fun and Tensor have no concept of maturity, so none of them render time as anything but a timestamp column. Fixed-income desks have had the *maturity ladder* for fifty years. Nobody in Solana NFT has drawn one.

**2 · Every position has an intrinsic value — par.** An ordinary NFT is worth whatever someone pays. A Phew Run NFT redeems for a known quantity of a known token on a known date. That is a **par value**, and it means the market price can sit at a **premium or a discount to par**.

This is the single most important realisation in this document:

> **A Phew Run token-lock NFT is a zero-coupon bearer bond with collectible artwork attached.
> A CLMM LP-lock NFT is a coupon-bearing one.**

That unlocks derived numbers no NFT marketplace can compute, because no other NFT has intrinsic value:

| Primitive | Degen reading | Professional reading |
|---|---|---|
| **Discount to par** | "this redeems for more than it costs — free money" | mispricing, arbitrage |
| **Yield to unlock (YTU)** | "locks up 90 days, pays 12%" | annualised return on a fixed-maturity instrument |
| **Days to maturity** | "countdown" | duration / ladder position |
| **Coupon** (CLMM only) | "it pays you while you hold" | fee yield |
| **Rarity premium** | "people pay extra for Mythic" | the component of price *not* explained by par |

**One number serves both audiences.** A degen sees "buy at 0.94, redeem 1.00." A trader sees "24.3% annualised, 90-day duration, Diamond tier." Identical data, two readings — which is exactly the brief's requirement to serve both without either feeling like a guest.

That is the product's own idea, derived from what Phew Run *is* rather than borrowed from what marketplaces look like.

---

## 4. Rules carried into the three directions

- **Never invent liquidity.** Floor, last sale and depth only render where listings genuinely exist; otherwise the UI says *no listings* rather than drawing an empty chart.
- **Par ≠ market.** Principal and market price are visually distinct at all times and never summed into one "value" figure.
- **Time is spatial, not a column.** Every direction renders maturity as position, length or arc — never only as a date string.
- **Colour is semantic before it is decorative.** Mint = discount/unlocked/success. Rose = premium/failure. Amber = locked/pending. Rarity uses a *separate, desaturated* ramp so it can never be mistaken for a financial signal.
- **Motion reports state changes only.** A position changing state animates. Nothing else does. `prefers-reduced-motion` disables all of it.
- **No decorative hero.** Function appears above the fold on every screen including the landing page.

---

## 5. What each direction tests

| | Organising idea | Structural break from the template |
|---|---|---|
| **A · The Tape** | The application *is* a live event stream; rows expand in place | No card grid and no pages at all |
| **B · The Ladder** | Maturity is the primary spatial axis | Time replaces the filter rail as the navigation model |
| **C · PAR** | One object, two faces; plotted by discount × maturity | Collapses "marketplace" and "portfolio" into a single object model |

Sources: [Magic Eden collection experience](https://help.magiceden.io/en/articles/8264557-welcome-to-the-new-magic-eden-collection-experience) · [Magic Eden guide](https://madeonsol.com/blog/how-to-use-magic-eden-solana) · [pump.fun review](https://tokenmetrics.com/blog/pump-fun-social-trading-review/) · [pump.fun guide](https://solanatradingbots.com/pump-fun-how-does-it-work/) · [Tensor pro tooling](https://www.solyzer.ai/articles/what-is-tensor-trade-advanced-nft-trading-tools-on-solana) · [Tensor overview](https://plisio.net/nft/tensor-nft)
