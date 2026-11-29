/**
 * Ingest tests.
 *
 * These cover the failure modes that actually happen in production — dropped
 * streams, replayed batches, out-of-order delivery — rather than only the
 * happy path. If one of these regresses, the database starts disagreeing with
 * the chain, which is the worst failure this system has.
 */

import { describe, it } from 'node:test';
import assert from 'node:assert/strict';

import {
  chunkGap, coldStartGap, gapSize, lagSlots, mergeGaps, planBatch,
  subtractGap, totalMissing,
} from './watermark.ts';
import { affectedTables, orderWithinSlot, projectNft, projectPosition } from './project.ts';
import { Reader, DecodeError, fromBase58, toBase58 } from './reader.ts';
import type { DecodedEvent, NftRow, PositionRow, Watermark } from './types.ts';
import { assertStatusTransition } from '../../domain/state.ts';

const W = (lastSlot: number, finalizedSlot = lastSlot + 1000): Watermark =>
  ({ stream: 'phew_lock', lastSlot, finalizedSlot });

const ref = (slot: number, ix = 0, sig = 'sig' + slot) =>
  ({ signature: sig, instructionIndex: ix, slot, blockTs: 1_700_000_000 + slot });

/* ───────────────────────── watermark ───────────────────────── */

describe('planBatch', () => {
  it('applies a contiguous slot with no gap', () => {
    assert.deepEqual(planBatch(W(100), 101), { action: 'apply', slot: 101, gap: null });
  });

  it('records the hole when slots are skipped — never silently', () => {
    const p = planBatch(W(100), 105);
    assert.equal(p.action, 'apply');
    assert.deepEqual(p.action === 'apply' && p.gap, { fromSlot: 101, toSlot: 104 });
  });

  it('skips a replayed slot', () => {
    assert.deepEqual(planBatch(W(100), 100), { action: 'skip', reason: 'already-applied' });
    assert.deepEqual(planBatch(W(100), 50), { action: 'skip', reason: 'already-applied' });
  });

  it('refuses anything past the finalized slot', () => {
    // We index finalized only, which removes fork handling from the DB entirely.
    assert.deepEqual(planBatch(W(100, 200), 201), { action: 'skip', reason: 'not-finalized' });
    assert.equal(planBatch(W(100, 200), 200).action, 'apply');
  });

  it('rejects a nonsense slot loudly', () => {
    assert.throws(() => planBatch(W(100), -1), /invalid slot/);
    assert.throws(() => planBatch(W(100), 1.5), /invalid slot/);
  });
});

describe('mergeGaps', () => {
  it('merges overlapping ranges', () => {
    assert.deepEqual(mergeGaps([{ fromSlot: 1, toSlot: 10 }, { fromSlot: 5, toSlot: 20 }]),
      [{ fromSlot: 1, toSlot: 20 }]);
  });

  it('merges adjacent ranges — restart churn produces many of these', () => {
    assert.deepEqual(mergeGaps([{ fromSlot: 10, toSlot: 12 }, { fromSlot: 13, toSlot: 15 }]),
      [{ fromSlot: 10, toSlot: 15 }]);
  });

  it('keeps genuinely separate ranges apart', () => {
    assert.deepEqual(mergeGaps([{ fromSlot: 10, toSlot: 12 }, { fromSlot: 20, toSlot: 25 }]),
      [{ fromSlot: 10, toSlot: 12 }, { fromSlot: 20, toSlot: 25 }]);
  });

  it('is order-independent', () => {
    const a = mergeGaps([{ fromSlot: 20, toSlot: 25 }, { fromSlot: 1, toSlot: 5 }, { fromSlot: 6, toSlot: 19 }]);
    assert.deepEqual(a, [{ fromSlot: 1, toSlot: 25 }]);
  });

  it('handles the empty case', () => {
    assert.deepEqual(mergeGaps([]), []);
  });
});

describe('chunkGap', () => {
  it('splits a large range into bounded chunks', () => {
    const c = chunkGap({ fromSlot: 1, toSlot: 250 }, 100);
    assert.equal(c.length, 3);
    assert.equal(c.reduce((n, g) => n + gapSize(g), 0), 250);
  });

  it('returns newest-first so recent history becomes correct first', () => {
    const c = chunkGap({ fromSlot: 1, toSlot: 250 }, 100);
    assert.deepEqual(c[0], { fromSlot: 151, toSlot: 250 });
    assert.deepEqual(c[c.length - 1], { fromSlot: 1, toSlot: 50 });
  });

  it('covers the range exactly with no overlap and no hole', () => {
    const c = chunkGap({ fromSlot: 7, toSlot: 7 + 997 }, 73).sort((a, b) => a.fromSlot - b.fromSlot);
    assert.equal(c[0]!.fromSlot, 7);
    assert.equal(c[c.length - 1]!.toSlot, 1004);
    for (let i = 1; i < c.length; i++) {
      assert.equal(c[i]!.fromSlot, c[i - 1]!.toSlot + 1, `chunk ${i} must abut the previous`);
    }
  });

  it('handles a single-slot gap', () => {
    assert.deepEqual(chunkGap({ fromSlot: 5, toSlot: 5 }, 100), [{ fromSlot: 5, toSlot: 5 }]);
  });

  it('rejects a zero span rather than looping forever', () => {
    assert.throws(() => chunkGap({ fromSlot: 1, toSlot: 10 }, 0), /maxSpan/);
  });
});

