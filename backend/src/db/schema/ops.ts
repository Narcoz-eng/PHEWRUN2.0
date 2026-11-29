/** Market tail + operational tables. */

import { sql } from 'drizzle-orm';
import {
  bigint, check, index, inet, integer, jsonb, pgTable, text, timestamp, uniqueIndex,
} from 'drizzle-orm/pg-core';
import { lamports, listingStatus, pubkey, signature, u128 } from './enums.ts';
import { collections, nfts, positions, wallets } from './core.ts';

export const offers = pgTable('offers', {
  id: bigint('id', { mode: 'number' }).primaryKey().generatedAlwaysAsIdentity(),
  asset: pubkey('asset').references(() => nfts.asset),
  collectionId: text('collection_id').references(() => collections.id),
  bidder: pubkey('bidder').notNull(),
  priceLamports: lamports('price_lamports').notNull(),
  expiresTs: bigint('expires_ts', { mode: 'number' }),
  status: listingStatus('status').notNull().default('OPEN'),
  createdSlot: bigint('created_slot', { mode: 'number' }).notNull(),
  createdSig: signature('created_sig').notNull(),
}, (t) => [
  check('offer_price_positive', sql`${t.priceLamports} > 0`),
  // Exactly one target: a single asset, or a collection-wide bid. Never both.
  check('offer_target', sql`num_nonnulls(${t.asset}, ${t.collectionId}) = 1`),
  index('offers_asset').on(t.asset, t.status, t.priceLamports),
  index('offers_coll').on(t.collectionId, t.status, t.priceLamports)
    .where(sql`${t.collectionId} IS NOT NULL`),
]);

export const couponClaims = pgTable('coupon_claims', {
  id: bigint('id', { mode: 'number' }).primaryKey().generatedAlwaysAsIdentity(),
  positionPda: pubkey('position_pda').notNull().references(() => positions.positionPda),
  claimant: pubkey('claimant').notNull(),
  mintA: pubkey('mint_a').notNull(),
  amountA: u128('amount_a').notNull(),
  mintB: pubkey('mint_b').notNull(),
  amountB: u128('amount_b').notNull(),
  protocolCutA: u128('protocol_cut_a').notNull().default(sql`0`),
  protocolCutB: u128('protocol_cut_b').notNull().default(sql`0`),
  slot: bigint('slot', { mode: 'number' }).notNull(),
  sig: signature('signature').notNull().unique(),
}, (t) => [index('coupon_position').on(t.positionPda, t.slot)]);

export const feeLedger = pgTable('fee_ledger', {
  id: bigint('id', { mode: 'number' }).primaryKey().generatedAlwaysAsIdentity(),
  kind: text('kind').notNull(),
  payer: pubkey('payer').notNull(),
  amountLamports: lamports('amount_lamports'),
  tokenMint: pubkey('token_mint'),
  tokenAmount: u128('token_amount'),
  positionPda: pubkey('position_pda'),
  slot: bigint('slot', { mode: 'number' }).notNull(),
  sig: signature('signature').notNull(),
}, (t) => [
  uniqueIndex('fee_once').on(t.sig, t.kind, t.payer),
  index('fee_kind_slot').on(t.kind, t.slot),
]);

export const reconciliationRuns = pgTable('reconciliation_runs', {
  id: bigint('id', { mode: 'number' }).primaryKey().generatedAlwaysAsIdentity(),
  startedAt: timestamp('started_at', { withTimezone: true }).notNull().defaultNow(),
  finishedAt: timestamp('finished_at', { withTimezone: true }),
  accountsRead: integer('accounts_read').notNull().default(0),
  driftFound: integer('drift_found').notNull().default(0),
  driftRepaired: integer('drift_repaired').notNull().default(0),
  details: jsonb('details').notNull().default(sql`'[]'::jsonb`),
});

export const notifications = pgTable('notifications', {
  id: bigint('id', { mode: 'number' }).primaryKey().generatedAlwaysAsIdentity(),
  wallet: pubkey('wallet').notNull().references(() => wallets.address),
  kind: text('kind').notNull(),
  payload: jsonb('payload').notNull(),
  readAt: timestamp('read_at', { withTimezone: true }),
  createdAt: timestamp('created_at', { withTimezone: true }).notNull().defaultNow(),
}, (t) => [
  index('notif_unread').on(t.wallet, t.createdAt).where(sql`${t.readAt} IS NULL`),
]);

/** Every privileged backend action. Append-only in practice, enforced in 0002. */
export const auditLog = pgTable('audit_log', {
  id: bigint('id', { mode: 'number' }).primaryKey().generatedAlwaysAsIdentity(),
  actor: text('actor').notNull(),
  action: text('action').notNull(),
  target: text('target'),
  before: jsonb('before'),
  after: jsonb('after'),
  ip: inet('ip'),
  createdAt: timestamp('created_at', { withTimezone: true }).notNull().defaultNow(),
}, (t) => [index('audit_actor_time').on(t.actor, t.createdAt)]);

/** Sign-In With Solana. Single-use, which is what kills signature replay. */
export const authNonces = pgTable('auth_nonces', {
  nonce: text('nonce').primaryKey(),
  wallet: pubkey('wallet').notNull(),
  expiresAt: timestamp('expires_at', { withTimezone: true }).notNull(),
  usedAt: timestamp('used_at', { withTimezone: true }),
}, (t) => [index('auth_nonces_gc').on(t.expiresAt)]);
