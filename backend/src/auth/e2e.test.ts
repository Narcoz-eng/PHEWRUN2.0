/**
 * End-to-end authentication tests: the real backend code against a real
 * PostgreSQL, with real Ed25519 keypairs.
 *
 * SQL-only tests are not sufficient for R-02 and these are not SQL-only: every
 * case drives `issueNonce` / `verifyAndCreateSession` / `authenticate` /
 * `withAuthenticatedTx` — the same functions a request handler would call —
 * and signs with node:crypto Ed25519 keys.
 *
 * Requires DATABASE_URL with migrations 0000-0005 applied.
 *   npm run test:auth
 */

import { after, before, describe, it } from 'node:test';
import assert from 'node:assert/strict';
import postgres from 'postgres';

import { decodeBase58, encodeBase58 } from './base58.ts';
import { authMessageBytes } from './message.ts';
import { newWallet, type TestWallet } from './testkeys.ts';
import {
  AuthError,
  authenticate,
  issueNonce,
  revokeSession,
  revokeWalletSessions,
  verifyAndCreateSession,
  withAuthenticatedTx,
} from './service.ts';

const URL = process.env.DATABASE_URL;
if (!URL) {
  console.error('DATABASE_URL is not set. These tests require a real Postgres with 0000-0005 applied.');
  process.exit(1);
}
const sql = postgres(URL, { max: 8, onnotice: () => {} });

/** Sign in fully, returning the bearer token. */
async function signIn(w: TestWallet, action = 'sign-in', domain = 'phew.run') {
  const n = await issueNonce(sql, w.address, domain, action);
  const sig = w.sign(n.message);
  return verifyAndCreateSession(sql, {
    wallet: w.address, nonce: n.nonce, signature: sig, domain, action,
  });
}

async function expectAuthError(fn: () => Promise<unknown>, code: string, label: string) {
  try {
    await fn();
  } catch (e) {
    assert.ok(e instanceof AuthError, `${label}: expected AuthError, got ${e}`);
    assert.equal((e as AuthError).code, code, `${label}: wrong code (${(e as AuthError).message})`);
    return;
  }
  assert.fail(`${label}: SUCCEEDED but should have been rejected`);
}

before(async () => {
  await sql`SELECT 1`;
  // Fail loudly if the auth migrations are missing, rather than reporting
  // misleading failures for every test.
  const fns = await sql<{ proname: string }[]>`
    SELECT proname FROM pg_proc p JOIN pg_namespace n ON n.oid = p.pronamespace
    WHERE n.nspname='public'
      AND proname IN ('issue_nonce','claim_nonce','create_session','resolve_session','begin_session')`;
  assert.ok(fns.length >= 5, `auth functions missing — apply 0004 and 0005 (found ${fns.length})`);
});
after(async () => { await sql.end(); });

// ══════════════════════════════════════════════════════════════ happy path ══

describe('authentication happy path', () => {
  it('issues a nonce, verifies a real signature, and opens a session', async () => {
    const w = newWallet();
    const n = await issueNonce(sql, w.address);
    assert.match(n.nonce, /^[0-9a-f]{64}$/, 'nonce is 256 bits of hex');
    assert.match(n.message, new RegExp(w.address));
    assert.match(n.message, /Domain: phew\.run/);
    assert.ok(n.expiresAt > n.issuedAt);

    const s = await verifyAndCreateSession(sql, {
      wallet: w.address, nonce: n.nonce, signature: w.sign(n.message),
    });
    assert.equal(s.wallet, w.address);
    assert.ok(s.token.length >= 40, 'token is substantial');
    assert.ok(s.expiresAt > new Date());

    const auth = await authenticate(sql, s.token);
    assert.equal(auth?.wallet, w.address);
  });

  it('nonces are unpredictable and never repeat', async () => {
    const w = newWallet();
    const seen = new Set<string>();
    for (let i = 0; i < 25; i++) {
      const n = await issueNonce(sql, w.address);
      assert.ok(!seen.has(n.nonce), 'nonce repeated');
      seen.add(n.nonce);
    }
    assert.equal(seen.size, 25);
  });

  it('only the token hash is stored, never the token', async () => {
    const w = newWallet();
    const s = await signIn(w);
    const rows = await sql<{ n: number }[]>`
      SELECT count(*)::int AS n FROM auth_sessions WHERE token_sha256 = ${s.token}`;
    assert.equal(rows[0]!.n, 0, 'the plaintext token must not appear in the table');
    const hashed = await sql<{ n: number }[]>`
      SELECT count(*)::int AS n FROM auth_sessions
      WHERE token_sha256 = encode(sha256(${s.token}::bytea), 'hex')`;
    assert.equal(hashed[0]!.n, 1, 'the hash must be there');
  });
});

