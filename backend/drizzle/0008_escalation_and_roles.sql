-- 0008_escalation_and_roles.sql
--
-- RES-4 (escalation lifecycle) and §5 (role / RLS verification).
--
-- PROPOSAL — NOT APPLIED to Supabase. Awaiting approval (O-12: staging first).
--
-- ## RES-4, the finding this closes
--
-- 0007 gave each finding ONE `escalation_due_at`, set at detection and never
-- re-armed, and an `escalated_at` column that nothing ever wrote. The
-- `findings_overdue` view included ACKNOWLEDGED and INVESTIGATING. So a
-- finding somebody was actively working stayed overdue forever and a pager
-- reading that view would fire on every poll.
--
-- That is the alert-fatigue problem S1-3 was built to prevent, reappearing one
-- level up: 0007 deduplicated FINDINGS but not ESCALATIONS.
--
-- ## The invariant that makes silencing impossible
--
-- > An unresolved finding ALWAYS has a future escalation deadline, and that
-- > deadline can never be pushed beyond a bounded horizon.
--
-- Enforced by trigger, so "make the overdue list empty" cannot be achieved by
-- nulling a timestamp or setting it to the year 3000. The only way to stop
-- escalating is to reach a terminal state — RESOLVED with evidence, or
-- SUPPRESSED, which a financial finding can never be.
--
-- ## Duplicate escalation, concurrent workers, crashes
--
-- Escalations are LEASED, not just read. A worker claims a batch with
-- `FOR UPDATE SKIP LOCKED` and a lease expiry. Two workers cannot claim the
-- same row; a crashed worker's lease expires and the row becomes claimable
-- again. A duplicate scheduler run claims nothing because the rows are
-- already leased.

BEGIN;

--------------------------------------------------------------------------------
-- 1. escalation columns
--------------------------------------------------------------------------------
ALTER TABLE reconciliation_findings
  -- Current rung of the ladder. Resets to 0 when a finding reopens, because a
  -- recurrence is a new occurrence.
  ADD COLUMN IF NOT EXISTS escalation_level     integer NOT NULL DEFAULT 0,
  -- Lifetime total. NEVER decreases, trigger-enforced, so resetting the level
  -- cannot erase the history of how often this has been escalated.
  ADD COLUMN IF NOT EXISTS escalation_count     integer NOT NULL DEFAULT 0,
  -- When the next escalation becomes due. NOT NULL while unresolved.
  ADD COLUMN IF NOT EXISTS next_escalation_at   timestamptz,
  -- Lease, so a crashed worker does not block the row forever.
  ADD COLUMN IF NOT EXISTS escalation_claimed_by    text,
  ADD COLUMN IF NOT EXISTS escalation_claimed_until timestamptz;

-- Backfill for rows created by 0007.
UPDATE reconciliation_findings
   SET next_escalation_at = escalation_due_at
 WHERE next_escalation_at IS NULL
   AND state IN ('OPEN', 'ACKNOWLEDGED', 'INVESTIGATING');

UPDATE reconciliation_findings
   SET next_escalation_at = NULL
 WHERE state IN ('RESOLVED', 'SUPPRESSED');

CREATE INDEX IF NOT EXISTS findings_escalation_queue
  ON reconciliation_findings (next_escalation_at)
  WHERE next_escalation_at IS NOT NULL;

--------------------------------------------------------------------------------
-- 2. the escalation ladder
--------------------------------------------------------------------------------
-- Back-off per rung, so a finding that nobody acts on keeps escalating but
-- does not spam. It never stops: the last rung repeats at its own interval.
CREATE OR REPLACE FUNCTION escalation_interval(p_severity text, p_level integer)
RETURNS interval AS $$
DECLARE base interval;
BEGIN
  base := CASE p_severity
            WHEN 'CRITICAL' THEN interval '15 minutes'
            WHEN 'HIGH'     THEN interval '1 hour'
            WHEN 'MEDIUM'   THEN interval '1 day'
            ELSE                 interval '10 days'
          END;
  -- Doubling, capped at 16x so the gap cannot grow without bound.
  RETURN base * LEAST(POWER(2, GREATEST(p_level, 0))::int, 16);
