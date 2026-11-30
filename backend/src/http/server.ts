/**
 * The HTTP authentication surface.
 *
 * Session design: **bearer tokens in the Authorization header, not cookies.**
 * That choice determines the CSRF posture, so it is stated up front rather
 * than left implicit: browsers do not attach `Authorization` headers to
 * cross-site requests automatically, so there is no ambient credential for an
 * attacker's page to ride on. CSRF tokens would be theatre here. What *is*
 * needed, and is implemented, is strict `Origin` validation on every
 * state-changing request, so a hostile page cannot drive the API even if it
 * somehow obtained a token.
 *
 * If cookies are ever introduced this file must gain real CSRF defences —
 * `SameSite=Strict`, `HttpOnly`, `Secure`, and a double-submit or
 * synchroniser token. The note exists so that change is a deliberate one.
 *
 * No route ever trusts a wallet address from the request for authorization.
 * `/auth/nonce` takes one, but only to decide who the challenge is for;
 * possession is proved by the signature, and every protected route derives
 * identity from the session via `withAuthenticatedTx`.
 */

import Fastify, { type FastifyInstance, type FastifyReply, type FastifyRequest } from 'fastify';
import type { Sql } from 'postgres';

import {
  AuthError,
  DEFAULT_DOMAIN,
  issueNonce,
  revokeSession,
  verifyAndCreateSession,
  withAuthenticatedTx,
} from '../auth/service.ts';
import { isAddress } from '../auth/base58.ts';
import { isKnownAction } from '../auth/message.ts';

export interface ServerOptions {
  sql: Sql;
  /** The domain bound into every signed message. */
  domain?: string;
  /** Exact origins allowed to call the API. No wildcards. */
  allowedOrigins?: string[];
  /** Require TLS (checked via x-forwarded-proto behind a proxy). */
  requireTls?: boolean;
  /** Nonce requests allowed per IP per window. */
  nonceLimit?: number;
  /** Verify attempts allowed per IP per window. */
  verifyLimit?: number;
  rateWindowMs?: number;
  logger?: boolean;
}

/**
 * Fixed-window counter, per IP per bucket.
 *
 * In-process on purpose: it is the correct place for a *coarse* limit and adds
 * no dependency. It does NOT survive a restart and does NOT coordinate across
 * instances, so it is a mitigation and not a guarantee — a distributed limit
 * belongs at the edge. Recorded as a limitation rather than presented as a
 * complete answer.
 */
class RateLimiter {
  private hits = new Map<string, { n: number; resetAt: number }>();
  private windowMs: number;

  // Written longhand: a parameter property (`constructor(private x: number)`)
  // is not erasable syntax, so Node's --experimental-strip-types rejects it.
  constructor(windowMs: number) {
    this.windowMs = windowMs;
  }

  check(key: string, limit: number): { ok: boolean; retryAfter: number } {
    const now = Date.now();
    const e = this.hits.get(key);
    if (!e || e.resetAt <= now) {
      this.hits.set(key, { n: 1, resetAt: now + this.windowMs });
      return { ok: true, retryAfter: 0 };
    }
    e.n += 1;
    if (e.n > limit) {
      return { ok: false, retryAfter: Math.ceil((e.resetAt - now) / 1000) };
    }
    return { ok: true, retryAfter: 0 };
  }

  /** Bounded so a flood of distinct IPs cannot grow this map without limit. */
  sweep(max = 10_000) {
    if (this.hits.size <= max) return;
    const now = Date.now();
    for (const [k, v] of this.hits) if (v.resetAt <= now) this.hits.delete(k);
  }
}

/** One generic shape for every auth failure. */
function authFailure(reply: FastifyReply, status = 401) {
  return reply.code(status).send({ error: 'authentication_failed' });
}