// ════════════════════════════════════════════════════════════ adversarial ══

describe('adversarial: signatures', () => {
  it('rejects an invalid signature', async () => {
    const w = newWallet();
    const n = await issueNonce(sql, w.address);
    const bogus = encodeBase58(new Uint8Array(64)); // 64 zero bytes
    await expectAuthError(
      () => verifyAndCreateSession(sql, { wallet: w.address, nonce: n.nonce, signature: bogus }),
      'signature_invalid', 'all-zero signature');
  });

  it('rejects a signature with a flipped bit', async () => {
    const w = newWallet();
    const n = await issueNonce(sql, w.address);
    const raw = decodeBase58(w.sign(n.message));
    raw[5] = raw[5]! ^ 0x80;
    await expectAuthError(
      () => verifyAndCreateSession(sql, { wallet: w.address, nonce: n.nonce, signature: encodeBase58(raw) }),
      'signature_invalid', 'bit-flipped signature');
  });

  it('rejects a signature made by the WRONG wallet', async () => {
    const owner = newWallet();
    const attacker = newWallet();
    const n = await issueNonce(sql, owner.address);
    // The attacker signs the owner's exact challenge with their own key.
    await expectAuthError(
      () => verifyAndCreateSession(sql, {
        wallet: owner.address, nonce: n.nonce, signature: attacker.sign(n.message),
      }),
      'signature_invalid', 'attacker signature for the owner challenge');
  });

  it('rejects a signature over a MODIFIED message', async () => {
    const w = newWallet();
    const n = await issueNonce(sql, w.address);
    // The wallet signs a message with a different domain, then presents it.
    const tampered = authMessageBytes({
      wallet: w.address, domain: 'evil.example', action: 'sign-in',
      nonce: n.nonce, issuedAt: n.issuedAt, expiresAt: n.expiresAt,
    });
    await expectAuthError(
      () => verifyAndCreateSession(sql, {
        wallet: w.address, nonce: n.nonce, signature: w.sign(tampered),
      }),
      'signature_invalid', 'signature over an altered domain');
  });

  it('a sign-in signature cannot authorize a redemption', async () => {
    const w = newWallet();
    // Challenge issued for 'authorize-redeem'...
    const n = await issueNonce(sql, w.address, 'phew.run', 'authorize-redeem');
    // ...but the wallet signs the 'sign-in' text for the same nonce.
    const signInText = authMessageBytes({
      wallet: w.address, domain: 'phew.run', action: 'sign-in',
      nonce: n.nonce, issuedAt: n.issuedAt, expiresAt: n.expiresAt,
    });
    await expectAuthError(
      () => verifyAndCreateSession(sql, {
        wallet: w.address, nonce: n.nonce, signature: w.sign(signInText),
      }),
      'signature_invalid', 'cross-action signature reuse');
  });
});