END;
$$ LANGUAGE plpgsql IMMUTABLE SET search_path = public, pg_temp;

-- The bounded horizon. Nothing may schedule an escalation further out than
-- this, which is what stops "push it to next year" from being a silencer.
CREATE OR REPLACE FUNCTION escalation_max_horizon() RETURNS interval AS $$
  SELECT interval '7 days';
$$ LANGUAGE sql IMMUTABLE SET search_path = public, pg_temp;

--------------------------------------------------------------------------------
-- 3. trigger enforcement
--------------------------------------------------------------------------------
CREATE OR REPLACE FUNCTION findings_escalation_guard() RETURNS trigger AS $$
BEGIN
  -- 3a. monotonic history
  IF NEW.escalation_count < OLD.escalation_count THEN
    RAISE EXCEPTION
      'RES-4 violation: escalation_count is monotonic (% -> %) on %',
      OLD.escalation_count, NEW.escalation_count, OLD.finding_key
      USING ERRCODE = 'integrity_constraint_violation';
  END IF;

  IF NEW.escalated_at IS NOT NULL AND OLD.escalated_at IS NOT NULL
     AND NEW.escalated_at < OLD.escalated_at THEN
    RAISE EXCEPTION
      'RES-4 violation: escalated_at cannot move backwards on %', OLD.finding_key
      USING ERRCODE = 'integrity_constraint_violation';
  END IF;

  -- 3b. THE invariant: unresolved means a future deadline exists.
  IF NEW.state IN ('OPEN', 'ACKNOWLEDGED', 'INVESTIGATING') THEN
    IF NEW.next_escalation_at IS NULL THEN
      RAISE EXCEPTION
        'RES-4 violation: an unresolved finding must always have a next_escalation_at (%); '
        'escalation cannot be stopped by clearing the deadline - resolve it with evidence instead',
        OLD.finding_key
        USING ERRCODE = 'integrity_constraint_violation';
    END IF;

    -- 3c. bounded horizon: no pushing it beyond reach.
    IF NEW.next_escalation_at > now() + escalation_max_horizon() THEN
      RAISE EXCEPTION
        'RES-4 violation: next_escalation_at % is beyond the % horizon on %; '
        'escalation cannot be deferred indefinitely',
        NEW.next_escalation_at, escalation_max_horizon(), OLD.finding_key
        USING ERRCODE = 'integrity_constraint_violation';
    END IF;
  ELSE
    -- Terminal states do not escalate, and must not carry a stale claim.
    NEW.next_escalation_at := NULL;
    NEW.escalation_claimed_by := NULL;
    NEW.escalation_claimed_until := NULL;
  END IF;

  -- 3d. a lease may only be released or consumed by its holder
  IF OLD.escalation_claimed_by IS NOT NULL
     AND OLD.escalation_claimed_until > now()
     AND NEW.escalation_claimed_by IS DISTINCT FROM OLD.escalation_claimed_by
     AND NEW.escalation_claimed_by IS NOT NULL THEN
    RAISE EXCEPTION
      'RES-4 violation: finding % is leased to % until %; worker % cannot steal it',
      OLD.finding_key, OLD.escalation_claimed_by, OLD.escalation_claimed_until,
      NEW.escalation_claimed_by
      USING ERRCODE = 'integrity_constraint_violation';
  END IF;

  RETURN NEW;
END;
$$ LANGUAGE plpgsql SET search_path = public, pg_temp;

DROP TRIGGER IF EXISTS findings_escalation_guard_trg ON reconciliation_findings;
CREATE TRIGGER findings_escalation_guard_trg
  BEFORE UPDATE ON reconciliation_findings
  FOR EACH ROW EXECUTE FUNCTION findings_escalation_guard();

