/**
 * HTTP integration tests through Fastify's real request lifecycle.
 *
 * `app.inject()` is not a mock: it runs the actual router, hooks, JSON schema
 * validation, serialisation and error handling. The only thing it skips is the
 * TCP socket. Combined with a real PostgreSQL behind it, this exercises the
 * complete HTTP-to-database path the brief asks for, rather than the service
 * functions in isolation.
 *
 * Requires DATABASE_URL with 0000-0006 applied.
 *   npm run test:http
 */

import { after, before, describe, it } from 'node:test';
import assert from 'node:assert/strict';
import postgres from 'postgres';

import { buildServer } from './server.ts';
import { newWallet, type TestWallet } from '../auth/testkeys.ts';
import { decodeBase58, encodeBase58 } from '../auth/base58.ts';

const URL = process.env.DATABASE_URL;
if (!URL) {
  console.error('DATABASE_URL is not set. Requires a real Postgres with 0000-0006 applied.');
  process.exit(1);
}
const sql = postgres(URL, { max: 8, onnotice: () => {} });

const ORIGIN = 'https://app.phew.run';
const app = buildServer({
  sql,
  domain: 'phew.run',
  allowedOrigins: [ORIGIN],
  nonceLimit: 1000,      // generous for the functional tests
  verifyLimit: 1000,
});

before(async () => {
  await sql`SELECT 1`;
  await app.ready();
});
after(async () => {
  await app.close();
  await sql.end();
});

/** Full round trip: nonce -> sign -> verify -> token. */
async function signIn(w: TestWallet, action?: string) {
  const n = await app.inject({
    method: 'POST', url: '/auth/nonce',
    headers: { origin: ORIGIN },
    payload: action ? { wallet: w.address, action } : { wallet: w.address },
  });
  assert.equal(n.statusCode, 201, `nonce failed: ${n.body}`);
  const nb = n.json() as { nonce: string; message: string };

  const v = await app.inject({
    method: 'POST', url: '/auth/verify',
    headers: { origin: ORIGIN },
    payload: {
      wallet: w.address, nonce: nb.nonce, signature: w.sign(nb.message),
      ...(action ? { action } : {}),
    },
  });
  return { nonceBody: nb, verify: v };
}

// ══════════════════════════════════════════════════════════════ happy path ══

describe('HTTP: valid authentication', () => {
  it('nonce -> sign -> verify -> protected route', async () => {
    const w = newWallet();
    await sql`INSERT INTO wallets (address, is_public) VALUES (${w.address}, false)
              ON CONFLICT (address) DO NOTHING`;

    const { nonceBody, verify } = await signIn(w);
    assert.match(nonceBody.nonce, /^[0-9a-f]{64}$/);
    assert.match(nonceBody.message, new RegExp(w.address));
    assert.match(nonceBody.message, /Domain: phew\.run/);

    assert.equal(verify.statusCode, 200, verify.body);
    const vb = verify.json() as { token: string; wallet: string; expiresAt: string };
    assert.equal(vb.wallet, w.address);
    assert.ok(vb.token.length >= 40);

    const me = await app.inject({
      method: 'GET', url: '/me',
      headers: { origin: ORIGIN, authorization: `Bearer ${vb.token}` },
    });
    assert.equal(me.statusCode, 200, me.body);
    const mb = me.json() as { wallet: string; profile: { address: string } | null };
    assert.equal(mb.wallet, w.address, 'identity came from the session');
    assert.equal(mb.profile?.address, w.address);
  });

  it('logout revokes the session', async () => {
    const w = newWallet();
    const { verify } = await signIn(w);
    const token = (verify.json() as { token: string }).token;

    const out = await app.inject({
      method: 'POST', url: '/auth/logout',
      headers: { origin: ORIGIN, authorization: `Bearer ${token}` },
    });
    assert.equal(out.statusCode, 204);

    const me = await app.inject({
      method: 'GET', url: '/me',
      headers: { origin: ORIGIN, authorization: `Bearer ${token}` },
    });
    assert.equal(me.statusCode, 401, 'a revoked session must not authenticate');
  });
});

// ═════════════════════════════════════════════════════════════ adversarial ══

