-- 0007_reconciliation_findings.sql
--
-- S1-3: the reconciliation finding lifecycle.
--
-- PROPOSAL — NOT APPLIED to Supabase. Awaiting approval (see O-12: staging
-- first).
--
-- ## Why this exists
--
-- F-11 established that a divergence on a D4-protected financial field cannot
-- be auto-repaired: `positions_guard` refuses the UPDATE, correctly, and
-- routing around it is the one capability D4 exists to deny. So those
-- divergences are ALERT_ONLY.
--
-- That is only defensible with a lifecycle. Without one, an unresolvable
-- divergence is re-detected on every sweep and pages on-call every time, until
-- a human mutes the alert — which is the worst possible outcome of a correct
-- detector, because the next, genuine divergence is muted too.
--
-- ## The shape of the solution
--
-- A finding has a STABLE IDENTITY (`finding_key`), so repeated detection
-- updates one row instead of creating unbounded duplicates. It has STATE, so
-- "someone is looking at this" is recorded rather than remembered. Recurrence
-- after resolution REOPENS it, because a fix that did not hold is worse than
-- one that was never attempted.
--
-- ## Two deliberate choices stronger than the minimum
--
-- 1. A FINANCIAL finding cannot be SUPPRESSED at all. Not "suppressed with
--    authorisation" — forbidden. Suppression exists for noisy cosmetic
--    findings; a discrepancy about money stays visible until it is formally
--    resolved with evidence. Enforced in the trigger, not in a code review.
--
-- 2. Rows cannot be DELETEd and `first_detected_at` cannot be rewritten. The
--    history of what was seen, and when, is evidence.

BEGIN;

--------------------------------------------------------------------------------
-- 1. states
--------------------------------------------------------------------------------
DO $e$
BEGIN
  IF NOT EXISTS (SELECT 1 FROM pg_type WHERE typname = 'finding_state') THEN
    CREATE TYPE finding_state AS ENUM (
      'OPEN',           -- detected, nobody has taken it
      'ACKNOWLEDGED',   -- an owner is assigned and aware
      'INVESTIGATING',  -- actively being worked
      'RESOLVED',       -- corrected, with evidence and an authoriser
      'SUPPRESSED'      -- deliberately silenced; NON-FINANCIAL ONLY
    );
  END IF;
END
$e$;

--------------------------------------------------------------------------------
-- 2. the table
--------------------------------------------------------------------------------
CREATE TABLE IF NOT EXISTS reconciliation_findings (
  id                     bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,

  -- Stable identity: '<position_pda>|<code>|<field>'. Computed by the
  -- application and UNIQUE here, so a second detection of the same divergence
  -- can only ever update this row.
  finding_key            text        NOT NULL UNIQUE,

  position_pda           text        NOT NULL,
  asset                  text,
  code                   text        NOT NULL,
  field                  text,
  severity               text        NOT NULL,

  -- Set once by the application from CUSTODY_CODES + IMMUTABLE_CODES. Drives
  -- the suppression ban below.
  is_financial           boolean     NOT NULL,

  state                  finding_state NOT NULL DEFAULT 'OPEN',

  first_detected_at      timestamptz NOT NULL DEFAULT now(),
  last_detected_at       timestamptz NOT NULL DEFAULT now(),
  detection_count        integer     NOT NULL DEFAULT 1,
  reopen_count           integer     NOT NULL DEFAULT 0,

  -- Escalation deadline, set from severity on insert.
  escalation_due_at      timestamptz NOT NULL,
  escalated_at           timestamptz,

  assigned_owner         text,
  acknowledged_at        timestamptz,
  acknowledged_by        text,

  investigation_notes    text,

  resolved_at            timestamptz,
  resolution_evidence    text,
  resolution_authorizer  text,

  suppressed_at          timestamptz,
  suppression_reason     text,
  suppression_authorizer text,

  -- Snapshot of the divergence as detected, for evidence.
  detail                 jsonb       NOT NULL DEFAULT '{}'::jsonb,

  CONSTRAINT findings_counts_positive
    CHECK (detection_count >= 1 AND reopen_count >= 0),

  -- A state is only reachable with the fields that justify it. These are
  -- CHECKs rather than application rules so a direct SQL write cannot bypass
  -- them.
  CONSTRAINT findings_ack_needs_owner
    CHECK (state <> 'ACKNOWLEDGED' OR (assigned_owner IS NOT NULL AND acknowledged_at IS NOT NULL)),
  CONSTRAINT findings_investigating_needs_owner
    CHECK (state <> 'INVESTIGATING' OR assigned_owner IS NOT NULL),
  CONSTRAINT findings_resolved_needs_evidence
    CHECK (state <> 'RESOLVED' OR (resolution_evidence IS NOT NULL
                               AND resolution_authorizer IS NOT NULL
                               AND resolved_at IS NOT NULL)),
  CONSTRAINT findings_suppressed_needs_reason
    CHECK (state <> 'SUPPRESSED' OR (suppression_reason IS NOT NULL
                                 AND suppression_authorizer IS NOT NULL
                                 AND suppressed_at IS NOT NULL)),

  -- THE financial rule. A money discrepancy is never silenced.
  CONSTRAINT findings_financial_never_suppressed
    CHECK (NOT (is_financial AND state = 'SUPPRESSED'))
);