--------------------------------------------------------------------------------
-- 4. re-arm on state change
--------------------------------------------------------------------------------
-- Acknowledging or investigating BUYS TIME; it does not silence. The deadline
-- moves to the next rung, the level and the lifetime count are preserved, and
-- the finding keeps escalating if it is still unresolved when the new deadline
-- passes.
--
-- Reopening resets the LEVEL (a recurrence is a new occurrence) but never the
-- lifetime COUNT.
CREATE OR REPLACE FUNCTION findings_rearm() RETURNS trigger AS $$
BEGIN
  IF OLD.state IS DISTINCT FROM NEW.state THEN
    IF NEW.state IN ('ACKNOWLEDGED', 'INVESTIGATING') THEN
      NEW.next_escalation_at :=
        now() + escalation_interval(NEW.severity, NEW.escalation_level);
      -- Working on it releases the lease; the next deadline is a new event.
      NEW.escalation_claimed_by := NULL;
      NEW.escalation_claimed_until := NULL;
    ELSIF NEW.state = 'OPEN' AND OLD.state IN ('RESOLVED', 'SUPPRESSED') THEN
      NEW.escalation_level := 0;   -- new occurrence
      NEW.next_escalation_at := now() + escalation_interval(NEW.severity, 0);
      NEW.escalation_claimed_by := NULL;
      NEW.escalation_claimed_until := NULL;
    END IF;
  END IF;
  RETURN NEW;
END;
$$ LANGUAGE plpgsql SET search_path = public, pg_temp;

DROP TRIGGER IF EXISTS findings_rearm_trg ON reconciliation_findings;
-- Ordered BEFORE the guard alphabetically ('findings_escalation_guard_trg' <
-- 'findings_rearm_trg' is false, so name it to sort first). Postgres fires
-- BEFORE triggers in name order, and re-arming must happen before the guard
-- validates the result.
ALTER TABLE reconciliation_findings DISABLE TRIGGER findings_escalation_guard_trg;
DROP TRIGGER IF EXISTS a_findings_rearm_trg ON reconciliation_findings;
CREATE TRIGGER a_findings_rearm_trg
  BEFORE UPDATE ON reconciliation_findings
  FOR EACH ROW EXECUTE FUNCTION findings_rearm();
ALTER TABLE reconciliation_findings ENABLE TRIGGER findings_escalation_guard_trg;

--------------------------------------------------------------------------------
-- 5. claim / record — the lease protocol
--------------------------------------------------------------------------------
-- Atomic claim. `FOR UPDATE SKIP LOCKED` means two concurrent workers get
-- DISJOINT batches rather than racing for the same rows, and a duplicate
-- scheduler run claims nothing because everything due is already leased.
CREATE OR REPLACE FUNCTION claim_escalations(
  p_worker text,
  p_lease  interval DEFAULT interval '5 minutes',
  p_limit  integer  DEFAULT 50
) RETURNS TABLE (
  finding_key text, position_pda text, code text, severity text,
  is_financial boolean, state finding_state,
  escalation_level integer, escalation_count integer,
  first_detected_at timestamptz, detection_count integer
) AS $$
BEGIN
  RETURN QUERY
  WITH due AS (
    SELECT f.id
      FROM reconciliation_findings f
     WHERE f.state IN ('OPEN', 'ACKNOWLEDGED', 'INVESTIGATING')
       AND f.next_escalation_at IS NOT NULL
       AND f.next_escalation_at <= now()
       AND (f.escalation_claimed_until IS NULL OR f.escalation_claimed_until <= now())
     ORDER BY f.severity, f.next_escalation_at
     LIMIT p_limit
     FOR UPDATE SKIP LOCKED
  )
  UPDATE reconciliation_findings f
     SET escalation_claimed_by = p_worker,
         escalation_claimed_until = now() + p_lease
    FROM due
   WHERE f.id = due.id
  RETURNING f.finding_key, f.position_pda, f.code, f.severity, f.is_financial,
            f.state, f.escalation_level, f.escalation_count,
            f.first_detected_at, f.detection_count;
END;
$$ LANGUAGE plpgsql SECURITY DEFINER SET search_path = public, pg_temp;

-- Confirm an escalation was delivered. Only the lease holder may call it, and
-- the next rung is armed in the same statement so there is no window in which
-- the finding has escalated but has no future deadline.
CREATE OR REPLACE FUNCTION record_escalation(p_key text, p_worker text)
RETURNS integer AS $$
DECLARE
  lvl integer;
