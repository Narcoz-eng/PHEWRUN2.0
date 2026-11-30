/**
 * The authentication flow, end to end.
 *
 * Trust boundary, stated once because everything else follows from it:
 *
 *   The authenticated wallet identity used for authorization comes ONLY from
 *   server-side state — the `auth_nonces` row the server wrote, and the
 *   `auth_sessions` row the server wrote. A wallet address in a request body,
 *   header or cookie is treated as a *lookup hint* that must then be proved by
 *   a signature over a message the server reconstructed. It is never the
 *   identity.
 *
 * Consequently:
 *   - `issueNonce` stores domain/action/issued_at/expires_at.
 *   - `verifyAndCreateSession` rebuilds the signed message from the row
 *     returned by `claim_nonce`, never from client input, and verifies against
 *     the wallet THAT ROW names.
 *   - `withAuthenticatedTx` sets `app.wallet` from the session row inside the
 *     same transaction as the protected query, so the identity cannot change
 *     between authentication and use.
 */

import { createHash, randomBytes, timingSafeEqual } from 'node:crypto';
import type { Sql } from 'postgres';
import { isAddress } from './base58.ts';
import { authMessageBytes, isKnownAction, type NonceBinding } from './message.ts';
import { verifyWalletSignature } from './ed25519.ts';

export const DEFAULT_DOMAIN = 'phew.run';

export interface IssuedNonce {
  nonce: string;
  issuedAt: Date;
  expiresAt: Date;
  /** The exact text the wallet must sign. Sent to the client for display only. */
  message: string;
}

export interface Session {
  token: string;
  wallet: string;
  expiresAt: Date;
}

export class AuthError extends Error {
  code: string;
  constructor(code: string, message: string) {
    super(message);
    this.code = code;
    this.name = 'AuthError';
  }
}

/**
 * Run `fn` with the `phew_api` role active.
 *
 * Needed because the production runtime role (`phew_api_login`, 0006) is
 * NOINHERIT: it holds `phew_api`'s privileges only after an explicit SET ROLE.
 * Without this, `issue_nonce` and friends fail with `permission denied` on the
 * real runtime connection — found by connecting as that role instead of
 * asserting its attributes from an owner session.
 *
 * Harmless when the connection is already `phew_api` or the owner. Scoped to a
 * transaction so it cannot leak across a pooled connection.
 */
async function asApiRole<T>(sql: Sql, fn: (tx: Sql) => Promise<T>): Promise<T> {
  return sql.begin(async (tx) => {
    await tx`SET LOCAL ROLE phew_api`;
    return fn(tx as unknown as Sql);
  }) as Promise<T>;
}

/** sha256 hex. Only the hash of a bearer token is ever stored. */
function sha256Hex(s: string): string {
  return createHash('sha256').update(s, 'utf8').digest('hex');
}

/**
 * Step 1 — issue a nonce bound to a wallet, domain and action.
 *
 * `wallet` here is client-supplied, and that is safe: it only determines who
 * the challenge is *for*. Possession is proved in step 2.
 */
export async function issueNonce(
  sql: Sql,
  wallet: string,
  domain: string = DEFAULT_DOMAIN,
  action: string = 'sign-in',
  ttlSeconds: number = 300,
): Promise<IssuedNonce> {
  if (!isAddress(wallet)) throw new AuthError('bad_wallet', 'wallet is not a base58 Solana address');
  if (!isKnownAction(action)) throw new AuthError('bad_action', `unknown action: ${action}`);
  if (!domain || domain.length > 253) throw new AuthError('bad_domain', 'domain is missing or too long');
  if (ttlSeconds <= 0 || ttlSeconds > 900) throw new AuthError('bad_ttl', 'ttl must be in (0, 900] seconds');

  const rows = await asApiRole(sql, (tx) => tx<{ nonce: string; issued_at: Date; expires_at: Date }[]>`
    SELECT * FROM issue_nonce(${wallet}, ${domain}, ${action},
                              ${`${ttlSeconds} seconds`}::interval)`);
  const r = rows[0];
  if (!r) throw new AuthError('nonce_failed', 'issue_nonce returned no row');

  const binding: NonceBinding = {
    wallet, domain, action,
    nonce: r.nonce,
    issuedAt: r.issued_at,
    expiresAt: r.expires_at,
  };
  return {
    nonce: r.nonce,
    issuedAt: r.issued_at,
    expiresAt: r.expires_at,
    message: new TextDecoder().decode(authMessageBytes(binding)),
  };
}

