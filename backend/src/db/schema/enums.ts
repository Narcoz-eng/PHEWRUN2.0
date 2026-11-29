import { customType, pgEnum } from 'drizzle-orm/pg-core';

export const productKind = pgEnum('product_kind', ['TOKEN_LOCK', 'LP_CPMM', 'LP_CLMM']);
export const storedStatus = pgEnum('stored_status', ['ACTIVE', 'REDEEMED']);
export const disposition = pgEnum('disposition', ['BURN', 'KEEP']);
export const revealStatus = pgEnum('reveal_status', ['PENDING_REVEAL', 'REVEALED']);
export const rarityBand = pgEnum('rarity_band', ['COMMON', 'RARE', 'EPIC', 'LEGENDARY', 'MYTHIC']);
export const financialTier = pgEnum('financial_tier', ['BRONZE', 'SILVER', 'GOLD', 'DIAMOND']);
export const collectionTier = pgEnum('collection_tier', ['HOUSE', 'PROJECT', 'PREMIUM']);
export const supplyModel = pgEnum('supply_model', ['OPEN', 'CAPPED']);
export const listingStatus = pgEnum('listing_status', ['OPEN', 'SOLD', 'CANCELLED', 'INVALID']);

export const eventKind = pgEnum('event_kind', [
  'LOCK_CREATED', 'NFT_MINTED', 'REVEALED', 'TRANSFERRED', 'REDEEMED', 'NFT_FINALIZED',
  'LISTED', 'DELISTED', 'SOLD', 'OFFER_MADE', 'OFFER_CANCELLED', 'OFFER_ACCEPTED',
  'COUPON_CLAIMED', 'COLLECTION_CREATED', 'CONFIG_FROZEN', 'ADMIN_ACTION',
]);

/**
 * A base58 Solana address, 32–44 chars. Stored as TEXT for operational sanity
 * — readable in psql, logs and support tickets. See 04 §1 for the documented
 * trigger point at which we would migrate to BYTEA.
 */
export const pubkey = customType<{ data: string; driverData: string }>({
  dataType: () => 'text',
});

/** A transaction signature, base58, 86–90 chars. */
export const signature = customType<{ data: string; driverData: string }>({
  dataType: () => 'text',
});

/**
 * NUMERIC(39,0) — holds u64 and u128 exactly.
 *
 * Mapped to `bigint` in TypeScript, never `number`. A u64 token balance
 * exceeds Number.MAX_SAFE_INTEGER, and silently losing precision on a balance
 * is the single worst bug class available to us.
 */
export const u128 = customType<{ data: bigint; driverData: string }>({
  dataType: () => 'numeric(39, 0)',
  fromDriver: (v: string) => BigInt(v),
  toDriver: (v: bigint) => v.toString(),
});

/** BIGINT lamports. Fits u64; mapped to bigint for the same reason. */
export const lamports = customType<{ data: bigint; driverData: string | number }>({
  dataType: () => 'bigint',
  fromDriver: (v) => BigInt(v),
  toDriver: (v: bigint) => v.toString(),
});
