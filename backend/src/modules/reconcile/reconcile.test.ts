/**
 * Reconciliation tests.
 *
 * The four indexer-data pathologies the closure brief names each get their own
 * section — corrupted, missing, delayed, duplicated — plus the two things that
 * matter more than any of them: that a custody divergence is never "repaired",
 * and that a rerun is a no-op.
 *
 * Everything here is pure. No database, no RPC, no clock.
 */

import { describe, it } from 'node:test';
import assert from 'node:assert/strict';

import { compareOwnership, comparePosition, planRepairs, reconcile, worstSeverity } from './compare.ts';
import {
  decodeAssetOwnerOrBurned,
  decodeLockPosition,
  isBurnedAssetAccount,
  toBase58,
} from './decode.ts';
import { runReconciliation, type ChainReader, type IndexStore } from './service.ts';
import {
  CUSTODY_CODES,
  DEFAULT_OPTIONS,
  IMMUTABLE_CODES,
  type ChainPosition,
  type Divergence,
  type IndexRepair,
  type IndexedNft,
  type IndexedPosition,
} from './types.ts';

// ───────────────────────────────────────────────────────────────  fixtures ──

/**
 * Fixture pubkeys.
 *
 * Generated from bytes rather than written as literals, for two reasons: a
 * hand-typed string is easy to get wrong (base58 has no `0`, `O`, `I` or `l`,
 * and the first version of this file used `Collection…`, which is not a
 * pubkey at all), and keeping the bytes means the test-local encoder never
 * needs a base58 *decoder*. One fewer hand-rolled codec in the thing that is
 * meant to be checking a codec.
 */
const BYTES = new Map<string, Uint8Array>();

function pk(tag: number): string {
  const b = new Uint8Array(32);
  for (let i = 0; i < 32; i++) b[i] = (tag * 31 + i * 7 + 1) & 0xff;
  const s = toBase58(b);
  BYTES.set(s, b);
  return s;
}

function bytesOf(key: string): Uint8Array {
  const b = BYTES.get(key);
  if (!b) throw new Error(`fixture pubkey ${key} was not created by pk()`);
  return b;
}

const PDA = pk(1);
const ASSET = pk(2);
const MINT = pk(3);
const VAULT = pk(4);
const OWNER = pk(5);
const DEPOSITOR = pk(6);
const TOKEN = pk(7);
const COLLECTION = pk(8);
const OTHER_PDA = pk(9);

/** A healthy ACTIVE position: vault fully backs the recorded par. */
function chainActive(over: Partial<ChainPosition> = {}): ChainPosition {
  return {
    positionPda: PDA,
    asset: ASSET,
    collection: COLLECTION,
    tokenMint: MINT,
    tokenProgram: TOKEN,
    product: 'TOKEN_LOCK',
    amountReceived: 100_000n,
    unlockTs: 2_000_000,
    createdTs: 1_000_000,
    storedStatus: 'ACTIVE',
    disposition: null,
    redeemedTs: null,
    redeemedAmount: null,
    originalDepositor: DEPOSITOR,
    vaultAta: VAULT,
    vaultBalance: 100_000n,
    assetOwner: OWNER,
    observedSlot: 10_000,
    ...over,
  };
}

function chainRedeemed(over: Partial<ChainPosition> = {}): ChainPosition {
  return chainActive({
    storedStatus: 'REDEEMED',
    disposition: 'BURN',
    redeemedTs: 2_000_500,
    redeemedAmount: 100_000n,
    vaultBalance: 0n,
    ...over,
  });
}

/** The matching index row — correct by construction. */
function indexOf(c: ChainPosition, over: Partial<IndexedPosition> = {}): IndexedPosition {
  return {
    positionPda: c.positionPda,
    asset: c.asset,
    tokenMint: c.tokenMint,
    product: c.product,
    amountReceived: c.amountReceived,
    unlockTs: c.unlockTs,
    createdTs: c.createdTs,
    storedStatus: c.storedStatus,
    disposition: c.disposition,
    redeemedTs: c.redeemedTs,
    redeemedAmount: c.redeemedAmount,
    originalDepositor: c.originalDepositor,
    vaultAta: c.vaultAta,
    updatedSlot: c.observedSlot,
    ...over,
  };
}

function nftOf(c: ChainPosition, over: Partial<IndexedNft> = {}): IndexedNft {
  return {
    asset: c.asset,
    owner: c.assetOwner ?? OWNER,
    burned: false,
    updatedSlot: c.observedSlot,
    ...over,
  };
}

const codes = (ds: readonly Divergence[]) => ds.map((d) => d.code).sort();

// ─────────────────────────────────────────────────────────── the happy path ──

describe('a healthy system reconciles to nothing', () => {
  it('reports clean when chain and index agree, ACTIVE', () => {
    const c = chainActive();
    const r = reconcile([c], [indexOf(c)], [nftOf(c)]);
    assert.deepEqual(r.divergences, []);
    assert.equal(r.clean, true);
    assert.equal(r.repairs.length, 0);
    assert.equal(r.alerts.length, 0);
    assert.equal(worstSeverity(r.divergences), 'NONE');
  });

  it('reports clean when chain and index agree, REDEEMED and vault drained', () => {
    const c = chainRedeemed();
    const r = reconcile([c], [indexOf(c)], [nftOf(c)]);
    assert.equal(r.clean, true);
  });

  it('an empty chain and an empty index is clean, not an error', () => {
    const r = reconcile([], [], []);
    assert.equal(r.clean, true);
    assert.equal(r.chainPositionsRead, 0);
  });

  it('a surplus in the vault is NOT a finding', () => {
    // The vault is a plain ATA; anyone may transfer tokens in. Redemption pays
    // exactly amount_received either way, so a surplus harms nobody.
    const c = chainActive({ vaultBalance: 150_000n });
    assert.deepEqual(comparePosition(c, indexOf(c)), []);
  });
});

// ──────────────────────────────────────────────────── 1. MISSING index data ──