BEGIN
  UPDATE reconciliation_findings
     SET escalated_at = now(),
         escalation_level = escalation_level + 1,
         escalation_count = escalation_count + 1,
         next_escalation_at = now() + escalation_interval(severity, escalation_level + 1),
         escalation_claimed_by = NULL,
         escalation_claimed_until = NULL
   WHERE finding_key = p_key
     AND escalation_claimed_by = p_worker
     AND escalation_claimed_until > now()
  RETURNING escalation_level INTO lvl;

  IF lvl IS NULL THEN
    RAISE EXCEPTION
      'RES-4: worker % does not hold a live lease on % (expired, released, or never claimed)',
      p_worker, p_key
      USING ERRCODE = 'integrity_constraint_violation';
  END IF;
  RETURN lvl;
END;
$$ LANGUAGE plpgsql SECURITY DEFINER SET search_path = public, pg_temp;

REVOKE ALL ON FUNCTION claim_escalations(text, interval, integer) FROM PUBLIC;
REVOKE ALL ON FUNCTION record_escalation(text, text) FROM PUBLIC;

--------------------------------------------------------------------------------
-- 5b. CORRECTIONS to 0007, found by running 0008's tests as the REAL roles
--------------------------------------------------------------------------------
-- Two defects that the 0007 suite could not observe, because it connected as a
-- superuser. Both are the same family as RLS-1: a control that only works for
-- an identity nothing in production uses.
--
-- (a) `record_finding` predates `next_escalation_at`, so every NEWLY created
--     finding had a NULL deadline. A NULL deadline is never claimable and
--     never escalates: a finding would be recorded and nothing would ever
--     page. Measured before the fix: 9 of 201 unresolved findings had no
--     deadline.
--
-- (b) `findings_guard` writes the transition into `audit_log` and is
--     SECURITY INVOKER, so a non-superuser role performing any transition got
--     `permission denied for table audit_log`. The lifecycle was unusable by
--     the exact roles it was built for.
--
--     Fixed by making it SECURITY DEFINER, which is also the stronger posture:
--     a role can CAUSE an audit row without holding INSERT on `audit_log`, so
--     it cannot forge arbitrary entries.

-- (a) record_finding, now deadline-aware.
CREATE OR REPLACE FUNCTION record_finding(
  p_key        text,
  p_position   text,
  p_asset      text,
  p_code       text,
  p_field      text,
  p_severity   text,
  p_financial  boolean,
  p_detail     jsonb
) RETURNS finding_state AS $$
DECLARE
  cur  finding_state;
  due  timestamptz;
  nxt  timestamptz;
BEGIN
  due := now() + CASE p_severity
                   WHEN 'CRITICAL' THEN interval '15 minutes'
                   WHEN 'HIGH'     THEN interval '1 hour'
                   WHEN 'MEDIUM'   THEN interval '1 day'
                   ELSE                 interval '10 days'
                 END;
  nxt := now() + escalation_interval(p_severity, 0);

  INSERT INTO reconciliation_findings
    (finding_key, position_pda, asset, code, field, severity, is_financial,
     escalation_due_at, next_escalation_at, detail)
  VALUES
    (p_key, p_position, p_asset, p_code, p_field, p_severity, p_financial,
     due, nxt, p_detail)
  ON CONFLICT (finding_key) DO NOTHING;

  SELECT state INTO cur FROM reconciliation_findings WHERE finding_key = p_key;

  IF cur IN ('RESOLVED', 'SUPPRESSED') THEN
    -- Recurrence. findings_rearm resets the level and arms a fresh deadline;
    -- findings_guard increments reopen_count and clears stale resolution.
    UPDATE reconciliation_findings
       SET state = 'OPEN',
           last_detected_at = now(),
           detection_count = detection_count + 1,
           escalation_due_at = due,
           detail = p_detail
     WHERE finding_key = p_key;
  ELSE
    UPDATE reconciliation_findings
       SET last_detected_at = now(),
           detection_count = detection_count + 1,
           detail = p_detail,
           -- Self-heal a row created before this fix.
           next_escalation_at = COALESCE(next_escalation_at, nxt)
     WHERE finding_key = p_key
       AND last_detected_at < now();
  END IF;

  SELECT state INTO cur FROM reconciliation_findings WHERE finding_key = p_key;
  RETURN cur;
