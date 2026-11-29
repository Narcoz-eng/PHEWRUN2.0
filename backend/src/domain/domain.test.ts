/**
 * Domain tests.
 *
 * The state tests map 1:1 onto the redemption matrix T1–T18 in the master
 * blueprint §G.6. They are the backend mirror of the on-chain invariants; if
 * one of these fails, the UI is capable of lying about whether a user can
 * reach their money.
 */

import { describe, it } from 'node:test';
import assert from 'node:assert/strict';

import {
  assertStatusTransition,
  assertTermsUnchanged,
  isRedeemable,
  isTransferable,
  isVaultNft,
  positionState,
  secondsToUnlock,
  viewOf,
} from './state.ts';
import {
  deviationBps,
  formatAmount,
  market,
  par,
  portfolioTotals,
  tierOf,
  valueInLamports,
  yieldToUnlock,
} from './money.ts';
import {
  advanceStreak,
  buildAward,
  diminishingMultiplierBps,
  durationMultiplier,
  isoWeekKey,
  levelForXp,
  levelProgress,
  lockBaseXp,
  REVEAL_XP,
  weeksBetween,
  xpForLevel,
} from './xp.ts';
import type { PositionLike } from './types.ts';

const NOW = 1_764_201_600; // 2025-11-27T00:00:00Z
const mk = (o: Partial<PositionLike> = {}): PositionLike => ({
  storedStatus: 'ACTIVE',
  unlockTs: NOW + 86_400,
  amountReceived: 1_000_000n,
  ...o,
});

/* ───────────────────────── state ───────────────────────── */

describe('positionState', () => {
  it('T1/T2 — zero or past maturity is UNLOCKED immediately', () => {
    assert.equal(positionState(mk({ unlockTs: NOW }), NOW), 'UNLOCKED');
    assert.equal(positionState(mk({ unlockTs: NOW - 1 }), NOW), 'UNLOCKED');
    assert.equal(positionState(mk({ unlockTs: 0 }), NOW), 'UNLOCKED');
  });

  it('T3 — future maturity is ACTIVE_LOCKED', () => {
    assert.equal(positionState(mk({ unlockTs: NOW + 1 }), NOW), 'ACTIVE_LOCKED');
  });

  it('the boundary is inclusive: unlock_ts == now is redeemable', () => {
    const p = mk({ unlockTs: NOW });
    assert.equal(isRedeemable(p, NOW), true);
    assert.equal(isRedeemable(p, NOW - 1), false);
  });

  it('T8 — REDEEMED is terminal regardless of the clock', () => {
    const p = mk({ storedStatus: 'REDEEMED', unlockTs: NOW - 99_999 });
    assert.equal(positionState(p, NOW), 'REDEEMED');
    assert.equal(positionState(p, NOW + 10 ** 9), 'REDEEMED');
    assert.equal(isRedeemable(p, NOW), false);
  });

  it('state is a pure function of (storedStatus, unlockTs, now) and nothing else', () => {
    // No pause flag, no admin field, no config — invariant I9 made structural.
    const p = mk({ unlockTs: NOW - 1 });
    for (const now of [NOW, NOW + 1, NOW + 10 ** 6]) {
      assert.equal(positionState(p, now), 'UNLOCKED');
    }
  });

  it('secondsToUnlock never goes negative', () => {
    assert.equal(secondsToUnlock(mk({ unlockTs: NOW - 500 }), NOW), 0);
    assert.equal(secondsToUnlock(mk({ unlockTs: NOW + 500 }), NOW), 500);
  });
});

describe('transferability is independent of redeemability', () => {
  it('T4/T5 — a locked position is transferable but not redeemable', () => {
    const v = viewOf(mk({ unlockTs: NOW + 86_400 }), NOW);
    assert.equal(v.transferable, true);
    assert.equal(v.redeemable, false);
    assert.equal(v.state, 'ACTIVE_LOCKED');
  });

  it('T6 — an unlocked position is both', () => {
    const v = viewOf(mk({ unlockTs: NOW - 1 }), NOW);
    assert.equal(v.transferable, true);
    assert.equal(v.redeemable, true);
  });

  it('a burned asset is not transferable, but that is an NFT fact not a lock fact', () => {
    assert.equal(isTransferable({ burned: true }), false);
    assert.equal(viewOf(mk({ unlockTs: NOW - 1 }), NOW, { burned: true }).redeemable, true);
  });
});

