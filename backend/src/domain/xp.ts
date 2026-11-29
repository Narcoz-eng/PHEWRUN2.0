/**
 * Gamification arithmetic. See docs/architecture/04a-gamification-social-multichain.md.
 *
 * THE CONSTRAINT THAT SHAPES THIS FILE:
 * Phew Run promises you can leave the moment your position unlocks. A reward
 * system that penalises leaving would quietly argue with that promise, so:
 *
 *   - XP is cumulative and is never lost, reduced, or expired.
 *   - Redeeming AWARDS XP. Exiting is rewarded, not punished.
 *   - Streaks count weeks of activity, not weeks of holding.
 *   - Nothing here may read lock state as a qualifying condition.
 *
 * That last rule is enforced by a CI grep over this directory.
 */

import type { RarityBand } from './types.ts';

export type XpKind =
  | 'lock_matured'        // credited at maturity/redemption, never at creation
  | 'redeemed'
  | 'coupon'
  | 'trade'
  | 'reveal'
  | 'first_in_collection'
  | 'achievement';

/** Rarity pull rewards. Cosmetic outcome, cosmetic reward. */
export const REVEAL_XP: Record<RarityBand, number> = {
  COMMON: 0,
  RARE: 50,
  EPIC: 200,
  LEGENDARY: 800,
  MYTHIC: 3000,
};

export const REDEEM_XP = 250;
export const FIRST_IN_COLLECTION_XP = 500;

/**
 * Longer commitments earn more, but a zero-duration Vault NFT still earns the
 * base. It is a legitimate product, not a loophole to be priced out.
 */
export function durationMultiplier(lockSeconds: number): number {
  const days = Math.max(0, lockSeconds) / 86_400;
  return 1 + Math.log(1 + days / 90);
}

/**
 * Base XP for a completed lock. Square-rooted so a 100x larger position earns
 * 10x the XP rather than 100x — a leaderboard that is purely a wealth ranking
 * is not a game, it is a rich list.
 */
export function lockBaseXp(parUsd: number, lockSeconds: number): number {
  if (!(parUsd > 0)) return 0;
  return Math.round(Math.sqrt(parUsd) * durationMultiplier(lockSeconds));
}

export function couponBaseXp(claimUsd: number): number {
  return Math.round(50 + Math.sqrt(Math.max(0, claimUsd)));
}

export function tradeBaseXp(priceUsd: number): number {
  return Math.round(Math.sqrt(Math.max(0, priceUsd)) * 2);
}

/**
 * Anti-sybil: diminishing returns within a rolling 7-day window.
 *
 *   effective = base / (1 + 0.25 * priorAwards7d)
 *
 * The 10th award in a week is worth ~29% of the first. Honest users never
 * notice; a mint-redeem farming loop hits a wall quickly. Crucially this
 * throttles REWARDS, never redemption itself — there is no cooldown, no
 * holding period, and no restriction on withdrawing at any point.
 */
export function diminishingMultiplierBps(priorAwards7d: number): number {
  const m = 1 / (1 + 0.25 * Math.max(0, priorAwards7d));
  return Math.round(m * 10_000);
}

export function applyMultiplier(baseXp: number, multiplierBps: number): number {
  return Math.round((baseXp * multiplierBps) / 10_000);
}

/**
 * xp_required(n) = 250 * (n-1)^2
 *
 * L2 = 250 · L5 = 4,000 · L7 = 9,000 · L10 = 20,250 · L20 = 90,250.
 * Early levels arrive quickly so a first-time user sees progress; the quadratic
 * keeps later levels meaningful without becoming unreachable.
 */
export function xpForLevel(level: number): number {
  if (level <= 1) return 0;
  return 250 * (level - 1) ** 2;
}

export function levelForXp(xpTotal: number): number {
  if (xpTotal < xpForLevel(2)) return 1;
  let lo = 1, hi = 200;
  while (lo < hi) {
    const mid = Math.ceil((lo + hi) / 2);
    if (xpForLevel(mid) <= xpTotal) lo = mid;
    else hi = mid - 1;
  }
  return lo;
}