/**
 * Step 2 — consume the nonce, verify the signature, open a session.
 *
 * Order matters and is deliberate:
 *
 *   1. Claim the nonce FIRST, atomically. A single statement whose WHERE
 *      clause is the check, so concurrent replays cannot both succeed. Doing
 *      this before signature verification means a replayed nonce is dead even
 *      if the attacker holds a valid signature.
 *   2. Rebuild the message from the CLAIMED ROW — server state only.
 *   3. Verify against the wallet the row names, not the wallet the client sent.
 *      If they disagree, the client's claim is irrelevant: the signature must
 *      satisfy the row.
 *
 * A consequence worth being explicit about: a valid signature presented with a
 * used nonce fails, and an invalid signature still burns the nonce. Burning on
 * failure is intentional — it stops an attacker grinding signatures against one
 * live nonce.
 */
export async function verifyAndCreateSession(
  sql: Sql,
  params: {
    wallet: string;
    nonce: string;
    signature: string;
    domain?: string;
    action?: string;
    sessionTtlSeconds?: number;
  },
): Promise<Session> {
  const { wallet, nonce, signature } = params;
  if (typeof nonce !== 'string' || !/^[0-9a-f]{64}$/.test(nonce)) {
    throw new AuthError('bad_nonce', 'nonce is malformed');
  }
  if (typeof signature !== 'string' || signature.length === 0) {
    throw new AuthError('bad_signature', 'signature is missing');
  }

  const claimed = await asApiRole(sql, (tx) => tx<{
    wallet: string; domain: string; action: string; issued_at: Date; expires_at: Date;
  }[]>`SELECT * FROM claim_nonce(${nonce})`);

  const row = claimed[0];
  if (!row || row.wallet === null) {
    // Unknown, expired, or already used — deliberately one error for all three.
    throw new AuthError('nonce_invalid', 'nonce is unknown, expired, or already used');
  }

  // The identity under test is the row's wallet. A client-supplied wallet that
  // disagrees is rejected before any crypto runs, so a caller cannot use this
  // endpoint to probe which nonces belong to which wallets.
  if (wallet !== row.wallet) {
    throw new AuthError('wallet_mismatch', 'wallet does not match the nonce it was issued to');
  }
  // If the caller asserted a domain or action, it must match what was bound.
  if (params.domain !== undefined && params.domain !== row.domain) {
    throw new AuthError('domain_mismatch', 'domain does not match the nonce binding');
  }
  if (params.action !== undefined && params.action !== row.action) {
    throw new AuthError('action_mismatch', 'action does not match the nonce binding');
  }

  const message = authMessageBytes({
    wallet: row.wallet,
    domain: row.domain,
    action: row.action,
    nonce,
    issuedAt: row.issued_at,
    expiresAt: row.expires_at,
  });

  const v = verifyWalletSignature(row.wallet, message, signature);
  if (!v.ok) throw new AuthError('signature_invalid', v.reason ?? 'signature does not verify');

  // 32 bytes of CSPRNG. Returned to the client once; only its hash is stored.
  const token = randomBytes(32).toString('base64url');
  const ttl = params.sessionTtlSeconds ?? 3600;
  if (ttl <= 0 || ttl > 86400) throw new AuthError('bad_ttl', 'session ttl must be in (0, 86400]');

  const exp = await asApiRole(sql, (tx) => tx<{ create_session: Date }[]>`
    SELECT create_session(${sha256Hex(token)}, ${row.wallet}, ${row.domain},
                          ${`${ttl} seconds`}::interval)`);
  const expiresAt = exp[0]?.create_session;
  if (!expiresAt) throw new AuthError('session_failed', 'create_session returned no row');

  return { token, wallet: row.wallet, expiresAt };
}

export interface Authenticated {
  wallet: string;
  domain: string;
  expiresAt: Date;
}