CREATE INDEX IF NOT EXISTS findings_open
  ON reconciliation_findings (severity, escalation_due_at)
  WHERE state IN ('OPEN', 'ACKNOWLEDGED', 'INVESTIGATING');

CREATE INDEX IF NOT EXISTS findings_position
  ON reconciliation_findings (position_pda, last_detected_at DESC);

CREATE INDEX IF NOT EXISTS findings_financial_unresolved
  ON reconciliation_findings (first_detected_at)
  WHERE is_financial AND state <> 'RESOLVED';

--------------------------------------------------------------------------------
-- 3. transition enforcement
--------------------------------------------------------------------------------
-- The same table the application enforces, enforced again here. Two layers
-- because the application is not the only thing that can issue an UPDATE.
--
--   OPEN          -> ACKNOWLEDGED | SUPPRESSED
--   ACKNOWLEDGED  -> INVESTIGATING | SUPPRESSED
--   INVESTIGATING -> RESOLVED | SUPPRESSED
--   RESOLVED      -> OPEN                      (recurrence reopens)
--   SUPPRESSED    -> OPEN                      (recurrence reopens)
--
-- Deliberately ABSENT: OPEN -> RESOLVED. A financial discrepancy cannot go
-- straight to resolved; it must be acknowledged and investigated first, so
-- that "resolved" always has an owner and a trail behind it.
CREATE OR REPLACE FUNCTION findings_guard() RETURNS trigger AS $$
DECLARE
  ok boolean;
BEGIN
  IF OLD.state IS DISTINCT FROM NEW.state THEN
    ok := CASE OLD.state
      WHEN 'OPEN'          THEN NEW.state IN ('ACKNOWLEDGED', 'SUPPRESSED')
      WHEN 'ACKNOWLEDGED'  THEN NEW.state IN ('INVESTIGATING', 'SUPPRESSED')
      WHEN 'INVESTIGATING' THEN NEW.state IN ('RESOLVED', 'SUPPRESSED')
      WHEN 'RESOLVED'      THEN NEW.state = 'OPEN'
      WHEN 'SUPPRESSED'    THEN NEW.state = 'OPEN'
      ELSE false
    END;

    IF NOT ok THEN
      RAISE EXCEPTION
        'S1-3 violation: invalid finding transition % -> % on %',
        OLD.state, NEW.state, OLD.finding_key
        USING ERRCODE = 'integrity_constraint_violation';
    END IF;

    -- Reopening is counted, so "this has come back three times" is visible
    -- without reading a log.
    IF NEW.state = 'OPEN' AND OLD.state IN ('RESOLVED', 'SUPPRESSED') THEN
      NEW.reopen_count := OLD.reopen_count + 1;
      -- A reopened finding is not still resolved.
      NEW.resolved_at := NULL;
      NEW.resolution_evidence := NULL;
      NEW.resolution_authorizer := NULL;
      NEW.suppressed_at := NULL;
      NEW.suppression_reason := NULL;
      NEW.suppression_authorizer := NULL;
    END IF;

    -- Every transition is written to the append-only audit ledger. Suppression
    -- therefore never erases evidence: the row keeps its history and the
    -- ledger keeps the act.
    INSERT INTO audit_log (actor, action, target, before, after)
    VALUES (
      COALESCE(
        NEW.resolution_authorizer,
        NEW.suppression_authorizer,
        NEW.acknowledged_by,
        NEW.assigned_owner,
        'reconciler'
      ),
      'finding_transition',
      OLD.finding_key,
      jsonb_build_object('state', OLD.state, 'detection_count', OLD.detection_count,
                         'reopen_count', OLD.reopen_count),
      jsonb_build_object('state', NEW.state, 'detection_count', NEW.detection_count,
                         'reopen_count', NEW.reopen_count,
                         'reason', COALESCE(NEW.suppression_reason, NEW.resolution_evidence))
    );
  END IF;

  -- Identity and history are immutable.
  IF OLD.finding_key IS DISTINCT FROM NEW.finding_key THEN
    RAISE EXCEPTION 'S1-3 violation: finding_key is immutable (%)' , OLD.finding_key
      USING ERRCODE = 'integrity_constraint_violation';
  END IF;
  IF OLD.first_detected_at IS DISTINCT FROM NEW.first_detected_at THEN
    RAISE EXCEPTION 'S1-3 violation: first_detected_at is immutable (%)', OLD.finding_key
      USING ERRCODE = 'integrity_constraint_violation';
  END IF;
  IF NEW.detection_count < OLD.detection_count THEN
    RAISE EXCEPTION 'S1-3 violation: detection_count is monotonic (%)', OLD.finding_key
      USING ERRCODE = 'integrity_constraint_violation';
  END IF;
  -- is_financial is set once, from the divergence code. Flipping it would be a
  -- route around findings_financial_never_suppressed.
  IF OLD.is_financial IS DISTINCT FROM NEW.is_financial THEN
    RAISE EXCEPTION 'S1-3 violation: is_financial is immutable (%)', OLD.finding_key
      USING ERRCODE = 'integrity_constraint_violation';
  END IF;

  RETURN NEW;