describe('subtractGap', () => {
  it('splits a gap filled in the middle', () => {
    assert.deepEqual(subtractGap({ fromSlot: 1, toSlot: 100 }, { fromSlot: 40, toSlot: 60 }),
      [{ fromSlot: 1, toSlot: 39 }, { fromSlot: 61, toSlot: 100 }]);
  });
  it('fully consumes a gap', () => {
    assert.deepEqual(subtractGap({ fromSlot: 10, toSlot: 20 }, { fromSlot: 1, toSlot: 100 }), []);
  });
  it('leaves a non-overlapping gap untouched', () => {
    assert.deepEqual(subtractGap({ fromSlot: 10, toSlot: 20 }, { fromSlot: 50, toSlot: 60 }),
      [{ fromSlot: 10, toSlot: 20 }]);
  });
});

describe('cold start and lag', () => {
  it('models a cold start as one large gap, reusing the backfill path', () => {
    const g = coldStartGap(1_000, 5_000)!;
    assert.deepEqual(g, { fromSlot: 1_000, toSlot: 5_000 });
    assert.equal(gapSize(g), 4_001);
  });
  it('returns null when head is behind deployment', () => {
    assert.equal(coldStartGap(5_000, 1_000), null);
  });
  it('reports lag and never goes negative', () => {
    assert.equal(lagSlots(W(100, 250)), 150);
    assert.equal(lagSlots(W(300, 250)), 0);
  });
  it('totals outstanding slots across overlapping gaps without double counting', () => {
    assert.equal(totalMissing([{ fromSlot: 1, toSlot: 10 }, { fromSlot: 5, toSlot: 20 }]), 20);
  });
});

/* ───────────────────────── projection ───────────────────────── */

const LOCK = (slot: number): DecodedEvent => ({
  ...ref(slot), kind: 'LOCK_CREATED',
  positionPda: 'PDA1', asset: 'ASSET1', collectionId: 'vault-apes',
  tokenMint: 'MINT1', product: 'TOKEN_LOCK', amountReceived: 1_000n,
  unlockTs: 2_000_000_000, createdTs: 1_700_000_000, financialTier: 'GOLD',
  originalDepositor: 'WALLET_A', vaultAta: 'VAULT1',
});

const REDEEM = (slot: number, amount = 1_000n): DecodedEvent => ({
  ...ref(slot), kind: 'REDEEMED',
  positionPda: 'PDA1', asset: 'ASSET1', claimant: 'WALLET_B',
  redeemedAmount: amount, redeemedTs: 2_000_000_100, disposition: 'BURN',
});

const base = (over: Partial<PositionRow> = {}): PositionRow => {
  const r = projectPosition(null, LOCK(10));
  assert.equal(r.outcome, 'insert');
  return { ...(r as { row: PositionRow }).row, ...over };
};

