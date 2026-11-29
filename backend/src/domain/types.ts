/**
 * Canonical domain types. Mirrors docs/architecture/01-product-domain-model.md.
 *
 * This module is imported by the gateway, the indexer, the tx-builder and the
 * workers. It is the single place where derived values are defined, so three
 * implementations cannot drift apart.
 */

export type ProductKind = 'TOKEN_LOCK' | 'LP_CPMM' | 'LP_CLMM';

/** STORED on-chain and in the database. Monotonic. Exactly two values. */
export type StoredStatus = 'ACTIVE' | 'REDEEMED';

/**
 * OBSERVED. Never persisted anywhere — see 01 §2.2.
 * Deriving this from the clock rather than storing it removes the possibility
 * of a stalled job telling a user they cannot withdraw when in fact they can.
 */
export type PositionState = 'ACTIVE_LOCKED' | 'UNLOCKED' | 'REDEEMED';

export type RarityBand = 'COMMON' | 'RARE' | 'EPIC' | 'LEGENDARY' | 'MYTHIC';
export type FinancialTier = 'BRONZE' | 'SILVER' | 'GOLD' | 'DIAMOND';
export type Disposition = 'BURN' | 'KEEP';
export type RevealStatus = 'PENDING_REVEAL' | 'REVEALED';
export type SupplyModel = 'OPEN' | 'CAPPED';

export const RARITY_BANDS: readonly RarityBand[] =
  ['COMMON', 'RARE', 'EPIC', 'LEGENDARY', 'MYTHIC'] as const;

export const FINANCIAL_TIERS: readonly FinancialTier[] =
  ['BRONZE', 'SILVER', 'GOLD', 'DIAMOND'] as const;

/** Minimal shape the derived-value helpers need. Real rows are supersets. */
export interface PositionLike {
  readonly storedStatus: StoredStatus;
  /** Unix seconds. Immutable for the life of the position. */
  readonly unlockTs: number;
  /** Base units actually received by the vault — never the amount sent. */
  readonly amountReceived: bigint;
}

export interface ListingLike {
  readonly priceLamports: bigint;
  readonly status: 'OPEN' | 'SOLD' | 'CANCELLED' | 'INVALID';
}

/** What the UI and API need in order to render a position honestly. */
export interface PositionView {
  readonly state: PositionState;
  /** True only when the underlying can be withdrawn right now. */
  readonly redeemable: boolean;
  /**
   * True whenever the NFT can change hands. Independent of `redeemable` —
   * a locked position is fully transferable. Conflating the two is the most
   * likely domain bug in the product, so they stay separate fields.
   */
  readonly transferable: boolean;
  readonly secondsToUnlock: number;
}