describe('HTTP: signature and identity attacks', () => {
  it('invalid signature -> 401 with a generic body', async () => {
    const w = newWallet();
    const n = await app.inject({
      method: 'POST', url: '/auth/nonce',
      headers: { origin: ORIGIN }, payload: { wallet: w.address },
    });
    const nb = n.json() as { nonce: string };
    const v = await app.inject({
      method: 'POST', url: '/auth/verify',
      headers: { origin: ORIGIN },
      payload: { wallet: w.address, nonce: nb.nonce, signature: encodeBase58(new Uint8Array(64)) },
    });
    assert.equal(v.statusCode, 401);
    assert.deepEqual(v.json(), { error: 'authentication_failed' },
      'the body must not say WHY it failed');
  });

  it('wrong wallet -> 401, indistinguishable from a bad signature', async () => {
    const victim = newWallet();
    const attacker = newWallet();
    const n = await app.inject({
      method: 'POST', url: '/auth/nonce',
      headers: { origin: ORIGIN }, payload: { wallet: victim.address },
    });
    const nb = n.json() as { nonce: string; message: string };
    const v = await app.inject({
      method: 'POST', url: '/auth/verify',
      headers: { origin: ORIGIN },
      payload: {
        wallet: attacker.address, nonce: nb.nonce, signature: attacker.sign(nb.message),
      },
    });
    assert.equal(v.statusCode, 401);
    assert.deepEqual(v.json(), { error: 'authentication_failed' });
  });

  it('a bit-flipped signature -> 401', async () => {
    const w = newWallet();
    const n = await app.inject({
      method: 'POST', url: '/auth/nonce',
      headers: { origin: ORIGIN }, payload: { wallet: w.address },
    });
    const nb = n.json() as { nonce: string; message: string };
    const raw = decodeBase58(w.sign(nb.message));
    raw[3] = raw[3]! ^ 0x40;
    const v = await app.inject({
      method: 'POST', url: '/auth/verify',
      headers: { origin: ORIGIN },
      payload: { wallet: w.address, nonce: nb.nonce, signature: encodeBase58(raw) },
    });
    assert.equal(v.statusCode, 401);
  });

  it('wrong action -> 401 (the message would differ)', async () => {
    const w = newWallet();
    // Challenge for sign-in...
    const n = await app.inject({
      method: 'POST', url: '/auth/nonce',
      headers: { origin: ORIGIN }, payload: { wallet: w.address, action: 'sign-in' },
    });
    const nb = n.json() as { nonce: string; message: string };
    // ...presented as authorize-redeem.
    const v = await app.inject({
      method: 'POST', url: '/auth/verify',
      headers: { origin: ORIGIN },
      payload: {
        wallet: w.address, nonce: nb.nonce, signature: w.sign(nb.message),
        action: 'authorize-redeem',
      },
    });
    assert.equal(v.statusCode, 401);
  });

  it('a signature for a DIFFERENT domain -> 401', async () => {
    // The server rebuilds the message with domain=phew.run; a signature over
    // any other domain cannot verify against it.
    const w = newWallet();
    const n = await app.inject({
      method: 'POST', url: '/auth/nonce',
      headers: { origin: ORIGIN }, payload: { wallet: w.address },
    });
    const nb = n.json() as { nonce: string; message: string };
    const forged = nb.message.replace('phew.run', 'evil.example');
    const v = await app.inject({
      method: 'POST', url: '/auth/verify',
      headers: { origin: ORIGIN },
      payload: { wallet: w.address, nonce: nb.nonce, signature: w.sign(forged) },
    });
    assert.equal(v.statusCode, 401);
  });

  it('a replayed nonce -> 401 on the second use', async () => {
    const w = newWallet();
    const n = await app.inject({
      method: 'POST', url: '/auth/nonce',
      headers: { origin: ORIGIN }, payload: { wallet: w.address },
    });
    const nb = n.json() as { nonce: string; message: string };
    const sig = w.sign(nb.message);
    const body = { wallet: w.address, nonce: nb.nonce, signature: sig };

    const first = await app.inject({
      method: 'POST', url: '/auth/verify', headers: { origin: ORIGIN }, payload: body });
    assert.equal(first.statusCode, 200);
    const second = await app.inject({
      method: 'POST', url: '/auth/verify', headers: { origin: ORIGIN }, payload: body });
    assert.equal(second.statusCode, 401, 'replay must fail');
  });

  it('an expired nonce -> 401', async () => {
    const w = newWallet();
    const nonce = 'c'.repeat(64);
    await sql`DELETE FROM auth_nonces WHERE nonce = ${nonce}`;
    await sql`INSERT INTO auth_nonces (nonce, wallet, domain, action, issued_at, expires_at)
              VALUES (${nonce}, ${w.address}, 'phew.run', 'sign-in',
                      now() - interval '10 minutes', now() - interval '5 minutes')`;
    const v = await app.inject({
      method: 'POST', url: '/auth/verify',
      headers: { origin: ORIGIN },
      payload: { wallet: w.address, nonce, signature: w.sign('anything') },
    });
    assert.equal(v.statusCode, 401);
  });

  it('an unknown nonce -> 401', async () => {
    const w = newWallet();
    const v = await app.inject({
      method: 'POST', url: '/auth/verify',
      headers: { origin: ORIGIN },
      payload: { wallet: w.address, nonce: 'd'.repeat(64), signature: w.sign('x') },
    });
    assert.equal(v.statusCode, 401);
  });
});

