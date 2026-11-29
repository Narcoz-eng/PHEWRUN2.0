/**
 * Ingest types. See docs/architecture/07-indexing-and-reconciliation.md.
 *
 * Every event carries (signature, instructionIndex, slot). That tuple is what
 * makes ingest idempotent and slot-ordered, so it is required on the type —
 * not optional, not inferred later.
 */

import type {
  Disposition, FinancialTier, ProductKind, RarityBand,
} from '../../domain/types.ts';

export interface EventRef {
  readonly signature: string;
  readonly instructionIndex: number;
  readonly slot: number;
  readonly blockTs: number;
}

export type DecodedEvent = EventRef & (
  | { kind: 'LOCK_CREATED'; positionPda: string; asset: string; collectionId: string;
      tokenMint: string; product: ProductKind; amountReceived: bigint;
      unlockTs: number; createdTs: number; financialTier: FinancialTier;
      originalDepositor: string; vaultAta: string }
  | { kind: 'NFT_MINTED'; asset: string; collectionId: string; owner: string; seq: number }
  | { kind: 'REVEALED'; asset: string; rarityBand: RarityBand; roll: number;
      applicableBps: number; vrfRequest: string; drawAttempts: number }
  | { kind: 'TRANSFERRED'; asset: string; from: string; to: string }
  | { kind: 'REDEEMED'; positionPda: string; asset: string; claimant: string;
      redeemedAmount: bigint; redeemedTs: number; disposition: Disposition }
  | { kind: 'NFT_FINALIZED'; asset: string; burned: boolean }
  | { kind: 'LISTED'; asset: string; seller: string; escrowPda: string; priceLamports: bigint }
  | { kind: 'DELISTED'; asset: string }
  | { kind: 'SOLD'; asset: string; buyer: string; seller: string;
      priceLamports: bigint; feeLamports: bigint; royaltyLamports: bigint }
  | { kind: 'COUPON_CLAIMED'; positionPda: string; claimant: string;
      amountA: bigint; amountB: bigint }
);

export type EventKind = DecodedEvent['kind'];

/** The indexer's position in a stream. One row per program. */
export interface Watermark {
  readonly stream: string;
  readonly lastSlot: number;
  readonly finalizedSlot: number;
}

export interface SlotGap {
  readonly fromSlot: number;
  readonly toSlot: number;
}

export type BatchPlan =
  | { action: 'apply'; slot: number; gap: SlotGap | null }
  | { action: 'skip'; reason: 'already-applied' | 'not-finalized' };

/** Minimal mutable projection of a position, as the indexer sees it. */
export interface PositionRow {
  readonly positionPda: string;
  readonly asset: string;
  readonly tokenMint: string;
  readonly product: ProductKind;
  readonly amountReceived: bigint;
  readonly unlockTs: number;
  readonly createdTs: number;
  readonly storedStatus: 'ACTIVE' | 'REDEEMED';
  readonly disposition: Disposition | null;
  readonly redeemedTs: number | null;
  readonly redeemedAmount: bigint | null;
  readonly couponAccrued: bigint;
  readonly updatedSlot: number;
}

export interface NftRow {
  readonly asset: string;
  readonly owner: string;
  readonly revealStatus: 'PENDING_REVEAL' | 'REVEALED';
  readonly rarityBand: RarityBand | null;
  readonly burned: boolean;
  readonly updatedSlot: number;
}

/**
 * The outcome of projecting one event onto current state.
 *
 * `ignored` is a first-class result, not an error: out-of-order and replayed
 * delivery are normal for an at-least-once stream, and the projector must make
 * them harmless rather than merely survivable.
 */
export type Projection<T> =
  | { outcome: 'insert'; row: T }
  | { outcome: 'update'; row: T }
  | { outcome: 'ignored'; reason: 'stale-slot' | 'already-applied' | 'unknown-target' };
