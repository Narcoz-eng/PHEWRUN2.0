/**
 * Database invariant tests.
 *
 * These prove the CHECK constraints and triggers in 0000-0003 actually
 * ENFORCE, rather than merely existing. Until this ran, the positions_guard
 * trigger (D2/D4) and the append-only ledgers had never been exercised — and
 * a trigger that is installed but wrong is worse than no trigger, because it
 * reads as protection.
 *
 * Requires DATABASE_URL. CI provides a throwaway postgres:16 service.
 *   npm run test:db
 */

import { after, before, describe, it } from 'node:test';
import assert from 'node:assert/strict';
import postgres from 'postgres';

const URL = process.env.DATABASE_URL;
if (!URL) {
  console.error('DATABASE_URL is not set. These tests require a real Postgres.');
  process.exit(1);
}
const sql = postgres(URL, { max: 2, onnotice: () => {} });

/** Assert a statement fails, AND that it fails for the expected reason. */
async function rejects(fn: () => Promise<unknown>, match: RegExp, label: string) {
  try {
    await fn();
  } catch (e) {
    const msg = String((e as Error).message);
    assert.match(msg, match, `${label}: wrong error -> ${msg}`);
    return;
  }
  assert.fail(`${label}: statement SUCCEEDED but should have been rejected`);
}

const PK_A = '11111111111111111111111111111112';
const PK_B = '2222222222222222222222222222222X';

/**
 * base58 excludes 0, O, I and l precisely because they are visually
 * ambiguous. The identity columns carry a CHECK for this (0002 section 5), so
 * a tag containing one of those letters produces a fixture the database
 * rightly refuses — and the test then fails inside `seed`, reporting a
 * constraint violation on `tokens` rather than the invariant under test.
 *
 * That happened: seed('lp') built `mintlpZZZ...`, the `l` tripped
 * tokens_mint_b58, and the lp_fields test failed for a reason that had nothing
 * to do with lp_fields. Asserting here turns that into a clear message at the
 * point of the mistake instead of a misleading failure downstream.
 */
const B58 = /^[1-9A-HJ-NP-Za-km-z]{32,44}$/;

/**
 * Every fixture id is scoped to one run.
 *
 * `seed` uses plain INSERTs, so with fixed ids the suite is runnable exactly
 * once per database: a second run dies on `tokens_pkey` before reaching any
 * assertion. CI hides that behind a fresh postgres service, but it makes the
 * suite useless for local iteration and turns a retried CI job into a red
 * build for no reason. A per-run suffix is cheaper than teardown, and teardown
 * is impossible anyway for the append-only ledgers, whose DELETE triggers
 * exist precisely to refuse it.
 */
const B58_ALPHABET = '123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz';
const RUN = Array.from(
  { length: 6 },
  () => B58_ALPHABET[Math.floor(Math.random() * B58_ALPHABET.length)],
).join('');

/** Minimal valid graph: chain -> token -> collection -> position. */
async function seed(tag: string) {
  const mint = `mint${tag}${RUN}`.padEnd(32, 'Z');
  const coll = `coll-${tag}-${RUN}`;
  const asset = `asset${tag}${RUN}`.padEnd(32, 'Y');
  const pda = `pda${tag}${RUN}`.padEnd(32, 'W');
  for (const [label, v] of [['mint', mint], ['asset', asset], ['pda', pda]] as const) {
    assert.match(v, B58, `seed('${tag}') produced a non-base58 ${label}; pick a tag without 0, O, I or l`);
  }
  await sql`INSERT INTO chains (id,name,kind,explorer,active)
            VALUES (1,'solana-mainnet','svm','https://solscan.io',true)
            ON CONFLICT (id) DO NOTHING`;
  await sql`INSERT INTO tokens (mint,symbol,name,decimals,token_program,first_seen_slot)
            VALUES (${mint},'TST','Test',9,${PK_A},1)`;
  await sql`INSERT INTO collections (id,token_mint,tier,name,symbol,created_slot)
            VALUES (${coll},${mint},'HOUSE','Test','TST',1)`;
  await sql`INSERT INTO positions
            (position_pda,asset,collection_id,token_mint,product,amount_received,
             unlock_ts,created_ts,financial_tier,original_depositor,vault_ata,
             created_slot,updated_slot,first_sig)
            VALUES (${pda},${asset},${coll},${mint},'TOKEN_LOCK',1000,
                    2000000000,1700000000,'GOLD',${PK_A},${PK_B},100,100,${'sig' + tag + RUN})`;
  return { mint, coll, asset, pda };
}

