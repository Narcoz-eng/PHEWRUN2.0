/**
 * Reconciliation against a REAL Postgres.
 *
 * `reconcile.test.ts` proves the comparison logic with an in-memory store that
 * imitates the slot guard. This file proves the guard is actually in the SQL,
 * that the database's own invariants (D2/D4, the foreign keys, the u128
 * precision) behave the way the store assumes, and that a repair which cannot
 * be applied is reported as blocked rather than as a race.
 *
 * The distinction matters: a fake store that returns `false` on a guard miss
 * tells you what the fake does. Only the UPDATE's row count tells you what
 * Postgres does.
 *
 * Requires DATABASE_URL with 0000-0006 applied.
 *   npm run test:reconcile
 */

import { after, before, describe, it } from 'node:test';
import assert from 'node:assert/strict';
import postgres from 'postgres';

import { PgIndexStore, RepairBlockedError } from './store.ts';
import { reconcile } from './compare.ts';
import { runReconciliation, type ChainReader } from './service.ts';
import { toBase58 } from './decode.ts';
import { DEFAULT_OPTIONS, type ChainPosition, type IndexRepair } from './types.ts';

const URL = process.env.DATABASE_URL;
if (!URL) {
  console.error('DATABASE_URL is not set. These tests require a real Postgres.');
  process.exit(1);
}
const sql = postgres(URL, { max: 3, onnotice: () => {} });
const store = new PgIndexStore(sql);

/** Per-run suffix, so the suite is repeatable against one database. */
const B58_ALPHABET = '123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz';
const RUN = Array.from(
  { length: 6 },
  () => B58_ALPHABET[Math.floor(Math.random() * B58_ALPHABET.length)],
).join('');

let seq = 0;
/** A valid 32-byte base58 pubkey, distinct per call. */
function pk(): string {
  const n = ++seq;
  const b = new Uint8Array(32);
  for (let i = 0; i < 32; i++) b[i] = (n * 37 + i * 11 + RUN.charCodeAt(i % 6)) & 0xff;
  b[0] = b[0] === 0 ? 1 : b[0]!; // keep the string a full 32 bytes wide
  return toBase58(b);
}

const TOKEN_PROGRAM = 'TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA';
/** The on-chain Core collection address. */
let CORE_COLLECTION = '';
/** The database's own collection slug. A different namespace entirely. */
let COLLECTION_ID = '';
let MINT = '';

function chainPos(over: Partial<ChainPosition> = {}): ChainPosition {
  const asset = over.asset ?? pk();
  return {
    positionPda: over.positionPda ?? pk(),
    asset,
    collection: CORE_COLLECTION,
    tokenMint: MINT,
    tokenProgram: TOKEN_PROGRAM,
    product: 'TOKEN_LOCK',
    amountReceived: 100_000n,
    unlockTs: 2_000_000,
    createdTs: 1_000_000,
    storedStatus: 'ACTIVE',
    disposition: null,
    redeemedTs: null,
    redeemedAmount: null,
    originalDepositor: pk(),
    vaultAta: pk(),
    vaultBalance: 100_000n,
    assetOwner: pk(),
    observedSlot: 500_000,
    ...over,
  };
}

function repairFor(c: ChainPosition, expectedUpdatedSlot: number | null): IndexRepair {
  return {
    kind: 'UPSERT_POSITION',
    positionPda: c.positionPda,
    asset: c.asset,
    observedSlot: c.observedSlot,
    expectedUpdatedSlot,
    reason: ['MISSING_IN_INDEX'],
    chain: c,
  };
}

before(async () => {
  MINT = pk();
  CORE_COLLECTION = pk();
  COLLECTION_ID = `coll-recon-${RUN}`;
  await sql`INSERT INTO chains (id,name,kind,explorer,active)
            VALUES (1,'Solana','SVM','https://solscan.io',true)
            ON CONFLICT (id) DO NOTHING`;
  await sql`INSERT INTO tokens (mint,symbol,name,decimals,token_program,first_seen_slot)
            VALUES (${MINT},'RCN','Recon',9,${TOKEN_PROGRAM},1)`;
  await sql`INSERT INTO collections
              (id,token_mint,core_collection,tier,name,symbol,created_slot)
            VALUES (${COLLECTION_ID},${MINT},${CORE_COLLECTION},'PROJECT','Recon','RCN',1)`;
});

after(async () => {
  await sql.end({ timeout: 5 });
});

// ──────────────────────────────────────────────────────────── the SQL guard ──

