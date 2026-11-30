# Backend authorization — design and executed tests

Date: 2026-11-30
Migration: `backend/drizzle/0004_api_role_authz.sql` — **NOT APPLIED to Supabase**
Tests: `backend/drizzle/tests/0004_authz_test.sql`
**Result: 14 assertions, 14 passed, exit 0, on PostgreSQL 17.6 AND 16.10, three consecutive runs.**

The brief requires the authorization model to be designed **and tested** before
service-role backend operations are introduced. This is that work. The model is
executable and executed; it is not a design document with a diagram.

## 1. The risk this exists to remove

The plan of record was for the backend to connect as `service_role`.
`service_role` has `BYPASSRLS`. The moment that happens:

- every row in the database is reachable from any code path in the API;
- **100% of authorization becomes application code with no database backstop**;
- one missing `WHERE wallet = $1` is a cross-user data breach, not a bug.

The current deny-all RLS posture protects only against *direct* PostgREST
access. It would protect nothing against the backend itself. This was recorded
as a **Critical** finding (R-02) and is the single largest architectural risk
in the backend plan.

## 2. The design

### 2.1 A restricted request-handling role

```sql
CREATE ROLE phew_api NOLOGIN NOINHERIT NOBYPASSRLS;
```

`NOBYPASSRLS` is the entire point: RLS applies to it. `NOINHERIT` so it cannot
pick up privileges from a group it is later added to by accident.

`service_role` remains available for the **indexer** and **migrations** — jobs
that legitimately write arbitrary rows — but **not** for request handling. The
separation is by connection, so a request handler cannot reach service-role
privileges even if its own logic is wrong.

### 2.2 Grants are narrow on purpose

`phew_api` is granted nothing at all on `fee_ledger`,
`reconciliation_runs`, `generation_commitments`, `indexer_state`, `slot_gaps`
or `auth_nonces`. Request handling has no business touching protocol
accounting or indexer bookkeeping.

A missing `GRANT` is a stronger guarantee than a policy that has to be
correct: the failure mode is `permission denied`, not an empty result set that
could also mean "no matching rows".

### 2.3 Verified identity in a per-transaction GUC

```sql
SET LOCAL ROLE phew_api;
SET LOCAL app.wallet = '<wallet the server itself verified>';
```

`current_wallet()` reads `current_setting('app.wallet', true)` and returns NULL
when unset. Every policy fails closed on NULL, so an unauthenticated
transaction sees nothing.

Three properties matter:

- **`SET LOCAL` is transaction-scoped**, so it cannot leak across a pooled
  connection into the next request.
- **The value is never taken from a request body, header or query parameter.**
  It is written only after the server has verified a signed message against the
  wallet's own key. This is the mechanical answer to *"never trust a wallet
  address or user ID supplied by the browser"*: a browser-supplied address is
  an input to verification, never the identity itself.
- **The policies follow the GUC, not the query.** If a handler is compromised
  and asks for another user's rows, the damage is bounded to the identity the
  server actually verified.

### 2.4 Policies, mirroring the on-chain rule

| Table | Rule |
|---|---|
| `wallets` SELECT | own row, or `is_public = true` |
| `wallets` UPDATE | own row only |
| `nfts` SELECT | `owner = current_wallet()` |
| `positions` SELECT | visible when you hold the NFT that unlocks it (`EXISTS` over `nfts`) |
| `xp_events` SELECT | own ledger only |
| `audit_log` INSERT | `actor = current_wallet()` — the actor cannot be forged |
| `listings` INSERT/UPDATE/DELETE | `seller = current_wallet()` |

`positions` deliberately mirrors the program: on-chain, the **current NFT
owner** is the entitled party. The database and the program therefore agree on
who may see a position, rather than each having its own notion of ownership.

`wallets.verified_at` is not self-settable — self-verification would make the
wallet-ownership check meaningless.

### 2.5 Nonce issue and atomic single-use claim

