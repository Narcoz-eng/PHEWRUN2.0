# Backend authorization and wallet authentication (R-02)

Date: 2026-11-30
Migrations: `0004_api_role_authz.sql`, `0005_auth_sessions.sql` — **NEITHER APPLIED to Supabase**
Code: `backend/src/auth/{base58,message,ed25519,service}.ts`
Tests: `src/auth/auth.test.ts` (17 unit) · `src/auth/e2e.test.ts` (29 end-to-end) · `drizzle/tests/0004_authz_test.sql` (14 SQL assertions)

**R-02 status: MITIGATED, not yet VERIFIED.** Real Ed25519 verification is
implemented and 29 end-to-end tests pass against real PostgreSQL on two
versions. It is not VERIFIED because the migrations are unapplied, no HTTP
layer exists, and nothing has run on Linux or in CI.

## 1. Evidence summary

| Suite | Unique | Executed on | Exit |
|---|---|---|---|
| auth primitives (unit) | **17** | Node 24, no DB | **0** |
| auth end-to-end | **29** | PG 17.6 ×3 runs, PG 16.10 | **0** |
| authorization model (SQL) | **14** | PG 17.6, PG 16.10 | **0** |

## 2. The flow

```
POST /auth/nonce   { wallet }
  -> issue_nonce(wallet, domain, action, ttl)        [SECURITY DEFINER]
  -> stores nonce, wallet, domain, action, issued_at, expires_at
  -> returns { nonce, issuedAt, expiresAt, message }

   client signs `message` with the wallet key

POST /auth/verify  { wallet, nonce, signature }
  -> claim_nonce(nonce)                              [atomic, single UPDATE]
  -> rebuild the message FROM THE CLAIMED ROW
  -> verifyWalletSignature(row.wallet, rebuilt, signature)   [node:crypto]
  -> create_session(sha256(token), row.wallet, row.domain)
  -> returns { token }  (plaintext token never stored)

any protected operation
  -> withAuthenticatedTx(sql, token, fn)
     BEGIN
       SET LOCAL ROLE phew_api          -- NOBYPASSRLS
       begin_session(sha256(token))     -- installs app.wallet, write-once
       fn(tx)                           -- RLS applies; cannot change identity
     COMMIT
```

## 3. Requirements, each with the test that proves it

| # | Requirement | Mitigation | Proving test | Status |
|---|---|---|---|---|
| 1 | Cryptographically secure, unpredictable, single-use nonces | Two `gen_random_uuid()` values = 256 bits, CSPRNG-backed, core PG (no pgcrypto). `nonce` is the PK, so reuse is impossible | e2e *"nonces are unpredictable and never repeat"* (25 distinct); *"rejects a REUSED nonce"* | **VERIFIED** |
| 2 | Message bound to wallet, domain, action, nonce, issued-at, expiry | `buildAuthMessage` emits all six in fixed order | unit *"binds wallet, domain, action, nonce, issued-at and expiry"*; *"changes if ANY bound field changes"* (6 variants) | **VERIFIED** |
| 3 | Ed25519 verified server-side with a maintained implementation | `node:crypto` (OpenSSL). Raw 32-byte key wrapped in the fixed Ed25519 SPKI prefix — a constant, not a DER parser | unit *"accepts a genuine signature"*, 7 negative cases; e2e 5 signature cases | **VERIFIED** |
| 4 | Nonce consumed atomically; concurrent replay must not succeed | One `UPDATE … WHERE used_at IS NULL AND expires_at > now() RETURNING` — the WHERE clause *is* the check, so the row lock lets exactly one through | e2e **"SIMULTANEOUS replay: exactly one of N concurrent attempts wins"** — 8 concurrent attempts on separate pooled connections, 1 fulfilled, 7 `nonce_invalid`, `used_at` set exactly once | **VERIFIED** |
| 5 | Never accept a wallet identity supplied only through body/header/cookie/client-controlled setting | The identity is the wallet in the `auth_nonces` row, then the wallet in the `auth_sessions` row. A client-supplied wallet is a lookup hint rejected on mismatch before any crypto runs | e2e *"rejects a forged wallet claim against someone else's nonce"* → `wallet_mismatch`; *"establishes the identity from the session, not from the caller"* | **VERIFIED** |
| 6 | Identity established inside the server-controlled transaction | `begin_session` is called after `SET LOCAL ROLE phew_api`, inside the same transaction as the query, and installs `app.wallet` itself | e2e *"establishes the identity from the session, not from the caller"* | **VERIFIED** |
| 7 | **Prevent identity changes between authentication and the protected operation** | Three locks: `app.wallet` is **write-once** (`begin_session` raises if already set); `set_config` is **REVOKED from `phew_api`**, so a handler cannot set it at all; the session's `wallet` column is immutable by trigger | e2e **"a handler CANNOT change the established identity"** — `set_config` → `permission denied`, second `begin_session` → `already established`, identity unchanged after both; *"the session wallet is immutable"* | **VERIFIED** |
| 8 | Secure session handling, expiry, revocation, re-auth | sha256-hashed bearer tokens, 1 h default / 24 h ceiling, one-way revocation, per-wallet revoke-all | e2e *"only the token hash is stored"*, *"an EXPIRED session is refused"*, *"a REVOKED session is refused, and revocation cannot be undone"*, *"revoke-all signs the wallet out everywhere"* | **VERIFIED** |
| 9 | Never expose service-role credentials to the browser | No Supabase client anywhere; key value absent from the repo and all history; the backend connects as `phew_api` | `new-project-security-review.md` §3 | **VERIFIED** (see limitation L-4) |
| 10 | Every protected operation enforces authorization independently of the frontend | `withAuthenticatedTx` has **no unauthenticated path** — it throws before opening a transaction. Authorization is RLS under `NOBYPASSRLS`, so a missing `WHERE` is contained by the database | e2e *"missing authentication is refused"* (5 cases), *"cross-user access is denied through the real handler path"*, *"the api role still cannot reach financial records"* | **VERIFIED** |

