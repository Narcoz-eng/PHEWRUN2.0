# 04a · Gamification (V1), Social (later), Multichain (later)

Addendum to [04 · Database schema](04-database-schema.md). Three features at three different horizons, documented together because each one needs schema seams now.

---

## 1. The trap in gamifying a custody protocol

Gamification normally rewards **retention**. Phew Run's central promise is that you can **leave whenever your position is unlocked** — Rule 2, instant redemption, no waiting period, no admin gate.

So the obvious design is actively harmful:

> ❌ "Hold for 30 days to keep your streak" · "Redeeming resets your multiplier" · "Leaderboard ranks by current TVL"

Each of those makes redeeming *cost something*. That is soft coercion against the exact right the protocol exists to guarantee, and it falls hardest on the users with the most at stake. We would be building a retention mechanic that quietly argues with our own marketing.

**The inversion that fixes it: reward the full lifecycle, including the exit.**

| Rule | Consequence |
|---|---|
| **XP is cumulative and never decays, never resets, and is never lost** | Nothing you do can take progress away |
| **Redeeming awards XP** | Exiting is a rewarded action, not a penalty |
| **Streaks count weeks of activity, not weeks of holding** | You keep a streak by using the product, not by being unable to leave |
| **Leaderboards rank lifetime totals, not current holdings** | Redeeming never drops your rank |
| **No mechanic may reference "still locked" as a qualifying condition** | Enforced in code review and by the CI grep below |

```
# CI guard — gamification may not read lock state as a reward condition
grep -rn "storedStatus\|unlockTs\|positionState" src/modules/gamification/ \
  && echo "FAIL: gamification must not condition rewards on lock state" && exit 1
```

With that in place the layer is pure upside: it makes the product fun without making it sticky in the dishonest sense.

---

## 2. Anti-sybil, and why XP is credited late

The obvious exploit: mint a zero-duration Vault NFT, redeem it immediately, repeat. That already exists as risk **R15** for collection spam; adding XP gives it a second payoff.

Three defences, none of which restrict redemption:

**1 · XP from a lock is credited at redemption or maturity, never at creation.** A lock-and-dump loop therefore earns the same XP as a single honest lock of the same size — it just pays the creation fee more times. The exploit becomes strictly unprofitable rather than merely discouraged.

**2 · Per-wallet diminishing returns within a rolling window.**

```
effective_xp = base_xp × (1 / (1 + 0.25 × prior_awards_7d))
```

The tenth lock in a week is worth ~29 % of the first. Honest users never notice; farmers hit a wall fast.

**3 · Economic floor.** Each loop costs the creation fee plus ~0.0049 SOL of unrecoverable rent and Core protocol fee. XP per SOL spent is capped by construction.

Deliberately **not** used: minimum holding periods, redemption cooldowns, or any rate limit on redeeming. All three would violate Rule 2, and none is necessary.

---

## 3. XP schedule

| Action | Base XP | Credited |
|---|---|---|
| Lock created | `sqrt(par_usd) × duration_multiplier` | **at redemption or maturity** |
| Position redeemed | 250 | on redemption |
| Coupon claimed | `50 + sqrt(claim_usd)` | on claim |
| Sale (either side) | `sqrt(price_usd) × 2` | on settlement |
| First lock in a collection | 500, once per collection | at maturity |
| Rarity pulled | Common 0 · Rare 50 · Epic 200 · Legendary 800 · Mythic 3000 | on reveal |

`duration_multiplier = 1 + ln(1 + days/90)`. Longer commitments earn more, but a zero-duration Vault NFT still earns the base — it is a legitimate product, not a loophole.

Levels follow `xp_required(n) = 250 × (n−1)²` — L2 = 250, L5 = 4,000, L7 = 9,000, L10 = 20,250, L20 = 90,250. Early levels arrive quickly so a first-time user sees progress immediately; the quadratic keeps later levels meaningful without becoming unreachable. *(Corrected from an earlier `1000 × n^1.6` draft, which put level 7 at 22,499 — caught by the round-trip test, not by review.)* Levels unlock cosmetics only: profile frames, badge slots, leaderboard flair. **No level ever grants a fee discount, better rarity odds, or priority access** — rarity must stay a published, tier-only function (blueprint §D.6), and fee tiers would reintroduce the whale-advantage problem the compressed odds table was designed to avoid.

---

## 4. Schema — gamification (ships in V1)

