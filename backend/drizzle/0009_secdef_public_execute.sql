-- 0009 — revoke PUBLIC EXECUTE on `findings_guard`, and make the omission
--        impossible to repeat.
--
-- ─────────────────────────────────────────────────────────────────────────────
-- The defect, and how it was found
-- ─────────────────────────────────────────────────────────────────────────────
--
-- 0008 §5b contains:
--
--     ALTER FUNCTION findings_guard() SECURITY DEFINER;
--
-- That line was correct and necessary: as SECURITY INVOKER the guard could not
-- write `audit_log`, so the lifecycle it enforces was unusable by the very
-- roles meant to use it. What it did NOT do is revoke the default grant.
--
-- PostgreSQL grants `EXECUTE` on every new function to `PUBLIC` unless told
-- otherwise. 0008 revokes it for `claim_escalations`, `record_escalation` and
-- `record_finding` — but `findings_guard` was altered, not created, so it kept
-- the default ACL it had acquired in 0007 as a harmless SECURITY INVOKER
-- trigger. Making it SECURITY DEFINER turned that same default into a
-- PUBLIC-executable definer-rights function.
--
-- Found by `backend/scripts/preflight-runtime-credential.mjs`, check **SDF-02**
-- ("no SECURITY DEFINER function is EXECUTEable by PUBLIC"), run as
-- `phew_api_login`:
--
--     FAILED CHECKS
--       SDF-02  no SECURITY DEFINER function is EXECUTEable by PUBLIC
--             expected: publicExecutable=0
--             observed: publicExecutable=findings_guard
--
--     23 checks, 1 failure.
--
-- Not found by any of the 28 findings tests or the 24 escalation tests. Those
-- exercise behaviour through the lifecycle; the grant is a property of the
-- catalog, and nothing in the behaviour changes when it is wrong. This is the
-- second defect in this area that a non-behavioural assertion caught and a
-- behavioural test could not — the first was `FORCE ROW LEVEL SECURITY`
-- silently returning zero rows to the table's own owner.
--
-- ─────────────────────────────────────────────────────────────────────────────
-- How exploitable is it, honestly
-- ─────────────────────────────────────────────────────────────────────────────
--
-- `findings_guard()` returns `trigger`. PostgreSQL refuses to call such a
-- function as an ordinary function:
--
--     ERROR:  trigger functions can only be called as triggers
--
-- and that check happens before the body runs, so there is **no known path**
-- by which a PUBLIC caller reaches definer-rights code through this grant. The
-- severity is therefore LOW, and this migration is written as hardening, not
-- as an incident.
--
-- It is still fixed rather than annotated, for three reasons:
--
--   1. the protection is a property of the return type, not of anything this
--      schema asserts — a later refactor that gives the guard a non-trigger
--      helper signature would silently become a privilege-escalation surface;
--   2. a preflight tool whose failures are explained away stops being read;
--   3. the posture every other definer function in this schema already has is
--      "PUBLIC revoked", and an inconsistent posture is the one a reviewer
--      has to reason about.
--
-- No behaviour changes: triggers execute as the table owner regardless of who
-- holds EXECUTE on the trigger function, so revoking PUBLIC cannot stop the
-- guard from firing. The verification block at the end proves the trigger is
-- still attached and still fires.

BEGIN;

-- ─────────────────────────────────────────────────────────────────────────────
-- 1. the fix
-- ─────────────────────────────────────────────────────────────────────────────

REVOKE ALL ON FUNCTION findings_guard() FROM PUBLIC;

-- Every trigger function in this schema, for the same reason. The hardcoded
-- list this block originally carried misnamed one of them
-- (`findings_rearm_on_state_change` for `findings_rearm`) and silently skipped
-- it — exactly the class of mistake that produced the defect being fixed. A
-- catalog loop cannot misname anything and needs no maintenance.
--
-- A function returning `trigger` has no legitimate caller other than the
-- trigger machinery, which ignores EXECUTE entirely, so PUBLIC EXECUTE on one
-- is never load-bearing. The ones here beyond `findings_guard` are SECURITY
-- INVOKER today; revoking now means that if any of them is later altered to
-- SECURITY DEFINER — the exact thing 0008 §5b did — the grant is already gone.
DO $r$
DECLARE
  r record;
  n integer := 0;