describe('HTTP: sessions', () => {
  it('missing or malformed Authorization -> 401', async () => {
    for (const headers of [
      { origin: ORIGIN },
      { origin: ORIGIN, authorization: '' },
      { origin: ORIGIN, authorization: 'Bearer' },
      { origin: ORIGIN, authorization: 'Basic abc' },
      { origin: ORIGIN, authorization: 'Bearer not-a-real-token' },
    ]) {
      const r = await app.inject({ method: 'GET', url: '/me', headers });
      assert.equal(r.statusCode, 401, `expected 401 for ${JSON.stringify(headers)}`);
    }
  });

  it('an expired session -> 401', async () => {
    const w = newWallet();
    const token = 'http-expired-token';
    const h = await sql<{ h: string }[]>`SELECT encode(sha256(${token}::bytea),'hex') AS h`;
    await sql`DELETE FROM auth_sessions WHERE token_sha256 = ${h[0]!.h}`;
    await sql`INSERT INTO auth_sessions (token_sha256, wallet, domain, created_at, expires_at)
              VALUES (${h[0]!.h}, ${w.address}, 'phew.run',
                      now() - interval '2 hours', now() - interval '1 hour')`;
    const r = await app.inject({
      method: 'GET', url: '/me',
      headers: { origin: ORIGIN, authorization: `Bearer ${token}` },
    });
    assert.equal(r.statusCode, 401);
  });

  it('the bearer token never appears in a response body other than /auth/verify', async () => {
    const w = newWallet();
    const { verify } = await signIn(w);
    const token = (verify.json() as { token: string }).token;
    for (const url of ['/me', '/positions', '/health']) {
      const r = await app.inject({
        method: 'GET', url, headers: { origin: ORIGIN, authorization: `Bearer ${token}` },
      });
      assert.ok(!r.body.includes(token), `${url} echoed the session token`);
    }
  });
});