describe('missing indexer data', () => {
  it('a position on chain with no indexed row is MISSING_IN_INDEX and repairable', () => {
    const c = chainActive();
    const r = reconcile([c], [], []);
    assert.deepEqual(codes(r.divergences), ['MISSING_IN_INDEX', 'MISSING_IN_INDEX']);
    const pos = r.divergences.find((d) => d.field === undefined)!;
    assert.equal(pos.action, 'REPAIR_INDEX');
    assert.equal(pos.severity, 'HIGH');
    // Two repairs, one per table: the position row and the nft row are
    // separate writes, because a position upsert does not touch `nfts`.
    assert.deepEqual(r.repairs.map((x) => x.kind).sort(), ['UPSERT_NFT_OWNER', 'UPSERT_POSITION']);
    // No row exists, so the guard is null: an insert, not a guarded update.
    assert.ok(r.repairs.every((x) => x.expectedUpdatedSlot === null));
    assert.equal(r.repairs[0]!.chain.amountReceived, 100_000n);
  });

  it('a missing nft row is reported separately from the position', () => {
    const c = chainActive();
    const ds = compareOwnership(c, null);
    assert.equal(ds.length, 1);
    assert.equal(ds[0]!.code, 'MISSING_IN_INDEX');
    assert.equal(ds[0]!.field, 'owner');
  });

  it('an indexed position with NO chain account is a PHANTOM and is never silently deleted', () => {
    const c = chainActive();
    const r = reconcile([], [indexOf(c)], []);
    const phantom = r.divergences.find((d) => d.code === 'PHANTOM_IN_INDEX')!;
    assert.ok(phantom, 'phantom must be detected');
    assert.equal(phantom.severity, 'CRITICAL');
    // Repairable in principle, but planRepairs emits nothing: there is no
    // chain record to copy, and deleting a row the API serves is a decision
    // for a human. The finding stands; the write does not happen.
    assert.equal(r.repairs.length, 0);
  });

  it('an orphan nft row is reported', () => {
    const r = reconcile([], [], [{ asset: ASSET, owner: OWNER, burned: false, updatedSlot: 1 }]);
    assert.deepEqual(codes(r.divergences), ['ORPHAN_NFT_IN_INDEX']);
  });
});

// ────────────────────────────────────────────────── 2. CORRUPTED index data ──

describe('corrupted indexer data', () => {
  it('an altered immutable term is CRITICAL at any lag (D4)', () => {
    const c = chainActive();
    // unlock_ts cannot change on chain. If the index disagrees, no amount of
    // slot lag explains it — the indexer wrote a maturity date that was never
    // on chain, which is the worst bug this system could have.
    const bad = indexOf(c, { unlockTs: 9_999_999, updatedSlot: c.observedSlot - 1 });
    const ds = comparePosition(c, bad);
    const term = ds.find((d) => d.code === 'TERMS_MISMATCH')!;
    assert.equal(term.severity, 'CRITICAL');
    // ALERT_ONLY, not REPAIR_INDEX: positions_guard refuses to rewrite a D4
    // field, and routing around that trigger is the one capability it exists
    // to deny. Found by running the repair against a real Postgres.
    assert.equal(term.action, 'ALERT_ONLY');
    assert.equal(term.field, 'unlockTs');
    assert.equal(term.chainValue, '2000000');
    assert.equal(term.indexValue, '9999999');
  });

  it('a wrong recorded principal is PRINCIPAL_MISMATCH, CRITICAL', () => {
    const c = chainActive();
    const ds = comparePosition(c, indexOf(c, { amountReceived: 99_000n }));
    assert.deepEqual(codes(ds), ['PRINCIPAL_MISMATCH']);
    assert.equal(ds[0]!.severity, 'CRITICAL');
    assert.equal(ds[0]!.action, 'ALERT_ONLY', 'amount_received is a D4 field');
    assert.equal(ds[0]!.chainValue, '100000');
    assert.equal(ds[0]!.indexValue, '99000');
  });

  it('an index that invents a redemption is CRITICAL and not excused as lag', () => {
    // stored_status is monotonic on chain (D2), so the index can never be
    // legitimately "ahead" of it. This direction told a user their position
    // was already spent.
    const c = chainActive();
    const ds = comparePosition(
      c,
      indexOf(c, { storedStatus: 'REDEEMED', redeemedTs: 123, redeemedAmount: 100_000n, updatedSlot: c.observedSlot - 1 }),
    );
    const d = ds.find((x) => x.code === 'STATUS_MISMATCH')!;
    assert.equal(d.severity, 'CRITICAL');
    assert.match(d.detail!, /not lag/);
  });

  it('wrong redemption details are reported field by field', () => {
    const c = chainRedeemed();
    const ds = comparePosition(
      c,
      indexOf(c, { redeemedAmount: 1n, redeemedTs: 7, disposition: 'KEEP' }),
    );
    assert.deepEqual(
      ds.map((d) => d.field).sort(),
      ['disposition', 'redeemedAmount', 'redeemedTs'],
    );
    // The disposition is cosmetic; the amount and timestamp are not.
    assert.equal(ds.find((d) => d.field === 'disposition')!.severity, 'MEDIUM');
    assert.equal(ds.find((d) => d.field === 'redeemedAmount')!.severity, 'HIGH');
  });

  it('a wrong NFT owner is HIGH but not CRITICAL, with the reason stated', () => {
    // The program reads ownership from the Core account, not from us, so a
    // wrong indexed owner cannot let the wrong person redeem. It can mislead a
    // marketplace buyer (R4), which is why it is not LOW either.
    const c = chainActive();
    const ds = compareOwnership(c, nftOf(c, { owner: DEPOSITOR, updatedSlot: 0 }));
    assert.equal(ds.length, 1);
    assert.equal(ds[0]!.code, 'OWNER_MISMATCH');
    assert.equal(ds[0]!.severity, 'HIGH');
  });

  it('corruption of immutable fields alerts and plans NO write', () => {
    // The architecture doc says "the chain always wins, repair and page". For
    // the D4 field set that is not implementable: positions_guard raises on
    // any UPDATE touching unlock_ts, amount_received, created_ts, asset,
    // token_mint, product or position_pda. So these alert instead.
    const c = chainActive();
    const r = reconcile(
      [c],
      [indexOf(c, { amountReceived: 1n, unlockTs: 5, createdTs: 6 })],
      [nftOf(c)],
    );
    assert.equal(r.repairs.length, 0, 'no automatic write to an immutable field');
    assert.ok(r.alerts.length >= 2, 'both the terms and the principal must alert');
    assert.ok(r.alerts.every((d) => d.severity === 'CRITICAL'));
    assert.equal(r.clean, false);
  });

  it('a repairable divergence alongside an immutable one still alerts, and repairs only the former', () => {
    const c = chainRedeemed({ observedSlot: 10_000 });
    const r = reconcile(
      [c],
      // Wrong par (immutable, alert) AND a wrong disposition (repairable).
      [indexOf(c, { amountReceived: 1n, disposition: 'KEEP' })],
      [nftOf(c)],
    );
    assert.ok(r.alerts.some((d) => d.code === 'PRINCIPAL_MISMATCH'));
    assert.equal(r.repairs.length, 1);
    assert.deepEqual(r.repairs[0]!.reason, ['REDEMPTION_DETAIL_MISMATCH']);
  });
});