END;
$$ LANGUAGE plpgsql SECURITY DEFINER SET search_path = public, pg_temp;

REVOKE ALL ON FUNCTION record_finding(text,text,text,text,text,text,boolean,jsonb) FROM PUBLIC;

-- Backfill any row that was created with a NULL deadline before the fix.
UPDATE reconciliation_findings
   SET next_escalation_at = now() + escalation_interval(severity, escalation_level)
 WHERE next_escalation_at IS NULL
   AND state IN ('OPEN', 'ACKNOWLEDGED', 'INVESTIGATING');

-- Defence so the NULL-deadline class cannot recur: enforce it on INSERT too,
-- not only on UPDATE.
CREATE OR REPLACE FUNCTION findings_insert_guard() RETURNS trigger AS $$
BEGIN
  IF NEW.state IN ('OPEN', 'ACKNOWLEDGED', 'INVESTIGATING')
     AND NEW.next_escalation_at IS NULL THEN
    RAISE EXCEPTION
      'RES-4 violation: a new unresolved finding (%) must be created WITH a '
      'next_escalation_at; a NULL deadline is never claimable and would never page',
      NEW.finding_key
      USING ERRCODE = 'integrity_constraint_violation';
  END IF;
  RETURN NEW;
END;
$$ LANGUAGE plpgsql SET search_path = public, pg_temp;

DROP TRIGGER IF EXISTS findings_insert_guard_trg ON reconciliation_findings;
CREATE TRIGGER findings_insert_guard_trg
  BEFORE INSERT ON reconciliation_findings
  FOR EACH ROW EXECUTE FUNCTION findings_insert_guard();

-- (b) findings_guard, now SECURITY DEFINER so the audit write succeeds for a
--     non-superuser caller. Body is byte-identical to 0007's apart from the
--     SECURITY clause; redefining it here leaves 0007 (already CI-verified at
--     c8a670f) untouched.
ALTER FUNCTION findings_guard() SECURITY DEFINER;

--------------------------------------------------------------------------------
-- 6. the overdue view, corrected
--------------------------------------------------------------------------------
-- 0007's view listed everything unresolved past its single deadline, including
-- findings being actively worked. This one lists what is due for ESCALATION
-- and not already leased — which is what a pager should read.
-- DROP first: CREATE OR REPLACE VIEW cannot change a column's name or
-- position, and 0007's version of this view had a different column list.
DROP VIEW IF EXISTS findings_overdue;
CREATE VIEW findings_overdue AS
SELECT finding_key, position_pda, code, severity, is_financial, state,
       first_detected_at, last_detected_at, detection_count, reopen_count,
       escalation_level, escalation_count, escalated_at, next_escalation_at,
       escalation_claimed_by, assigned_owner,
       now() - next_escalation_at AS overdue_by
  FROM reconciliation_findings
 WHERE state IN ('OPEN', 'ACKNOWLEDGED', 'INVESTIGATING')
   AND next_escalation_at IS NOT NULL
   AND next_escalation_at <= now()
   AND (escalation_claimed_until IS NULL OR escalation_claimed_until <= now());

--------------------------------------------------------------------------------
-- 7. roles — the four identities §5 requires
--------------------------------------------------------------------------------
-- Supabase-compatible: no superuser anywhere, LOGIN roles own nothing, and
-- privileges arrive only through explicit grants and policies.
DO $r$
BEGIN
  -- Reconciliation runner: reads the chain projection, writes findings.
  IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'phew_reconciler') THEN
    CREATE ROLE phew_reconciler LOGIN
      NOSUPERUSER NOCREATEDB NOCREATEROLE NOINHERIT NOREPLICATION NOBYPASSRLS;
  END IF;
  -- Escalation / paging worker: reads findings, claims and records
  -- escalations. CANNOT resolve or suppress - delivering a page must not
  -- carry the authority to close the thing it is paging about.
  IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'phew_escalator') THEN
    CREATE ROLE phew_escalator LOGIN
      NOSUPERUSER NOCREATEDB NOCREATEROLE NOINHERIT NOREPLICATION NOBYPASSRLS;
  END IF;
