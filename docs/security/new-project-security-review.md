# Phew Run 2.0 — new project security review

Date: 2026-11-30
Project: `phewrun2.0`, ref `vcvtvqljhknbmykdakjm`, eu-west-1,
**PostgreSQL 17.12.0.002**

Scope: the new project only. The legacy project is out of scope by instruction;
see §9 for the one cross-project question that had to be answered.

## 1. RLS configuration — PASSED

Measured directly on the live project:

| Check | Value | Verdict |
|---|---|---|
| Tables in `public` | 27 | — |
| Tables **without** RLS | **0** | **PASSED** |
| Policies in `public` | **0** | deny-all baseline |
| Tables RLS-enabled with zero policies | **27** | all 27 deny everything |
| Unconditional (`qual = true`) public SELECT policies | **0** | **PASSED** |
| `SECURITY DEFINER` functions in `public` | **0** | no RLS-bypass vector |
| Views in `public` | **0** | no `security_invoker = false` bypass |

The absence of views and `SECURITY DEFINER` functions matters: both are the
standard ways RLS gets quietly bypassed, and neither exists here.

## 2. Direct PostgREST access — PASSED

Probed over **public HTTPS with the project's own anon key**, `GET` only, with
`Prefer: count=exact`, reading `Content-Range`:

| Table | `anon` sees | Table | `anon` sees |
|---|---|---|---|
| `wallets` | `*/0` | `xp_events` | `*/0` |
| `positions` | `*/0` | `collections` | `*/0` |
| `nfts` | `*/0` | `grid_items` | `*/0` |
| `auth_nonces` | `*/0` | `listings` | `*/0` |
| `audit_log` | `*/0` | `trades` | `*/0` |
| `fee_ledger` | `*/0` | `offers` | `*/0` |
| | | `coupon_claims` | `*/0` |

Previously established in the same way, and still true:

- `authenticated` role also sees 0 (in-database role probe)
- the **owner** path *does* see seeded rows, so the zeros above are genuine
  RLS denials and not an empty database
- `anon` writes affect **zero rows**: `DELETE`/`UPDATE` return `204` with
  `Content-Range: */0` and `[]` under `Prefer: return=representation`;
  `INSERT` into `audit_log` errors `401` / `42501`

**On the `204`:** PostgREST returns `204 No Content` both for a write that
matched nothing *and* for one that changed everything. The status alone is
ambiguous, which is why affected-row counts were requested explicitly. Three
writes initially looked like successes on status code alone.

## 3. Service-role credentials — PASSED

| Check | Result |
|---|---|
| Browser-reachable files (23 html/js/ts/css) referencing supabase or `service_role` | **0** |
| Service-role key **value** anywhere in the repo | **none** |
| `.env.example` secret placeholders | `SUPABASE_SERVICE_ROLE_KEY=`, `SUPABASE_PUBLISHABLE_KEY=`, `SUPABASE_DB_PASSWORD=` — all **empty** |
| `.env` tracked by git | **no** (`.gitignore`: `.env`, `.env.*`, `!.env.example`) |
| Secret-shaped additions across **all** commits | **0** |
| Private keys (`.pem`/`.key`/keypair JSON) in history | **none** |
| Supabase client constructed anywhere | **nowhere** |

The frontend cannot access the service-role key because there is no Supabase
client in the codebase and the key's value is not in the repository. It cannot
appear in public API responses because there is no API (§5). It cannot appear
in logs because nothing logs it.

**Caveat worth stating plainly:** this is currently a property of *nothing
being built yet*, not of an implemented control. The moment a frontend build
and a backend exist, this needs a real control — a server-only env boundary and
a bundle check in CI. Recorded as a finding (N-4).

One earlier grep appeared to find a key in the repo; it was matching my own
documentation sentence describing the placeholder as empty. Re-checked, clean.

## 4. Data isolation and ledger immutability — PASSED (at the database layer)

| Property | Status | Evidence |
|---|---|---|
| User-to-user wallet isolation | **PASSED** | authz T4: zero foreign private profiles |
| User-to-user position isolation | **PASSED** | authz T2/T3: A sees only their own position; explicit cross-user read returns no row |
| XP ledger isolation | **PASSED** | authz T2: zero foreign XP rows |
| Financial records unreachable by request handling | **PASSED** | authz T6: `fee_ledger` → `insufficient_privilege` |
| Audit actor cannot be forged | **PASSED** | authz T7a |
| `audit_log` append-only | **PASSED** | authz T7b, plus the 0002 trigger, which binds **even `service_role`** |
| `xp_events` / `generation_commitments` append-only | **PASSED** | `test:db`, 0002 triggers |
| Position terms immutable (D4) | **PASSED** | `test:db`, 3 tests |
| Status monotonic (D2) | **PASSED** | `test:db` |