// ──────────────────────────────────────────────────── 3. DELAYED index data ──

describe('delayed indexer data', () => {
  it('a redemption the index has not caught up to yet is STALE_PROJECTION, LOW', () => {
    // Reconciliation races the live indexer by design. Without a tolerance
    // window every single run would report noise, and a reconciler whose
    // output is always non-empty is a reconciler nobody reads.
    const c = chainRedeemed({ observedSlot: 10_000 });
    const behind = indexOf(c, {
      storedStatus: 'ACTIVE',
      redeemedTs: null,
      redeemedAmount: null,
      disposition: null,
      updatedSlot: 9_950, // 50 slots ≈ 20 s
    });
    const ds = comparePosition(c, behind);
    assert.deepEqual(codes(ds), ['STALE_PROJECTION']);
    assert.equal(ds[0]!.severity, 'LOW');
    assert.equal(ds[0]!.action, 'REPAIR_INDEX');
  });

  it('the same difference beyond the tolerance window is a real STATUS_MISMATCH', () => {
    const c = chainRedeemed({ observedSlot: 10_000 });
    const behind = indexOf(c, {
      storedStatus: 'ACTIVE',
      redeemedTs: null,
      redeemedAmount: null,
      disposition: null,
      updatedSlot: 9_000, // 1000 slots ≈ 7 min
    });
    const ds = comparePosition(c, behind);
    assert.deepEqual(codes(ds), ['STATUS_MISMATCH']);
    assert.equal(ds[0]!.severity, 'HIGH');
  });

  it('the boundary is exact and inclusive', () => {
    const mk = (lag: number) =>
      comparePosition(
        chainRedeemed({ observedSlot: 10_000 }),
        indexOf(chainRedeemed({ observedSlot: 10_000 }), {
          storedStatus: 'ACTIVE',
          redeemedTs: null,
          redeemedAmount: null,
          disposition: null,
          updatedSlot: 10_000 - lag,
        }),
      )[0]!;
    assert.equal(mk(DEFAULT_OPTIONS.staleToleranceSlots).code, 'STALE_PROJECTION');
    assert.equal(mk(DEFAULT_OPTIONS.staleToleranceSlots + 1).code, 'STATUS_MISMATCH');
  });

  it('lag never excuses an immutable term', () => {
    const c = chainActive({ observedSlot: 10_000 });
    const ds = comparePosition(c, indexOf(c, { unlockTs: 1, updatedSlot: 9_999 }));
    assert.equal(ds[0]!.code, 'TERMS_MISMATCH');
    assert.equal(ds[0]!.severity, 'CRITICAL');
  });

  it('a stale NFT owner within tolerance is LOW', () => {
    const c = chainActive({ observedSlot: 10_000 });
    const ds = compareOwnership(c, nftOf(c, { owner: DEPOSITOR, updatedSlot: 9_990 }));
    assert.equal(ds[0]!.code, 'STALE_PROJECTION');
    assert.equal(ds[0]!.severity, 'LOW');
  });

  it('an index AHEAD of the observation slot is not treated as stale', () => {
    // Negative lag means the indexer wrote a slot the sweep has not read yet.
    // That is not lag and must not be excused as it.
    const c = chainActive({ observedSlot: 10_000 });
    const ds = comparePosition(c, indexOf(c, { unlockTs: 1, updatedSlot: 10_500 }));
    assert.equal(ds[0]!.severity, 'CRITICAL');
  });
});

// ───────────────────────────────────────────────── 4. DUPLICATED index data ──

describe('duplicated indexer data', () => {
  it('two rows for one position are DUPLICATE_IN_INDEX and QUARANTINED', () => {
    const c = chainActive();
    const r = reconcile([c], [indexOf(c, { updatedSlot: 5 }), indexOf(c)], [nftOf(c)]);
    const dup = r.divergences.find((d) => d.code === 'DUPLICATE_IN_INDEX')!;
    assert.ok(dup);
    assert.equal(dup.action, 'QUARANTINE');
    assert.equal(dup.severity, 'CRITICAL');
    assert.equal(dup.field, 'positionPda');
    // Quarantined, so it produces no write: the data is not trustworthy enough
    // to act on, and acting would pick a winner arbitrarily.
    assert.equal(r.repairs.length, 0);
    assert.equal(r.quarantined.length, 1);
  });

  it('the fresher of a duplicate pair is still field-compared, so the run stays useful', () => {
    const c = chainActive();
    const r = reconcile(
      [c],
      [indexOf(c, { updatedSlot: 5, amountReceived: 1n }), indexOf(c, { amountReceived: 7n })],
      [nftOf(c)],
    );
    // The duplicate is reported AND the surviving row's corruption is found.
    assert.ok(r.divergences.some((d) => d.code === 'DUPLICATE_IN_INDEX'));
    const p = r.divergences.find((d) => d.code === 'PRINCIPAL_MISMATCH')!;
    assert.equal(p.indexValue, '7'); // the fresher row, not the stale one
  });

  it('two positions claiming one asset violates D1 and is reported', () => {
    const c1 = chainActive();
    const c2 = chainActive({ positionPda: OTHER_PDA });
    const r = reconcile(
      [c1, c2],
      [indexOf(c1), indexOf(c2, { asset: ASSET })], // both rows claim ASSET
      [nftOf(c1)],
    );
    const dup = r.divergences.find((d) => d.field === 'asset' && d.code === 'DUPLICATE_IN_INDEX')!;
    assert.ok(dup, 'asset-level duplicate must be detected');
    assert.match(dup.detail!, /one position per asset/);
  });

  it('two nft rows for one asset are detected', () => {
    const c = chainActive();
    const r = reconcile(
      [c],
      [indexOf(c)],
      [nftOf(c), nftOf(c, { owner: DEPOSITOR })],
    );
    const dup = r.divergences.find((d) => d.field === 'nft.asset')!;
    assert.ok(dup);
    assert.equal(dup.action, 'QUARANTINE');
  });
});

