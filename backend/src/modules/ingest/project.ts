/**
 * Event projection: (current row, decoded event) -> next row.
 *
 * Pure. No database, no clock, no network — so the rules that decide whether
 * someone's position is redeemable are testable in isolation and can be
 * exercised exhaustively.
 *
 * Three guarantees enforced here, mirroring the Postgres triggers in
 * drizzle/0002_hardening.sql:
 *
 *   1. slot-monotonic   an older observation never overwrites a newer one
 *   2. status-monotonic REDEEMED never returns to ACTIVE          (D2)
 *   3. terms immutable  unlock_ts and amount_received never change (D4)
 */

import { assertStatusTransition, assertTermsUnchanged } from '../../domain/state.ts';
import type { DecodedEvent, NftRow, PositionRow, Projection } from './types.ts';

/**
 * Out-of-order delivery is normal on an at-least-once stream. Rather than
 * requiring the transport to guarantee order, we make disorder harmless.
 */
function isStale(current: { updatedSlot: number } | null, slot: number): boolean {
  return current !== null && slot < current.updatedSlot;
}

export function projectPosition(
  current: PositionRow | null,
  ev: DecodedEvent,
): Projection<PositionRow> {
  switch (ev.kind) {
    case 'LOCK_CREATED': {
      if (current) {
        // Re-delivery of the creating instruction. The PDA is derived from the
        // asset, so a second LOCK_CREATED for the same key is always a replay,
        // never a genuinely new position.
        return { outcome: 'ignored', reason: 'already-applied' };
      }
      return {
        outcome: 'insert',
        row: {
          positionPda: ev.positionPda,
          asset: ev.asset,
          tokenMint: ev.tokenMint,
          product: ev.product,
          amountReceived: ev.amountReceived,
          unlockTs: ev.unlockTs,
          createdTs: ev.createdTs,
          storedStatus: 'ACTIVE',
          disposition: null,
          redeemedTs: null,
          redeemedAmount: null,
          couponAccrued: 0n,
          updatedSlot: ev.slot,
        },
      };
    }

    case 'REDEEMED': {
      if (!current) return { outcome: 'ignored', reason: 'unknown-target' };
      if (isStale(current, ev.slot)) return { outcome: 'ignored', reason: 'stale-slot' };
      if (current.storedStatus === 'REDEEMED') {
        return { outcome: 'ignored', reason: 'already-applied' };
      }
      assertStatusTransition(current.storedStatus, 'REDEEMED', current.positionPda);

      const next: PositionRow = {
        ...current,
        storedStatus: 'REDEEMED',
        disposition: ev.disposition,
        redeemedTs: ev.redeemedTs,
        redeemedAmount: ev.redeemedAmount,
        updatedSlot: ev.slot,
      };
      assertTermsUnchanged(current, next, current.positionPda);
      return { outcome: 'update', row: next };
    }

    case 'COUPON_CLAIMED': {
      if (!current) return { outcome: 'ignored', reason: 'unknown-target' };
      if (isStale(current, ev.slot)) return { outcome: 'ignored', reason: 'stale-slot' };
      // Coupons accumulate; a claim is additive, so replay protection comes
      // from the (signature, instruction_index) key, not from this comparison.
      const next: PositionRow = {
        ...current,
        couponAccrued: current.couponAccrued + ev.amountA + ev.amountB,
        updatedSlot: ev.slot,
      };
      assertTermsUnchanged(current, next, current.positionPda);
      return { outcome: 'update', row: next };
    }

    default:
      return { outcome: 'ignored', reason: 'unknown-target' };
  }
}

export function projectNft(
  current: NftRow | null,
  ev: DecodedEvent,
): Projection<NftRow> {
  switch (ev.kind) {
    case 'NFT_MINTED': {
      if (current) return { outcome: 'ignored', reason: 'already-applied' };
      return {
        outcome: 'insert',
        row: {
          asset: ev.asset,
          owner: ev.owner,
          revealStatus: 'PENDING_REVEAL',
          rarityBand: null,
          burned: false,
          updatedSlot: ev.slot,
        },
      };
    }

    case 'REVEALED': {
      if (!current) return { outcome: 'ignored', reason: 'unknown-target' };
      if (isStale(current, ev.slot)) return { outcome: 'ignored', reason: 'stale-slot' };
      // Reveal is one-shot on-chain. A second one means a replay, and silently
      // overwriting a rarity band would be indistinguishable from a reroll.
      if (current.revealStatus === 'REVEALED') {
        return { outcome: 'ignored', reason: 'already-applied' };
      }
      return {
        outcome: 'update',
        row: { ...current, revealStatus: 'REVEALED', rarityBand: ev.rarityBand, updatedSlot: ev.slot },
      };
    }

    case 'TRANSFERRED': {
      if (!current) return { outcome: 'ignored', reason: 'unknown-target' };
      if (isStale(current, ev.slot)) return { outcome: 'ignored', reason: 'stale-slot' };
      // Ownership moves; NOTHING about the underlying position changes. The
      // position row is deliberately not touched by this branch.
      return { outcome: 'update', row: { ...current, owner: ev.to, updatedSlot: ev.slot } };
    }

    case 'SOLD': {
      if (!current) return { outcome: 'ignored', reason: 'unknown-target' };
      if (isStale(current, ev.slot)) return { outcome: 'ignored', reason: 'stale-slot' };
      return { outcome: 'update', row: { ...current, owner: ev.buyer, updatedSlot: ev.slot } };
    }

    case 'NFT_FINALIZED': {
      if (!current) return { outcome: 'ignored', reason: 'unknown-target' };
      if (isStale(current, ev.slot)) return { outcome: 'ignored', reason: 'stale-slot' };
      return { outcome: 'update', row: { ...current, burned: ev.burned, updatedSlot: ev.slot } };
    }

    default:
      return { outcome: 'ignored', reason: 'unknown-target' };
  }
}

/**
 * Which tables an event touches. Drives the apply layer's locking order so
 * concurrent batches cannot deadlock.
 */
export function affectedTables(ev: DecodedEvent): readonly ('positions' | 'nfts' | 'listings' | 'trades')[] {
  switch (ev.kind) {
    case 'LOCK_CREATED':    return ['positions'];
    case 'NFT_MINTED':
    case 'REVEALED':
    case 'TRANSFERRED':
    case 'NFT_FINALIZED':   return ['nfts'];
    case 'REDEEMED':        return ['positions', 'nfts'];
    case 'COUPON_CLAIMED':  return ['positions'];
    case 'LISTED':
    case 'DELISTED':        return ['listings'];
    case 'SOLD':            return ['listings', 'trades', 'nfts'];
    default:                return [];
  }
}

/**
 * Deterministic ordering within a slot.
 *
 * Several instructions in one transaction can touch the same position
 * (mint then reveal; redeem then finalize). Sorting by instruction index
 * makes the applied result identical on every replay — which is what lets
 * the reconciler treat a mismatch as a real bug rather than a race.
 */
export function orderWithinSlot(events: readonly DecodedEvent[]): DecodedEvent[] {
  return [...events].sort((a, b) =>
    a.slot - b.slot ||
    a.signature.localeCompare(b.signature) ||
    a.instructionIndex - b.instructionIndex);
}