## 4. Adversarial coverage requested

| Attack | Result | Code | Test |
|---|---|---|---|
| Invalid signature | rejected | `signature_invalid` | e2e, all-zero signature |
| Bit-flipped signature | rejected | `signature_invalid` | e2e + unit |
| Wrong wallet (attacker signs victim's challenge) | rejected | `signature_invalid` | e2e |
| Modified message (domain swapped) | rejected | `signature_invalid` | e2e + unit |
| Expired nonce | rejected | `nonce_invalid` | e2e, past-dated fixture |
| Reused nonce | rejected | `nonce_invalid` | e2e |
| **Simultaneous nonce replay (8 concurrent)** | **exactly 1 wins** | 7 × `nonce_invalid` | e2e |
| Forged wallet identity | rejected | `wallet_mismatch` | e2e |
| Cross-user access | denied | 0 rows / 0 updated | e2e, real handler path |
| Session expiration | rejected | `unauthenticated` | e2e |
| Missing authentication | rejected | `unauthenticated` | e2e, 5 shapes |
| Altered domain | rejected | `domain_mismatch` | e2e |
| Altered authentication purpose | rejected | `action_mismatch` | e2e |
| Cross-action signature reuse | rejected | `signature_invalid` | e2e + unit |
| Identity promotion mid-transaction | rejected | `permission denied` / `already established` | e2e |
| Session wallet repointing | rejected | trigger `immutable` | e2e |
| Un-revoking a session | rejected | trigger `cannot be undone` | e2e |
| Malformed wallet / unknown action / oversized TTL | rejected | `bad_wallet` / `bad_action` / `bad_ttl` | e2e |

## 5. Two deliberate design decisions

**An invalid signature still burns the nonce.** Otherwise an attacker could
grind signatures against one live nonce indefinitely. Proven by e2e *"an
invalid signature still burns the nonce"*: after a failed attempt, even the
correct signature returns `nonce_invalid`. The cost is that a user who signs
incorrectly must request a new nonce.

**One error for unknown, expired and used nonces.** `nonce_invalid` covers all
three so a caller cannot probe which nonces exist or which wallet they belong
to. Likewise `withAuthenticatedTx` maps unknown/expired/revoked sessions to a
single `unauthenticated`.

## 6. Defects found in my own implementation, by testing it

1. **`withAuthenticatedTx` originally set `app.wallet` itself with
   `set_config`.** A compromised handler, running in the same transaction,
   could simply call `set_config` again and promote itself to any wallet. Fixed
   with the write-once `begin_session` plus revoking `set_config` from
   `phew_api`. This was the most serious hole and it was in my own code.
2. **0005 failed to apply** — `CREATE OR REPLACE` cannot change a function's
   return type, and 0004 had already created `claim_nonce(text) -> text`.
   Fixed with explicit `DROP FUNCTION` by full signature.
3. **0004 became non-idempotent once 0005 had run** (`cannot change return
   type`, exit 3). Found by re-applying *every* migration in sequence rather
   than each in isolation. Fixed by moving nonce-function ownership to 0005;
   0004 and 0005 are now an ordered pair.
4. **The 0004 SQL test set `app.wallet` after dropping to `phew_api`**, which
   now fails `permission denied` — the new control working. Reordered to
   establish the GUC first.
5. **`begin_session` raised a raw `PostgresError`** instead of `AuthError`,
   leaking the failure mode. Mapped to a single `unauthenticated`.
6. **A `permission denied` aborts the whole PostgreSQL transaction**, so a test
   asserting two failures in one transaction reported *"current transaction is
   aborted"* for the second. Split into separate transactions. The abort is
   itself correct fail-closed behaviour.

## 7. Remaining limitations

| ID | Severity | Limitation |
|---|---|---|
| **L-1** | **High** | **No HTTP layer.** `issueNonce` / `verifyAndCreateSession` / `withAuthenticatedTx` are library functions. `fastify` is still imported nowhere, and there are no routes. The flow is proven at the service boundary, not over the wire — so CORS, CSRF, cookie handling, TLS and header parsing are all **NOT TESTED**. |
| **L-2** | **High** | **0004 and 0005 are not applied to Supabase.** The deployed project has deny-all RLS, no `phew_api`, no session tables. If a backend shipped today it would use `service_role` and R-01 would be live. |
| **L-3** | **High** | **The production connection must log in AS a role that cannot escape to a higher one.** These tests connect as the owner and `SET LOCAL ROLE phew_api`; a compromised handler could issue `RESET ROLE` and regain owner privileges. In production the pool must authenticate as a dedicated `LOGIN` role whose only membership is `phew_api`, so there is nothing to reset to. **Not enforced by anything yet** — this is a deployment requirement, and it is the weakest link in the chain today. |
| **L-4** | Medium | Service-role safety is still a consequence of no frontend existing. A bundle check belongs in CI once a build exists. |
| **L-5** | Medium | **No rate limiting.** Nonce issuance is unauthenticated by necessity, so it is a free write per request. Needs an edge limit plus a per-wallet cap; `gc_nonces()` exists but nothing schedules it. |
| **L-6** | Medium | No audit-log writes in the auth path. `audit_log` accepts inserts where `actor = current_wallet()`, but the auth service does not record sign-ins, failures or revocations. |
| **L-7** | Low | `withAuthenticatedTx` returns a stub `domain`/`expiresAt` because `begin_session` returns only the wallet. Harmless, but the shape is misleading. |
| **L-8** | Low | Session TTL is fixed at 1 h by default with no sliding renewal and no re-authentication prompt for privileged actions. The `authorize-redeem` action exists in the message vocabulary but nothing requires a fresh signature for it. |
| **L-9** | Low | base58 is implemented in-repo. Covered by a round-trip property test over every length 0–64 and leading-zero vectors, but it is not an audited implementation. |

## 8. Status

| Claim | Level |
|---|---|
| Ed25519 verification implemented | **IMPLEMENTED** |
| Compiles / typechecks | **COMPILED** — `tsc --noEmit` exit 0 |
| Unit tests executed | **EXECUTED** — 17 |
| End-to-end tests executed against real PostgreSQL | **EXECUTED** — 29 |
| All auth tests pass | **PASSED** — 17 + 29 + 14, exit 0, PG 17.6 and 16.10 |
| Executed on Linux | **NOT TESTED** |
| Executed in CI | **NOT TESTED** — wired into the `database` job, needs push authorization |
| Exercised over HTTP | **NOT TESTED** — no HTTP layer |
| Independently audited | **NOT DONE** |
| **R-02** | **MITIGATED** — real implementation + passing end-to-end tests; not VERIFIED until L-1, L-2, L-3 are closed and CI has run |