describe('adversarial: wallet identity', () => {
  it('rejects a forged wallet claim against someone else\'s nonce', async () => {
    const victim = newWallet();
    const attacker = newWallet();
    const n = await issueNonce(sql, victim.address);
    // Attacker presents their own wallet with the victim's nonce, signing
    // correctly for themselves. The nonce is bound to the victim, so this must
    // fail on the binding, before any signature check.
    await expectAuthError(
      () => verifyAndCreateSession(sql, {
        wallet: attacker.address, nonce: n.nonce, signature: attacker.sign(n.message),
      }),
      'wallet_mismatch', 'forged wallet identity');
  });

  it('rejects a mismatched domain assertion', async () => {
    const w = newWallet();
    const n = await issueNonce(sql, w.address, 'phew.run', 'sign-in');
    await expectAuthError(
      () => verifyAndCreateSession(sql, {
        wallet: w.address, nonce: n.nonce, signature: w.sign(n.message), domain: 'evil.example',
      }),
      'domain_mismatch', 'altered domain');
  });

  it('rejects a mismatched action assertion', async () => {
    const w = newWallet();
    const n = await issueNonce(sql, w.address, 'phew.run', 'sign-in');
    await expectAuthError(
      () => verifyAndCreateSession(sql, {
        wallet: w.address, nonce: n.nonce, signature: w.sign(n.message), action: 'authorize-redeem',
      }),
      'action_mismatch', 'altered authentication purpose');
  });

  it('rejects a malformed wallet at nonce issue', async () => {
    await expectAuthError(() => issueNonce(sql, 'not-a-wallet'), 'bad_wallet', 'malformed wallet');
    await expectAuthError(() => issueNonce(sql, ''), 'bad_wallet', 'empty wallet');
  });

  it('rejects an unknown action at nonce issue', async () => {
    const w = newWallet();
    await expectAuthError(() => issueNonce(sql, w.address, 'phew.run', 'drain-everything'),
      'bad_action', 'unknown action');
  });

  it('refuses a nonce TTL beyond the ceiling', async () => {
    const w = newWallet();
    await expectAuthError(() => issueNonce(sql, w.address, 'phew.run', 'sign-in', 86400),
      'bad_ttl', 'oversized ttl');
  });
});

describe('adversarial: nonce lifecycle', () => {
  it('rejects a REUSED nonce', async () => {
    const w = newWallet();
    const n = await issueNonce(sql, w.address);
    const sig = w.sign(n.message);
    await verifyAndCreateSession(sql, { wallet: w.address, nonce: n.nonce, signature: sig });
    // Same nonce, same valid signature, second time.
    await expectAuthError(
      () => verifyAndCreateSession(sql, { wallet: w.address, nonce: n.nonce, signature: sig }),
      'nonce_invalid', 'nonce replay');
  });

  it('rejects an EXPIRED nonce', async () => {
    const w = newWallet();
    // Inserted directly as the owner with a past expiry: the TTL constraint
    // forbids issuing one this way, and there is no clock to advance.
    const nonce = 'e'.repeat(64);
    await sql`DELETE FROM auth_nonces WHERE nonce = ${nonce}`;
    await sql`INSERT INTO auth_nonces (nonce, wallet, domain, action, issued_at, expires_at)
              VALUES (${nonce}, ${w.address}, 'phew.run', 'sign-in',
                      now() - interval '10 minutes', now() - interval '5 minutes')`;
    const msg = authMessageBytes({
      wallet: w.address, domain: 'phew.run', action: 'sign-in', nonce,
      issuedAt: new Date(Date.now() - 600_000), expiresAt: new Date(Date.now() - 300_000),
    });
    await expectAuthError(
      () => verifyAndCreateSession(sql, { wallet: w.address, nonce, signature: w.sign(msg) }),
      'nonce_invalid', 'expired nonce');
  });

  it('rejects an unknown nonce', async () => {
    const w = newWallet();
    await expectAuthError(
      () => verifyAndCreateSession(sql, {
        wallet: w.address, nonce: 'f'.repeat(64), signature: w.sign('anything'),
      }),
      'nonce_invalid', 'never-issued nonce');
  });

  it('SIMULTANEOUS replay: exactly one of N concurrent attempts wins', async () => {
    // The real concurrency test. Eight identical, valid attempts fired at once
    // on separate pooled connections. The claim is one UPDATE whose WHERE
    // clause is the check, so the row lock must let exactly one through.
    const w = newWallet();
    const n = await issueNonce(sql, w.address);
    const sig = w.sign(n.message);

    const results = await Promise.allSettled(
      Array.from({ length: 8 }, () =>
        verifyAndCreateSession(sql, { wallet: w.address, nonce: n.nonce, signature: sig })),
    );
    const ok = results.filter((r) => r.status === 'fulfilled');
    const rejected = results.filter((r) => r.status === 'rejected');

    assert.equal(ok.length, 1, `exactly one concurrent claim may succeed, got ${ok.length}`);
    assert.equal(rejected.length, 7);
    for (const r of rejected) {
      const e = (r as PromiseRejectedResult).reason;
      assert.ok(e instanceof AuthError && e.code === 'nonce_invalid',
        `concurrent loser should be nonce_invalid, got ${e}`);
    }

    const used = await sql<{ n: number }[]>`
      SELECT count(*)::int AS n FROM auth_nonces WHERE nonce = ${n.nonce} AND used_at IS NOT NULL`;
    assert.equal(used[0]!.n, 1, 'nonce marked used exactly once');
  });

  it('an invalid signature still burns the nonce', async () => {
    // Deliberate: otherwise an attacker could grind signatures against one
    // live nonce indefinitely.
    const w = newWallet();
    const n = await issueNonce(sql, w.address);
    await expectAuthError(
      () => verifyAndCreateSession(sql, {
        wallet: w.address, nonce: n.nonce, signature: encodeBase58(new Uint8Array(64)),
      }),
      'signature_invalid', 'bad signature');
    // Now even the CORRECT signature is refused.
    await expectAuthError(
      () => verifyAndCreateSession(sql, {
        wallet: w.address, nonce: n.nonce, signature: w.sign(n.message),
      }),
      'nonce_invalid', 'nonce already burned by the failed attempt');
  });
});