END;
$$ LANGUAGE plpgsql SET search_path = public, pg_temp;

DROP TRIGGER IF EXISTS findings_guard_trg ON reconciliation_findings;
CREATE TRIGGER findings_guard_trg
  BEFORE UPDATE ON reconciliation_findings
  FOR EACH ROW EXECUTE FUNCTION findings_guard();

-- Findings are never deleted. The alternative to a visible unresolved finding
-- is not a tidy table, it is an invisible unresolved problem.
CREATE OR REPLACE FUNCTION findings_no_delete() RETURNS trigger AS $$
BEGIN
  RAISE EXCEPTION 'S1-3 violation: reconciliation_findings is append-only; use RESOLVED or SUPPRESSED'
    USING ERRCODE = 'integrity_constraint_violation';
END;
$$ LANGUAGE plpgsql SET search_path = public, pg_temp;

DROP TRIGGER IF EXISTS findings_no_delete_trg ON reconciliation_findings;
CREATE TRIGGER findings_no_delete_trg
  BEFORE DELETE ON reconciliation_findings
  FOR EACH ROW EXECUTE FUNCTION findings_no_delete();

--------------------------------------------------------------------------------
-- 4. detection upsert — one row per divergence, however often it is seen
--------------------------------------------------------------------------------
-- Called once per detected divergence per sweep. Repeated detection bumps the
-- counter and the timestamp; it does NOT create a second row and does NOT
-- reset state, so an acknowledged finding stays acknowledged while it persists.
--
-- A divergence that recurs after RESOLVED or SUPPRESSED is reopened, which is
-- the one case where detection changes state.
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
  cur   finding_state;
  due   timestamptz;
BEGIN
  due := now() + CASE p_severity
                   WHEN 'CRITICAL' THEN interval '15 minutes'
                   WHEN 'HIGH'     THEN interval '1 hour'
                   WHEN 'MEDIUM'   THEN interval '1 day'
                   ELSE                 interval '10 days'
                 END;

  INSERT INTO reconciliation_findings
    (finding_key, position_pda, asset, code, field, severity, is_financial,
     escalation_due_at, detail)
  VALUES
    (p_key, p_position, p_asset, p_code, p_field, p_severity, p_financial, due, p_detail)
  ON CONFLICT (finding_key) DO NOTHING;

  SELECT state INTO cur FROM reconciliation_findings WHERE finding_key = p_key;

  IF cur IN ('RESOLVED', 'SUPPRESSED') THEN
    -- Recurrence. The transition trigger increments reopen_count and clears
    -- the resolution/suppression fields.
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
           detail = p_detail
     WHERE finding_key = p_key
       AND last_detected_at < now();   -- no-op guard for same-instant replays
  END IF;

  SELECT state INTO cur FROM reconciliation_findings WHERE finding_key = p_key;
  RETURN cur;
END;
$$ LANGUAGE plpgsql SECURITY DEFINER SET search_path = public, pg_temp;

REVOKE ALL ON FUNCTION record_finding(text,text,text,text,text,text,boolean,jsonb) FROM PUBLIC;