before(async () => { await sql`SELECT 1`; });
after(async () => { await sql.end(); });

describe('CHECK constraints', () => {
  it('D1: one position per asset (UNIQUE asset)', async () => {
    const s = await seed('d1');
    await rejects(() => sql`INSERT INTO positions
      (position_pda,asset,collection_id,token_mint,product,amount_received,unlock_ts,
       created_ts,financial_tier,original_depositor,vault_ata,created_slot,updated_slot,first_sig)
      VALUES (${'z' + s.pda},${s.asset},${s.coll},${s.mint},'TOKEN_LOCK',1,1,1,'GOLD',
              ${PK_A},${PK_B},1,1,'x')`,
      /positions_asset_unique|duplicate key/i, 'duplicate asset');
  });

  it('D5: redeemed_coherent — REDEEMED requires redeemed_ts', async () => {
    const s = await seed('d5');
    await rejects(() => sql`UPDATE positions SET stored_status='REDEEMED', updated_slot=101
                            WHERE position_pda = ${s.pda}`,
      /redeemed_coherent/i, 'REDEEMED without timestamp');
  });

  it('open_has_no_supply: an OPEN collection cannot store a cap', async () => {
    // Structural anti-fiction rule — makes "only N exist" unrepresentable.
    const s = await seed('cap');
    await rejects(() => sql`UPDATE collections SET max_supply = 1000 WHERE id = ${s.coll}`,
      /open_has_no_supply/i, 'cap on OPEN collection');
  });

  it('coupon_only_clmm: a token lock cannot accrue a coupon', async () => {
    const s = await seed('cpn');
    await rejects(() => sql`UPDATE positions SET coupon_accrued = 5, updated_slot=101
                            WHERE position_pda = ${s.pda}`,
      /coupon_only_clmm/i, 'coupon on TOKEN_LOCK');
  });

  it('lp_fields: a TOKEN_LOCK may not carry an amm_program', async () => {
    // tag deliberately not 'lp' — see the B58 note above.
    const s = await seed('amm');
    await rejects(() => sql`UPDATE positions SET amm_program = ${PK_A}, updated_slot=101
                            WHERE position_pda = ${s.pda}`,
      /lp_fields/i, 'amm_program on TOKEN_LOCK');
  });
});

describe('positions_guard trigger', () => {
  it('D4: unlock_ts is immutable', async () => {
    const s = await seed('t1');
    await rejects(() => sql`UPDATE positions SET unlock_ts = 1, updated_slot=101
                            WHERE position_pda = ${s.pda}`,
      /D4 violation/i, 'rewrite unlock_ts');
  });

  it('D4: amount_received is immutable', async () => {
    const s = await seed('t2');
    await rejects(() => sql`UPDATE positions SET amount_received = 999, updated_slot=101
                            WHERE position_pda = ${s.pda}`,
      /D4 violation/i, 'rewrite amount_received');
  });

  it('D4: token_mint is immutable', async () => {
    const s = await seed('t2b');
    await rejects(() => sql`UPDATE positions SET token_mint = ${PK_A}, updated_slot=101
                            WHERE position_pda = ${s.pda}`,
      /D4 violation/i, 'rewrite token_mint');
  });

  it('D2: stored_status is monotonic (REDEEMED -> ACTIVE rejected)', async () => {
    const s = await seed('t3');
    await sql`UPDATE positions SET stored_status='REDEEMED', redeemed_ts=1700000001,
              redeemed_amount=1000, updated_slot=101 WHERE position_pda = ${s.pda}`;
    await rejects(() => sql`UPDATE positions SET stored_status='ACTIVE',
                            redeemed_ts=NULL, redeemed_amount=NULL, updated_slot=102
                            WHERE position_pda = ${s.pda}`,
      /D2 violation/i, 'resurrect a redeemed position');
  });

  it('stale writes rejected: updated_slot must not go backwards', async () => {
    // Out-of-order stream delivery must be harmless, not merely survivable.
    const s = await seed('t4');
    await rejects(() => sql`UPDATE positions SET updated_slot = 1
                            WHERE position_pda = ${s.pda}`,
      /stale write rejected/i, 'older observation overwrites newer');
  });

  it('a legitimate redemption still succeeds', async () => {
    // The guard must not be so strict that it blocks the real path.
    const s = await seed('t5');
    await sql`UPDATE positions SET stored_status='REDEEMED', redeemed_ts=1700000002,
              redeemed_amount=1000, disposition='BURN', updated_slot=200
              WHERE position_pda = ${s.pda}`;
    const [row] = await sql`SELECT stored_status, redeemed_amount
                            FROM positions WHERE position_pda = ${s.pda}`;
    assert.equal(row!.stored_status, 'REDEEMED');
    assert.equal(String(row!.redeemed_amount), '1000');
  });
});