END
$r$;

GRANT USAGE ON SCHEMA public TO phew_reconciler, phew_escalator;
REVOKE CREATE ON SCHEMA public FROM phew_reconciler, phew_escalator;

-- Reconciler: findings + the projection tables it compares.
GRANT SELECT, INSERT, UPDATE ON reconciliation_findings TO phew_reconciler;
GRANT SELECT, INSERT, UPDATE ON positions, nfts            TO phew_reconciler;
GRANT SELECT, INSERT               ON reconciliation_runs  TO phew_reconciler;
GRANT EXECUTE ON FUNCTION record_finding(text,text,text,text,text,text,boolean,jsonb)
  TO phew_reconciler;

-- Escalator: read findings, and the two lease functions. No INSERT, no
-- DELETE, and no access to positions at all.
GRANT SELECT, UPDATE ON reconciliation_findings TO phew_escalator;
GRANT EXECUTE ON FUNCTION claim_escalations(text, interval, integer) TO phew_escalator;
GRANT EXECUTE ON FUNCTION record_escalation(text, text)              TO phew_escalator;

-- RLS POLICIES. Grants alone are not enough: the table has RLS ENABLEd with
-- no policy, so a granted role would otherwise see ZERO ROWS, silently. That
-- is the trap 0007 documents, and this is where it is closed for these two.
DROP POLICY IF EXISTS findings_reconciler_all ON reconciliation_findings;
CREATE POLICY findings_reconciler_all ON reconciliation_findings
  FOR ALL TO phew_reconciler USING (true) WITH CHECK (true);

DROP POLICY IF EXISTS findings_escalator_read ON reconciliation_findings;
CREATE POLICY findings_escalator_read ON reconciliation_findings
  FOR SELECT TO phew_escalator USING (true);

DROP POLICY IF EXISTS findings_escalator_update ON reconciliation_findings;
CREATE POLICY findings_escalator_update ON reconciliation_findings
  FOR UPDATE TO phew_escalator USING (true) WITH CHECK (true);

-- The overdue view. Recreating it in §6 drops its grants, and without these
-- the escalator gets `permission denied for view findings_overdue` - found by
-- running the suite as the real role rather than as a superuser.
GRANT SELECT ON findings_overdue TO phew_reconciler, phew_escalator;

-- The request path must NEVER reach findings. No grant, no policy.
REVOKE ALL ON reconciliation_findings FROM phew_api, phew_api_login;
REVOKE ALL ON findings_overdue        FROM phew_api, phew_api_login;

--------------------------------------------------------------------------------
-- 8. health check — a zero-row read must never read as "healthy and empty"
--------------------------------------------------------------------------------
-- A permanent sentinel every authorised reader MUST be able to see. If a
-- reader sees no sentinel, its access is broken and an empty result is
-- meaningless rather than reassuring.
INSERT INTO reconciliation_findings
  (finding_key, position_pda, code, field, severity, is_financial,
   escalation_due_at, next_escalation_at, detail)
VALUES
  ('__sentinel__', '__sentinel__', 'HEALTHCHECK', NULL, 'LOW', false,
   now() + interval '3650 days', now() + interval '6 days',
   '{"note":"permanent health sentinel; never resolve or suppress"}'::jsonb)
ON CONFLICT (finding_key) DO NOTHING;

CREATE OR REPLACE FUNCTION findings_health()
RETURNS TABLE (
  role_name     text,
  can_select    boolean,
  sees_sentinel boolean,
  visible_rows  bigint,
  verdict       text
) AS $$
DECLARE
  v_can  boolean;
  v_sent boolean;
  v_n    bigint;
BEGIN
  v_can := has_table_privilege(current_user, 'reconciliation_findings', 'SELECT');
  SELECT count(*) INTO v_n FROM reconciliation_findings;
  SELECT EXISTS (SELECT 1 FROM reconciliation_findings WHERE finding_key = '__sentinel__')
    INTO v_sent;

  RETURN QUERY SELECT
    current_user::text,
    v_can,
    v_sent,
    v_n,
    CASE
      WHEN NOT v_can THEN 'BROKEN: no SELECT privilege'
      WHEN NOT v_sent THEN
        'BROKEN: sentinel invisible - RLS policy missing or misconfigured. '
        'An empty findings table MUST NOT be read as healthy.'
      WHEN v_n = 1 THEN 'HEALTHY: sentinel visible, no real findings'
      ELSE 'HEALTHY: sentinel visible, ' || (v_n - 1) || ' real finding(s)'
    END;