describe('adversarial: sessions', () => {
  it('missing authentication is refused', async () => {
    assert.equal(await authenticate(sql, undefined), null);
    assert.equal(await authenticate(sql, ''), null);
    assert.equal(await authenticate(sql, 'not-a-real-token'), null);
    await expectAuthError(
      () => withAuthenticatedTx(sql, undefined, async () => 1), 'unauthenticated', 'no token');
    await expectAuthError(
      () => withAuthenticatedTx(sql, 'garbage', async () => 1), 'unauthenticated', 'bogus token');
  });

  it('an EXPIRED session is refused', async () => {
    const w = newWallet();
    const token = 'expired-token-for-test';
    const hash = await sql<{ h: string }[]>`SELECT encode(sha256(${token}::bytea),'hex') AS h`;
    await sql`DELETE FROM auth_sessions WHERE token_sha256 = ${hash[0]!.h}`;
    await sql`INSERT INTO auth_sessions (token_sha256, wallet, domain, created_at, expires_at)
              VALUES (${hash[0]!.h}, ${w.address}, 'phew.run',
                      now() - interval '2 hours', now() - interval '1 hour')`;
    assert.equal(await authenticate(sql, token), null, 'expired session must not resolve');
    await expectAuthError(
      () => withAuthenticatedTx(sql, token, async () => 1), 'unauthenticated', 'expired session');
  });

  it('a REVOKED session is refused, and revocation cannot be undone', async () => {
    const w = newWallet();
    const s = await signIn(w);
    assert.ok(await authenticate(sql, s.token));
    assert.equal(await revokeSession(sql, s.token), true);
    assert.equal(await authenticate(sql, s.token), null, 'revoked session must not resolve');
    assert.equal(await revokeSession(sql, s.token), false, 'second revoke is a no-op');

    const hash = await sql<{ h: string }[]>`SELECT encode(sha256(${s.token}::bytea),'hex') AS h`;
    await assert.rejects(
      () => sql`UPDATE auth_sessions SET revoked_at = NULL WHERE token_sha256 = ${hash[0]!.h}`,
      /cannot be undone/i, 'un-revoking must be refused');
  });

  it('revoke-all signs the wallet out everywhere', async () => {
    const w = newWallet();
    const a = await signIn(w);
    const b = await signIn(w);
    assert.ok(await authenticate(sql, a.token));
    assert.ok(await authenticate(sql, b.token));
    const n = await revokeWalletSessions(sql, w.address);
    assert.ok(n >= 2, `expected >=2 revocations, got ${n}`);
    assert.equal(await authenticate(sql, a.token), null);
    assert.equal(await authenticate(sql, b.token), null);
  });

  it('the session wallet is immutable', async () => {
    const victim = newWallet();
    const attacker = newWallet();
    const s = await signIn(victim);
    const hash = await sql<{ h: string }[]>`SELECT encode(sha256(${s.token}::bytea),'hex') AS h`;
    await assert.rejects(
      () => sql`UPDATE auth_sessions SET wallet = ${attacker.address}
                WHERE token_sha256 = ${hash[0]!.h}`,
      /immutable/i, 'repointing a session at another wallet must be refused');
  });
});