describe('the slot guard is in the SQL, not only in the fake', () => {
  it('inserts a position the index was missing', async () => {
    const c = chainPos();
    assert.equal(await store.applyRepair(repairFor(c, null)), true);

    const rows = await sql`SELECT amount_received, updated_slot, stored_status
                             FROM positions WHERE position_pda = ${c.positionPda}`;
    assert.equal(rows.length, 1);
    assert.equal(BigInt(rows[0]!.amount_received), 100_000n);
    assert.equal(Number(rows[0]!.updated_slot), c.observedSlot);
  });

  it('a guarded update applies when updated_slot matches exactly', async () => {
    const c = chainPos();
    await store.applyRepair(repairFor(c, null));

    // A non-D4 field: the vault address. Changing amount_received here would
    // be refused by positions_guard, which is why a PRINCIPAL_MISMATCH never
    // reaches this code path at all.
    const newVault = pk();
    const fixed = { ...c, vaultAta: newVault, observedSlot: c.observedSlot + 10 };
    assert.equal(await store.applyRepair(repairFor(fixed, c.observedSlot)), true);

    const [row] = await sql`SELECT vault_ata, updated_slot FROM positions
                             WHERE position_pda = ${c.positionPda}`;
    assert.equal(row!.vault_ata, newVault);
    assert.equal(Number(row!.updated_slot), c.observedSlot + 10);
  });

  it('positions_guard refuses an UPDATE to a D4 field even from the reconciler', async () => {
    // The finding that made PRINCIPAL_MISMATCH alert-only rather than
    // repairable. Asserted directly against the trigger so the reason for
    // that design decision is itself tested, not just documented.
    const c = chainPos();
    await store.applyRepair(repairFor(c, null));
    await assert.rejects(
      () => sql`UPDATE positions SET amount_received = 1
                 WHERE position_pda = ${c.positionPda}`,
      /D4 violation: immutable position field modified/,
    );
  });

  it('a guarded update whose expected slot is stale writes NOTHING', async () => {
    // The real race: the indexer wrote a fresher value between the sweep's
    // read and its write. Postgres must match zero rows, so the fresher value
    // survives. This is the single clause that makes the reconciler safe to
    // run next to a live indexer.
    const c = chainPos();
    await store.applyRepair(repairFor(c, null));
    await sql`UPDATE positions SET updated_slot = ${c.observedSlot + 1000}
               WHERE position_pda = ${c.positionPda}`;

    const stale = { ...c, vaultAta: pk() };
    assert.equal(await store.applyRepair(repairFor(stale, c.observedSlot)), false);

    const [row] = await sql`SELECT vault_ata, updated_slot FROM positions
                             WHERE position_pda = ${c.positionPda}`;
    assert.equal(row!.vault_ata, c.vaultAta, 'the fresher row must survive');
    assert.equal(Number(row!.updated_slot), c.observedSlot + 1000);
  });

  it('an insert whose row appeared in the meantime is a no-op, not a clobber', async () => {
    const c = chainPos();
    await store.applyRepair(repairFor(c, null));
    // Same repair again: expectedUpdatedSlot is still null, but the row exists.
    assert.equal(await store.applyRepair(repairFor({ ...c, amountReceived: 7n }, null)), false);
    const [row] = await sql`SELECT amount_received FROM positions
                             WHERE position_pda = ${c.positionPda}`;
    assert.equal(BigInt(row!.amount_received), 100_000n);
  });

  it('applying the same report twice writes once', async () => {
    // Rerun safety, end to end through real SQL.
    const c = chainPos();
    const report = reconcile([c], [], []);
    const position = report.repairs.find((r) => r.kind === 'UPSERT_POSITION')!;
    assert.equal(await store.applyRepair(position), true);
    assert.equal(await store.applyRepair(position), false);
  });
});

// ─────────────────────────────────────────────────────── blocked, not raced ──

describe('an unrepairable position is reported as blocked', () => {
  it('a foreign key the ingest path has not satisfied raises RepairBlockedError', async () => {
    // A position whose collection the indexer has never seen cannot be
    // inserted at all. Returning false here would make a permanently broken
    // position look like a transient race on every single run, forever.
    // An on-chain Core collection the database has never indexed. The
    // collection carries product data (slug, tier, name, royalty) that is not
    // on chain, so the reconciler cannot invent it.
    const c = chainPos({ collection: pk() });
    await assert.rejects(
      () => store.applyRepair(repairFor(c, null)),
      (e: Error) => {
        assert.ok(e instanceof RepairBlockedError, `wrong error type: ${e.name}`);
        assert.match(e.message, /no collections row with core_collection/);
        assert.match(e.message, /ingest must create it first/);
        return true;
      },
    );
  });

  it('the D2 trigger refuses a REDEEMED -> ACTIVE repair, and that surfaces as blocked', async () => {
    // If the chain ever appeared to go backwards, the database must refuse the
    // write rather than accept it because "the chain is authoritative". A
    // monotonicity violation means our decoder is wrong, not that the program
    // reversed itself.
    const c = chainPos({
      storedStatus: 'REDEEMED',
      disposition: 'BURN',
      redeemedTs: 2_000_500,
      redeemedAmount: 100_000n,
      vaultBalance: 0n,
    });
    assert.equal(await store.applyRepair(repairFor(c, null)), true);

    const backwards = {
      ...c,
      storedStatus: 'ACTIVE' as const,
      disposition: null,
      redeemedTs: null,
      redeemedAmount: null,
      observedSlot: c.observedSlot + 5,
    };
    await assert.rejects(
      () => store.applyRepair(repairFor(backwards, c.observedSlot)),
      (e: Error) => {
        assert.ok(e instanceof RepairBlockedError, `wrong error type: ${e.name} ${e.message}`);
        assert.match(e.message, /database invariant refused the repair/);
        return true;
      },
    );

    const [row] = await sql`SELECT stored_status FROM positions
                             WHERE position_pda = ${c.positionPda}`;
    assert.equal(row!.stored_status, 'REDEEMED', 'the terminal state must stand');
  });
});