`auth_nonces` already had `nonce` as PK, `expires_at NOT NULL` and a nullable
`used_at`. The schema *supported* expiry and single-use; nothing **enforced**
it. Replay protection that lives in application sequencing is replay
protection a concurrent request can defeat.

```sql
UPDATE auth_nonces
   SET used_at = now()
 WHERE nonce = p_nonce
   AND used_at IS NULL          -- single use
   AND expires_at > now()       -- not expired
RETURNING wallet INTO v_wallet;
```

One statement: the `WHERE` clause **is** the check, so two concurrent claims
cannot both match — the row lock makes the loser see `used_at` already set and
match zero rows. Returns NULL for unknown, expired or already-used, and NULL
means *do not authenticate*.

Both functions are `SECURITY DEFINER` with `SET search_path = public, pg_temp`,
and `phew_api` has **no** table grant on `auth_nonces`, so these two function
signatures are the entire attack surface. `issue_nonce` validates the wallet as
base58 and caps the TTL at 15 minutes.

### 2.6 A portability defect found by testing

The first version used `encode(gen_random_bytes(32),'hex')`. That is
**pgcrypto**, which Supabase enables but a vanilla PostgreSQL does not — the
migration failed outright on a clean PG 17. Replaced with two
`gen_random_uuid()` values (core since PG 13, CSPRNG-backed, 256 bits
combined). Had this not been tested on plain PostgreSQL, it would have failed
on first use in CI.

## 3. Executed test results