// ─────────────────────────────────────────────── custody: the money itself ──

describe('custody divergence is an alarm, never a repair', () => {
  it('an ACTIVE position whose vault is short is CRITICAL and ALERT_ONLY', () => {
    const c = chainActive({ vaultBalance: 40_000n });
    const ds = comparePosition(c, indexOf(c));
    const d = ds.find((x) => x.code === 'VAULT_SHORTFALL')!;
    assert.equal(d.severity, 'CRITICAL');
    assert.equal(d.action, 'ALERT_ONLY');
    assert.match(d.detail!, /shortfall 60000/);
  });

  it('an ACTIVE position with no vault account at all is CRITICAL', () => {
    const ds = comparePosition(chainActive({ vaultBalance: null }), null);
    assert.ok(ds.some((d) => d.code === 'VAULT_MISSING' && d.action === 'ALERT_ONLY'));
  });

  it('a REDEEMED position whose vault still holds the payout is CRITICAL', () => {
    // The status write is terminal and happens before the transfer, so a
    // position in this state can never be redeemed again. The holder lost it.
    const c = chainRedeemed({ vaultBalance: 100_000n });
    const ds = comparePosition(c, indexOf(c));
    assert.ok(ds.some((d) => d.code === 'VAULT_NOT_DRAINED' && d.severity === 'CRITICAL'));
  });

  it('a zero-amount redeemed position with an empty vault is not flagged', () => {
    const c = chainRedeemed({ redeemedAmount: 0n, vaultBalance: 0n, amountReceived: 0n });
    assert.deepEqual(codes(comparePosition(c, indexOf(c))).filter((x) => x.startsWith('VAULT')), []);
  });

  it('an on-chain redeemed amount that differs from par is CHAIN_SELF_INCONSISTENT', () => {
    // The signature of the R-06 class of defect: promised more than the
    // redemption path delivered.
    const c = chainRedeemed({ redeemedAmount: 90_250n, amountReceived: 95_000n, vaultBalance: 0n });
    const ds = comparePosition(c, indexOf(c));
    const d = ds.find((x) => x.code === 'CHAIN_SELF_INCONSISTENT')!;
    assert.equal(d.action, 'ALERT_ONLY');
    assert.equal(d.field, 'redeemedAmount');
  });

  it('an ACTIVE position whose Core asset is gone is CRITICAL', () => {
    // The asset is the only credential able to redeem. If it is burned while
    // the position is ACTIVE, the funds are unreachable.
    const c = chainActive({ assetOwner: null });
    const ds = comparePosition(c, indexOf(c));
    assert.ok(ds.some((d) => d.code === 'CHAIN_SELF_INCONSISTENT' && d.field === 'assetOwner'));
  });

  it('ACTIVE with a redeemed_ts, or REDEEMED without one, is CHAIN_SELF_INCONSISTENT', () => {
    assert.ok(
      comparePosition(chainActive({ redeemedTs: 5 }), null)
        .some((d) => d.code === 'CHAIN_SELF_INCONSISTENT'),
    );
    assert.ok(
      comparePosition(chainRedeemed({ redeemedTs: null }), null)
        .some((d) => d.code === 'CHAIN_SELF_INCONSISTENT'),
    );
  });

  it('planRepairs THROWS if a custody code is ever marked repairable', () => {
    // Defence against a future edit. If someone changes VAULT_SHORTFALL's
    // action to REPAIR_INDEX, this fails instead of quietly overwriting the
    // only evidence that money is missing.
    const c = chainActive({ vaultBalance: 1n });
    const forged: Divergence[] = [{
      code: 'VAULT_SHORTFALL',
      severity: 'CRITICAL',
      action: 'REPAIR_INDEX',
      positionPda: PDA,
      asset: ASSET,
    }];
    assert.throws(
      () => planRepairs([c], new Map(), forged),
      /refusing to plan a repair for custody divergence VAULT_SHORTFALL/,
    );
  });

  it('planRepairs THROWS if an immutable-field code is ever marked repairable', () => {
    const c = chainActive();
    assert.throws(
      () => planRepairs([c], new Map(), [{
        code: 'PRINCIPAL_MISMATCH',
        severity: 'CRITICAL',
        action: 'REPAIR_INDEX',
        positionPda: PDA,
        asset: ASSET,
      }]),
      /positions_guard \(D4\) forbids rewriting it/,
    );
  });

  it('every immutable code is declared ALERT_ONLY by the comparator', () => {
    const c = chainActive();
    const produced = comparePosition(c, indexOf(c, { amountReceived: 5n, unlockTs: 9 }))
      .filter((d) => IMMUTABLE_CODES.includes(d.code));
    assert.ok(produced.length >= 2);
    for (const d of produced) assert.equal(d.action, 'ALERT_ONLY', `${d.code} must be ALERT_ONLY`);
  });

  it('every custody code is declared ALERT_ONLY by the comparator', () => {
    const produced = [
      ...comparePosition(chainActive({ vaultBalance: 1n }), null),
      ...comparePosition(chainActive({ vaultBalance: null }), null),
      ...comparePosition(chainRedeemed({ vaultBalance: 100_000n }), null),
      ...comparePosition(chainActive({ redeemedTs: 1 }), null),
    ].filter((d) => CUSTODY_CODES.includes(d.code));
    assert.ok(produced.length >= 4);
    for (const d of produced) {
      assert.equal(d.action, 'ALERT_ONLY', `${d.code} must be ALERT_ONLY`);
      assert.equal(d.severity, 'CRITICAL', `${d.code} must be CRITICAL`);
    }
  });
});