describe('projectPosition', () => {
  it('creates a position from LOCK_CREATED', () => {
    const r = projectPosition(null, LOCK(10));
    assert.equal(r.outcome, 'insert');
    const row = (r as { row: PositionRow }).row;
    assert.equal(row.storedStatus, 'ACTIVE');
    assert.equal(row.amountReceived, 1_000n);
    assert.equal(row.updatedSlot, 10);
  });

  it('treats a replayed LOCK_CREATED as a no-op', () => {
    const r = projectPosition(base(), LOCK(10));
    assert.deepEqual(r, { outcome: 'ignored', reason: 'already-applied' });
  });

  it('applies a redemption', () => {
    const r = projectPosition(base(), REDEEM(20));
    assert.equal(r.outcome, 'update');
    const row = (r as { row: PositionRow }).row;
    assert.equal(row.storedStatus, 'REDEEMED');
    assert.equal(row.redeemedAmount, 1_000n);
    assert.equal(row.updatedSlot, 20);
  });

  it('ignores a redemption replay instead of double-counting', () => {
    const redeemed = projectPosition(base(), REDEEM(20));
    const again = projectPosition((redeemed as { row: PositionRow }).row, REDEEM(20));
    assert.deepEqual(again, { outcome: 'ignored', reason: 'already-applied' });
  });

  it('ignores an out-of-order older observation', () => {
    // An at-least-once stream WILL redeliver out of order. This must be
    // harmless, not merely survivable.
    const cur = base({ updatedSlot: 50 });
    assert.deepEqual(projectPosition(cur, REDEEM(20)), { outcome: 'ignored', reason: 'stale-slot' });
  });

  it('ignores events for a position it has never seen', () => {
    assert.deepEqual(projectPosition(null, REDEEM(20)), { outcome: 'ignored', reason: 'unknown-target' });
  });

  it('accumulates coupon claims', () => {
    const r1 = projectPosition(base(), { ...ref(21), kind: 'COUPON_CLAIMED', positionPda: 'PDA1', claimant: 'W', amountA: 5n, amountB: 7n });
    const row1 = (r1 as { row: PositionRow }).row;
    assert.equal(row1.couponAccrued, 12n);
    const r2 = projectPosition(row1, { ...ref(22), kind: 'COUPON_CLAIMED', positionPda: 'PDA1', claimant: 'W', amountA: 3n, amountB: 0n });
    assert.equal((r2 as { row: PositionRow }).row.couponAccrued, 15n);
  });

  it('NEVER lets a redeemed position return to active (D2)', () => {
    const redeemed = base({ storedStatus: 'REDEEMED', redeemedTs: 1, redeemedAmount: 1_000n });
    // The projector short-circuits on already-applied, so a redeemed position
    // is inert. The guard underneath is asserted directly as a second line.
    assert.throws(() => assertStatusTransition('REDEEMED', 'ACTIVE', 'PDA1'), /D2/);
    assert.equal(projectPosition(redeemed, REDEEM(99)).outcome, 'ignored');
  });

  it('never mutates terms on any transition (D4)', () => {
    const before = base();
    const after = (projectPosition(before, REDEEM(20)) as { row: PositionRow }).row;
    assert.equal(after.unlockTs, before.unlockTs);
    assert.equal(after.amountReceived, before.amountReceived);
    assert.equal(after.tokenMint, before.tokenMint);
    assert.equal(after.createdTs, before.createdTs);
  });

  it('does not mutate the input row', () => {
    const before = base();
    projectPosition(before, REDEEM(20));
    assert.equal(before.storedStatus, 'ACTIVE', 'projector must be pure');
  });
});

describe('projectNft', () => {
  const nft = (over: Partial<NftRow> = {}): NftRow => ({
    asset: 'ASSET1', owner: 'A', revealStatus: 'PENDING_REVEAL',
    rarityBand: null, burned: false, updatedSlot: 10, ...over,
  });

  it('transfers ownership', () => {
    const r = projectNft(nft(), { ...ref(20), kind: 'TRANSFERRED', asset: 'ASSET1', from: 'A', to: 'B' });
    assert.equal((r as { row: NftRow }).row.owner, 'B');
  });

  it('a transfer touches NOTHING on the position', () => {
    // The single most important domain property: selling the NFT moves the
    // claim, it does not reset, extend, or alter the lock.
    const pos = base();
    const r = projectPosition(pos, { ...ref(20), kind: 'TRANSFERRED', asset: 'ASSET1', from: 'A', to: 'B' });
    assert.equal(r.outcome, 'ignored');
  });

  it('reveals once and refuses a second reveal', () => {
    const r1 = projectNft(nft(), { ...ref(20), kind: 'REVEALED', asset: 'ASSET1', rarityBand: 'EPIC', roll: 1234, applicableBps: 1500, vrfRequest: 'VRF1', drawAttempts: 0 });
    const row = (r1 as { row: NftRow }).row;
    assert.equal(row.rarityBand, 'EPIC');
    // A silent overwrite would be indistinguishable from a reroll.
    const r2 = projectNft(row, { ...ref(21), kind: 'REVEALED', asset: 'ASSET1', rarityBand: 'MYTHIC', roll: 1, applicableBps: 150, vrfRequest: 'VRF2', drawAttempts: 0 });
    assert.deepEqual(r2, { outcome: 'ignored', reason: 'already-applied' });
  });

  it('a sale moves ownership to the buyer', () => {
    const r = projectNft(nft(), { ...ref(30), kind: 'SOLD', asset: 'ASSET1', buyer: 'C', seller: 'A', priceLamports: 5n, feeLamports: 1n, royaltyLamports: 0n });
    assert.equal((r as { row: NftRow }).row.owner, 'C');
  });

  it('rejects stale NFT events too', () => {
    const r = projectNft(nft({ updatedSlot: 99 }), { ...ref(20), kind: 'TRANSFERRED', asset: 'ASSET1', from: 'A', to: 'B' });
    assert.deepEqual(r, { outcome: 'ignored', reason: 'stale-slot' });
  });
});