describe('indexer guards mirror the Postgres triggers', () => {
  it('D2 — REDEEMED -> ACTIVE is rejected', () => {
    assert.throws(() => assertStatusTransition('REDEEMED', 'ACTIVE', 'PDA1'), /D2 violation/);
    assert.doesNotThrow(() => assertStatusTransition('ACTIVE', 'REDEEMED', 'PDA1'));
    assert.doesNotThrow(() => assertStatusTransition('ACTIVE', 'ACTIVE', 'PDA1'));
  });

  it('D4 — rewriting a maturity date throws rather than corrupting the record', () => {
    assert.throws(
      () => assertTermsUnchanged({ unlockTs: 100 }, { unlockTs: 200 }, 'PDA1'),
      /D4 violation: immutable field 'unlockTs'/,
    );
    assert.throws(
      () => assertTermsUnchanged({ amountReceived: 5n }, { amountReceived: 6n }, 'PDA1'),
      /amountReceived/,
    );
    assert.doesNotThrow(
      () => assertTermsUnchanged({ unlockTs: 100 }, { unlockTs: 100 }, 'PDA1'),
    );
  });

  it('a transfer changes owner without touching terms', () => {
    const before = { owner: 'A', unlockTs: 100, amountReceived: 5n };
    const after = { owner: 'B', unlockTs: 100, amountReceived: 5n };
    assert.doesNotThrow(() => assertTermsUnchanged(before, after, 'PDA1'));
  });
});

describe('zero-duration Vault NFTs', () => {
  it('are a supported product, redeemable at creation', () => {
    const created = NOW;
    const p = mk({ unlockTs: created });
    assert.equal(isVaultNft(p, created), true);
    assert.equal(isRedeemable(p, created), true);
  });
});

/* ───────────────────────── money ───────────────────────── */

describe('par and market', () => {
  it('par is amount_received, not amount sent', () => {
    assert.equal(par(mk({ amountReceived: 12_437_500_000n })), 12_437_500_000n);
  });

  it('market is null unless a listing is OPEN', () => {
    assert.equal(market(null), null);
    assert.equal(market({ priceLamports: 5n, status: 'SOLD' }), null);
    assert.equal(market({ priceLamports: 5n, status: 'OPEN' }), 5n);
  });

  it('deviation is null when unlisted — never 0', () => {
    // 0 would imply "trading exactly at par", a different and false claim.
    assert.equal(deviationBps(null, 100n), null);
    assert.equal(deviationBps(100n, null), null);
    assert.equal(deviationBps(100n, 0n), null);
  });

  it('deviation sign and magnitude', () => {
    assert.equal(deviationBps(94n, 100n), -600);   // 6% discount
    assert.equal(deviationBps(106n, 100n), 600);   // 6% premium
    assert.equal(deviationBps(100n, 100n), 0);
  });

  it('handles u64-scale values without precision loss', () => {
    const parL = 18_402_100_000_000n;
    const mktL = 19_240_000_000_000n;
    assert.equal(deviationBps(mktL, parL), 455);
  });
});

describe('yieldToUnlock', () => {
  it('is null at or above par — a loss is not a yield', () => {
    assert.equal(yieldToUnlock(100n, 100n, 86_400), null);
    assert.equal(yieldToUnlock(110n, 100n, 86_400), null);
  });

  it('is Infinity for a matured position below par (instant arbitrage)', () => {
    assert.equal(yieldToUnlock(94n, 100n, 0), Number.POSITIVE_INFINITY);
  });

  it('annualises a discount correctly', () => {
    // 0.94 -> 1.00 over 90 days ≈ 27.5% annualised
    const y = yieldToUnlock(94n, 100n, 90 * 86_400)!;
    assert.ok(y > 0.26 && y < 0.29, `got ${y}`);
  });

  it('a longer horizon yields less for the same discount', () => {
    const short = yieldToUnlock(90n, 100n, 30 * 86_400)!;
    const long = yieldToUnlock(90n, 100n, 365 * 86_400)!;
    assert.ok(short > long);
  });
});

describe('tierOf', () => {
  const T = [0n, 1_000n, 10_000n, 100_000n];
  it('assigns the highest threshold met', () => {
    assert.equal(tierOf(0n, T), 'BRONZE');
    assert.equal(tierOf(999n, T), 'BRONZE');
    assert.equal(tierOf(1_000n, T), 'SILVER');
    assert.equal(tierOf(9_999n, T), 'SILVER');
    assert.equal(tierOf(10_000n, T), 'GOLD');
    assert.equal(tierOf(100_000n, T), 'DIAMOND');
    assert.equal(tierOf(10n ** 18n, T), 'DIAMOND');
  });
  it('rejects a malformed threshold list rather than guessing', () => {
    assert.throws(() => tierOf(1n, [0n, 1n]), /must have 4 entries/);
  });
});

describe('valueInLamports and formatting', () => {
  it('scales by decimals using integer maths', () => {
    // 1.25e12 base units at 5 decimals = 12,500,000 whole tokens.
    // At 1,000 lamports per whole token that is 1.25e10 lamports.
    assert.equal(valueInLamports(1_250_000_000_000n, 5, 1000n), 12_500_000_000n);
    // truncation is toward zero and never rounds a balance up
    assert.equal(valueInLamports(1n, 9, 1n), 0n);
  });
  it('formats without floating point', () => {
    assert.equal(formatAmount(1_250_000_000_000n, 5), '12,500,000');
    assert.equal(formatAmount(420_050n, 2), '4,200.5');
    assert.equal(formatAmount(1n, 9), '0');
  });
});

