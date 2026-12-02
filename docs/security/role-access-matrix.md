# Database role and RLS access matrix

Every cell below was **measured** on 2026-12-02 against a clean PostgreSQL
17.6 database with migrations `0000`–`0009` applied from empty, by connecting
as each role and running the statement. Nothing here is read off a `GRANT`
line in a migration: a grant is an intention, and the thing worth recording is
what the server actually answered.

Reproduce it with the commands in §7.

---

## 1. The four identities, and why there are four

| Role | Purpose | `LOGIN` | `SUPERUSER` | `BYPASSRLS` | `CREATEDB` / `CREATEROLE` | `INHERIT` |
|---|---|---|---|---|---|---|
| `phew_api_login` | the **request path** — what the API server's connection string authenticates as | ✅ | ❌ | ❌ | ❌ | ❌ |
| `phew_api` | the privilege-bearing group `phew_api_login` is a member of | ❌ | ❌ | ❌ | ❌ | ❌ |
| `phew_reconciler` | the **reconciliation runner** — authors findings, moves them through the lifecycle | ✅ | ❌ | ❌ | ❌ | ❌ |
| `phew_escalator` | the **escalation / paging worker** — claims and delivers escalations | ✅ | ❌ | ❌ | ❌ | ❌ |
| `phew_migrator` | DDL only; not used at runtime | ❌ | ❌ | ❌ | ❌ | ❌ |
| `postgres` | cluster owner and table owner; **development and migration only** | ✅ | ✅ | ✅ | ✅ | ✅ |

`NOSUPERUSER` and `NOBYPASSRLS` on all four application roles is the load-bearing
part. The RLS-1 defect in `0007` survived 28 passing tests precisely because
every one of them connected as the superuser owner, for whom RLS is not
enforced at all. The role separation is not an aspiration: the findings and
escalation suites connect as `phew_reconciler` and `phew_escalator`, so a
privilege that is missing shows up as a failing test rather than as a
production surprise.

Membership, measured: `phew_api_login -> phew_api` is the only grant. The
reconciler and the escalator are members of nothing; neither can borrow the
other's rights.

---

## 2. Row-level security on `reconciliation_findings`

| Property | Value | Why |
|---|---|---|
| Owner | `postgres` | the migration runner |
| `ENABLE ROW LEVEL SECURITY` | ✅ **on** | non-owner roles are policy-governed |
| `FORCE ROW LEVEL SECURITY` | ❌ **deliberately off** | **this is the RLS-1 fix.** With FORCE and no policy covering the owner, the table's own owner gets **zero rows with no error**. `0008` contains a verification block that fails the migration if FORCE is ever set, and `0009` leaves it alone. |
| Policies | 3 | below |

| Policy | Command | Roles | `USING` | `WITH CHECK` |
|---|---|---|---|---|
| `findings_reconciler_all` | `ALL` | `phew_reconciler` | `true` | `true` |
| `findings_escalator_read` | `SELECT` | `phew_escalator` | `true` | — |
| `findings_escalator_update` | `UPDATE` | `phew_escalator` | `true` | `true` |

The predicates are `true` rather than tenant filters because this table is not
multi-tenant — there is one protocol. The separation of powers here is carried
by **which commands each role holds a policy for** and by the triggers, not by
row predicates. A policy with a `true` predicate still matters: without one, an
RLS-enabled table returns nothing to that role.

---

## 3. Table privileges, measured

| Role | `reconciliation_findings` | `findings_overdue` | `reconciliation_runs` | `audit_log` |
|---|---|---|---|---|
| `phew_api_login` | **none** | **none** | none | none |
| `phew_reconciler` | `SELECT, INSERT, UPDATE` | `SELECT` | `SELECT, INSERT` | **none** |
| `phew_escalator` | `SELECT, UPDATE` | `SELECT` | none | **none** |
| `phew_api` | none | none | none | `INSERT` |

Three things to read out of that table.

**`DELETE` appears nowhere.** Measured for all three login roles:
`permission denied for table reconciliation_findings`. Findings are
append-only by privilege, and `findings_no_delete` is a second, independent
layer behind it.

