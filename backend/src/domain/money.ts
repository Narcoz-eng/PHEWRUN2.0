/**
 * Par, market, and the values derived from the gap between them.
 *
 * Rule enforced throughout: par and market are NEVER summed. Par is the
 * vault's on-chain obligation; market is one seller's opinion. Adding them
 * produces a number that means nothing, so no function here returns one.
 */

import type { FinancialTier, ListingLike, PositionLike } from './types.ts';
import { FINANCIAL_TIERS } from './types.ts';

export const BPS = 10_000n;
export const LAMPORTS_PER_SOL = 1_000_000_000n;

/**
 * Par: what the position redeems for, in token base units.
 * This is `amount_received` — the vault's actual post-transfer balance — and
 * never the amount the user sent, because transfer-fee mints differ.
 */
export function par(p: PositionLike): bigint {
  return p.amountReceived;
}

/** Market price in lamports, or null when there is no open listing. */
export function market(l: ListingLike | null | undefined): bigint | null {
  return l && l.status === 'OPEN' ? l.priceLamports : null;
}

/**
 * Premium (+) or discount (−) of market to par, in basis points.
 *
 * Both sides must already be in the same unit (lamports). Returns null when
 * either side is unknown — an unlisted position has no deviation, and
 * rendering 0 would imply "trading exactly at par", which is a different and
 * false claim.
 */
export function deviationBps(
  marketLamports: bigint | null,
  parLamports: bigint | null,
): number | null {
  if (marketLamports === null || parLamports === null || parLamports === 0n) return null;
  return Number(((marketLamports - parLamports) * BPS) / parLamports);
}

/**
 * Yield to unlock, annualised, as a fraction (0.243 = 24.3%).
 *
 * Only meaningful at a discount: buying above par and holding to maturity is a
 * guaranteed loss, so we return null rather than a negative "yield" that a UI
 * might render as if it were a rate.
 *
 * Returns Infinity for an already-matured position bought below par — that is
 * instant arbitrage, not an annual rate, and callers must render it as such.
 *
 * Floating point is acceptable here and only here: this is a display metric,
 * never an amount that moves.
 */
export function yieldToUnlock(
  marketLamports: bigint | null,
  parLamports: bigint | null,
  secondsToUnlock: number,
): number | null {
  if (marketLamports === null || parLamports === null) return null;
  if (marketLamports <= 0n || parLamports <= 0n) return null;
  if (marketLamports >= parLamports) return null;
  if (secondsToUnlock <= 0) return Number.POSITIVE_INFINITY;

  const ratio = Number(parLamports) / Number(marketLamports);
  const years = secondsToUnlock / 31_536_000;
  return ratio ** (1 / years) - 1;
}

/**
 * Financial tier from the on-chain amount against the collection's frozen
 * thresholds. Deterministic, contains no randomness, and is snapshotted at
 * creation so a later threshold revision cannot reclassify a past position.
 *
 * `thresholds` must be ascending and the same length as FINANCIAL_TIERS.
 */
export function tierOf(
  amountReceived: bigint,
  thresholds: readonly bigint[],
): FinancialTier {
  if (thresholds.length !== FINANCIAL_TIERS.length) {
    throw new Error(
      `tier thresholds must have ${FINANCIAL_TIERS.length} entries, got ${thresholds.length}`,
    );
  }
  let tier: FinancialTier = FINANCIAL_TIERS[0]!;
  for (let i = 0; i < thresholds.length; i++) {
    if (amountReceived >= thresholds[i]!) tier = FINANCIAL_TIERS[i]!;
    else break;
  }
  return tier;
}

/**
 * Value a token amount in lamports using a price expressed as
 * lamports-per-whole-token. Integer maths throughout; no float ever touches
 * a quantity that is displayed next to the word "par".
 */
export function valueInLamports(
  amountBaseUnits: bigint,
  decimals: number,
  lamportsPerWholeToken: bigint,
): bigint {
  const scale = 10n ** BigInt(decimals);
  return (amountBaseUnits * lamportsPerWholeToken) / scale;
}

/** Format base units for display. Never used for arithmetic. */
export function formatAmount(
  baseUnits: bigint,
  decimals: number,
  maxFractionDigits = 4,
): string {
  const scale = 10n ** BigInt(decimals);
  const whole = baseUnits / scale;
  const frac = baseUnits % scale;
  if (frac === 0n) return whole.toLocaleString('en-US');
  const fracStr = frac.toString().padStart(decimals, '0')
    .slice(0, maxFractionDigits).replace(/0+$/, '');
  return fracStr
    ? `${whole.toLocaleString('en-US')}.${fracStr}`
    : whole.toLocaleString('en-US');
}

/**
 * A portfolio total. Two figures, deliberately never collapsed into one.
 * There is no `total` field and there will not be one.
 */
export interface PortfolioTotals {
  readonly parLamports: bigint;
  readonly marketLamports: bigint;
  readonly deviationBps: number | null;
  readonly redeemableParLamports: bigint;
  readonly positionCount: number;
  readonly redeemableCount: number;
}

export function portfolioTotals(
  rows: readonly {
    parLamports: bigint | null;
    marketLamports: bigint | null;
    redeemable: boolean;
  }[],
): PortfolioTotals {
  let p = 0n, m = 0n, r = 0n, rc = 0;
  for (const row of rows) {
    if (row.parLamports !== null) {
      p += row.parLamports;
      if (row.redeemable) { r += row.parLamports; rc++; }
    }
    // Unlisted positions contribute nothing to market value. We do NOT
    // substitute par as an estimate — that would quietly turn an obligation
    // into a quote.
    if (row.marketLamports !== null) m += row.marketLamports;
  }
  return {
    parLamports: p,
    marketLamports: m,
    deviationBps: deviationBps(m, p),
    redeemableParLamports: r,
    positionCount: rows.length,
    redeemableCount: rc,
  };
}