describe('HTTP: cross-user access through the real route', () => {
  it('/positions is scoped by the database, not by the handler', async () => {
    // The handler issues `SELECT ... FROM positions` with NO filter. If the
    // RLS policy were missing or the identity were forgeable, this would
    // return Bob's position too.
    const alice = newWallet();
    const bob = newWallet();
    for (const w of [alice, bob]) {
      await sql`INSERT INTO wallets (address, is_public) VALUES (${w.address}, false)
                ON CONFLICT (address) DO NOTHING`;
    }

    const tag = Math.random().toString(36).slice(2, 8).replace(/[0ol]/g, 'x');
    const mint = `mint${tag}`.padEnd(32, 'Z');
    const coll = `coll-${tag}`;
    await sql`INSERT INTO chains (id,name,kind,explorer,active)
              VALUES (1,'solana-mainnet','svm','https://solscan.io',true)
              ON CONFLICT (id) DO NOTHING`;
    await sql`INSERT INTO tokens (mint,symbol,name,decimals,token_program,first_seen_slot)
              VALUES (${mint},'T','T',9,'11111111111111111111111111111112',1)
              ON CONFLICT DO NOTHING`;
    await sql`INSERT INTO collections (id,token_mint,tier,name,symbol,created_slot)
              VALUES (${coll},${mint},'HOUSE','C','C',1) ON CONFLICT DO NOTHING`;

    // One position per user, each with its NFT owned by that user.
    for (const [w, n] of [[alice, 'a'], [bob, 'b']] as const) {
      const asset = `asset${n}${tag}`.padEnd(32, 'Y');
      const pda = `pda${n}${tag}`.padEnd(32, 'W');
      await sql`INSERT INTO positions
        (position_pda,asset,collection_id,token_mint,product,amount_received,unlock_ts,
         created_ts,financial_tier,original_depositor,vault_ata,created_slot,updated_slot,first_sig)
        VALUES (${pda},${asset},${coll},${mint},'TOKEN_LOCK',${n === 'a' ? 111 : 222},
                2000000000,1700000000,'GOLD',${w.address},
                ${`vault${n}${tag}`.padEnd(32, 'V')},1,1,${`sig${n}${tag}`})
        ON CONFLICT DO NOTHING`;
      await sql`INSERT INTO nfts (asset, collection_id, owner, rarity_band, rank, image_url, updated_slot)
        VALUES (${asset},${coll},${w.address},'COMMON',1,'',1) ON CONFLICT DO NOTHING`;
    }

    const { verify } = await signIn(alice);
    const token = (verify.json() as { token: string }).token;
    const r = await app.inject({
      method: 'GET', url: '/positions',
      headers: { origin: ORIGIN, authorization: `Bearer ${token}` },
    });
    assert.equal(r.statusCode, 200, r.body);
    const got = (r.json() as { positions: { amount_received: string }[] }).positions;
    assert.equal(got.length, 1, `Alice must see exactly one position, saw ${got.length}`);
    assert.equal(String(got[0]!.amount_received), '111', 'and it must be hers, not Bob\'s 222');
  });
});

describe('HTTP: origin, CORS and request validation', () => {
  it('a disallowed origin is rejected on both GET and POST', async () => {
    const r1 = await app.inject({
      method: 'POST', url: '/auth/nonce',
      headers: { origin: 'https://evil.example' },
      payload: { wallet: newWallet().address },
    });
    assert.equal(r1.statusCode, 403);
    assert.equal((r1.json() as { error: string }).error, 'origin_not_allowed');

    const r2 = await app.inject({
      method: 'GET', url: '/me', headers: { origin: 'https://evil.example' },
    });
    assert.equal(r2.statusCode, 403);
  });

  it('a mutating request with NO origin is rejected when an allowlist is set', async () => {
    // A browser always sends Origin on a cross-origin POST, so its absence is
    // not something to wave through.
    const r = await app.inject({
      method: 'POST', url: '/auth/nonce', payload: { wallet: newWallet().address },
    });
    assert.equal(r.statusCode, 403);
    assert.equal((r.json() as { error: string }).error, 'origin_required');
  });

  it('CORS headers are echoed only for the allowed origin', async () => {
    const ok = await app.inject({ method: 'GET', url: '/health', headers: { origin: ORIGIN } });
    assert.equal(ok.headers['access-control-allow-origin'], ORIGIN);
    assert.equal(ok.headers['vary'], 'Origin');
    assert.equal(ok.headers['access-control-allow-credentials'], undefined,
      'no credentialed CORS: the session is a bearer token, not a cookie');
  });

  it('rejects malformed and oversized bodies', async () => {
    const cases: Array<[unknown, number]> = [
      [{}, 400],                                       // missing wallet
      [{ wallet: 'short' }, 400],                       // fails minLength
      [{ wallet: newWallet().address, extra: 1 }, 400],  // additionalProperties
      [{ wallet: newWallet().address, action: 'drain-everything' }, 400],
      [{ wallet: 'l'.repeat(40) }, 400],                 // right length, not base58
    ];
    for (const [payload, want] of cases) {
      const r = await app.inject({
        method: 'POST', url: '/auth/nonce', headers: { origin: ORIGIN }, payload: payload as object,
      });
      assert.equal(r.statusCode, want, `payload ${JSON.stringify(payload)} -> ${r.statusCode}`);
    }
  });

  it('a body over the limit is refused', async () => {
    const r = await app.inject({
      method: 'POST', url: '/auth/nonce', headers: { origin: ORIGIN },
      payload: { wallet: newWallet().address, action: 'x'.repeat(64 * 1024) },
    });
    assert.ok(r.statusCode === 413 || r.statusCode === 400,
      `expected 413 or 400, got ${r.statusCode}`);
  });
});