**`audit_log` is writable by no runtime role.** Measured — `INSERT INTO
audit_log` as `phew_api_login`, `phew_reconciler` and `phew_escalator` all
return `permission denied for table audit_log`. Audit rows exist only as a
side effect of the SECURITY DEFINER functions, which means a role can **cause**
an audit entry but cannot **forge** one, and cannot write an audit entry that
does not correspond to a real state change. (`phew_api` holds `INSERT` for the
request path's own auth events, which is a different table use.)

**The escalator cannot author a finding.** `record_finding(...)` as
`phew_escalator`: `permission denied for function record_finding`. Delivering a
page does not carry the authority to create the thing being paged about, nor
to close it.

---

## 4. Function `EXECUTE`, measured

| Function | `phew_reconciler` | `phew_escalator` | `phew_api_login` | PUBLIC |
|---|---|---|---|---|
| `record_finding(...)` | ✅ | ❌ | ❌ | ❌ |
| `claim_escalations(...)` | ❌ | ✅ | ❌ | ❌ |
| `record_escalation(...)` | ❌ | ✅ | ❌ | ❌ |
| `findings_health()` | ✅ | ✅ | ✅ (but see §5) | ❌ |
| `findings_guard()` (trigger) | ❌ | ❌ | ❌ | ❌ **as of 0009** |

The last row is the SDF-02 defect. `0008 §5b` made `findings_guard` SECURITY
DEFINER — necessary, so its audit write succeeds for a non-superuser role —
but PostgreSQL had already granted `EXECUTE` to PUBLIC by default and an
`ALTER` revokes nothing. `0009` revokes it, and refuses to apply if any other
definer function is left PUBLIC-executable. Details and the honest severity
assessment are in `0009_secdef_public_execute.sql` itself.

---

## 5. Observable failure, not silent emptiness

This is §5 of the brief: *"A zero-row result must never silently be
interpreted as a healthy empty findings table when access is denied or
misconfigured."*

`findings_health()` is `SECURITY INVOKER` and reads the table as the caller,
and the table permanently holds a `__sentinel__` finding that every authorised
reader must see. The three outcomes are therefore distinguishable, and all
three were measured:

| Caller | `findings_health()` returns | Meaning |
|---|---|---|
| `phew_reconciler` | `t \| t \| 51 \| HEALTHY: sentinel visible, 50 real finding(s)` | readable, and 50 is a real count |
| `phew_escalator` | `t \| t \| 51 \| HEALTHY: sentinel visible, 50 real finding(s)` | same |
| `phew_api_login` | **`ERROR: permission denied for table reconciliation_findings`** | **loud**, not an empty list |

That last row is the point. The request-path role does not receive "healthy,
zero findings". It receives an error, raised from inside the function, which a
caller cannot mistake for good news. `PgEscalationStore.claim()` additionally
refuses to run at all when `health()` reports unhealthy, and raises
`FindingsUnreadableError` whose message states the rule, so a blinded worker
cannot report "nothing is due".

The sentinel is protected by `findings_protect_sentinel()`. Measured as
`phew_escalator`:

```
update reconciliation_findings set state='SUPPRESSED' where finding_key='__sentinel__'
ERROR:  the health sentinel must remain OPEN; it is how a reader distinguishes
        "no findings" from "cannot see findings"
```

---

## 6. What the escalator cannot do, measured one statement at a time

Each of these was run as `phew_escalator` against the clean database:

| Attempt | Server's answer |
|---|---|
| author a finding (`record_finding`) | `ERROR: permission denied for function record_finding` |
| resolve a finding directly | `ERROR: S1-3 violation: invalid finding transition OPEN -> RESOLVED on __sentinel__` |
| suppress a finding | `ERROR: the health sentinel must remain OPEN; ...` |
| stop escalation by clearing the deadline | `ERROR: RES-4 violation: an unresolved finding must always have a next_escalation_at (__sentinel__); escalation cannot be stopped by clearing the deadline — resolve it with evidence instead` |
| delete a finding | `ERROR: permission denied for table reconciliation_findings` |
| forge an audit entry | `ERROR: permission denied for table audit_log` |

Note that these refusals come from **three different mechanisms** — role
privileges, a transition trigger, and the RES-4 escalation guard. That is
deliberate: a single mechanism is a single thing to get wrong, and the RLS-1
defect showed that a mechanism can fail silently.

---

## 7. Reproducing every cell

```bash
# roles and their attributes
psql -c "select rolname, rolsuper, rolbypassrls, rolcanlogin, rolinherit
           from pg_roles where rolname like 'phew%' order by 1"

# memberships
psql -c "select r.rolname, m.rolname from pg_auth_members am
           join pg_roles r on r.oid = am.member
           join pg_roles m on m.oid = am.roleid
          where r.rolname like 'phew%'"

# RLS state and policies
psql -c "select relname, relrowsecurity, relforcerowsecurity,
                pg_get_userbyid(relowner)
           from pg_class where relname = 'reconciliation_findings'"
psql -c "select polname, polcmd::text, polroles::regrole[],
                pg_get_expr(polqual, polrelid), pg_get_expr(polwithcheck, polrelid)
           from pg_policy where polrelid = 'reconciliation_findings'::regclass"

# table privileges
psql -c "select grantee, table_name,
                string_agg(privilege_type, ',' order by privilege_type)
           from information_schema.role_table_grants
          where grantee like 'phew%' group by 1,2 order by 2,1"

# then, as each role in turn, the statements in sections 3, 5 and 6
PGPASSWORD=... psql -U phew_escalator -c "select * from findings_health()"
PGPASSWORD=... psql -U phew_api_login  -c "select * from findings_health()"
```

The suites that assert the same properties as tests rather than as a document:
`backend/src/modules/reconcile/findings-db.test.ts` (28) and
`escalation-db.test.ts` (26) — both connect as the real non-superuser roles —
plus `backend/scripts/preflight-runtime-credential.mjs` (23 checks, run in both
directions) and `backend/drizzle/tests/0006_runtime_role_test.sql` (8 PASS).

---

## 8. What this document does not establish

* **RES-2 remains open.** The lifecycle records *who* acted
  (`acknowledged_by`, `resolved_by`); it does not verify that the actor was
  *entitled* to act. Attribution is not authorisation. Blocked on O-2g.
* **No production database has been configured this way.** Every measurement
  above is from a local PostgreSQL 17.6 and from Linux CI. Supabase's own role
  model (`authenticator`, `anon`, `authenticated`, `service_role`) is
  compatible with `NOSUPERUSER`/`NOBYPASSRLS` application roles but has not
  been exercised here, and the brief's requirement to test "against a normal
  Supabase-compatible database role" is met in the sense of *a non-superuser,
  non-BYPASSRLS role* — not in the sense of *a Supabase instance*.
* **The owner path is not contained.** `postgres` is superuser and bypasses
  everything by construction. Containment is a property of the four
  application roles; it is not a property of the migration runner, and the
  deployment policy in `deployment-database-security.md` is what keeps the
  owner credential out of the request path.