```sql
-- Append-only ledger. The audit trail for every point awarded.
CREATE TABLE xp_events (
  id              BIGSERIAL PRIMARY KEY,
  wallet          pubkey NOT NULL REFERENCES wallets(address),
  kind            TEXT   NOT NULL,              -- 'lock_matured' | 'redeemed' | 'coupon' | 'trade' | 'reveal' | 'first_in_collection'
  base_xp         INTEGER NOT NULL CHECK (base_xp >= 0),
  multiplier_bps  INTEGER NOT NULL DEFAULT 10000,
  awarded_xp      INTEGER NOT NULL CHECK (awarded_xp >= 0),
  position_pda    pubkey REFERENCES positions(position_pda),
  asset           pubkey,
  signature       sig,
  slot            BIGINT,
  created_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
  -- idempotency: one award per (wallet, kind, source)
  UNIQUE (wallet, kind, signature, position_pda)
);
CREATE INDEX xp_events_wallet_time ON xp_events (wallet, created_at DESC);
CREATE RULE xp_no_update AS ON UPDATE TO xp_events DO INSTEAD NOTHING;
CREATE RULE xp_no_delete AS ON DELETE TO xp_events DO INSTEAD NOTHING;

-- Materialised rollup. Leaderboard source. Rebuildable from xp_events alone.
CREATE TABLE wallet_stats (
  wallet                 pubkey PRIMARY KEY REFERENCES wallets(address),
  xp_total               BIGINT NOT NULL DEFAULT 0,
  level                  SMALLINT NOT NULL DEFAULT 1,

  -- lifetime, monotonic: redeeming never reduces these
  lifetime_par_locked    NUMERIC(39,0) NOT NULL DEFAULT 0,
  lifetime_volume_lamports BIGINT NOT NULL DEFAULT 0,
  positions_created      INTEGER NOT NULL DEFAULT 0,
  positions_redeemed     INTEGER NOT NULL DEFAULT 0,
  coupons_claimed        INTEGER NOT NULL DEFAULT 0,
  best_rarity            rarity_band,
  mythics_pulled         INTEGER NOT NULL DEFAULT 0,

  -- activity streak, in ISO weeks. Not a holding streak.
  streak_weeks           INTEGER NOT NULL DEFAULT 0,
  longest_streak_weeks   INTEGER NOT NULL DEFAULT 0,
  last_active_week       INTEGER,                  -- yyyyww

  awards_7d              INTEGER NOT NULL DEFAULT 0,   -- diminishing-returns counter
  awards_7d_reset_at     TIMESTAMPTZ,
  updated_at             TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX ws_xp     ON wallet_stats (xp_total DESC);
CREATE INDEX ws_par    ON wallet_stats (lifetime_par_locked DESC);
CREATE INDEX ws_volume ON wallet_stats (lifetime_volume_lamports DESC);
CREATE INDEX ws_streak ON wallet_stats (streak_weeks DESC);
```

Every counter above is **monotonic**. There is no column that can go down when a user redeems — which makes the Rule-2 guarantee structural rather than a policy we have to remember.

```sql
-- Frozen ranks so positions don't shuffle while a user reads the page.
CREATE TABLE leaderboard_snapshots (
  id          BIGSERIAL PRIMARY KEY,
  board       TEXT NOT NULL,            -- 'xp' | 'par_locked' | 'volume' | 'streak'
  period      TEXT NOT NULL,            -- '24h' | '7d' | 'all'
  captured_at TIMESTAMPTZ NOT NULL DEFAULT now(),
  entries     JSONB NOT NULL,           -- [{rank, wallet, handle, value, level, avatar_asset}]
  UNIQUE (board, period, captured_at)
);
CREATE INDEX lb_latest ON leaderboard_snapshots (board, period, captured_at DESC);

CREATE TABLE achievements (
  id           TEXT PRIMARY KEY,
  name         TEXT NOT NULL,
  description  TEXT NOT NULL,
  icon         TEXT NOT NULL,
  criteria     JSONB NOT NULL,
  xp_reward    INTEGER NOT NULL DEFAULT 0,
  secret       BOOLEAN NOT NULL DEFAULT false,
  active       BOOLEAN NOT NULL DEFAULT true
);

CREATE TABLE wallet_achievements (
  wallet         pubkey NOT NULL REFERENCES wallets(address),
  achievement_id TEXT   NOT NULL REFERENCES achievements(id),
  earned_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
  signature      sig,
  PRIMARY KEY (wallet, achievement_id)
);
```

Leaderboards are **snapshotted every 5 minutes**, not computed per request. A top-100 board is one `jsonb` read; ranking 500 k wallets live on every page view is not a thing we will do.

**Rebuildability.** `wallet_stats` is derived entirely from `xp_events` + `chain_events`, both of which are derived from the chain. A corrupted rollup is a `TRUNCATE` and a replay, same as everything else in this system.

---

## 5. Social layer — seams now, build later

