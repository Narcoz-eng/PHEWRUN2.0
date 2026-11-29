/**
 * Core chain-derived tables. Mirrors docs/architecture/04-database-schema.md.
 *
 * Everything here is a cache of on-chain state. No row in this file is ever
 * authored by a user request — the indexer is the only writer.
 */

import { sql } from 'drizzle-orm';
import {
  bigint, boolean, check, index, integer, jsonb, pgTable, primaryKey,
  smallint, text, timestamp, uniqueIndex,
} from 'drizzle-orm/pg-core';
import {
  collectionTier, disposition, financialTier, lamports, listingStatus,
  productKind, pubkey, rarityBand, revealStatus, signature, storedStatus,
  supplyModel, u128,
} from './enums.ts';

/* ── reference ─────────────────────────────────────────────────────────── */

export const chains = pgTable('chains', {
  id: smallint('id').primaryKey(),
  name: text('name').notNull().unique(),
  kind: text('kind').notNull(),          // 'svm' | 'evm' | 'move'
  explorer: text('explorer').notNull(),
  active: boolean('active').notNull().default(false),
});

export const tokens = pgTable('tokens', {
  mint: pubkey('mint').primaryKey(),
  symbol: text('symbol').notNull(),      // DISPLAY ONLY — never an identifier
  name: text('name').notNull(),
  decimals: smallint('decimals').notNull(),
  tokenProgram: pubkey('token_program').notNull(),
  extensions: jsonb('extensions').notNull().default(sql`'[]'::jsonb`),
  /** Passes the Token-2022 allow-list in blueprint §G.2. */
  extensionsOk: boolean('extensions_ok').notNull().default(false),
  /** Material risk, disclosed to users: a live freeze authority can freeze the vault ATA. */
  freezeAuthority: pubkey('freeze_authority'),
  logoUrl: text('logo_url'),
  usdPrice: text('usd_price'),
  usdPriceAt: timestamp('usd_price_at', { withTimezone: true }),
  firstSeenSlot: bigint('first_seen_slot', { mode: 'number' }).notNull(),
  createdAt: timestamp('created_at', { withTimezone: true }).notNull().defaultNow(),
}, (t) => [
  check('tokens_decimals', sql`${t.decimals} BETWEEN 0 AND 18`),
  index('tokens_allowed').on(t.extensionsOk).where(sql`${t.extensionsOk}`),
]);

export const wallets = pgTable('wallets', {
  address: pubkey('address').primaryKey(),
  prefs: jsonb('prefs').notNull().default(sql`'{}'::jsonb`),
  // social seam — created now, written in V2 (04a §5)
  handle: text('handle').unique(),
  displayName: text('display_name'),
  bio: text('bio'),
  avatarAsset: pubkey('avatar_asset'),
  bannerAsset: pubkey('banner_asset'),
  links: jsonb('links').notNull().default(sql`'{}'::jsonb`),
  /** Opt-in. A wallet address is a full financial history; default private. */
  isPublic: boolean('is_public').notNull().default(false),
  verifiedAt: timestamp('verified_at', { withTimezone: true }),
  firstSeenAt: timestamp('first_seen_at', { withTimezone: true }).notNull().defaultNow(),
  lastSeenAt: timestamp('last_seen_at', { withTimezone: true }).notNull().defaultNow(),
}, (t) => [
  check('wallets_bio_len', sql`${t.bio} IS NULL OR length(${t.bio}) <= 280`),
  uniqueIndex('wallets_handle_ci').on(sql`lower(${t.handle})`).where(sql`${t.handle} IS NOT NULL`),
]);

/* ── collections ───────────────────────────────────────────────────────── */

export const collections = pgTable('collections', {
  id: text('id').primaryKey(),
  chainId: smallint('chain_id').notNull().default(1).references(() => chains.id),
  /** Canonical key. '__HOUSE__' sentinel for the shared house collection. */
  tokenMint: pubkey('token_mint').notNull(),
  coreCollection: pubkey('core_collection').unique(),
  tier: collectionTier('tier').notNull(),
  supplyModelV: supplyModel('supply_model').notNull().default('OPEN'),
  /** NULL unless CAPPED — enforced by the check below. */
  maxSupply: integer('max_supply'),
  name: text('name').notNull(),
  symbol: text('symbol').notNull(),
  description: text('description'),
  bannerUrl: text('banner_url'),
  avatarUrl: text('avatar_url'),
  royaltyBps: smallint('royalty_bps').notNull().default(250),
  active: boolean('active').notNull().default(true),
  createdSlot: bigint('created_slot', { mode: 'number' }).notNull(),
  createdAt: timestamp('created_at', { withTimezone: true }).notNull().defaultNow(),
}, (t) => [
  check('capped_needs_supply', sql`${t.supplyModelV} <> 'CAPPED' OR ${t.maxSupply} IS NOT NULL`),
  // Makes the anti-fiction rule structural: an OPEN collection physically
  // cannot store a cap, so no endpoint can advertise one by accident.
  check('open_has_no_supply', sql`${t.supplyModelV} <> 'OPEN' OR ${t.maxSupply} IS NULL`),
  check('royalty_range', sql`${t.royaltyBps} BETWEEN 0 AND 1000`),
  uniqueIndex('collections_mint_active').on(t.tokenMint).where(sql`${t.active}`),
]);