--------------------------------------------------------------------------------
-- 5. escalation
--------------------------------------------------------------------------------
-- Overdue, unresolved findings. A view rather than a job: whatever runs the
-- pager reads this, and "nothing is overdue" is a query rather than an
-- assumption.
CREATE OR REPLACE VIEW findings_overdue AS
SELECT finding_key, position_pda, code, severity, is_financial, state,
       first_detected_at, last_detected_at, detection_count, reopen_count,
       escalation_due_at, assigned_owner,
       now() - escalation_due_at AS overdue_by
  FROM reconciliation_findings
 WHERE state IN ('OPEN', 'ACKNOWLEDGED', 'INVESTIGATING')
   AND now() > escalation_due_at;

--------------------------------------------------------------------------------
-- 6. RLS — deny-all, consistent with 0003
--------------------------------------------------------------------------------
ALTER TABLE reconciliation_findings ENABLE ROW LEVEL SECURITY;

-- ⚠️ FORCE ROW LEVEL SECURITY IS DELIBERATELY *NOT* SET, and must not be.
--
-- The first version of this migration set it, and that was a defect found by
-- self-review rather than by a test — because the tests run as a superuser,
-- which bypasses RLS entirely and therefore could not see it.
--
-- FORCE's only effect is to subject the table's OWNER to policies as well.
-- With zero policies that makes the table unreadable BY ITS OWNER, and the
-- failure is silent: a SELECT returns **zero rows**, not an error.
-- Demonstrated on this schema, as a non-superuser owner:
--
--     with FORCE,    owner sees rows: 0     (after inserting one)
--     without FORCE, owner sees rows: 1
--
-- That matters because `record_finding` is SECURITY DEFINER owned by the
-- migration owner, and on Supabase `postgres` is NOT a superuser. With FORCE
-- set, the reconciler would read an empty findings table, conclude everything
-- was resolved, and never page anyone — a silent-empty failure mode in the
-- one component whose entire job is to not be silent.
--
-- ENABLE alone still denies every non-owner role, because no policy exists.
-- That preserves the deny-all posture from 0003 for the request path.
--
-- ⚠️ TRAP FOR WHOEVER PROVISIONS THE RECONCILER CREDENTIAL (O-2g):
-- granting SELECT to a role without also creating a policy for it produces
-- the same silent empty read. A new role needs a POLICY, not just a GRANT.
REVOKE ALL ON reconciliation_findings FROM PUBLIC;

--------------------------------------------------------------------------------
-- 7. verification — the migration fails rather than installing a false sense
--    of a lifecycle
--------------------------------------------------------------------------------
DO $v$
DECLARE
  n integer;
BEGIN
  SELECT count(*) INTO n FROM pg_trigger
   WHERE tgrelid = 'reconciliation_findings'::regclass AND NOT tgisinternal;
  IF n < 2 THEN
    RAISE EXCEPTION 'expected the transition and no-delete triggers, found %', n;
  END IF;

  SELECT count(*) INTO n FROM pg_constraint
   WHERE conrelid = 'reconciliation_findings'::regclass
     AND conname = 'findings_financial_never_suppressed';
  IF n <> 1 THEN
    RAISE EXCEPTION 'the financial suppression ban is missing';
  END IF;

  IF NOT EXISTS (
    SELECT 1 FROM pg_proc p JOIN pg_namespace ns ON ns.oid = p.pronamespace
     WHERE ns.nspname = 'public' AND p.proname = 'record_finding'
       AND p.prosecdef
       AND EXISTS (SELECT 1 FROM unnest(p.proconfig) c WHERE c LIKE 'search_path=%')
  ) THEN
    RAISE EXCEPTION 'record_finding must be SECURITY DEFINER with a pinned search_path';
  END IF;

  IF NOT EXISTS (SELECT 1 FROM pg_class
                  WHERE relname = 'reconciliation_findings' AND relrowsecurity) THEN
    RAISE EXCEPTION 'RLS is not enabled on reconciliation_findings';
  END IF;

  -- The defect this migration shipped with once. FORCE + zero policies makes
  -- the table silently unreadable by its own owner, so a future re-enable must
  -- fail the migration rather than quietly blind the reconciler.
  IF EXISTS (SELECT 1 FROM pg_class
              WHERE relname = 'reconciliation_findings' AND relforcerowsecurity) THEN
    RAISE EXCEPTION
      'FORCE ROW LEVEL SECURITY is set on reconciliation_findings with % policies. '
      'With no policy this makes the table return ZERO ROWS to its own owner, '
      'silently, which would blind the reconciler. Use ENABLE only.',
      (SELECT count(*) FROM pg_policies WHERE tablename = 'reconciliation_findings');
  END IF;

  RAISE NOTICE 'S1-3 finding lifecycle installed: 5 states, transition trigger, append-only, financial findings cannot be suppressed';
END
$v$;

COMMIT;