export function levelProgress(xpTotal: number): {
  level: number; into: number; needed: number; fraction: number;
} {
  const level = levelForXp(xpTotal);
  const floor = xpForLevel(level);
  const next = xpForLevel(level + 1);
  const needed = next - floor;
  const into = xpTotal - floor;
  return { level, into, needed, fraction: needed > 0 ? into / needed : 1 };
}

/* ── streaks: weeks in which the wallet did ANYTHING ───────────────────── */

/** ISO-week key as yyyyww, so weeks are comparable integers. */
export function isoWeekKey(d: Date): number {
  const t = new Date(Date.UTC(d.getUTCFullYear(), d.getUTCMonth(), d.getUTCDate()));
  const day = t.getUTCDay() || 7;
  t.setUTCDate(t.getUTCDate() + 4 - day);
  const yearStart = new Date(Date.UTC(t.getUTCFullYear(), 0, 1));
  const week = Math.ceil(((t.getTime() - yearStart.getTime()) / 86_400_000 + 1) / 7);
  return t.getUTCFullYear() * 100 + week;
}

/**
 * ISO weeks in a year: 53 when 1 Jan is a Thursday, or when it is a leap year
 * and 1 Jan is a Wednesday. Otherwise 52.
 *
 * Getting this wrong silently breaks streaks across new year — the user did
 * nothing wrong and their streak resets, which is exactly the kind of bug that
 * erodes trust in a rewards system.
 */
export function isoWeeksInYear(year: number): number {
  const jan1 = new Date(Date.UTC(year, 0, 1)).getUTCDay(); // 0 = Sunday
  const isLeap = (year % 4 === 0 && year % 100 !== 0) || year % 400 === 0;
  return jan1 === 4 || (isLeap && jan1 === 3) ? 53 : 52;
}

/** Number of ISO weeks between two yyyyww keys. Handles year boundaries. */
export function weeksBetween(from: number, to: number): number {
  if (from === to) return 0;
  const yf = Math.floor(from / 100), wf = from % 100;
  const yt = Math.floor(to / 100), wt = to % 100;
  if (yf === yt) return wt - wf;

  let weeks = isoWeeksInYear(yf) - wf;         // remaining weeks in the start year
  for (let y = yf + 1; y < yt; y++) weeks += isoWeeksInYear(y);
  return weeks + wt;
}

/**
 * Advance an activity streak.
 *
 * Same week  → unchanged.
 * Next week  → +1.
 * A gap      → reset to 1 (this week still counts).
 *
 * Note what cannot break a streak: redeeming, selling, or holding nothing.
 * Only inactivity does.
 */
export function advanceStreak(
  current: { streakWeeks: number; longestStreakWeeks: number; lastActiveWeek: number | null },
  thisWeek: number,
): { streakWeeks: number; longestStreakWeeks: number; lastActiveWeek: number } {
  const { lastActiveWeek } = current;
  let streak: number;
  if (lastActiveWeek === null) streak = 1;
  else if (lastActiveWeek === thisWeek) streak = current.streakWeeks || 1;
  else if (weeksBetween(lastActiveWeek, thisWeek) === 1) streak = current.streakWeeks + 1;
  else streak = 1;

  return {
    streakWeeks: streak,
    longestStreakWeeks: Math.max(current.longestStreakWeeks, streak),
    lastActiveWeek: thisWeek,
  };
}

/* ── the award record the indexer writes ──────────────────────────────── */

export interface XpAward {
  readonly kind: XpKind;
  readonly baseXp: number;
  readonly multiplierBps: number;
  readonly awardedXp: number;
}

export function buildAward(
  kind: XpKind,
  baseXp: number,
  priorAwards7d: number,
): XpAward {
  // Reveal rewards are a published, fixed schedule tied to a VRF outcome the
  // user cannot influence, so farming them is not possible and throttling them
  // would just make rare pulls feel arbitrarily cheapened.
  const multiplierBps = kind === 'reveal' ? 10_000 : diminishingMultiplierBps(priorAwards7d);
  return { kind, baseXp, multiplierBps, awardedXp: applyMultiplier(baseXp, multiplierBps) };
}