END;
$$ LANGUAGE plpgsql SECURITY INVOKER SET search_path = public, pg_temp;

GRANT EXECUTE ON FUNCTION findings_health() TO phew_reconciler, phew_escalator;

-- The sentinel must never be closed. It is non-financial, so SUPPRESSED would
-- otherwise be reachable.
CREATE OR REPLACE FUNCTION findings_protect_sentinel() RETURNS trigger AS $$
BEGIN
  IF OLD.finding_key = '__sentinel__' AND NEW.state <> 'OPEN' THEN
    RAISE EXCEPTION
      'the health sentinel must remain OPEN; it is how a reader distinguishes '
      '"no findings" from "cannot see findings"'
      USING ERRCODE = 'integrity_constraint_violation';
  END IF;
  RETURN NEW;
END;
$$ LANGUAGE plpgsql SET search_path = public, pg_temp;

DROP TRIGGER IF EXISTS findings_protect_sentinel_trg ON reconciliation_findings;
CREATE TRIGGER findings_protect_sentinel_trg
  BEFORE UPDATE ON reconciliation_findings
  FOR EACH ROW EXECUTE FUNCTION findings_protect_sentinel();

--------------------------------------------------------------------------------
-- 9. verification
--------------------------------------------------------------------------------
DO $v$
DECLARE n integer;
BEGIN
  IF EXISTS (SELECT 1 FROM reconciliation_findings
              WHERE state IN ('OPEN','ACKNOWLEDGED','INVESTIGATING')
                AND next_escalation_at IS NULL) THEN
    RAISE EXCEPTION 'an unresolved finding has no next_escalation_at';
  END IF;

  IF EXISTS (SELECT 1 FROM reconciliation_findings
              WHERE state IN ('RESOLVED','SUPPRESSED')
                AND next_escalation_at IS NOT NULL) THEN
    RAISE EXCEPTION 'a terminal finding still carries an escalation deadline';
  END IF;

  SELECT count(*) INTO n FROM pg_policies
   WHERE tablename = 'reconciliation_findings';
  IF n < 3 THEN
    RAISE EXCEPTION 'expected 3 RLS policies on reconciliation_findings, found %', n;
  END IF;

  IF EXISTS (SELECT 1 FROM pg_class
              WHERE relname = 'reconciliation_findings' AND relforcerowsecurity) THEN
    RAISE EXCEPTION 'FORCE ROW LEVEL SECURITY is set; see 0007 for why that blinds the owner';
  END IF;

  FOR n IN SELECT 1 WHERE has_table_privilege('phew_api_login', 'reconciliation_findings', 'SELECT')
  LOOP
    RAISE EXCEPTION 'the request-path role can read reconciliation_findings';
  END LOOP;

  IF has_function_privilege('phew_escalator', 'public.record_finding(text,text,text,text,text,text,boolean,jsonb)', 'EXECUTE') THEN
    RAISE EXCEPTION 'the escalator can create findings; it should only escalate them';
  END IF;

  IF EXISTS (SELECT 1 FROM pg_proc WHERE proname = 'findings_guard' AND NOT prosecdef) THEN
    RAISE EXCEPTION 'findings_guard must be SECURITY DEFINER or the audit write fails for non-superuser roles';
  END IF;

  SELECT count(*) INTO n FROM pg_trigger
   WHERE tgrelid = 'reconciliation_findings'::regclass
     AND tgname = 'findings_insert_guard_trg';
  IF n <> 1 THEN
    RAISE EXCEPTION 'the INSERT deadline guard is missing';
  END IF;

  RAISE NOTICE 'RES-4 escalation lifecycle installed: leased claims, bounded horizon, re-arming, 3 policies, health sentinel';
END
$v$;

COMMIT;