describe('HTTP: TLS and rate limiting', () => {
  it('requireTls rejects plaintext', async () => {
    const tlsApp = buildServer({ sql, allowedOrigins: [ORIGIN], requireTls: true });
    await tlsApp.ready();
    const r = await tlsApp.inject({
      method: 'GET', url: '/health',
      headers: { origin: ORIGIN, 'x-forwarded-proto': 'http' },
    });
    assert.equal(r.statusCode, 403);
    assert.equal((r.json() as { error: string }).error, 'tls_required');

    const ok = await tlsApp.inject({
      method: 'GET', url: '/health',
      headers: { origin: ORIGIN, 'x-forwarded-proto': 'https' },
    });
    assert.equal(ok.statusCode, 200);
    await tlsApp.close();
  });

  it('nonce issuance is rate limited, with Retry-After', async () => {
    const limited = buildServer({ sql, allowedOrigins: [ORIGIN], nonceLimit: 3, rateWindowMs: 60_000 });
    await limited.ready();
    const w = newWallet();
    const codes: number[] = [];
    for (let i = 0; i < 5; i++) {
      const r = await limited.inject({
        method: 'POST', url: '/auth/nonce',
        headers: { origin: ORIGIN }, payload: { wallet: w.address },
      });
      codes.push(r.statusCode);
      if (r.statusCode === 429) {
        assert.ok(r.headers['retry-after'], '429 must carry Retry-After');
        assert.equal((r.json() as { error: string }).error, 'rate_limited');
      }
    }
    assert.deepEqual(codes.slice(0, 3), [201, 201, 201], 'first three allowed');
    assert.deepEqual(codes.slice(3), [429, 429], 'the rest limited');
    await limited.close();
  });

  it('verify attempts are rate limited independently of nonce issuance', async () => {
    const limited = buildServer({ sql, allowedOrigins: [ORIGIN], nonceLimit: 1000, verifyLimit: 2 });
    await limited.ready();
    const w = newWallet();
    const codes: number[] = [];
    for (let i = 0; i < 4; i++) {
      const r = await limited.inject({
        method: 'POST', url: '/auth/verify',
        headers: { origin: ORIGIN },
        payload: { wallet: w.address, nonce: 'a'.repeat(64), signature: encodeBase58(new Uint8Array(64)) },
      });
      codes.push(r.statusCode);
    }
    assert.deepEqual(codes.slice(0, 2), [401, 401], 'first two reach the verifier');
    assert.deepEqual(codes.slice(2), [429, 429], 'then limited');
    await limited.close();
  });
});

describe('HTTP: database failure during authentication', () => {
  it('a dead database yields 503, not 200 and not a stack trace', async () => {
    const dead = postgres('postgres://nobody@127.0.0.1:1/none', {
      max: 1, connect_timeout: 1, onnotice: () => {},
    });
    const broken = buildServer({ sql: dead, allowedOrigins: [ORIGIN] });
    await broken.ready();

    const r = await broken.inject({
      method: 'POST', url: '/auth/nonce',
      headers: { origin: ORIGIN }, payload: { wallet: newWallet().address },
    });
    assert.equal(r.statusCode, 503, `expected 503, got ${r.statusCode}: ${r.body}`);
    assert.deepEqual(r.json(), { error: 'unavailable' });
    assert.ok(!r.body.includes('127.0.0.1'), 'must not leak connection details');

    const me = await broken.inject({
      method: 'GET', url: '/me',
      headers: { origin: ORIGIN, authorization: 'Bearer anything' },
    });
    // Either a clean 401 (no session resolvable) or 503 — never a 2xx.
    assert.ok(me.statusCode === 401 || me.statusCode === 503,
      `expected 401 or 503, got ${me.statusCode}`);

    await broken.close();
    await dead.end({ timeout: 1 }).catch(() => {});
  });
});