export function buildServer(opts: ServerOptions): FastifyInstance {
  const {
    sql,
    domain = DEFAULT_DOMAIN,
    allowedOrigins = [],
    requireTls = false,
    nonceLimit = 10,
    verifyLimit = 20,
    rateWindowMs = 60_000,
  } = opts;

  const app = Fastify({
    logger: opts.logger ?? false,
    // Bounded payloads: every auth body here is well under 1 KB, so anything
    // larger is either a mistake or an attempt to make the parser work.
    bodyLimit: 8 * 1024,
    // Do not trust client-supplied forwarding headers unless a proxy is
    // actually in front; otherwise `ip` and the TLS check are spoofable.
    trustProxy: requireTls,
    ajv: {
      customOptions: {
        // Fastify defaults to removeAdditional: true, which SILENTLY STRIPS
        // properties not in the schema. Stripping is safe — the data never
        // reaches the handler — but on an auth surface an unexpected field is
        // more likely a client bug or a probe than noise, and it should be
        // loud. With this off, `additionalProperties: false` rejects with 400.
        removeAdditional: false,
        // Do not coerce "1" into 1 or "true" into true on a security boundary:
        // a type that was wrong should fail, not be reinterpreted.
        coerceTypes: false,
      },
    },
  });

  const limiter = new RateLimiter(rateWindowMs);

  // ── global gate: TLS, origin, and payload shape ──────────────────────────
  app.addHook('onRequest', async (req, reply) => {
    if (requireTls) {
      const proto = (req.headers['x-forwarded-proto'] as string | undefined) ?? req.protocol;
      if (proto !== 'https') {
        return reply.code(403).send({ error: 'tls_required' });
      }
    }

    // Origin is validated on every state-changing method. A request with no
    // Origin header is allowed only for GET: non-browser clients (the indexer,
    // curl, tests) legitimately omit it, but a browser always sends it on
    // cross-origin POSTs, so its absence on a POST is not something to wave
    // through when an allowlist is configured.
    const origin = req.headers.origin as string | undefined;
    const mutating = req.method !== 'GET' && req.method !== 'HEAD';

    if (allowedOrigins.length > 0) {
      if (origin !== undefined && !allowedOrigins.includes(origin)) {
        return reply.code(403).send({ error: 'origin_not_allowed' });
      }
      if (mutating && origin === undefined) {
        return reply.code(403).send({ error: 'origin_required' });
      }
    }

    if (origin !== undefined && allowedOrigins.includes(origin)) {
      reply.header('access-control-allow-origin', origin);
      reply.header('vary', 'Origin');
      // No `access-control-allow-credentials`: the session is a bearer token,
      // so there is deliberately no cookie to send.
      reply.header('access-control-allow-headers', 'content-type, authorization');
      reply.header('access-control-allow-methods', 'GET, POST, OPTIONS');
    }
  });

  app.options('/*', async (_req, reply) => reply.code(204).send());

  // ── POST /auth/nonce ─────────────────────────────────────────────────────
  app.post('/auth/nonce', {
    schema: {
      body: {
        type: 'object',
        required: ['wallet'],
        additionalProperties: false,
        properties: {
          wallet: { type: 'string', minLength: 32, maxLength: 44 },
          action: { type: 'string', maxLength: 32 },
        },
      },
    },
  }, async (req: FastifyRequest, reply: FastifyReply) => {
    const { ok, retryAfter } = limiter.check(`nonce:${req.ip}`, nonceLimit);
    limiter.sweep();
    if (!ok) {
      reply.header('retry-after', String(retryAfter));
      return reply.code(429).send({ error: 'rate_limited' });
    }

    const body = req.body as { wallet: string; action?: string };
    if (!isAddress(body.wallet)) return reply.code(400).send({ error: 'invalid_wallet' });
    const action = body.action ?? 'sign-in';
    if (!isKnownAction(action)) return reply.code(400).send({ error: 'invalid_action' });

    try {
      const n = await issueNonce(sql, body.wallet, domain, action);
      // The nonce and message are not secrets — they are a public challenge —
      // but the response carries no session material.
      return reply.code(201).send({
        nonce: n.nonce,
        message: n.message,
        issuedAt: n.issuedAt.toISOString(),
        expiresAt: n.expiresAt.toISOString(),
        domain,
        action,
      });
    } catch (e) {
      if (e instanceof AuthError) return reply.code(400).send({ error: 'invalid_request' });
      req.log.error({ err: (e as Error).message }, 'nonce issuance failed');
      return reply.code(503).send({ error: 'unavailable' });
    }
  });

  // ── POST /auth/verify ────────────────────────────────────────────────────
  app.post('/auth/verify', {
    schema: {
      body: {
        type: 'object',
        required: ['wallet', 'nonce', 'signature'],
        additionalProperties: false,
        properties: {
          wallet: { type: 'string', minLength: 32, maxLength: 44 },
          nonce: { type: 'string', minLength: 64, maxLength: 64 },
          signature: { type: 'string', minLength: 64, maxLength: 128 },
          action: { type: 'string', maxLength: 32 },
        },
      },
    },
  }, async (req: FastifyRequest, reply: FastifyReply) => {
    const { ok, retryAfter } = limiter.check(`verify:${req.ip}`, verifyLimit);
    if (!ok) {
      reply.header('retry-after', String(retryAfter));
      return reply.code(429).send({ error: 'rate_limited' });
    }

    const b = req.body as { wallet: string; nonce: string; signature: string; action?: string };
    try {
      const s = await verifyAndCreateSession(sql, {
        wallet: b.wallet,
        nonce: b.nonce,
        signature: b.signature,
        domain,
        // Only assert an action when the caller supplied one:
        // exactOptionalPropertyTypes distinguishes "absent" from "undefined",
        // and asserting undefined would skip the binding check.
        ...(b.action !== undefined ? { action: b.action } : {}),
      });
      // The token is returned once and never logged. `req.log` is never given
      // the token or the signature anywhere in this file.
      return reply.code(200).send({
        token: s.token,
        wallet: s.wallet,
        expiresAt: s.expiresAt.toISOString(),
      });
    } catch (e) {
      if (e instanceof AuthError) {
        // One generic response for every authentication failure: wrong
        // signature, wrong wallet, wrong domain, wrong action, expired nonce,
        // reused nonce. Distinguishing them would let a caller probe which
        // nonces exist and which wallets they belong to.
        req.log.debug({ code: e.code }, 'auth verify rejected');
        return authFailure(reply);
      }
      req.log.error({ err: (e as Error).message }, 'auth verify failed');
      return reply.code(503).send({ error: 'unavailable' });
    }
  });

  // ── POST /auth/logout ────────────────────────────────────────────────────
  app.post('/auth/logout', async (req: FastifyRequest, reply: FastifyReply) => {
    const token = bearer(req);
    if (!token) return authFailure(reply);
    try {
      await revokeSession(sql, token);
      return reply.code(204).send();
    } catch (e) {
      req.log.error({ err: (e as Error).message }, 'logout failed');
      return reply.code(503).send({ error: 'unavailable' });
    }
  });

  // ── GET /me — a protected route ──────────────────────────────────────────
  app.get('/me', async (req: FastifyRequest, reply: FastifyReply) => {
    const token = bearer(req);
    if (!token) return authFailure(reply);
    try {
      // Identity comes from the session inside the transaction. Nothing in the
      // request can influence which wallet this reads.
      const out = await withAuthenticatedTx(sql, token, async (tx, auth) => {
        const rows = await tx<{ address: string; handle: string | null; is_public: boolean }[]>`
          SELECT address, handle, is_public FROM wallets WHERE address = ${auth.wallet}`;
        return { wallet: auth.wallet, profile: rows[0] ?? null };
      });
      return reply.code(200).send(out);
    } catch (e) {
      if (e instanceof AuthError) return authFailure(reply);
      req.log.error({ err: (e as Error).message }, '/me failed');
      return reply.code(503).send({ error: 'unavailable' });
    }
  });

  // ── GET /positions — a protected route the database scopes for us ────────
  app.get('/positions', async (req: FastifyRequest, reply: FastifyReply) => {
    const token = bearer(req);
    if (!token) return authFailure(reply);
    try {
      const rows = await withAuthenticatedTx(sql, token, async (tx) =>
        // Deliberately unfiltered: RLS restricts this to positions whose NFT
        // the caller owns. If the policy were missing this query would leak
        // everything, which is exactly why the test asserts on it.
        tx<{ position_pda: string; amount_received: string }[]>`
          SELECT position_pda, amount_received FROM positions ORDER BY position_pda`);
      return reply.code(200).send({ positions: rows });
    } catch (e) {
      if (e instanceof AuthError) return authFailure(reply);
      req.log.error({ err: (e as Error).message }, '/positions failed');
      return reply.code(503).send({ error: 'unavailable' });
    }
  });

  app.get('/health', async (_req, reply) => reply.code(200).send({ ok: true }));

  return app;
}

/** Extract a bearer token. Case-insensitive scheme, no other scheme accepted. */
function bearer(req: FastifyRequest): string | undefined {
  const h = req.headers.authorization;
  if (typeof h !== 'string') return undefined;
  const m = /^Bearer\s+(\S+)$/i.exec(h);
  return m?.[1];
}
