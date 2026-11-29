/**
 * Slot watermark and gap detection.
 *
 * This is the only thing standing between a dropped stream connection and
 * silent data loss. A gap that is not recorded is a set of events the system
 * will never know it is missing — so a gap is a WORK ITEM, never a log line.
 *
 * Pure functions: no DB, no clock, no network. Fully testable.
 */

import type { BatchPlan, SlotGap, Watermark } from './types.ts';

/**
 * Decide what to do with an incoming slot batch.
 *
 *   slot <= lastSlot      already applied, skip (idempotent replay)
 *   slot >  finalizedSlot not finalized yet, skip — we only index finalized
 *   slot == lastSlot + 1  contiguous, apply
 *   slot >  lastSlot + 1  apply AND record the hole
 */
export function planBatch(w: Watermark, slot: number): BatchPlan {
  if (!Number.isInteger(slot) || slot < 0) {
    throw new Error(`invalid slot: ${slot}`);
  }
  if (slot <= w.lastSlot) return { action: 'skip', reason: 'already-applied' };
  if (slot > w.finalizedSlot) return { action: 'skip', reason: 'not-finalized' };

  const gap: SlotGap | null =
    slot > w.lastSlot + 1 ? { fromSlot: w.lastSlot + 1, toSlot: slot - 1 } : null;

  return { action: 'apply', slot, gap };
}

/**
 * Coalesce overlapping and adjacent gaps.
 *
 * Restart churn produces many small adjacent holes; backfilling them as one
 * range is dramatically cheaper than issuing a request per slot.
 */
export function mergeGaps(gaps: readonly SlotGap[]): SlotGap[] {
  if (gaps.length === 0) return [];
  const sorted = [...gaps].sort((a, b) => a.fromSlot - b.fromSlot);
  const out: SlotGap[] = [{ ...sorted[0]! }];

  for (let i = 1; i < sorted.length; i++) {
    const g = sorted[i]!;
    const last = out[out.length - 1]!;
    // Adjacent counts as overlapping: [10,12] and [13,15] become [10,15].
    if (g.fromSlot <= last.toSlot + 1) {
      out[out.length - 1] = {
        fromSlot: last.fromSlot,
        toSlot: Math.max(last.toSlot, g.toSlot),
      };
    } else {
      out.push({ ...g });
    }
  }
  return out;
}

/**
 * Split a gap into bounded chunks for backfill.
 *
 * A cold start is a gap of hundreds of millions of slots. Requesting it as a
 * single range would time out or exhaust memory, so the backfiller always
 * works in chunks it can finish and checkpoint.
 *
 * Returned newest-first: recent history is what users are looking at, so it
 * should become correct before the distant past does.
 */
export function chunkGap(gap: SlotGap, maxSpan: number): SlotGap[] {
  if (maxSpan < 1) throw new Error(`maxSpan must be >= 1, got ${maxSpan}`);
  if (gap.toSlot < gap.fromSlot) return [];

  const out: SlotGap[] = [];
  let hi = gap.toSlot;
  while (hi >= gap.fromSlot) {
    const lo = Math.max(gap.fromSlot, hi - maxSpan + 1);
    out.push({ fromSlot: lo, toSlot: hi });
    if (lo === gap.fromSlot) break;
    hi = lo - 1;
  }
  return out;
}

/** Remove the covered span from a gap, returning whatever is still missing. */
export function subtractGap(gap: SlotGap, filled: SlotGap): SlotGap[] {
  if (filled.toSlot < gap.fromSlot || filled.fromSlot > gap.toSlot) return [{ ...gap }];
  const out: SlotGap[] = [];
  if (filled.fromSlot > gap.fromSlot) out.push({ fromSlot: gap.fromSlot, toSlot: filled.fromSlot - 1 });
  if (filled.toSlot < gap.toSlot) out.push({ fromSlot: filled.toSlot + 1, toSlot: gap.toSlot });
  return out;
}

export function gapSize(g: SlotGap): number {
  return Math.max(0, g.toSlot - g.fromSlot + 1);
}

/** Total slots still outstanding — the number the staleness alert watches. */
export function totalMissing(gaps: readonly SlotGap[]): number {
  return mergeGaps(gaps).reduce((n, g) => n + gapSize(g), 0);
}

/**
 * A cold start is modelled as one enormous gap, so startup and incident
 * recovery run through exactly the same backfill path. One implementation
 * means one set of bugs and one set of tests.
 */
export function coldStartGap(deploymentSlot: number, headSlot: number): SlotGap | null {
  if (headSlot < deploymentSlot) return null;
  return { fromSlot: deploymentSlot, toSlot: headSlot };
}

/** Lag in slots. ~400ms per slot, so 150 slots ≈ 60s — the alert threshold. */
export function lagSlots(w: Watermark): number {
  return Math.max(0, w.finalizedSlot - w.lastSlot);
}