// ───────────────────────────────────────────────────────── rerun behaviour ──

/** An in-memory store that enforces the same slot guard the SQL does. */
class FakeStore implements IndexStore {
  rows = new Map<string, IndexedPosition>();
  nfts: IndexedNft[] = [];
  runs: Array<{ accountsRead: number; driftFound: number; driftRepaired: number }> = [];
  writes = 0;

  async listPositions() {
    return [...this.rows.values()];
  }
  async listNfts() {
    return this.nfts;
  }
  async applyRepair(r: IndexRepair) {
    if (r.kind === 'UPSERT_NFT_OWNER') {
      const i = this.nfts.findIndex((n) => n.asset === r.asset);
      const curSlot = i < 0 ? null : this.nfts[i]!.updatedSlot;
      if (curSlot !== r.expectedUpdatedSlot) return false;
      this.writes++;
      const row: IndexedNft = {
        asset: r.asset,
        owner: r.chain.assetOwner ?? '∅',
        burned: r.chain.assetOwner === null,
        updatedSlot: r.observedSlot,
      };
      if (i < 0) this.nfts.push(row);
      else this.nfts[i] = row;
      return true;
    }

    const cur = this.rows.get(r.positionPda) ?? null;
    const curSlot = cur?.updatedSlot ?? null;
    // The guard: apply only if the row is exactly as it was when read.
    if (curSlot !== r.expectedUpdatedSlot) return false;
    this.writes++;
    this.rows.set(r.positionPda, {
      positionPda: r.chain.positionPda,
      asset: r.chain.asset,
      tokenMint: r.chain.tokenMint,
      product: r.chain.product,
      amountReceived: r.chain.amountReceived,
      unlockTs: r.chain.unlockTs,
      createdTs: r.chain.createdTs,
      storedStatus: r.chain.storedStatus,
      disposition: r.chain.disposition,
      redeemedTs: r.chain.redeemedTs,
      redeemedAmount: r.chain.redeemedAmount,
      originalDepositor: r.chain.originalDepositor,
      vaultAta: r.chain.vaultAta,
      updatedSlot: r.observedSlot,
    });
    return true;
  }
  async recordRun(run: { accountsRead: number; driftFound: number; driftRepaired: number }) {
    this.runs.push(run);
  }
}

/** A reader that serves one position and cannot write anything. */
function fakeReader(c: ChainPosition): ChainReader {
  return {
    async headSlot() {
      return c.observedSlot;
    },
    async listPositionAccounts() {
      return [{ pubkey: c.positionPda, data: encodePosition(c) }];
    },
    async account(pubkey: string) {
      if (pubkey === c.vaultAta) {
        return c.vaultBalance === null ? null : encodeTokenAccount(c.vaultBalance);
      }
      if (pubkey === c.asset) {
        return c.assetOwner === null ? null : encodeAsset(c.assetOwner);
      }
      return null;
    },
    async vaultAddress() {
      return c.vaultAta;
    },
  };
}

describe('the service is safe to rerun', () => {
  it('a second run over unchanged state writes nothing and still records the run', async () => {
    const c = chainActive();
    const store = new FakeStore();
    const reader = fakeReader(c);

    const first = await runReconciliation(reader, store, DEFAULT_OPTIONS);
    assert.equal(first.report.clean, false, 'the index starts empty, so drift is expected');
    // Two writes: the position row and the nft row.
    assert.equal(first.repairsApplied, 2);
    assert.equal(store.writes, 2);

    const second = await runReconciliation(reader, store, DEFAULT_OPTIONS);
    assert.equal(second.report.clean, true, 'after repair, the second run finds nothing');
    assert.equal(second.repairsApplied, 0);
    assert.equal(store.writes, 2, 'no further writes');
    assert.equal(store.runs.length, 2, 'both runs are recorded, including the clean one');
    assert.equal(store.runs[1]!.driftFound, 0);
  });

  it('a repair whose row moved under it is skipped, not clobbered', async () => {
    const c = chainActive();
    const store = new FakeStore();
    // A row that is corrupt AND fresher than the repair expects.
    store.rows.set(PDA, indexOf(c, { amountReceived: 1n, updatedSlot: 99_999 }));

    const report = reconcile([c], await store.listPositions(), [], DEFAULT_OPTIONS);
    const stale: IndexRepair = { ...report.repairs[0]!, expectedUpdatedSlot: 1 };
    assert.equal(await store.applyRepair(stale), false);
    assert.equal(store.writes, 0);
    // The genuine repair, with the right guard, does apply.
    assert.equal(await store.applyRepair(report.repairs[0]!), true);
  });

  it('a custody alert is recorded and, when configured, stops repairs', async () => {
    const c = chainActive({ vaultBalance: 1n });
    const store = new FakeStore();
    const res = await runReconciliation(fakeReader(c), store, {
      ...DEFAULT_OPTIONS,
      continueOnCustodyAlert: false,
    });
    assert.equal(res.custodyAlert, true);
    assert.equal(res.repairsApplied, 0);
    assert.equal(store.writes, 0);
    assert.equal(store.runs.length, 1, 'the run is still recorded');
    assert.equal(store.runs[0]!.driftRepaired, 0);
  });

  it('a custody alert does not block index repairs by default', async () => {
    const c = chainActive({ vaultBalance: 1n });
    const store = new FakeStore();
    const res = await runReconciliation(fakeReader(c), store, DEFAULT_OPTIONS);
    assert.equal(res.custodyAlert, true);
    // The shortfall is alerted; the missing index rows are still fixed,
    // because leaving the projection wrong too helps nobody.
    assert.equal(res.repairsApplied, 2);
  });

  it('an undecodable account is quarantined and the sweep continues', async () => {
    const c = chainActive();
    const reader: ChainReader = {
      ...fakeReader(c),
      async listPositionAccounts() {
        return [
          { pubkey: 'Garbage1111111111111111111111111111111111111', data: new Uint8Array(12) },
          { pubkey: c.positionPda, data: encodePosition(c) },
        ];
      },
    };
    const store = new FakeStore();
    const res = await runReconciliation(reader, store, DEFAULT_OPTIONS);

    const q = res.report.divergences.find((d) => d.code === 'UNDECODABLE')!;
    assert.ok(q, 'the bad account must be reported, not skipped');
    assert.equal(q.action, 'QUARANTINE');
    assert.equal(q.positionPda, 'Garbage1111111111111111111111111111111111111');
    // The good account was still processed.
    assert.equal(res.repairsApplied, 2);
    assert.equal(res.report.clean, false);
  });

  it('the reader exposes no way to write to the chain', () => {
    // The structural guarantee, asserted rather than trusted: every member of
    // the port is a read. If someone adds `send` or `sign`, this fails.
    const reader = fakeReader(chainActive());
    assert.deepEqual(
      Object.keys(reader).sort(),
      ['account', 'headSlot', 'listPositionAccounts', 'vaultAddress'],
    );
  });
});

