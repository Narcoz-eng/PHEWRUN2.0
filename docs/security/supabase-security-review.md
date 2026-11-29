# Supabase security review — `phewrun2.0`

**Project:** `vcvtvqljhknbmykdakjm`, eu-west-1 · **Postgres 17.12.0.002**
(an earlier note in this engagement said 17.6.1; that was the *legacy*
project's version. Corrected here.)

Every probe below was run over **public HTTPS against PostgREST using the
project's own anon key** — the exact path a browser takes — rather than by
simulating a role inside the database. Where a database-internal check was
used instead, it is labelled as such.

## 0. The finding that governs all the others

**There is no backend.** The review was asked to confirm that "the deny-all RLS
approach is acceptable only if the backend correctly enforces authorization."
It cannot be confirmed, because the backend does not exist yet:

- 13 TypeScript source files, all of them schema definitions, pure domain
  logic, or pure ingest projection
- `fastify` is a declared dependency and is **imported nowhere**
- no route registration of any kind (`.get(`, `.post(`, `app.route`, …)
- no authentication implementation: `auth_nonces` exists only as a table
  definition in `src/db/schema/ops.ts`; nothing issues or verifies a nonce
- no Supabase client is constructed anywhere in the repository

So the current posture is safe largely because almost nothing is built. The
important consequence:

> **`service_role` bypasses RLS entirely.** The moment a backend connects with
> the service-role key, the deny-all policy stops protecting any row it
> touches, and *100% of authorization becomes application code with no
> database-layer backstop*.

The deny-all RLS is the right foundation, but today it is load-bearing only
against direct API access. It will not be load-bearing against the backend.
Every authorization rule in §7 is therefore a requirement on code not yet
written, not a property of the system as it stands.

## 1. Cross-user wallet access — DENIED

A row was seeded into `wallets` with `is_public = false`, then read back per
role.

| Role | `wallets` rows visible |
|---|---|
| owner / service_role | **1** (the seed) |
| `authenticated` | **0** |
| `anon` (over HTTPS) | **0** — `Content-Range: */0` |

The owner result is what makes this meaningful: it proves the seed committed,
so `0` for the other roles is genuine RLS denial and not an empty table. That
distinction is the whole test; without the owner row, both outcomes look
identical.

## 2. Cross-user position access — DENIED

`GET /rest/v1/positions?select=*` as `anon` → `200 []`, `Content-Range: */0`.

Relationship traversal also fails closed:
`GET /rest/v1/wallets?select=*,positions(*)` → `400 PGRST200`, no foreign-key
relationship exposed in the schema cache. There is no embed path from a wallet
to its positions for an unauthenticated caller.

## 3. Authentication nonce disclosure and replay — TABLE PROTECTED, LOGIC ABSENT

A nonce (`secret-nonce-abc`) was seeded into `auth_nonces`.

| Attack | Result |
|---|---|
| `anon` read `auth_nonces` | `*/0` — **cannot be disclosed** |
| `anon` `DELETE auth_nonces` | `204` but `Content-Range: */0` → **0 rows affected** |

**On the `204`:** PostgREST returns `204 No Content` for a `DELETE` that
matched nothing *and* for one that deleted everything. The status alone is
ambiguous and must not be read as either outcome. Re-issuing the request with
`Prefer: return=representation` and `Prefer: count=exact` resolved it: the
response body was `[]` and `Content-Range: */0`, proving **zero rows were
touched**. Three writes initially looked like successes on status code alone;
all three were confirmed no-ops this way.

**Replay itself is untestable.** There is no nonce issuance, no single-use
consumption, and no signature verification anywhere in the codebase. The table
is safe; the protocol it exists for has not been written. Replay resistance is
therefore **NOT IMPLEMENTED**, not "verified".

## 4. Unauthorized financial record access or modification — DENIED

| Target | Attack | Result |
|---|---|---|
| `fee_ledger` | `anon` SELECT | `*/0` — denied |
| `positions.amount_received` | `anon` PATCH to `999999999` | `204`, **0 rows affected** |
| `wallets.is_public` | `anon` PATCH to `true` | `204`, **0 rows affected** |

`amount_received` is the vault's on-chain obligation. Independently of RLS it
is also immutable at the database layer: `positions_guard_trg` raises
`D4 violation` on any change — **verified by execution**, not inspection
(`npm run test:db`, 3 D4 tests passing on PostgreSQL 17.6).

## 5. Audit-log tampering — DENIED, at two layers

| Attack | Result |
|---|---|
| `anon` INSERT forged entry | **`401`**, `42501` — *"new row violates row-level security policy for table audit_log"* |
| `anon` DELETE whole trail | `204`, **0 rows affected** |
| `anon` UPDATE entry | `204`, **0 rows affected** |

The INSERT errors outright while UPDATE/DELETE silently match nothing — that
asymmetry is expected: an INSERT must satisfy a `WITH CHECK` to proceed, so it
fails loudly, whereas UPDATE/DELETE simply see no rows.

Second layer: `audit_append_only` (0002) raises on any UPDATE or DELETE
regardless of role — *including `service_role`*. This is the one guarantee in
this document that survives the backend connecting with the service-role key.
**Verified by execution**, 2 tests passing.

## 6. Service-role key exposure — CONFIRMED NOT EXPOSED

Asked specifically: *confirm that no frontend or browser code can access the
service-role key.* **Confirmed**, and more strongly than expected.

| Check | Result |
|---|---|
| Browser-reachable files (23 html/js/ts/css) referencing supabase at all | **0** |
| Service-role key value present anywhere in the repo | **none** — only `SUPABASE_SERVICE_ROLE_KEY=` (empty) in `.env.example` |
| `.env` tracked by git | **no** — `.gitignore` has `.env`, `.env.*`, `!.env.example` |
| Secret-shaped additions across all 6 commits of history | **0** |
| Private keys (`.pem`, `.key`, keypair JSON) in history | **none** |
| Supabase client constructed anywhere | **nowhere** |

The frontend cannot access the service-role key because the frontend has no
Supabase client, and the key's value does not exist in the repository at all.
The only Supabase identifiers committed are the project ref and URL, neither
of which is a secret.

Note that `0003_rls_denyall.sql` documents in a comment that the backend is
*intended* to connect as `service_role`. That intent is what §0 and §7 are
about.

## 7. SQL injection — PARAMETERISED

Payloads were URL-encoded so they reached PostgREST rather than being eaten
upstream.

| Payload | Result | Interpretation |
|---|---|---|
| `position_pda=eq.x' OR '1'='1` | `200 []` | quote treated as **literal data**; no rows matched |
| `order=position_pda; DROP TABLE positions` | `400 PGRST100` | rejected by PostgREST's grammar before SQL |
| `select=position_pda::text\|\|version()` | `400 PGRST100` | expression injection rejected |
| `position_pda=eq.x'; DROP TABLE positions; --` | `403` (Cloudflare) | never reached PostgREST |
| `select=*,pg_sleep(5)` | `403` (Cloudflare) | never reached PostgREST |
| `address=in.(1); DELETE FROM wallets…` | `403` (Cloudflare) | never reached PostgREST |

`positions` remained reachable (`200`) afterwards, so no DDL executed.

**Being precise about what proves what:** the three `403`s are Cloudflare's
WAF. That is useful defence-in-depth but it is *not* evidence of
parameterisation — the request never reached the database. The real evidence is
the `200 []` (a quote handled as a value) and the two `400 PGRST100` parse
errors (rejected by grammar, not by a blocklist). Treating the WAF 403s as
proof would be the same error as reading a `204` as a successful delete.

## 8. Insecure API authorization — CANNOT BE TESTED

No endpoints exist (§0). This is reported as untested, not as passing.

## 9. RLS posture

Verified by execution on local PostgreSQL 17.6 as part of `npm run test:db`:
every table in `public` has RLS enabled, **0** exposed.

A gap was found and fixed in the process: `0003_rls_denyall.sql` was absent
from the CI migration chain, so this assertion had been running against a
database where RLS had never been enabled — it reported 32 exposed tables for
that reason alone. `verify.yml` now applies 0003 (and re-applies it to prove
idempotency) before the tests run.

## 10. Requirements this review generates

Ordered by what breaks first.

1. **Do not let the backend's service-role connection become the only
   authorization layer.** Either connect as a restricted role with RLS applied
   and `SET LOCAL ROLE`/`request.jwt.claims` per request, or accept that every
   authorization bug is a direct data breach with no backstop. This is the
   single highest-value decision still open.
2. **Implement nonce single-use consumption** (`UPDATE … WHERE consumed_at IS
   NULL RETURNING`) when auth is built, so replay is prevented by the database
   rather than by application sequencing.
3. **Keep the append-only triggers.** They are the only control in this
   document that binds `service_role`.
4. **Never ship the service-role key to any client bundle.** Currently
   impossible to do accidentally (no client exists); becomes possible the
   moment a frontend build is added.
5. **Rotate the legacy project's keys** — see `legacy-project-record.md`.

## 11. Evidence classification

| Claim | Level |
|---|---|
| anon cannot read wallets/positions/nonces/fees/audit/xp | **Executed** — HTTPS, `*/0` on 6 tables |
| `authenticated` cannot read them either | **Executed** — in-database role probe |
| Owner *can* (so denial is real, not an empty table) | **Executed** |
| anon writes affect zero rows | **Executed** — `return=representation` → `[]`, `count=exact` → `*/0` |
| anon INSERT into `audit_log` rejected | **Executed** — `401` / `42501` |
| Injection payloads parameterised | **Executed** — `200 []` + two `400 PGRST100` |
| Service-role key absent from all browser-reachable code and git history | **Executed** — 23 files, 6 commits |
| D4 immutability + append-only enforced by triggers | **Executed** — `npm run test:db`, 18/18 on PG 17.6 |
| Every `public` table has RLS | **Executed** — PG 17.6 |
| Nonce replay resistance | **NOT IMPLEMENTED** — no auth code exists |
| API endpoint authorization | **NOT TESTED** — no endpoints exist |
| Backend correctly enforces authorization | **CANNOT BE ASSESSED** — no backend |
| Any of this verified against the *Supabase* instance with 0002 applied | **NOT DONE** — 0002 unapproved; trigger evidence is from local PG 17.6 |