Not in V1. The cost of the seams is three nullable columns and one unused table; the cost of retrofitting identity into a live system is a migration against every row.

```sql
ALTER TABLE wallets
  ADD COLUMN handle        TEXT UNIQUE,                     -- claimed, case-insensitive
  ADD COLUMN display_name  TEXT,
  ADD COLUMN bio           TEXT CHECK (length(bio) <= 280),
  ADD COLUMN avatar_asset  pubkey,                          -- an NFT they own
  ADD COLUMN banner_asset  pubkey,
  ADD COLUMN links         JSONB NOT NULL DEFAULT '{}',
  ADD COLUMN is_public     BOOLEAN NOT NULL DEFAULT false,  -- opt-in, default private
  ADD COLUMN verified_at   TIMESTAMPTZ;

CREATE UNIQUE INDEX wallets_handle_ci ON wallets (lower(handle)) WHERE handle IS NOT NULL;

-- created in V1, written in V2
CREATE TABLE follows (
  follower   pubkey NOT NULL REFERENCES wallets(address),
  followee   pubkey NOT NULL REFERENCES wallets(address),
  created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
  PRIMARY KEY (follower, followee),
  CHECK (follower <> followee)
);
CREATE INDEX follows_followee ON follows (followee);
```

**`is_public` defaults to false.** A wallet address is a complete financial history. Making portfolios public by default would expose holdings nobody consented to publish, and "we'll add a toggle later" is how that becomes an incident. Leaderboards show a wallet only if `is_public` is true; otherwise the entry renders as a truncated address with no profile link.

V2 adds: profile pages, follows, collection-scoped comments, shareable position cards. Each needs moderation and rate limiting, which is the real reason it is not V1 — social features are cheap to build and expensive to run.

---

## 6. Multichain — seam now, build much later

Phew Run is Solana-only and stays that way through V2. But `chain_id` costs 2 bytes per row now and a full-table rewrite later, so it goes in today.

```sql
CREATE TABLE chains (
  id          SMALLINT PRIMARY KEY,
  name        TEXT NOT NULL UNIQUE,
  kind        TEXT NOT NULL,        -- 'svm' | 'evm' | 'move'
  explorer    TEXT NOT NULL,
  active      BOOLEAN NOT NULL DEFAULT false
);
INSERT INTO chains VALUES (1,'solana-mainnet','svm','https://solscan.io',true);

ALTER TABLE collections   ADD COLUMN chain_id SMALLINT NOT NULL DEFAULT 1 REFERENCES chains(id);
ALTER TABLE positions     ADD COLUMN chain_id SMALLINT NOT NULL DEFAULT 1 REFERENCES chains(id);
ALTER TABLE nfts          ADD COLUMN chain_id SMALLINT NOT NULL DEFAULT 1 REFERENCES chains(id);
ALTER TABLE chain_events  ADD COLUMN chain_id SMALLINT NOT NULL DEFAULT 1;
ALTER TABLE trades        ADD COLUMN chain_id SMALLINT NOT NULL DEFAULT 1;
ALTER TABLE grid_items    ADD COLUMN chain_id SMALLINT NOT NULL DEFAULT 1;
```

**What this does and does not buy.** It means a second chain is additive rather than a rewrite. It does **not** mean the system is multichain-ready — the `pubkey` domain is base58-specific, the indexer decodes Anchor and Core, and the tx-builder emits Solana `VersionedTransaction`s. Those are the real work, and abstracting them speculatively now would add indirection to every hot path for a chain we have not committed to.

Honest statement of what remains: a `ChainAdapter` interface covering address codec, transaction building, event decoding, and account fetching; a second indexer implementation; and a cross-chain identity decision (one profile per wallet, or one profile linking several). All deferred, none blocked.

**Not in scope at any horizon currently planned:** bridging, cross-chain positions, or a position on one chain redeemable on another. Those are a different product with a materially different threat model.

---

## 7. Impact on the API

Additive only. No existing endpoint changes shape.

| Method | Route | Notes |
|---|---|---|
| `GET` | `/leaderboards/{board}?period=` | Served from the latest snapshot; `Cache-Control: 60s` |
| `GET` | `/wallets/{address}/stats` | XP, level, streak, lifetime totals, badges |
| `GET` | `/wallets/{address}/xp` | Paginated `xp_events` — the audit trail is public |
| `GET` | `/achievements` | Definitions; `secret: true` entries hidden until earned |
| `PATCH` | `/me/profile` | JWT. Handle, bio, avatar, **`is_public`**. V2. |

`GET /wallets/{address}/xp` being public matters: if we are going to rank people, the arithmetic behind the ranking should be checkable by anyone who wants to check it.