// ───────────────────────────────────────────────────────────────── decoding ──

describe('decoding is strict', () => {
  it('round-trips a position through the real byte layout', () => {
    const c = chainRedeemed();
    const d = decodeLockPosition(encodePosition(c));
    assert.equal(d.asset, c.asset);
    assert.equal(d.tokenMint, c.tokenMint);
    assert.equal(d.amountReceived, c.amountReceived);
    assert.equal(d.unlockTs, c.unlockTs);
    assert.equal(d.createdTs, c.createdTs);
    assert.equal(d.storedStatus, 'REDEEMED');
    assert.equal(d.disposition, 'BURN');
    assert.equal(d.redeemedTs, c.redeemedTs);
    assert.equal(d.redeemedAmount, c.redeemedAmount);
    assert.equal(d.originalDepositor, c.originalDepositor);
  });

  it('round-trips an ACTIVE position, whose Option<Disposition> is one byte shorter', () => {
    const c = chainActive();
    const d = decodeLockPosition(encodePosition(c));
    assert.equal(d.storedStatus, 'ACTIVE');
    assert.equal(d.disposition, null);
    // The program leaves these zeroed while ACTIVE; 0 must not be reported as
    // a redemption at the Unix epoch.
    assert.equal(d.redeemedTs, null);
    assert.equal(d.redeemedAmount, null);
    assert.equal(d.originalDepositor, c.originalDepositor);
  });

  it('refuses a truncated account rather than guessing', () => {
    assert.throws(() => decodeLockPosition(new Uint8Array(200)), /too small/);
  });

  it('refuses unknown enum discriminants', () => {
    const bad = encodePosition(chainActive());
    bad[164] = 7; // not a StoredStatus
    assert.throws(() => decodeLockPosition(bad), /unknown StoredStatus/);

    const bad2 = encodePosition(chainActive());
    bad2[138] = 9; // not a ProductKind
    assert.throws(() => decodeLockPosition(bad2), /unknown ProductKind/);

    const bad3 = encodePosition(chainActive());
    bad3[165] = 5; // not a valid Option tag
    assert.throws(() => decodeLockPosition(bad3), /invalid Option<Disposition> tag/);
  });

  it('base58 matches known vectors', () => {
    assert.equal(toBase58(new Uint8Array(32)), '1'.repeat(32));
    assert.equal(toBase58(new Uint8Array([0, 0, 1])), '112');
    assert.equal(toBase58(new Uint8Array([1])), '2');
    assert.equal(toBase58(new Uint8Array([255])), '5Q');
  });
});

// ───────────────────────────────────────── test-local encoders (not shipped) ──
//
// These build the byte layout the PROGRAM writes, so the decoder is tested
// against the real shape rather than against itself. They live in the test
// file deliberately: nothing in production has any reason to serialise a
// LockPosition, and an encoder in src/ would be a tool for writing fake
// authoritative state.

function encodePosition(c: ChainPosition): Uint8Array {
  const buf = new Uint8Array(300);
  const dv = new DataView(buf.buffer);
  buf.set(bytesOf(c.asset), 10);
  buf.set(bytesOf(c.collection), 42);
  buf.set(bytesOf(c.tokenMint), 74);
  buf.set(bytesOf(c.tokenProgram), 106);
  buf[8] = 254; // bump
  buf[138] = ['TOKEN_LOCK', 'LP_CPMM', 'LP_CLMM'].indexOf(c.product);
  dv.setBigUint64(139, c.amountReceived, true);
  dv.setBigInt64(147, BigInt(c.unlockTs), true);
  dv.setBigInt64(155, BigInt(c.createdTs), true);
  buf[163] = 0; // tier
  buf[164] = c.storedStatus === 'ACTIVE' ? 0 : 1;

  let after = 166;
  if (c.disposition === null) {
    buf[165] = 0;
  } else {
    buf[165] = 1;
    buf[166] = c.disposition === 'BURN' ? 0 : 1;
    after = 167;
  }
  dv.setBigInt64(after, BigInt(c.redeemedTs ?? 0), true);
  dv.setBigUint64(after + 8, c.redeemedAmount ?? 0n, true);
  buf.set(bytesOf(c.originalDepositor), after + 16);
  return buf;
}

function encodeTokenAccount(amount: bigint): Uint8Array {
  const buf = new Uint8Array(165);
  new DataView(buf.buffer).setBigUint64(64, amount, true);
  buf[108] = 1; // Initialized
  return buf;
}

