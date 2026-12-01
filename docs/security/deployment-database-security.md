# Deployment Database Security (O-3)

How the running service authenticates to Postgres, what enforces it, and what
still cannot be enforced from inside a migration.

Date: 2026-12-01 · Closes the enforceable half of O-3. Companion to
`backend-authorization-design.md` (the model) and
`supabase-security-review.md` (the hosted project).

---

## 1. The gap this closes

`0004` built a restricted `phew_api` role. `0006` added `phew_api_login`, the
LOGIN role whose only membership is `phew_api`, and proved from inside the
migration that it cannot escape. Both were real progress and neither answered
the question that actually matters:

> **Does the deployed service use that credential?**

A migration cannot know. If the service holds the owner password, every policy
in 0004, every guarantee in 0005 and every assertion in 0006 is decorative —
the owner bypasses RLS on its own tables, and `RESET ROLE` hands the owner
back to any handler that asks. That is why O-3 was filed as HIGH and recorded
as *"the weakest link in the chain today"*.

It cannot be closed by a migration. It can be closed by a **gate that runs as
the service, with the service's own connection string, and refuses the deploy
if the credential is not contained.**

## 2. The gate

`backend/scripts/preflight-runtime-credential.mjs` · `npm run preflight:db`

It connects using `DATABASE_URL` — the same variable the service will use —
and runs 23 checks. Exit 0 means the credential is contained. Exit 1 means do
not deploy.

| Group | Checks |
|---|---|
| Identity | `session_user` is `phew_api_login` |
| Attributes | not SUPERUSER, no BYPASSRLS, no CREATEROLE, no CREATEDB, no REPLICATION |
| Escape surface | member of exactly one role (`phew_api`); `phew_api` is a member of nothing; `RESET ROLE` lands back on `phew_api_login` |
| Ownership | owns no relation in `public` (an owner bypasses RLS on its own tables) |
| Migration rights | cannot `CREATE TABLE`, cannot `CREATE SCHEMA`, cannot write `drizzle.__drizzle_migrations` |
| Identity forging | cannot `EXECUTE set_config`, so `app.wallet` is not forgeable |
| RLS | every table in `public` has RLS enabled; cannot `DISABLE ROW LEVEL SECURITY` |
| SECURITY DEFINER | all 8 functions pin `search_path`; none is EXECUTEable by PUBLIC; none is owned by a runtime role |
| Privileged tables | cannot read `fee_ledger`, `reconciliation_runs`, `audit_log` |
| Session identity | `begin_session` is reachable and validates its input |

### 2.1 Why almost every check is an attempted escape

Reading `pg_roles` tells you what the catalog says. Opening a connection as
the role and *trying* the escape tells you what happens. Only the second is
evidence — and the difference is the whole reason 0006 was needed after 0004
had already "passed". The gate attempts `CREATE TABLE`, `DROP` of the
migration journal, `DISABLE ROW LEVEL SECURITY` and `set_config`, and requires
each to be refused with a matching error. A denial for an unexpected reason is
reported as a failure, not a pass.

### 2.2 Both directions, executed

A one-directional check is not evidence: a gate that passes everything would
also pass the contained credential.

| Credential | Result | Exit |
|---|---|---|
| `phew_api_login` (the runtime role) | **23 checks, 0 failures** | `0` |
| `postgres` (the owner / migration role) | **17 of 23 checks FAIL**, output ends `DO NOT DEPLOY` | `1` |

Executed on PostgreSQL 17.6. Both directions are wired into CI
(`.github/workflows/verify.yml`, `database` job) so the negative control
cannot rot: if the gate ever starts passing an owner credential, the build
fails.

### 2.3 🟡 A defect the negative control found in the gate itself

Worth recording because it is the kind of bug a security tool is most likely
to have.

The first version ran its probes directly. Against the *owner* credential —
which is exactly the case the gate exists to catch — every probe **succeeded**,
so the run left a `preflight_should_fail` table behind, **emptied
`drizzle.__drizzle_migrations`**, and **left RLS disabled on `positions`**. It
reported the failures correctly and damaged the database while doing it.

Fixed: every probe now runs inside a transaction that is **always** rolled
back, including on success, via a sentinel thrown after the statement. The
test database was rebuilt from scratch and all seven migrations re-applied.

The failure count on the owner credential fell from 18 to **17** after the
fix, and the one that changed is the proof the fix works: "every table in
`public` has RLS enabled" used to fail because the gate's own
`CREATE TABLE preflight_should_fail` had committed a table with no RLS. It now
passes, because the probe no longer survives.

CI asserts the rollback held — on the owner credential, where the probes do
succeed — by checking afterwards that no stray table or schema exists, that
the migration journal is non-empty, and that `positions.relrowsecurity` is
still true. **A preflight that damages what it inspects is worse than no
preflight.**

## 3. Role layout