/** Resolve a bearer token to the wallet it was bound to, or null. */
export async function authenticate(sql: Sql, token: string | undefined): Promise<Authenticated | null> {
  if (typeof token !== 'string' || token.length === 0 || token.length > 512) return null;
  const rows = await asApiRole(sql, (tx) => tx<{ wallet: string; domain: string; expires_at: Date }[]>`
    SELECT * FROM resolve_session(${sha256Hex(token)})`);
  const r = rows[0];
  if (!r || r.wallet === null) return null;
  return { wallet: r.wallet, domain: r.domain, expiresAt: r.expires_at };
}

export async function revokeSession(sql: Sql, token: string): Promise<boolean> {
  const rows = await asApiRole(sql, (tx) => tx<{ revoke_session: boolean }[]>`
    SELECT revoke_session(${sha256Hex(token)})`);
  return rows[0]?.revoke_session === true;
}

export async function revokeWalletSessions(sql: Sql, wallet: string): Promise<number> {
  if (!isAddress(wallet)) throw new AuthError('bad_wallet', 'wallet is not a base58 address');
  const rows = await asApiRole(sql, (tx) => tx<{ revoke_wallet_sessions: number }[]>`
    SELECT revoke_wallet_sessions(${wallet})`);
  return Number(rows[0]?.revoke_wallet_sessions ?? 0);
}

/**
 * Run `fn` as the restricted `phew_api` role with the authenticated wallet
 * established INSIDE the transaction.
 *
 * This is the only sanctioned way to touch user data. Three properties:
 *
 *   - The role is `phew_api`, which has NOBYPASSRLS, so the policies in 0004
 *     apply. A missing WHERE clause in a handler is contained by the database
 *     rather than becoming a cross-user breach.
 *   - `SET LOCAL` is transaction-scoped, so the identity cannot leak to the
 *     next request on a pooled connection.
 *   - The wallet comes from the session row resolved here, not from the
 *     caller, and is set in the same transaction as the query, so it cannot be
 *     changed in between.
 *
 * Throws if the token does not resolve. There is no unauthenticated path
 * through this function, which is what makes "every protected operation
 * enforces authorization independently of the frontend" true by construction
 * rather than by review.
 */
export async function withAuthenticatedTx<T>(
  sql: Sql,
  token: string | undefined,
  fn: (tx: Sql, auth: Authenticated) => Promise<T>,
): Promise<T> {
  if (typeof token !== 'string' || token.length === 0) {
    throw new AuthError('unauthenticated', 'no session token');
  }
  const hash = sha256Hex(token);

  return sql.begin(async (tx) => {
    await tx`SET LOCAL ROLE phew_api`;

    // begin_session resolves the token AND installs app.wallet itself, inside
    // this transaction. The identity is never chosen by this code: we hand over
    // a token hash and receive whatever wallet it is bound to.
    //
    // It is also write-once — a second call raises — and `set_config` is
    // revoked from phew_api, so `fn` cannot overwrite app.wallet and promote
    // itself to another wallet. That is what makes the identity stable between
    // authentication and the protected operation rather than merely
    // conventionally stable.
    // begin_session RAISES when the token does not resolve. Translate that into
    // the same AuthError an absent token produces, so callers have one failure
    // mode to handle and cannot distinguish "unknown" from "expired" from
    // "revoked" by the error type.
    let wallet: string | undefined;
    try {
      const rows = await tx<{ begin_session: string }[]>`SELECT begin_session(${hash})`;
      wallet = rows[0]?.begin_session;
    } catch (e) {
      const msg = (e as Error).message ?? '';
      if (/no valid session/.test(msg)) {
        throw new AuthError('unauthenticated', 'no valid session');
      }
      throw e;
    }
    if (!wallet) throw new AuthError('unauthenticated', 'no valid session');

    const auth: Authenticated = {
      wallet,
      domain: '',
      expiresAt: new Date(0),
    };
    return fn(tx as unknown as Sql, auth);
  }) as Promise<T>;
}

/** Constant-time compare, for any future token comparison in application code. */
export function safeEqual(a: string, b: string): boolean {
  const ab = Buffer.from(a, 'utf8');
  const bb = Buffer.from(b, 'utf8');
  if (ab.length !== bb.length) return false;
  return timingSafeEqual(ab, bb);
}