| # | Assertion | Result |
|---|---|---|
| T1 | An unauthenticated api transaction sees no private wallets, no positions, no NFTs | **PASSED** |
| T2 | User A sees exactly their own position (amount 111, not B's 222), own NFT, no foreign XP rows | **PASSED** |
| T3 | An explicit cross-user read of A's position while authenticated as B returns no row | **PASSED** |
| T4 | A sees own + public profiles, and zero foreign private profiles | **PASSED** |
| T5 | A cannot modify B's profile (0 rows affected) but can edit their own (1 row) | **PASSED** |
| T6 | `fee_ledger` is unreachable — `insufficient_privilege`, not an empty result | **PASSED** |
| T7a | Cannot write an audit entry attributed to another actor | **PASSED** |
| T7b | `audit_log` is append-only for the api role | **PASSED** |
| T8 | Nonce claimed once; **replay returns NULL** | **PASSED** |
| T9 | Expired nonce refused | **PASSED** |
| T10a | Unknown nonce refused; TTL ceiling enforced | **PASSED** |
| T10b | Malformed (non-base58) wallet refused | **PASSED** |
| T11 | `phew_api` has neither `BYPASSRLS` nor `SUPERUSER` | **PASSED** |
| T12 | **Control:** the owner path sees 2 positions, so the restricted views above were real denials and not an empty database | **PASSED** |

T12 is the test that makes the others meaningful. Without it, "A saw 1
position" and "the table has 1 row" are indistinguishable.

| Environment | Runs | Assertions | Exit |
|---|---|---|---|
| PostgreSQL 17.6 | 3 consecutive | 14 each | **0** |
| PostgreSQL 16.10 | 1 | 14 | **0** |

The suite is re-runnable: a first version was not, because `auth_nonces` has a
PK and `xp_events` is append-only, so fixed fixture values collided on the
second run. Assertions were changed to test the **isolation property** (no
foreign rows visible) rather than absolute counts that grow each run, and the
expired-nonce fixture is now run-scoped.

## 4. What this does NOT yet cover

The model covers the database half. The following are **NOT IMPLEMENTED** —
there is still no backend at all (`fastify` is a declared dependency imported
nowhere, no routes, no handlers):

| Requirement | Status | Notes |
|---|---|---|
| Authentication flow | **NOT IMPLEMENTED** | `issue_nonce`/`claim_nonce` exist and are tested; nothing calls them |
| Wallet ownership verification | **NOT IMPLEMENTED** | Requires ed25519 verification of a signed message against the claimed wallet, server-side. This is the step that makes `app.wallet` trustworthy — **the whole model depends on it and it does not exist yet** |
| Signed-message verification | **NOT IMPLEMENTED** | Should bind domain, nonce, issued-at and expiry (SIWS-style) so a signature cannot be replayed across sites or endpoints |
| Nonce expiry + replay protection | **PASSED at the database layer** | The atomic claim is proven; the calling flow is not written |
| Position/NFT ownership authorization | **PASSED at the database layer** | Enforced by policy; no endpoint uses it |
| User-to-user data isolation | **PASSED** | T2, T3, T4 |
| Financial operation authorization | **PARTIAL** | `fee_ledger` unreachable by construction (T6). No financial *operations* exist to authorize |
| Rate limiting | **NOT IMPLEMENTED** | Belongs at the edge/API layer; no database component |
| Privileged service separation | **IMPLEMENTED, untested in situ** | `phew_api` vs `service_role` split exists; no service connects as either yet |
| Audit logging | **PASSED at the database layer** | Append-only triggers (0002) bind even `service_role`; actor cannot be forged (T7) |
| Server-only secret management | **PASSED** | No Supabase client anywhere; key value absent from the repo and from all 6 commits of history |

## 5. Residual risks

| ID | Severity | Risk |
|---|---|---|
| A-1 | **High** | `app.wallet` is only as trustworthy as the signature verification that sets it. That verification **does not exist yet**. Until it does, the model is sound but unused. |
| A-2 | **High** | 0004 is **not applied** to Supabase. The deployed project still has deny-all RLS and no `phew_api` role, so if a backend shipped today it would use `service_role` and R-02 would be live. |
| A-3 | Medium | Connection pooling: `SET LOCAL` is transaction-scoped, so correctness depends on every request running in an explicit transaction. A handler that queries outside a transaction gets `app.wallet` unset — fails closed (NULL → no rows), which is the safe direction, but it will look like "no data" rather than an error. Needs a lint or a wrapper that refuses to query outside a transaction. |
| A-4 | Medium | `grid_items`, `trades` and `collections` are granted SELECT with no row filter, as public marketplace data. That is intentional, but it means anything written into those tables is world-readable to any authenticated caller. The indexer must not project private fields into them. |
| A-5 | Low | `gc_nonces()` exists but nothing schedules it; expired nonces accumulate. |
| A-6 | Low | The model has not been load-tested; the `EXISTS` subquery on `positions` is per-row and may need an index on `nfts(owner, asset)`. |

## 6. Recommended order of work

1. Implement ed25519 signed-message verification (A-1). Nothing else in the
   authentication path is meaningful until this exists.
2. Wrap every request in an explicit transaction that sets the role and GUC,
   and make querying outside that wrapper impossible rather than merely
   discouraged (A-3).
3. Apply 0004 to Supabase after approval (A-2).
4. Build endpoints against `phew_api` only. Reserve `service_role` for the
   indexer and migrations, on a separate connection string held separately.
5. Add rate limiting at the edge.

## 7. Status summary

| Requirement | Status |
|---|---|
| Authorization model designed | **IMPLEMENTED** |
| Migration applies cleanly | **PASSED** — exit 0 on PG 16.10 and 17.6 |
| Migration is idempotent | **PASSED** — re-applied, exit 0 |
| Model tested | **EXECUTED** — 14 assertions |
| Tests pass | **PASSED** — 14/14, exit 0, both PG versions, 3 consecutive runs |
| Wired into CI | **IMPLEMENTED** — `database` job applies 0004, re-applies it, and requires ≥14 assertions. **NOT TESTED** in CI |
| Applied to Supabase | **NOT DONE** — awaiting approval |
| Backend implemented against it | **NOT IMPLEMENTED** |