BEGIN
  FOR r IN
    SELECT p.oid,
           p.proname,
           pg_get_function_identity_arguments(p.oid) AS args
      FROM pg_proc p
      JOIN pg_namespace ns ON ns.oid = p.pronamespace
     WHERE ns.nspname = 'public'
       AND p.prorettype = 'trigger'::regtype
       AND has_function_privilege('public', p.oid, 'EXECUTE')
     ORDER BY p.proname
  LOOP
    EXECUTE format('REVOKE ALL ON FUNCTION public.%I(%s) FROM PUBLIC', r.proname, r.args);
    RAISE NOTICE '0009: revoked PUBLIC EXECUTE on %()', r.proname;
    n := n + 1;
  END LOOP;
  RAISE NOTICE '0009: % trigger function(s) had PUBLIC EXECUTE; now none do', n;
END
$r$;

-- ─────────────────────────────────────────────────────────────────────────────
-- 2. make the omission impossible to repeat
-- ─────────────────────────────────────────────────────────────────────────────
--
-- SDF-02 lives in the preflight tool, which runs against a deployment. This
-- block is the same assertion inside the migration, so the property is checked
-- where the schema is built and not only where it is deployed.
--
-- The division of labour between this block and section 1, verified by
-- deliberately reintroducing each case:
--
--   * a TRIGGER-returning definer function left PUBLIC-executable is REPAIRED
--     by section 1, so this block then passes. Reintroducing the original
--     defect (GRANT EXECUTE ON findings_guard() TO PUBLIC) and re-applying
--     gives exit 0 and a clean catalog, not a failure.
--
--   * any OTHER SECURITY DEFINER function left PUBLIC-executable is NOT
--     repaired - the schema cannot know which named roles should hold EXECUTE -
--     so this block REFUSES. Measured: granting PUBLIC on record_finding and
--     re-applying gives psql exit 3 and
--     "ERROR: SDF-02 violation: ... record_finding(...)".
--
-- So this is a repair for the class that produced the defect and a hard stop
-- for the class that cannot be repaired safely. Neither is a substitute for
-- the preflight run, which also checks the live role the service will use.

DO $v$
DECLARE
  bad text;
BEGIN
  SELECT string_agg(p.proname || '(' || pg_get_function_identity_arguments(p.oid) || ')', ', ')
    INTO bad
    FROM pg_proc p
    JOIN pg_namespace n ON n.oid = p.pronamespace
   WHERE n.nspname = 'public'
     AND p.prosecdef
     AND has_function_privilege('public', p.oid, 'EXECUTE');

  IF bad IS NOT NULL THEN
    RAISE EXCEPTION
      'SDF-02 violation: SECURITY DEFINER function(s) EXECUTEable by PUBLIC: %. '
      'Every SECURITY DEFINER function must REVOKE ALL ... FROM PUBLIC and grant '
      'EXECUTE only to the roles that need it.', bad;
  END IF;

  -- The guard must still be SECURITY DEFINER (0008 §5b) ...
  IF EXISTS (SELECT 1 FROM pg_proc WHERE proname = 'findings_guard' AND NOT prosecdef) THEN
    RAISE EXCEPTION '0009 must not undo 0008 §5b: findings_guard is no longer SECURITY DEFINER';
  END IF;

  -- ... and must still be attached to the table.
  IF NOT EXISTS (
    SELECT 1 FROM pg_trigger
     WHERE tgrelid = 'reconciliation_findings'::regclass
       AND NOT tgisinternal
       AND tgfoid = 'findings_guard()'::regprocedure
  ) THEN
    RAISE EXCEPTION 'findings_guard is no longer attached to reconciliation_findings';
  END IF;

  RAISE NOTICE '0009: PUBLIC EXECUTE revoked; no SECURITY DEFINER function is PUBLIC-executable';
END
$v$;

-- ─────────────────────────────────────────────────────────────────────────────
-- 3. prove the guard still fires
-- ─────────────────────────────────────────────────────────────────────────────
--
-- A revoke that disabled the invariant it protects would be worse than the
-- defect. This provokes a transition the guard must refuse, inside a savepoint
-- that is always rolled back.

DO $t$
DECLARE
  fired boolean := false;
BEGIN
  BEGIN
    UPDATE reconciliation_findings
       SET state = 'SUPPRESSED'
     WHERE finding_key = '__sentinel__';
  EXCEPTION WHEN OTHERS THEN
    fired := true;
  END;

  IF NOT fired THEN
    RAISE EXCEPTION
      'the findings guard did not fire after the revoke; the invariant is not enforced';
  END IF;
  RAISE NOTICE '0009: the guard still refuses a forbidden transition after the revoke';
END
$t$;

-- The provocation above is undone by PL/pgSQL's implicit savepoint around the
-- BEGIN ... EXCEPTION block, so nothing it touched survives this migration.

COMMIT;