// ──────────────────────────────────────────────────────────────── precision ──

describe('u128 par survives the round trip exactly', () => {
  it('a par above Number.MAX_SAFE_INTEGER is not rounded', async () => {
    // amount_received is numeric(39,0) precisely so a whale position is exact.
    // Reading it through Number() would silently corrupt it, which is why the
    // store uses BigInt().
    const big = 18_446_744_073_709_551_615n; // u64::MAX
    const c = chainPos({ amountReceived: big, vaultBalance: big });
    await store.applyRepair(repairFor(c, null));

    const listed = await store.listPositions();
    const found = listed.find((p) => p.positionPda === c.positionPda)!;
    assert.equal(found.amountReceived, big);
    // Sanity, stated correctly: the round trip through Number is lossy. The
    // first version of this line compared Number(big) against the same
    // literal, which of course rounds identically and asserted nothing.
    assert.notEqual(BigInt(Number(big)), big, 'sanity: Number really does lose this');
    // And the comparison therefore finds no drift.
    assert.deepEqual(reconcile([c], [found], []).divergences.filter((d) => d.code === 'PRINCIPAL_MISMATCH'), []);
  });
});

// ────────────────────────────────────────────────────────────── run records ──

describe('runs are recorded, including clean ones', () => {
  it('recordRun appends and serialises bigint details without throwing', async () => {
    const before_ = await sql`SELECT count(*)::int AS n FROM reconciliation_runs`;
    await store.recordRun({
      accountsRead: 3,
      driftFound: 1,
      driftRepaired: 0,
      // A real report carries bigints; JSON.stringify throws on them, so the
      // store must handle it rather than the caller remembering to.
      details: [{ code: 'PRINCIPAL_MISMATCH', chainValue: 100_000n }],
    });
    const after_ = await sql`SELECT count(*)::int AS n FROM reconciliation_runs`;
    assert.equal(after_[0]!.n, before_[0]!.n + 1);

    const [row] = await sql`SELECT accounts_read, drift_found, drift_repaired, details,
                                   finished_at IS NOT NULL AS finished
                              FROM reconciliation_runs ORDER BY id DESC LIMIT 1`;
    assert.equal(row!.accounts_read, 3);
    assert.equal(row!.drift_found, 1);
    assert.equal(row!.finished, true);
    assert.equal(row!.details[0].chainValue, '100000');
  });

  it('a clean run is recorded too', async () => {
    // A reconciler that stops reporting is itself a failure, so zero drift is
    // evidence rather than silence.
    await store.recordRun({ accountsRead: 0, driftFound: 0, driftRepaired: 0, details: [] });
    const [row] = await sql`SELECT drift_found FROM reconciliation_runs ORDER BY id DESC LIMIT 1`;
    assert.equal(row!.drift_found, 0);
  });
});

// ────────────────────────────────────────────────────── end to end, real DB ──