describe('ordering and table targeting', () => {
  it('orders deterministically within a slot', () => {
    const evs = [
      { ...ref(5, 2, 'sigB') } as DecodedEvent,
      { ...ref(5, 0, 'sigA') } as DecodedEvent,
      { ...ref(4, 9, 'sigZ') } as DecodedEvent,
      { ...ref(5, 1, 'sigA') } as DecodedEvent,
    ];
    const o = orderWithinSlot(evs);
    assert.deepEqual(o.map(e => [e.slot, e.signature, e.instructionIndex]),
      [[4, 'sigZ', 9], [5, 'sigA', 0], [5, 'sigA', 1], [5, 'sigB', 2]]);
  });

  it('is stable across shuffles — the reconciler depends on this', () => {
    const evs = [ref(1, 0, 'a'), ref(1, 1, 'a'), ref(2, 0, 'b')] as DecodedEvent[];
    const a = orderWithinSlot(evs).map(e => e.signature + e.instructionIndex);
    const b = orderWithinSlot([...evs].reverse()).map(e => e.signature + e.instructionIndex);
    assert.deepEqual(a, b);
  });

  it('knows which tables each event touches', () => {
    assert.deepEqual(affectedTables(LOCK(1)), ['positions']);
    assert.deepEqual(affectedTables(REDEEM(1)), ['positions', 'nfts']);
  });
});

/* ───────────────────────── binary reader ───────────────────────── */

describe('Reader', () => {
  const buf = (...b: number[]) => new Uint8Array(b);

  it('reads little-endian integers', () => {
    assert.equal(new Reader(buf(0x01, 0x02)).u16(), 0x0201);
    assert.equal(new Reader(buf(1, 0, 0, 0, 0, 0, 0, 0)).u64(), 1n);
    assert.equal(new Reader(buf(0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff)).u64(), 18446744073709551615n);
  });

  it('reads u128 across both halves', () => {
    const b = new Uint8Array(16); b[8] = 1;        // 2^64
    assert.equal(new Reader(b).u128(), 1n << 64n);
  });

  it('THROWS on truncation rather than returning a plausible number', () => {
    assert.throws(() => new Reader(buf(1, 2)).u64(), DecodeError);
    assert.throws(() => new Reader(new Uint8Array(0)).u8(), /truncated/);
  });

  it('rejects an implausible timestamp instead of making a lock look expired', () => {
    const b = new Uint8Array(8); b.fill(0xff); b[7] = 0x7f;   // huge i64
    assert.throws(() => new Reader(b).i64AsTimestamp(), /out of plausible range/);
  });

  it('rejects a non-0/1 bool, which means we are misaligned', () => {
    assert.throws(() => new Reader(buf(7)).bool(), /invalid bool/);
  });

  it('rejects an unknown enum discriminant', () => {
    assert.throws(() => new Reader(buf(9)).enumVariant(['A', 'B'] as const), /unknown enum discriminant/);
    assert.equal(new Reader(buf(1)).enumVariant(['A', 'B'] as const), 'B');
  });

  it('flags unexpected trailing bytes — the on-chain layout may have changed', () => {
    const r = new Reader(buf(1, 2, 3)); r.u8();
    assert.throws(() => r.assertConsumed('LockPosition'), /trailing bytes/);
    assert.doesNotThrow(() => r.assertConsumed('CoreAsset', { allowTrailing: true }));
  });

  it('round-trips base58 including leading zeros', () => {
    const cases = [
      new Uint8Array(32),                              // all zeros
      Uint8Array.from({ length: 32 }, (_, i) => i),
      Uint8Array.from({ length: 32 }, () => 255),
      buf(0, 0, 1, 2, 3),
    ];
    for (const c of cases) {
      assert.deepEqual(fromBase58(toBase58(c)), c, `round-trip ${c.slice(0, 4)}`);
    }
  });

  it('produces pubkeys in the 32..44 char range the DB CHECK expects', () => {
    const s = toBase58(Uint8Array.from({ length: 32 }, (_, i) => (i * 7 + 3) & 0xff));
    assert.ok(s.length >= 32 && s.length <= 44, `got length ${s.length}`);
    assert.match(s, /^[1-9A-HJ-NP-Za-km-z]+$/);
  });

  it('rejects invalid base58 characters', () => {
    assert.throws(() => fromBase58('abc0def'), /invalid base58/);   // '0' is not in the alphabet
  });
});