/** Append-only. A revision is a new row — never an UPDATE. */
export const generationCommitments = pgTable('generation_commitments', {
  id: bigint('id', { mode: 'number' }).primaryKey().generatedAlwaysAsIdentity(),
  collectionId: text('collection_id').notNull().references(() => collections.id),
  version: integer('version').notNull(),
  traitConfigHash: text('trait_config_hash').notNull(),
  rarityTableHash: text('rarity_table_hash').notNull(),
  rarityTable: jsonb('rarity_table').notNull(),       // 4×5 integer bps matrix
  tierThresholds: jsonb('tier_thresholds').notNull(), // bigint[] as strings
  generatorHash: text('generator_hash').notNull(),
  generatorVersion: integer('generator_version').notNull(),
  algorithm: text('algorithm').notNull(),
  merkleRoot: text('merkle_root'),
  frozenSlot: bigint('frozen_slot', { mode: 'number' }).notNull(),
  frozenAt: timestamp('frozen_at', { withTimezone: true }).notNull().defaultNow(),
}, (t) => [uniqueIndex('gc_coll_version').on(t.collectionId, t.version)]);

export const traits = pgTable('traits', {
  id: text('id').primaryKey(),
  collectionId: text('collection_id').notNull().references(() => collections.id),
  category: text('category').notNull(),
  name: text('name').notNull(),
  layer: smallint('layer').notNull(),
  weight: integer('weight').notNull(),
  assetUri: text('asset_uri'),
  sha256: text('sha256'),
  rules: jsonb('rules').notNull().default(sql`'{}'::jsonb`),
  mintCount: integer('mint_count').notNull().default(0),
}, (t) => [
  check('traits_weight', sql`${t.weight} > 0`),
  uniqueIndex('traits_unique').on(t.collectionId, t.category, t.name),
  index('traits_coll_cat').on(t.collectionId, t.category),
]);

/* ── positions: the product ────────────────────────────────────────────── */

export const positions = pgTable('positions', {
  positionPda: pubkey('position_pda').primaryKey(),
  /** D1: one position per asset, enforced by the chain's PDA derivation too. */
  asset: pubkey('asset').notNull().unique(),
  chainId: smallint('chain_id').notNull().default(1).references(() => chains.id),
  collectionId: text('collection_id').notNull().references(() => collections.id),
  tokenMint: pubkey('token_mint').notNull().references(() => tokens.mint),
  product: productKind('product').notNull(),

  /** Vault balance AFTER the transfer. Not the amount sent. This is par. */
  amountReceived: u128('amount_received').notNull(),
  /** Immutable forever. No instruction on-chain or here can write it again. */
  unlockTs: bigint('unlock_ts', { mode: 'number' }).notNull(),
  createdTs: bigint('created_ts', { mode: 'number' }).notNull(),
  financialTier: financialTier('financial_tier').notNull(),

  // NOTE: there is deliberately NO `state` column. ACTIVE_LOCKED vs UNLOCKED
  // is derived from (stored_status, unlock_ts, now). See 01 §2.2.
  storedStatus: storedStatus('stored_status').notNull().default('ACTIVE'),
  dispositionV: disposition('disposition'),
  redeemedTs: bigint('redeemed_ts', { mode: 'number' }),
  redeemedAmount: u128('redeemed_amount'),

  originalDepositor: pubkey('original_depositor').notNull(),
  vaultAta: pubkey('vault_ata').notNull(),

  ammProgram: pubkey('amm_program'),
  ammPool: pubkey('amm_pool'),
  ammPositionNft: pubkey('amm_position_nft'),
  tickLower: integer('tick_lower'),
  tickUpper: integer('tick_upper'),
  couponAccrued: u128('coupon_accrued').notNull().default(sql`0`),

  createdSlot: bigint('created_slot', { mode: 'number' }).notNull(),
  updatedSlot: bigint('updated_slot', { mode: 'number' }).notNull(),
  firstSig: signature('first_sig').notNull(),
}, (t) => [
  check('amount_positive', sql`${t.amountReceived} > 0`),
  check('redeemed_coherent',
    sql`(${t.storedStatus} = 'REDEEMED') = (${t.redeemedTs} IS NOT NULL)`),
  check('redeemed_has_amount',
    sql`${t.storedStatus} <> 'REDEEMED' OR ${t.redeemedAmount} IS NOT NULL`),
  check('lp_fields', sql`(${t.product} = 'TOKEN_LOCK') = (${t.ammProgram} IS NULL)`),
  check('coupon_only_clmm', sql`${t.product} = 'LP_CLMM' OR ${t.couponAccrued} = 0`),
  index('pos_owner_lookup').on(t.collectionId, t.storedStatus, t.unlockTs),
  index('pos_unlocking_soon').on(t.unlockTs).where(sql`${t.storedStatus} = 'ACTIVE'`),
  index('pos_token').on(t.tokenMint, t.storedStatus),
  index('pos_updated_slot').on(t.updatedSlot),
]);