describe('the full service against a real database', () => {
  it('repairs on the first pass and is clean on the second', async () => {
    const c = chainPos();
    const reader: ChainReader = {
      async headSlot() {
        return c.observedSlot;
      },
      async listPositionAccounts() {
        return [{ pubkey: c.positionPda, data: encodePosition(c) }];
      },
      async account(pubkey: string) {
        if (pubkey === c.vaultAta) return encodeTokenAccount(c.vaultBalance!);
        if (pubkey === c.asset) return encodeAsset(c.assetOwner!);
        return null;
      },
      async vaultAddress() {
        return c.vaultAta;
      },
    };

    // Scope the comparison to this position: the database carries rows from
    // every other test in this file, and reconciling against all of them would
    // report findings that belong to those tests rather than this one.
    const scoped = {
      ...store,
      listPositions: async () =>
        (await store.listPositions()).filter((p) => p.positionPda === c.positionPda),
      listNfts: async () => (await store.listNfts()).filter((n) => n.asset === c.asset),
      applyRepair: (r: IndexRepair) => store.applyRepair(r),
      recordRun: (r: Parameters<typeof store.recordRun>[0]) => store.recordRun(r),
    };

    const first = await runReconciliation(reader, scoped, DEFAULT_OPTIONS);
    assert.equal(first.repairsBlocked.length, 0, JSON.stringify(first.repairsBlocked));
    assert.equal(first.repairsApplied, 2, 'position row and nft row');
    assert.equal(first.custodyAlert, false);

    const second = await runReconciliation(reader, scoped, DEFAULT_OPTIONS);
    assert.equal(second.report.clean, true, JSON.stringify(second.report.divergences));
    assert.equal(second.repairsApplied, 0);
  });

  it('a vault shortfall alerts and writes nothing to the vault-bearing row', async () => {
    const c = chainPos({ vaultBalance: 1n });
    const reader: ChainReader = {
      async headSlot() {
        return c.observedSlot;
      },
      async listPositionAccounts() {
        return [{ pubkey: c.positionPda, data: encodePosition(c) }];
      },
      async account(pubkey: string) {
        if (pubkey === c.vaultAta) return encodeTokenAccount(1n);
        if (pubkey === c.asset) return encodeAsset(c.assetOwner!);
        return null;
      },
      async vaultAddress() {
        return c.vaultAta;
      },
    };
    const scoped = {
      ...store,
      listPositions: async () =>
        (await store.listPositions()).filter((p) => p.positionPda === c.positionPda),
      listNfts: async () => (await store.listNfts()).filter((n) => n.asset === c.asset),
      applyRepair: (r: IndexRepair) => store.applyRepair(r),
      recordRun: (r: Parameters<typeof store.recordRun>[0]) => store.recordRun(r),
    };

    const res = await runReconciliation(reader, scoped, {
      ...DEFAULT_OPTIONS,
      continueOnCustodyAlert: false,
    });
    assert.equal(res.custodyAlert, true);
    assert.equal(res.repairsApplied, 0);
    const rows = await sql`SELECT 1 FROM positions WHERE position_pda = ${c.positionPda}`;
    assert.equal(rows.length, 0, 'nothing was written while a custody alert was open');
    // The run is still on the record.
    const [run] = await sql`SELECT drift_found FROM reconciliation_runs ORDER BY id DESC LIMIT 1`;
    assert.ok(run!.drift_found > 0);
  });
});

// ──────────────────────────────── test-local encoders (see reconcile.test.ts) ──

const BYTES = new Map<string, Uint8Array>();
function remember(key: string): Uint8Array {
  const cached = BYTES.get(key);
  if (cached) return cached;
  // Reconstruct the 32 bytes from the base58 string. Only the test needs this
  // direction, and only for keys this file generated, so a decode table built
  // from `toBase58` keeps a second hand-rolled codec out of src/.
  for (let n = 1; n <= seq + 4; n++) {
    const b = new Uint8Array(32);
    for (let i = 0; i < 32; i++) b[i] = (n * 37 + i * 11 + RUN.charCodeAt(i % 6)) & 0xff;
    b[0] = b[0] === 0 ? 1 : b[0]!;
    BYTES.set(toBase58(b), b);
  }
  const found = BYTES.get(key);
  if (found) return found;
  // Keys not generated by pk() (the SPL token program id) are only compared as
  // strings, never decoded, so a deterministic filler is sufficient.
  const filler = new Uint8Array(32);
  for (let i = 0; i < 32; i++) filler[i] = (key.charCodeAt(i % key.length) + i) & 0xff;
  BYTES.set(key, filler);
  return filler;
}

function encodePosition(c: ChainPosition): Uint8Array {
  const buf = new Uint8Array(300);
  const dv = new DataView(buf.buffer);
  buf.set(remember(c.asset), 10);
  buf.set(remember(c.collection), 42);
  buf.set(remember(c.tokenMint), 74);
  buf.set(remember(c.tokenProgram), 106);
  buf[8] = 254;
  buf[138] = 0; // TOKEN_LOCK
  dv.setBigUint64(139, c.amountReceived, true);
  dv.setBigInt64(147, BigInt(c.unlockTs), true);
  dv.setBigInt64(155, BigInt(c.createdTs), true);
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
  buf.set(remember(c.originalDepositor), after + 16);
  return buf;
}

function encodeTokenAccount(amount: bigint): Uint8Array {
  const buf = new Uint8Array(165);
  new DataView(buf.buffer).setBigUint64(64, amount, true);
  buf[108] = 1;
  return buf;
}

function encodeAsset(owner: string): Uint8Array {
  const buf = new Uint8Array(100);
  buf[0] = 1;
  buf.set(remember(owner), 1);
  return buf;
}
