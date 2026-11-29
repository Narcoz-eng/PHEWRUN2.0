/**
 * Position state. The most load-bearing function in the codebase.
 *
 * Mirrors the on-chain derivation in phew_lock exactly. If these two ever
 * disagree, the UI lies about whether someone can access their money — so this
 * file is deliberately tiny, dependency-free, and exhaustively tested.
 */

import type {
  PositionLike,
  PositionState,
  PositionView,
  StoredStatus,
} from './types.ts';

/**
 * Derive the observed state.
 *
 *   REDEEMED       stored_status = 'REDEEMED'
 *   UNLOCKED       stored_status = 'ACTIVE' AND now >= unlock_ts
 *   ACTIVE_LOCKED  stored_status = 'ACTIVE' AND now <  unlock_ts
 *
 * `nowTs` is always passed in, never read from the ambient clock, so that
 * every caller is testable and the API can use a single consistent timestamp
 * across a whole response.
 */
export function positionState(p: PositionLike, nowTs: number): PositionState {
  if (p.storedStatus === 'REDEEMED') return 'REDEEMED';
  return nowTs >= p.unlockTs ? 'UNLOCKED' : 'ACTIVE_LOCKED';
}

/** Seconds until maturity. Clamped at 0 — never negative. */
export function secondsToUnlock(p: PositionLike, nowTs: number): number {
  return Math.max(0, p.unlockTs - nowTs);
}

/**
 * Can the current NFT owner withdraw the underlying right now?
 *
 * There is deliberately no `isPaused` parameter and no admin override. The
 * on-chain redeem instruction has no pause gate and no admin authority in its
 * account list (blueprint §C.6.5, invariant I9); representing one here would
 * make the client disagree with the chain.
 */
export function isRedeemable(p: PositionLike, nowTs: number): boolean {
  return positionState(p, nowTs) === 'UNLOCKED';
}

/**
 * Can the NFT change hands?
 *
 * Always true while the asset exists. Being locked restricts *redemption*, not
 * *transfer* — that separation is the whole point of a tradable position.
 */
export function isTransferable(opts: { burned: boolean }): boolean {
  return !opts.burned;
}

export function viewOf(
  p: PositionLike,
  nowTs: number,
  opts: { burned?: boolean } = {},
): PositionView {
  const state = positionState(p, nowTs);
  return {
    state,
    redeemable: state === 'UNLOCKED',
    transferable: !opts.burned,
    secondsToUnlock: secondsToUnlock(p, nowTs),
  };
}

/**
 * Guard for the indexer: stored_status is monotonic (invariant D2).
 * Mirrors the Postgres trigger so a bad write is caught before it reaches the DB.
 */
export function assertStatusTransition(
  from: StoredStatus,
  to: StoredStatus,
  positionPda: string,
): void {
  if (from === 'REDEEMED' && to === 'ACTIVE') {
    throw new Error(
      `D2 violation: stored_status is monotonic; attempted REDEEMED -> ACTIVE on ${positionPda}`,
    );
  }
}

/**
 * Guard for the indexer: terms are immutable after creation (invariant D4).
 * Mirrors the Postgres trigger. Belt and braces, on purpose — a silently
 * rewritten maturity date is the worst bug this system could have.
 */
const IMMUTABLE_FIELDS = [
  'asset',
  'tokenMint',
  'product',
  'amountReceived',
  'unlockTs',
  'createdTs',
] as const;

export function assertTermsUnchanged<T extends object>(
  before: T,
  after: T,
  positionPda: string,
): void {
  // Generic over the row shape so callers pass their real types rather than
  // widening to Record<string, unknown> at every call site. The index access
  // is narrowed here, once.
  const b = before as Record<string, unknown>;
  const a = after as Record<string, unknown>;
  for (const f of IMMUTABLE_FIELDS) {
    if (f in b && f in a && b[f] !== a[f]) {
      throw new Error(
        `D4 violation: immutable field '${f}' changed on ${positionPda} ` +
          `(${String(b[f])} -> ${String(a[f])})`,
      );
    }
  }
}

/**
 * A fresh deposit becomes a position whose maturity may already have passed.
 * Zero-duration Vault NFTs are a supported product, not an edge case
 * (blueprint §C.6.2), so this is an ordinary code path.
 */
export function isVaultNft(p: PositionLike, createdTs: number): boolean {
  return p.unlockTs <= createdTs;
}