describe('adversarial: authorization inside the transaction', () => {
  it('establishes the identity from the session, not from the caller', async () => {
    const w = newWallet();
    const s = await signIn(w);
    const seen = await withAuthenticatedTx(sql, s.token, async (tx) => {
      const r = await tx<{ w: string | null }[]>`SELECT current_wallet() AS w`;
      return r[0]!.w;
    });
    assert.equal(seen, w.address, 'app.wallet must be the session wallet');
  });

  it('a handler CANNOT change the established identity', async () => {
    // The hole this closes: without a write-once GUC and set_config revoked
    // from phew_api, a compromised handler could promote itself mid-transaction.
    const w = newWallet();
    const attacker = newWallet();
    const s = await signIn(w);

    // Each attempt needs its own transaction: a permission error aborts the
    // whole transaction in PostgreSQL, so a second statement after the first
    // failure would report "current transaction is aborted" rather than its own
    // result. That abort is itself correct fail-closed behaviour.

    // (a) the handler cannot call set_config at all
    await assert.rejects(
      () => withAuthenticatedTx(sql, s.token, async (tx) => {
        await tx`SELECT set_config('app.wallet', ${attacker.address}, true)`;
      }),
      /permission denied|must be owner/i,
      'phew_api must not be able to call set_config');

    // (b) begin_session refuses a second identity in the same transaction
    await assert.rejects(
      () => withAuthenticatedTx(sql, s.token, async (tx) => {
        await tx`SELECT begin_session(encode(sha256('anything'::bytea),'hex'))`;
      }),
      /already established/i,
      'begin_session must refuse a second identity in one transaction');

    // (c) and after both attempts the session still resolves to the real wallet
    const still = await withAuthenticatedTx(sql, s.token, async (tx) => {
      const r = await tx<{ w: string | null }[]>`SELECT current_wallet() AS w`;
      return r[0]!.w;
    });
    assert.equal(still, w.address, 'identity unchanged after both attempts');
  });

  it('cross-user access is denied through the real handler path', async () => {
    const alice = newWallet();
    const bob = newWallet();
    await sql`INSERT INTO wallets (address, is_public) VALUES (${alice.address}, false)
              ON CONFLICT (address) DO NOTHING`;
    await sql`INSERT INTO wallets (address, is_public) VALUES (${bob.address}, false)
              ON CONFLICT (address) DO NOTHING`;

    const aliceSession = await signIn(alice);
    const visible = await withAuthenticatedTx(sql, aliceSession.token, async (tx) => {
      const rows = await tx<{ address: string }[]>`
        SELECT address FROM wallets WHERE address IN (${alice.address}, ${bob.address})`;
      return rows.map((r) => r.address);
    });
    assert.deepEqual(visible, [alice.address], 'Alice must see only her own private row');

    // And she cannot write to Bob's.
    const changed = await withAuthenticatedTx(sql, aliceSession.token, async (tx) => {
      const r = await tx`UPDATE wallets SET display_name = 'hijacked' WHERE address = ${bob.address}`;
      return r.count;
    });
    assert.equal(changed, 0, 'Alice must not modify Bob\'s profile');
  });

  it('a revoked session cannot open a transaction', async () => {
    const w = newWallet();
    const s = await signIn(w);
    await revokeSession(sql, s.token);
    await expectAuthError(
      () => withAuthenticatedTx(sql, s.token, async () => 1),
      'unauthenticated', 'revoked session in withAuthenticatedTx');
  });

  it('the api role still cannot reach financial records', async () => {
    const w = newWallet();
    const s = await signIn(w);
    await assert.rejects(
      () => withAuthenticatedTx(sql, s.token, async (tx) => tx`SELECT count(*) FROM fee_ledger`),
      /permission denied/i, 'fee_ledger must be unreachable');
  });
});