export const nfts = pgTable('nfts', {
  asset: pubkey('asset').primaryKey().references(() => positions.asset),
  chainId: smallint('chain_id').notNull().default(1).references(() => chains.id),
  collectionId: text('collection_id').notNull().references(() => collections.id),
  owner: pubkey('owner').notNull(),
  commitmentId: bigint('commitment_id', { mode: 'number' }).references(() => generationCommitments.id),

  revealStatusV: revealStatus('reveal_status').notNull().default('PENDING_REVEAL'),
  rarityBandV: rarityBand('rarity_band'),
  seq: bigint('seq', { mode: 'number' }),
  vrfRequest: pubkey('vrf_request'),
  roll: integer('roll'),
  applicableBps: smallint('applicable_bps'),
  drawAttempts: smallint('draw_attempts').notNull().default(0),

  rarityScore: text('rarity_score'),
  rank: integer('rank'),
  traitsJson: jsonb('traits').notNull().default(sql`'{}'::jsonb`),
  // Cosmetic and nullable. A null image must never break a client or block
  // a redemption (invariant I8).
  imageUrl: text('image_url'),
  metadataUri: text('metadata_uri'),
  isFrozen: boolean('is_frozen').notNull().default(false),
  burned: boolean('burned').notNull().default(false),

  updatedSlot: bigint('updated_slot', { mode: 'number' }).notNull(),
}, (t) => [
  check('revealed_has_band',
    sql`${t.revealStatusV} <> 'REVEALED' OR ${t.rarityBandV} IS NOT NULL`),
  index('nfts_owner').on(t.owner).where(sql`NOT ${t.burned}`),
  index('nfts_coll_rank').on(t.collectionId, t.rank),
  index('nfts_pending').on(t.collectionId, t.seq)
    .where(sql`${t.revealStatusV} = 'PENDING_REVEAL'`),
  uniqueIndex('nfts_coll_seq').on(t.collectionId, t.seq).where(sql`${t.seq} IS NOT NULL`),
]);

/* ── market ────────────────────────────────────────────────────────────── */

export const listings = pgTable('listings', {
  id: bigint('id', { mode: 'number' }).primaryKey().generatedAlwaysAsIdentity(),
  asset: pubkey('asset').notNull().references(() => nfts.asset),
  seller: pubkey('seller').notNull(),
  /** While OPEN the escrow holds the asset, so the seller cannot redeem it. */
  escrowPda: pubkey('escrow_pda').notNull(),
  priceLamports: lamports('price_lamports').notNull(),
  status: listingStatus('status').notNull().default('OPEN'),
  createdSlot: bigint('created_slot', { mode: 'number' }).notNull(),
  closedSlot: bigint('closed_slot', { mode: 'number' }),
  createdSig: signature('created_sig').notNull(),
  closedSig: signature('closed_sig'),
}, (t) => [
  check('price_positive', sql`${t.priceLamports} > 0`),
  uniqueIndex('listings_one_open').on(t.asset).where(sql`${t.status} = 'OPEN'`),
  index('listings_seller').on(t.seller, t.status),
]);

export const trades = pgTable('trades', {
  id: bigint('id', { mode: 'number' }).primaryKey().generatedAlwaysAsIdentity(),
  chainId: smallint('chain_id').notNull().default(1),
  asset: pubkey('asset').notNull().references(() => nfts.asset),
  collectionId: text('collection_id').notNull().references(() => collections.id),
  buyer: pubkey('buyer').notNull(),
  seller: pubkey('seller').notNull(),
  priceLamports: lamports('price_lamports').notNull(),
  feeLamports: lamports('fee_lamports').notNull(),
  royaltyLamports: lamports('royalty_lamports').notNull().default(sql`0`),
  venue: text('venue').notNull().default('phewrun'),
  slot: bigint('slot', { mode: 'number' }).notNull(),
  blockTs: bigint('block_ts', { mode: 'number' }).notNull(),
  sig: signature('signature').notNull().unique(),
}, (t) => [
  index('trades_coll_time').on(t.collectionId, t.blockTs),
  index('trades_asset').on(t.asset, t.blockTs),
]);