| Role | Login | Purpose | Held by |
|---|---|---|---|
| `postgres` (owner) | yes | owns the schema; runs migrations | the migration pipeline **only** |
| `phew_migrator` | no | marker role documenting the split | — |
| `phew_api` | **no** | the privilege set; owns nothing | nothing — reached only by `SET ROLE` |
| `phew_api_login` | yes | **the runtime credential**; member of `phew_api` only | the API service |
| indexer / reconciler | yes | writes `positions`, `nfts`, `chain_events` | **NOT PROVISIONED — see §5** |

`phew_api_login` is `NOINHERIT` deliberately: privileges arrive only through an
explicit `SET ROLE phew_api`, so nothing is picked up implicitly. That
property caused a real failure the role tests caught — `issueNonce` failed
`permission denied` because it ran without the `SET ROLE`, which means **the
auth endpoints would have broken in production**. Fixed with `asApiRole()`.

## 4. Deployment requirements

Not enforceable by migration. Each must be verified by the pipeline.

1. The service's `DATABASE_URL` authenticates as `phew_api_login`.
2. `npm run preflight:db` runs **against the production connection string** as
   a deploy gate, and a non-zero exit blocks the deploy.
3. The owner password is **not present** in the service's environment, in its
   secret store, or in any config map it can read.
4. Migrations run from a separate credential and a separate pipeline step that
   the service's runtime identity cannot assume.
5. `phew_api_login`'s password is set out of band (`ALTER ROLE … PASSWORD`)
   and never committed. `0006` deliberately sets no password: a migration file
   lives in git and a credential must not.
6. On Supabase: neither `postgres` nor `service_role` may be used by the
   request path. `service_role` bypasses RLS entirely.
7. Rotation: changing the runtime password must not require a migration, and
   the gate must be re-run after rotation.

## 5. Still open

| ID | Item | Why it is not closed |
|---|---|---|
| **O-3a** | The gate is not wired into a deployment pipeline, because there is no deployment pipeline. | It is executed in CI against a throwaway database, which proves the gate works, not that it guards production. |
| **O-3b** | The indexer/reconciler credential does not exist. `phew_api` has SELECT only on `positions`; writes need a separate, more privileged role that is still not the owner. The separation is designed and the role is unprovisioned. | `reconcile/store.ts` documents which credential it needs. Nothing creates it. |
| **O-12** | One Supabase project serves dev and production; no staging. | Not provisioned — see §6. |
| **N-3** | `0002`, `0004`, `0005`, `0006` are **not applied** to the Supabase project. | Awaiting approval; deliberately untouched this phase. |

## 6. Staging, before any production migration

The brief requires a separate staging environment first, and it does not exist.
The minimum, in order:

1. **Provision staging** — a Supabase branch, or a second project. A branch is
   cheaper and shares the organisation's billing; a separate project gives
   stronger isolation. Either is acceptable; the current single-project
   arrangement is not.
2. **Apply `0000`–`0006` to staging from an empty database**, in order, as
   production would.
3. **Re-apply each migration a second time** and require exit 0. Idempotency
   is a property of the chain, not of each file in isolation — which is how
   F-8 was found: `0004` and `0005` both defined `claim_nonce` with different
   return types, and `CREATE OR REPLACE` cannot change a return type. Each
   file passed alone; the sequence did not.
4. **Create `phew_api_login`, set a password out of band, and run
   `npm run preflight:db` against it.** 23 checks, 0 failures, or stop.
5. **Run `test:db`, `test:auth`, `test:role`, `test:http`, `test:reconcile`
   and both SQL assertion suites against staging.**
6. **Rehearse the rollback.** A migration with no tested rollback is not ready
   for production, and several of these create roles and revoke privileges —
   the kind of change that is awkward to reverse under pressure.
7. Only then schedule the production migration, with the preflight as its gate.

**Do not apply migrations to the project the report treats as production until
steps 1–6 have been executed on a separate environment.** Nothing in this
phase has been applied to `vcvtvqljhknbmykdakjm`.

## 7. Reproducing

```bash
# A throwaway cluster; no admin install required.
initdb -D "$PGDATA" -U postgres --auth-host=scram-sha-256 --pwfile=pw.txt
pg_ctl -D "$PGDATA" -o "-p 55432 -c listen_addresses=127.0.0.1" -w start
createdb -h 127.0.0.1 -p 55432 -U postgres phewrun

cd backend
export DATABASE_URL=postgres://postgres:<pw>@127.0.0.1:55432/phewrun
npx drizzle-kit migrate
for f in 0002_hardening 0003_rls_denyall 0004_api_role_authz \
         0005_auth_sessions 0006_runtime_role_isolation; do
  psql -v ON_ERROR_STOP=1 -d "$DATABASE_URL" -f "drizzle/$f.sql"
done

psql -d "$DATABASE_URL" -c "ALTER ROLE phew_api_login WITH PASSWORD 'x'"

# PASS direction: 23 checks, 0 failures, exit 0
DATABASE_URL=postgres://phew_api_login:x@127.0.0.1:55432/phewrun npm run preflight:db

# FAIL direction: 18 failures, "DO NOT DEPLOY", exit 1
npm run preflight:db
```