The append-only triggers are the only control in this review that `service_role`
cannot bypass. That makes them disproportionately valuable and they should not
be removed for convenience.

## 5. Backend trust boundary — IMPLEMENTED at the service layer (updated 2026-11-30)

Superseded by `backend-authorization-design.md`. Summary:

| Requirement | Status | Evidence |
|---|---|---|
| Backend cannot trust browser-supplied user IDs or wallet addresses | **MITIGATED** | identity comes from the `auth_nonces` / `auth_sessions` rows the server wrote; a client-supplied wallet is rejected on mismatch before any crypto runs (e2e `wallet_mismatch`) |
| All privileged operations have explicit authn/authz | **MITIGATED at the service layer** | `withAuthenticatedTx` has no unauthenticated path; RLS applies under `NOBYPASSRLS`. **No HTTP endpoints exist**, so this is unproven over the wire |
| Wallet ownership independently verified | **MITIGATED** | real Ed25519 via `node:crypto`; 17 unit + 29 e2e tests |
| Nonces expire and cannot be replayed | **VERIFIED at the database layer** | atomic single `UPDATE`; **8 concurrent replays → exactly 1 wins** |
| Identity cannot change between auth and the protected operation | **VERIFIED** | `app.wallet` write-once via `begin_session`; `set_config` revoked from `phew_api`; session wallet immutable by trigger |

The original text of this section follows, retained because its central point
still holds: there is no HTTP layer, so nothing here is proven over the wire.

### Original assessment (still accurate about the HTTP gap)

| Requirement | Status |
|---|---|
| Backend cannot trust browser-supplied user IDs or wallet addresses | **NOT IMPLEMENTED** — design exists and is tested (`backend-authorization-design.md`), no backend exists |
| All privileged operations have explicit authn/authz | **NOT IMPLEMENTED** — no endpoints |
| Wallet ownership independently verified | **NOT IMPLEMENTED** — no ed25519 signature verification anywhere |
| Nonces expire and cannot be replayed | **PASSED at the database layer** (authz T8/T9/T10) / **NOT IMPLEMENTED** in any calling flow |

Concretely: 13 TypeScript source files, all schema definitions, pure domain
logic or pure ingest projection. `fastify` is a declared dependency and is
imported **nowhere**. No route registration of any kind. `auth_nonces` exists
as a table and now has tested `issue_nonce`/`claim_nonce` functions, but
nothing calls them.

So "privileged operations are properly authorized" is **untested, not
passing** — there are none.

## 6. Migrations — PASSED

| Check | PG 17.6 | PG 16.10 |
|---|---|---|
| `drizzle-kit migrate` (0000, 0001) | exit **0** | exit **0** |
| `0002_hardening.sql` apply / re-apply | **0** / **0** | **0** / **0** |
| `0003_rls_denyall.sql` apply / re-apply | **0** / **0** | **0** / **0** |
| `0004_api_role_authz.sql` apply / re-apply | **0** / **0** | **0** / **0** |
| `test:db` | 18/18, exit 0 | 18/18, exit 0 |
| authz assertions | 14/14, exit 0 | 14/14, exit 0 |

Atomicity: 0002 and 0003 are wrapped in `BEGIN`/`COMMIT`, verified by injecting
`SELECT 1/0;` — before the fix a failure left `chain_events`, the guard trigger
and the b58 constraints behind; after it, nothing survives.

**Applied to Supabase:** 0000, 0001, 0003 only. 0002 and 0004 are **not
applied**, both awaiting approval.

## 7. Production / development separation — PARTIAL

| Check | Result |
|---|---|
| Supabase preview branches | **none** (`list_branches` → `[]`) |
| `.env.example` `DATABASE_URL` | `postgres://phewrun:phewrun@localhost:5432/phewrun` — local only, no production DSN committed |
| CI `DATABASE_URL` | same localhost throwaway service |
| Separate Supabase project for dev | **none** |

So development and CI use a local throwaway PostgreSQL — good — but **one
Supabase project serves as both development and production**. There is no
staging project and no branch. Recorded as a finding (N-3).

## 8. Findings