function encodeAsset(owner: string): Uint8Array {
  const buf = new Uint8Array(100);
  buf[0] = 1; // Key::AssetV1
  buf.set(bytesOf(owner), 1);
  return buf;
}

// ════════════════════════════════════════════════════════════════════════════
// A burned Core asset must reach the CRITICAL finding, not be filed as
// UNDECODABLE.
//
// mpl-core 0.12.1 does NOT close a burned asset's account. Measured in
// `tests/integration/tests/burnprobe.rs` (`p1`): the account survives,
// truncated to one zero byte, still owned by mpl-core, lamports retained.
//
// The comparator's NFT-existence branch keys off `assetOwner === null`, which
// was only ever produced when the account was ABSENT. So that branch was
// unreachable for a real burn, and a burn was reported as UNDECODABLE
// (severity HIGH, "not a Core asset: 1 bytes") rather than as
// CHAIN_SELF_INCONSISTENT (severity CRITICAL, principal unreachable).
//
// This detection is the primary mitigation for the stranding risk that Design
// B's PermanentBurnDelegate would create, so it has to actually work.
// ════════════════════════════════════════════════════════════════════════════
describe('a burned asset is recognised as burned, not as undecodable', () => {
  it('maps the measured burned shape to a null owner', () => {
    // Exactly what the chain holds after BurnV1: one zero byte.
    assert.equal(decodeAssetOwnerOrBurned(new Uint8Array([0])), null);
    assert.equal(isBurnedAssetAccount(new Uint8Array([0])), true);
    // A zeroed but longer stub is the same situation.
    assert.equal(decodeAssetOwnerOrBurned(new Uint8Array(16)), null);
  });

  it('still throws for a short account that is NOT all zero', () => {
    // Deliberately narrow. A truncated account with real bytes in it is not a
    // burn, it is something unexplained, and it must stay UNDECODABLE rather
    // than be quietly reclassified as an expected state.
    const odd = new Uint8Array(16);
    odd[3] = 7;
    assert.equal(isBurnedAssetAccount(odd), false);
    assert.throws(() => decodeAssetOwnerOrBurned(odd), /not a Core asset: 16 bytes/);
  });

  it('leaves a well-formed asset account decoding normally', () => {
    const data = new Uint8Array(33);
    data[0] = 1; // Key::AssetV1
    data[1] = 9; // first byte of the owner
    const owner = decodeAssetOwnerOrBurned(data);
    assert.ok(typeof owner === 'string' && owner.length > 0);
    assert.equal(isBurnedAssetAccount(data), false);
  });

  it('an ACTIVE position whose asset was burned is CRITICAL and unrepairable', () => {
    const c = chainActive({ assetOwner: null });
    const ds = comparePosition(c, null);
    const d = ds.find((x) => x.code === 'CHAIN_SELF_INCONSISTENT' && x.field === 'assetOwner');
    assert.ok(d, 'a burned asset on an ACTIVE position must be reported');
    assert.equal(d!.severity, 'CRITICAL', 'the principal is unreachable; this is not HIGH');
    assert.equal(d!.action, 'ALERT_ONLY', 'nothing in the database can fix a burned NFT');
    assert.match(d!.detail!, /no longer exists/);
    assert.match(d!.detail!, /unreachable/);

    // And no repair is planned for it.
    //
    // Worth stating because my first version of this assertion was wrong:
    // `planRepairs` THROWS only when a repair would touch a financial field.
    // For an ALERT_ONLY finding it plans nothing at all, which is the right
    // outcome here - there is no database edit that could bring a burned NFT
    // back, so the repair planner should stay silent and the pager should not.
    const repairs = planRepairs([c], new Map(), [d!]);
    assert.deepEqual(
      repairs.filter((r) => r.positionPda === c.positionPda),
      [],
      'a burned-asset finding must produce no repair: nothing in the database can fix it',
    );
  });
});