describe('append-only ledgers', () => {
  it('xp_events rejects UPDATE and DELETE', async () => {
    await sql`INSERT INTO wallets (address) VALUES (${PK_A}) ON CONFLICT DO NOTHING`;
    await sql`INSERT INTO xp_events (wallet,kind,base_xp,awarded_xp)
              VALUES (${PK_A},'redeemed',250,250)`;
    await rejects(() => sql`UPDATE xp_events SET awarded_xp = 999999 WHERE wallet = ${PK_A}`,
      /append-only/i, 'UPDATE xp_events');
    await rejects(() => sql`DELETE FROM xp_events WHERE wallet = ${PK_A}`,
      /append-only/i, 'DELETE xp_events');
  });

  it('audit_log rejects UPDATE and DELETE', async () => {
    await sql`INSERT INTO audit_log (actor,action) VALUES ('invariant-test','probe')`;
    await rejects(() => sql`UPDATE audit_log SET action='tampered' WHERE actor='invariant-test'`,
      /append-only/i, 'UPDATE audit_log');
    await rejects(() => sql`DELETE FROM audit_log WHERE actor='invariant-test'`,
      /append-only/i, 'DELETE audit_log');
  });
});

describe('chain_events: partitioning and idempotent ingest', () => {
  const now = Math.floor(Date.now() / 1000);

  it('routes a row into a dated monthly partition', async () => {
    await sql`INSERT INTO chain_events (signature,instruction_index,slot,block_ts,program,kind)
              VALUES (${'sigpart'+RUN},0,1,${now},${PK_A},'LOCK_CREATED')`;
    const [r] = await sql`SELECT tableoid::regclass::text AS part
                          FROM chain_events WHERE signature=${'sigpart'+RUN}`;
    assert.match(String(r!.part), /^chain_events_\d{4}_\d{2}$/,
      'row must live in a dated partition, not the parent');
  });

  it('replay is a no-op: (signature, instruction_index) is the natural key', async () => {
    await sql`INSERT INTO chain_events (signature,instruction_index,slot,block_ts,program,kind)
              VALUES (${'sigdup'+RUN},0,1,${now},${PK_A},'LOCK_CREATED')`;
    const r = await sql`INSERT INTO chain_events
              (signature,instruction_index,slot,block_ts,program,kind)
              VALUES (${'sigdup'+RUN},0,1,${now},${PK_A},'LOCK_CREATED')
              ON CONFLICT DO NOTHING RETURNING signature`;
    assert.equal(r.length, 0, 'duplicate must be silently ignored');
    const [c] = await sql`SELECT count(*)::int AS n FROM chain_events WHERE signature=${'sigdup'+RUN}`;
    assert.equal(c!.n, 1, 'exactly one row survives a replay');
  });

  it('a different instruction_index in the same tx is a distinct event', async () => {
    await sql`INSERT INTO chain_events (signature,instruction_index,slot,block_ts,program,kind)
              VALUES (${'sigmulti'+RUN},0,1,${now},${PK_A},'LOCK_CREATED'),
                     (${'sigmulti'+RUN},1,1,${now},${PK_A},'NFT_MINTED')`;
    const [c] = await sql`SELECT count(*)::int AS n FROM chain_events WHERE signature=${'sigmulti'+RUN}`;
    assert.equal(c!.n, 2);
  });
});

describe('RLS posture (0003 deny-all)', () => {
  it('every table in public has RLS enabled', async () => {
    const rows = await sql`SELECT c.relname FROM pg_class c
      JOIN pg_namespace n ON n.oid=c.relnamespace
      WHERE n.nspname='public' AND c.relkind IN ('r','p') AND NOT c.relrowsecurity`;
    assert.equal(rows.length, 0,
      `tables exposed without RLS: ${rows.map((r) => r.relname).join(', ')}`);
  });
});

describe('D3: position state is derived, never stored', () => {
  it('no `state` column exists on positions or grid_items', async () => {
    const rows = await sql`SELECT table_name FROM information_schema.columns
      WHERE table_schema='public' AND table_name IN ('positions','grid_items')
        AND column_name='state'`;
    assert.equal(rows.length, 0,
      'a stored state column would need a crank to flip at maturity');
  });
});
