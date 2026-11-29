/**
 * Gamification. See docs/architecture/04a-gamification-social-multichain.md.
 *
 * Every counter in this file is MONOTONIC. There is deliberately no column
 * that can decrease when a user redeems — the Rule 2 guarantee ("you can leave
 * whenever your position unlocks") is enforced by the shape of the schema, not
 * by remembering a policy.
 */

import { sql } from 'drizzle-orm';
import {
  bigint, boolean, check, index, integer, jsonb, pgTable, primaryKey,
  smallint, text, timestamp, uniqueIndex,
} from 'drizzle-orm/pg-core';
import { lamports, pubkey, rarityBand, signature, u128 } from './enums.ts';
import { positions, wallets } from './core.ts';

/**
 * Append-only ledger. The public audit trail behind every point awarded —
 * if we are going to rank people, the arithmetic should be checkable.
 */
export const xpEvents = pgTable('xp_events', {
  id: bigint('id', { mode: 'number' }).primaryKey().generatedAlwaysAsIdentity(),
  wallet: pubkey('wallet').notNull().references(() => wallets.address),
  kind: text('kind').notNull(),
  baseXp: integer('base_xp').notNull(),
  multiplierBps: integer('multiplier_bps').notNull().default(10_000),
  awardedXp: integer('awarded_xp').notNull(),
  positionPda: pubkey('position_pda').references(() => positions.positionPda),
  asset: pubkey('asset'),
  sig: signature('signature'),
  slot: bigint('slot', { mode: 'number' }),
  createdAt: timestamp('created_at', { withTimezone: true }).notNull().defaultNow(),
}, (t) => [
  check('xp_base_nonneg', sql`${t.baseXp} >= 0`),
  check('xp_awarded_nonneg', sql`${t.awardedXp} >= 0`),
  // Idempotency: replaying an indexed event cannot double-award.
  uniqueIndex('xp_once_per_source').on(t.wallet, t.kind, t.sig, t.positionPda),
  index('xp_wallet_time').on(t.wallet, t.createdAt),
]);

/**
 * Materialised rollup. Leaderboard source, fully rebuildable from xp_events.
 * A corrupted rollup is a TRUNCATE and a replay, like everything else here.
 */
export const walletStats = pgTable('wallet_stats', {
  wallet: pubkey('wallet').primaryKey().references(() => wallets.address),
  xpTotal: bigint('xp_total', { mode: 'number' }).notNull().default(0),
  level: smallint('level').notNull().default(1),

  // Lifetime and monotonic. Redeeming never reduces any of these.
  lifetimeParLocked: u128('lifetime_par_locked').notNull().default(sql`0`),
  lifetimeVolumeLamports: lamports('lifetime_volume_lamports').notNull().default(sql`0`),
  positionsCreated: integer('positions_created').notNull().default(0),
  positionsRedeemed: integer('positions_redeemed').notNull().default(0),
  couponsClaimed: integer('coupons_claimed').notNull().default(0),
  bestRarity: rarityBand('best_rarity'),
  mythicsPulled: integer('mythics_pulled').notNull().default(0),

  // Activity streak in ISO weeks — NOT a holding streak. Only inactivity
  // breaks it; nothing a user does with their positions can.
  streakWeeks: integer('streak_weeks').notNull().default(0),
  longestStreakWeeks: integer('longest_streak_weeks').notNull().default(0),
  lastActiveWeek: integer('last_active_week'),

  awards7d: integer('awards_7d').notNull().default(0),
  awards7dResetAt: timestamp('awards_7d_reset_at', { withTimezone: true }),
  updatedAt: timestamp('updated_at', { withTimezone: true }).notNull().defaultNow(),
}, (t) => [
  index('ws_xp').on(t.xpTotal),
  index('ws_par').on(t.lifetimeParLocked),
  index('ws_volume').on(t.lifetimeVolumeLamports),
  index('ws_streak').on(t.streakWeeks),
]);

/**
 * Frozen ranks, captured every 5 minutes. Ranking 500k wallets live on every
 * page view is not something we will do, and a board that reshuffles while
 * you read it is worse than one that is 5 minutes old.
 */
export const leaderboardSnapshots = pgTable('leaderboard_snapshots', {
  id: bigint('id', { mode: 'number' }).primaryKey().generatedAlwaysAsIdentity(),
  board: text('board').notNull(),     // 'xp' | 'par_locked' | 'volume' | 'streak'
  period: text('period').notNull(),   // '24h' | '7d' | 'all'
  capturedAt: timestamp('captured_at', { withTimezone: true }).notNull().defaultNow(),
  entries: jsonb('entries').notNull(),
}, (t) => [
  uniqueIndex('lb_unique').on(t.board, t.period, t.capturedAt),
  index('lb_latest').on(t.board, t.period, t.capturedAt),
]);

export const achievements = pgTable('achievements', {
  id: text('id').primaryKey(),
  name: text('name').notNull(),
  description: text('description').notNull(),
  icon: text('icon').notNull(),
  criteria: jsonb('criteria').notNull(),
  xpReward: integer('xp_reward').notNull().default(0),
  secret: boolean('secret').notNull().default(false),
  active: boolean('active').notNull().default(true),
});

export const walletAchievements = pgTable('wallet_achievements', {
  wallet: pubkey('wallet').notNull().references(() => wallets.address),
  achievementId: text('achievement_id').notNull().references(() => achievements.id),
  earnedAt: timestamp('earned_at', { withTimezone: true }).notNull().defaultNow(),
  sig: signature('signature'),
}, (t) => [primaryKey({ columns: [t.wallet, t.achievementId] })]);

/** Social seam — table exists in V1, written in V2. */
export const follows = pgTable('follows', {
  follower: pubkey('follower').notNull().references(() => wallets.address),
  followee: pubkey('followee').notNull().references(() => wallets.address),
  createdAt: timestamp('created_at', { withTimezone: true }).notNull().defaultNow(),
}, (t) => [
  primaryKey({ columns: [t.follower, t.followee] }),
  check('no_self_follow', sql`${t.follower} <> ${t.followee}`),
  index('follows_followee').on(t.followee),
]);