// ════════════════════════════════════════════════════════════════════════════
// §7 of the owner mandate (2026-12-03): the destroyed-credential
// classification table, end to end through `runReconciliation`.
//
// The earlier burn tests exercise the decoders directly. These go through the
// whole sweep, because the thing that was wrong before was not a decoder - it
// was which branch the sweep ended up in. The required table:
//
//   | chain account state                      | expected                     |
//   |------------------------------------------|------------------------------|
//   | absent where the position requires it    | CHAIN_SELF_INCONSISTENT/CRIT |
//   | present, < 33 bytes, entirely zero       | CHAIN_SELF_INCONSISTENT/CRIT |
//   | present, < 33 bytes, some non-zero byte  | UNDECODABLE                  |
//   | valid mpl-core account                   | normal reconciliation        |
//   | wrong owner / wrong relationship         | existing corruption finding  |
//
// Two of these rows produced a result I did not expect and did not design, and
// both are recorded as findings rather than smoothed over: see
// `wrong account owner` and `a transient RPC failure` below.
// ════════════════════════════════════════════════════════════════════════════
describe('the destroyed-credential classification table', () => {
  /** A reader serving exactly these bytes for the asset account. */
  function readerWithAssetBytes(c: ChainPosition, bytes: Uint8Array | null): ChainReader {
    return {
      async headSlot() {
        return c.observedSlot;
      },
      async listPositionAccounts() {
        return [{ pubkey: c.positionPda, data: encodePosition(c) }];
      },
      async account(pubkey: string) {
        if (pubkey === c.vaultAta) {
          return c.vaultBalance === null ? null : encodeTokenAccount(c.vaultBalance);
        }
        if (pubkey === c.asset) return bytes;
        return null;
      },
      async vaultAddress() {
        return c.vaultAta;
      },
    };
  }

  async function sweep(bytes: Uint8Array | null) {
    const c = chainActive();
    const report = await runReconciliation(
      readerWithAssetBytes(c, bytes),
      new FakeStore(),
      DEFAULT_OPTIONS,
    );
    return report.report.divergences;
  }

  function destroyed(ds: readonly Divergence[]): Divergence | undefined {
    return ds.find((d) => d.code === 'CHAIN_SELF_INCONSISTENT' && d.field === 'assetOwner');
  }

  // ── the CRITICAL rows ───────────────────────────────────────────────────
  for (const [label, bytes] of [
    ['the measured one-byte zero account', new Uint8Array([0])],
    ['a 16-byte all-zero stub', new Uint8Array(16)],
    ['a 32-byte all-zero stub (the boundary)', new Uint8Array(32)],
    ['an absent account', null],
  ] as const) {
    it(`${label} is CRITICAL and alert-only`, async () => {
      const ds = await sweep(bytes);
      const d = destroyed(ds);
      assert.ok(d, `${label} must reach the destroyed-credential finding`);
      assert.equal(d.severity, 'CRITICAL');
      assert.equal(d.action, 'ALERT_ONLY');
      // And it must NOT also be filed as a decode failure: a burned asset is
      // a known state, not an unexplained one, and two findings for one cause
      // would split the operator's attention at exactly the wrong moment.
      assert.equal(
        ds.filter((x) => x.code === 'UNDECODABLE').length,
        0,
        'a destroyed credential is not an undecodable account',
      );
    });
  }

  // ── the UNDECODABLE rows ────────────────────────────────────────────────
  for (const [label, bytes] of [
    ['a one-byte non-zero account', new Uint8Array([7])],
    ['a 32-byte stub with one non-zero byte', (() => {
      const b = new Uint8Array(32);
      b[31] = 1;
      return b;
    })()],
  ] as const) {
    it(`${label} stays UNDECODABLE and is quarantined`, async () => {
      const ds = await sweep(bytes);
      const u = ds.find((d) => d.code === 'UNDECODABLE');
      assert.ok(u, `${label} must be quarantined, not reclassified`);
      assert.equal(u.action, 'QUARANTINE');
      assert.equal(
        destroyed(ds),
        undefined,
        'a short account with real bytes in it is unexplained, not a burn',
      );
    });
  }

  it('exactly 33 bytes reconciles normally', async () => {
    const c = chainActive();
    const ds = await sweep(encodeAsset(c.assetOwner as string));
    assert.equal(destroyed(ds), undefined);
    assert.equal(ds.filter((d) => d.code === 'UNDECODABLE').length, 0);
  });

  // ── the two rows that came out differently than designed ────────────────
  it('FINDING: a wrong account owner is undetectable today', async () => {
    // `ChainReader.account()` returns bytes and nothing else - it discards the
    // account's program owner. So an asset-shaped 33 bytes sitting at the
    // expected address reconciles cleanly even if mpl-core does not own the
    // account. The mandate's table asks for this row and the honest answer is
    // that the interface cannot express it.
    //
    // Reachability is low: the address comes from the position account the
    // program itself wrote, and a burn leaves the account mpl-core-owned. It is
    // recorded as an OPEN detection gap, with the fix being an owner field on
    // the reader, NOT silently extended here - that is a production interface
    // change across every implementation and needs its own approval.
    const c = chainActive();
    const ds = await sweep(encodeAsset(c.assetOwner as string));
    assert.equal(
      ds.filter((d) => d.field === 'assetOwner').length,
      0,
      'documenting current behaviour: owner is not checked because it is not read',
    );
  });

  it('FINDING: a transient RPC failure is reported as a corrupt account', async () => {
    // A rejected `account()` call propagates out of `snapshotPosition`, is
    // caught by the per-account guard, and becomes UNDECODABLE/HIGH/QUARANTINE
    // - the same classification as genuinely corrupt bytes.
    //
    // The guard itself is right: one bad account must not hide the rest of the
    // sweep. What is wrong is the label. A flaky RPC endpoint will page an
    // operator with "this position is corrupt" for every position it touches,
    // which is both alarming and misdirecting, and on a bad endpoint it is the
    // fastest way to train people to ignore a HIGH finding.
    //
    // Asserted as current behaviour so the fix - a distinct transient/retry
    // classification - changes a test deliberately rather than by accident.
    const c = chainActive();
    const reader: ChainReader = {
      ...readerWithAssetBytes(c, null),
      async account(pubkey: string) {
        if (pubkey === c.asset) throw new Error('fetch failed: 503 Service Unavailable');
        if (pubkey === c.vaultAta) return encodeTokenAccount(c.vaultBalance as bigint);
        return null;
      },
    };
    const r = await runReconciliation(reader, new FakeStore(), DEFAULT_OPTIONS);
    const u = r.report.divergences.find((d) => d.code === 'UNDECODABLE');
    assert.ok(u, 'the sweep must not swallow it');
    assert.equal(u.severity, 'HIGH');
    assert.match(u.detail ?? '', /503/);
    assert.equal(
      r.report.divergences.find((d) => d.code === 'CHAIN_SELF_INCONSISTENT'),
      undefined,
      'it must at least not be reported as a destroyed credential',
    );
  });

  it('two INDEX rows claiming one asset is reported; on chain it cannot happen', () => {
    // The relationship row of the table, and it needs splitting in two.
    //
    // On chain the relationship cannot be violated: the position PDA is
    // derived from the asset (`["position", asset]`), so one asset has exactly
    // one possible position address. That is proved by `a20`, structurally
    // rather than by a check. My first version of this test fed two chain
    // positions one asset and expected a finding; there is none, and there
    // should not be, because the comparator would be guarding against a state
    // the address derivation already forbids.
    //
    // In the INDEX the relationship is only a convention, so it is checked.
    const c = chainActive();
    const ds = reconcile(
      [c],
      [indexOf(c), indexOf(c, { positionPda: OTHER_PDA })],
      [],
      DEFAULT_OPTIONS,
    ).divergences;
    const d = ds.find((x) => /claimed by two positions/.test(x.detail ?? ''));
    assert.ok(d, 'one asset claimed by two indexed positions must be a finding');
    assert.equal(d.severity, 'CRITICAL');
    assert.equal(d.action, 'QUARANTINE');
  });
});