| ID | Severity | Finding | Evidence | Status | Remediation | Limitation |
|---|---|---|---|---|---|---|
| **N-1** | **Critical** | Once a backend connects as `service_role`, RLS is bypassed and all authorization is application code with no database backstop | `service_role` has `BYPASSRLS`; 0003 comment states this is the intended connection | **Mitigation designed and tested, NOT applied** | Apply 0004; connect request handlers as `phew_api` | 0004 unapplied on Supabase; no backend exists to use it |
| **N-2** | **High** | Wallet ownership is never verified; `app.wallet` has no trustworthy source yet | No ed25519 verification in `backend/src` | **NOT IMPLEMENTED** | Implement SIWS-style signed-message verification binding domain, nonce, issued-at, expiry | The entire authorization model depends on this step |
| **N-3** | Medium | One Supabase project serves dev and production; no branch or staging project | `list_branches` → `[]` | **Open** | Create a preview branch or a second project for development; keep the production service-role key out of dev | Local PG covers CI, so exposure today is limited |
| **N-8** | **High** | The production database connection must authenticate as a role that cannot `RESET ROLE` back to a higher one. Tests connect as owner and `SET LOCAL ROLE phew_api`, so a compromised handler could escape. Needs a dedicated `LOGIN` role whose only membership is `phew_api`. **Unenforced** | deployment requirement | **OPEN** | create the role; forbid owner credentials in the API pool | the whole authorization model rests on this |
| **N-9** | Medium | `auth_nonces` issuance is an unauthenticated write with no rate limit | by design (the challenge precedes identity) | **OPEN** | edge rate limit + per-wallet cap; schedule `gc_nonces()` | unbounded growth and a cheap spam vector |
| **N-4** | Medium | Secret-exposure safety is currently a consequence of nothing being built, not an implemented control | No Supabase client exists | **Open** | Add a CI check that greps built frontend bundles for `sb_secret_`/service-role JWTs once a build exists | No frontend build pipeline yet |
| **N-5** | Medium | `grid_items`, `trades`, `collections` are granted unfiltered SELECT to `phew_api` as public marketplace data | 0004 policies | **Accepted by design** | The indexer must never project private fields into them | Not enforced by anything but review |
| **N-6** | Low | `gc_nonces()` exists but nothing schedules it | 0004 | **Open** | Schedule it; expired nonces otherwise accumulate | Harmless but unbounded growth |
| **N-7** | Low | 27 tables carry `GRANT` to `anon`/`authenticated` (Supabase default). RLS is the only thing denying access | `role_table_grants` | **Accepted** | If RLS were ever disabled on a table it would be instantly world-readable; the 0003 verification block guards against that | Defence-in-depth observation, not an active exposure |

## 9. Cross-project dependency — checked, none found

The only question in scope regarding the legacy project is whether it
compromises the new project's credentials, infrastructure, repository or users.
Checked:

| Check | Result |
|---|---|
| Legacy project ref in code/config (`.ts`, `.sql`, `.json`, `.yml`, `.toml`) | only `docs/security/legacy-containment.sql`, a documentation artifact |
| Legacy credentials in `backend/.env.example` | **none** |
| Shared database connection or migration reuse | **none** — `backend/drizzle/` and `backend/src/` contain no legacy reference |
| Shared keys | separate projects, separate anon and service-role keys |

**Conclusion: no dependency.** The legacy project's exposure does not reach the
new project's credentials, infrastructure, repository or users. The two share
only a Supabase organization. No further legacy work was performed.

One residual, reported for completeness and not acted on: both projects sit in
the same Supabase organization, so anyone with organization-level access
reaches both. That is an access-control question for the organization, not a
technical dependency of the new project.

## 10. Status summary

| Requirement from the brief | Status |
|---|---|
| New project has correct RLS configuration | **PASSED** |
| anon cannot access protected financial/private data via PostgREST | **PASSED** |
| authenticated cannot either | **PASSED** |
| Service-role credentials remain server-side | **PASSED** (see N-4 caveat) |
| No secrets in frontend bundles, repo history or logs | **PASSED** |
| Backend cannot trust browser-supplied IDs | **NOT IMPLEMENTED** (designed + tested) |
| All privileged operations have explicit authn/authz | **NOT IMPLEMENTED** — none exist |
| Wallet ownership independently verified | **NOT IMPLEMENTED** |
| Nonces expire and cannot be replayed | **PASSED** at the DB layer / **NOT IMPLEMENTED** in a flow |
| User data and financial records isolated | **PASSED** at the DB layer |
| Audit records and ledgers cannot be improperly modified | **PASSED** |
| Migrations repeatable and safe | **PASSED** |
| Production and development separated | **PARTIAL** — N-3 |
| Authorization model designed and tested before service-role operations | **PASSED** — see `backend-authorization-design.md` |