describe('portfolioTotals', () => {
  it('reports par and market separately and never sums them', () => {
    const t = portfolioTotals([
      { parLamports: 100n, marketLamports: 94n, redeemable: false },
      { parLamports: 200n, marketLamports: null, redeemable: true },
    ]);
    assert.equal(t.parLamports, 300n);
    assert.equal(t.marketLamports, 94n);          // unlisted contributes nothing
    assert.equal(t.redeemableParLamports, 200n);
    assert.equal(t.redeemableCount, 1);
    assert.ok(!('total' in t));                   // no combined figure exists
  });

  it('does not substitute par as a market estimate for unlisted positions', () => {
    const t = portfolioTotals([{ parLamports: 500n, marketLamports: null, redeemable: false }]);
    assert.equal(t.marketLamports, 0n);
  });
});

/* ───────────────────────── gamification ───────────────────────── */

describe('XP rewards the full lifecycle, including the exit', () => {
  it('redeeming awards XP — leaving is never penalised', () => {
    const a = buildAward('redeemed', 250, 0);
    assert.ok(a.awardedXp > 0);
  });

  it('a rarity pull is never throttled', () => {
    const a = buildAward('reveal', REVEAL_XP.MYTHIC, 50);
    assert.equal(a.multiplierBps, 10_000);
    assert.equal(a.awardedXp, 3000);
  });

  it('diminishing returns throttle farming without restricting redemption', () => {
    assert.equal(diminishingMultiplierBps(0), 10_000);
    const tenth = diminishingMultiplierBps(9);
    assert.ok(tenth > 2800 && tenth < 3100, `got ${tenth}`);
    assert.ok(diminishingMultiplierBps(100) > 0); // never reaches zero
  });

  it('lock XP grows sub-linearly with size', () => {
    const small = lockBaseXp(100, 0);
    const large = lockBaseXp(10_000, 0);
    assert.ok(large < small * 100, 'a leaderboard must not be a pure rich list');
    assert.ok(large > small);
  });

  it('a zero-duration Vault NFT still earns the base reward', () => {
    assert.ok(lockBaseXp(100, 0) > 0);
    assert.equal(durationMultiplier(0), 1);
    assert.ok(durationMultiplier(365 * 86_400) > 1);
  });
});

describe('levels', () => {
  it('round-trip between xp and level is consistent', () => {
    for (const lvl of [1, 2, 5, 7, 12, 20, 50]) {
      const xp = xpForLevel(lvl);
      assert.equal(levelForXp(xp), lvl, `level ${lvl} at ${xp} xp`);
      assert.equal(levelForXp(xp - 1), lvl - 1 || 1);
    }
  });
  it('matches the published curve', () => {
    assert.equal(xpForLevel(2), 250);
    assert.equal(xpForLevel(7), 9_000);
    assert.equal(xpForLevel(20), 90_250);
  });

  it('is strictly increasing so a level can never be lost', () => {
    for (let n = 2; n < 60; n++) {
      assert.ok(xpForLevel(n) > xpForLevel(n - 1), `level ${n}`);
    }
  });
  it('progress is bounded 0..1', () => {
    const p = levelProgress(5000);
    assert.ok(p.fraction >= 0 && p.fraction <= 1);
    assert.ok(p.into < p.needed);
  });
});

describe('activity streaks', () => {
  const base = { streakWeeks: 3, longestStreakWeeks: 5, lastActiveWeek: 202_548 };

  it('consecutive weeks extend the streak', () => {
    const r = advanceStreak(base, 202_549);
    assert.equal(r.streakWeeks, 4);
    assert.equal(r.longestStreakWeeks, 5);
  });

  it('the same week is idempotent', () => {
    assert.equal(advanceStreak(base, 202_548).streakWeeks, 3);
  });

  it('a gap resets to 1, and this week still counts', () => {
    assert.equal(advanceStreak(base, 202_551).streakWeeks, 1);
  });

  it('a new personal best is recorded', () => {
    const r = advanceStreak({ ...base, streakWeeks: 5 }, 202_549);
    assert.equal(r.longestStreakWeeks, 6);
  });

  it('crosses a year boundary without resetting', () => {
    assert.equal(weeksBetween(202_552, 202_601), 1);
    const r = advanceStreak({ streakWeeks: 9, longestStreakWeeks: 9, lastActiveWeek: 202_552 }, 202_601);
    assert.equal(r.streakWeeks, 10);
  });

  it('isoWeekKey is monotonic within a year', () => {
    const a = isoWeekKey(new Date('2026-01-15T00:00:00Z'));
    const b = isoWeekKey(new Date('2026-06-15T00:00:00Z'));
    assert.ok(b > a);
  });

  it('NOTHING a user does to their positions can break a streak', () => {
    // Only inactivity does. Redeeming is activity, so it extends.
    const r = advanceStreak(base, 202_549);
    assert.ok(r.streakWeeks > base.streakWeeks);
  });
});