/* ── the read model that makes the grid fast ───────────────────────────── */

export const gridItems = pgTable('grid_items', {
  asset: pubkey('asset').primaryKey().references(() => nfts.asset),
  chainId: smallint('chain_id').notNull().default(1),
  collectionId: text('collection_id').notNull(),
  tokenMint: pubkey('token_mint').notNull(),
  tokenSymbol: text('token_symbol').notNull(),

  storedStatus: storedStatus('stored_status').notNull(),
  unlockTs: bigint('unlock_ts', { mode: 'number' }).notNull(),
  product: productKind('product').notNull(),
  amountReceived: u128('amount_received').notNull(),
  parLamports: lamports('par_lamports'),
  financialTier: financialTier('financial_tier').notNull(),

  rarityBandV: rarityBand('rarity_band'),
  rank: integer('rank'),
  revealStatusV: revealStatus('reveal_status').notNull(),
  owner: pubkey('owner').notNull(),
  imageUrl: text('image_url'),
  seq: bigint('seq', { mode: 'number' }),

  listingId: bigint('listing_id', { mode: 'number' }),
  priceLamports: lamports('price_lamports'),
  listedAtSlot: bigint('listed_at_slot', { mode: 'number' }),
  /** (price/par − 1) × 10000. NULL when unlisted — never 0. */
  deviationBps: integer('deviation_bps'),
  lastSaleLamports: lamports('last_sale_lamports'),

  updatedSlot: bigint('updated_slot', { mode: 'number' }).notNull(),
}, (t) => [
  index('gi_below_par').on(t.collectionId, t.deviationBps, t.asset)
    .where(sql`${t.priceLamports} IS NOT NULL AND ${t.deviationBps} < 0`),
  index('gi_redeemable').on(t.unlockTs, t.priceLamports, t.asset)
    .where(sql`${t.storedStatus} = 'ACTIVE'`),
  index('gi_rank').on(t.collectionId, t.rank, t.asset).where(sql`${t.rank} IS NOT NULL`),
  index('gi_owner').on(t.owner, t.unlockTs),
  index('gi_band').on(t.collectionId, t.rarityBandV, t.priceLamports, t.asset),
  index('gi_coupon').on(t.collectionId, t.priceLamports).where(sql`${t.product} = 'LP_CLMM'`),
]);

export const collectionStats = pgTable('collection_stats', {
  collectionId: text('collection_id').primaryKey().references(() => collections.id),
  /** NOT "supply" — an OPEN collection grows with every lock. */
  mintedCount: integer('minted_count').notNull().default(0),
  listedCount: integer('listed_count').notNull().default(0),
  ownerCount: integer('owner_count').notNull().default(0),
  /** NULL when genuinely unlisted. Never coerced to 0. */
  floorLamports: lamports('floor_lamports'),
  bestOfferLamports: lamports('best_offer_lamports'),
  volume24h: lamports('volume_24h').notNull().default(sql`0`),
  volume7d: lamports('volume_7d').notNull().default(sql`0`),
  volumeAll: lamports('volume_all').notNull().default(sql`0`),
  sales24h: integer('sales_24h').notNull().default(0),
  medianDeviationBps: integer('median_deviation_bps'),
  parTotal: u128('par_total').notNull().default(sql`0`),
  refreshedAt: timestamp('refreshed_at', { withTimezone: true }).notNull().defaultNow(),
});

/* ── operational ───────────────────────────────────────────────────────── */

export const indexerState = pgTable('indexer_state', {
  stream: text('stream').primaryKey(),
  lastSlot: bigint('last_slot', { mode: 'number' }).notNull(),
  lastSignature: signature('last_signature'),
  finalizedSlot: bigint('finalized_slot', { mode: 'number' }).notNull(),
  lagSlots: integer('lag_slots').notNull().default(0),
  healthy: boolean('healthy').notNull().default(true),
  updatedAt: timestamp('updated_at', { withTimezone: true }).notNull().defaultNow(),
});

/** A detected hole in the slot sequence. A work item, never just a log line. */
export const slotGaps = pgTable('slot_gaps', {
  stream: text('stream').notNull(),
  fromSlot: bigint('from_slot', { mode: 'number' }).notNull(),
  toSlot: bigint('to_slot', { mode: 'number' }).notNull(),
  filled: boolean('filled').notNull().default(false),
  detectedAt: timestamp('detected_at', { withTimezone: true }).notNull().defaultNow(),
  filledAt: timestamp('filled_at', { withTimezone: true }),
}, (t) => [primaryKey({ columns: [t.stream, t.fromSlot] })]);
