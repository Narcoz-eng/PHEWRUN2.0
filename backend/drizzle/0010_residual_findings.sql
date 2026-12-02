-- 0010 — RES-1, RES-6, and as much of RES-3 as PostgreSQL permits.
--
-- Three residual findings from the S1-3 self-review
-- (docs/security/s1-3-review.md §4). RES-2 is deliberately NOT addressed here:
-- it is blocked on O-2g, and faking a fix would be worse than leaving it open.
--
-- ─────────────────────────────────────────────────────────────────────────────
-- RES-1 — `record_finding` takes no row lock
-- ─────────────────────────────────────────────────────────────────────────────
--
-- It did `INSERT ... ON CONFLICT DO NOTHING`, then `SELECT state`, then
-- `UPDATE`: three statements with no `FOR UPDATE`. Two concurrent detections of
-- the same finding could both read `RESOLVED` and both attempt a reopen.
--
-- The outcome was already benign, and that is exactly the problem the review
-- raised. The second reopen is an `OPEN -> OPEN` transition, which
-- `findings_guard` skips, so `reopen_count` was not double-incremented. But
-- **that correctness was incidental to the trigger skipping same-state
-- transitions, not intentional.** A later change that made `OPEN -> OPEN`
-- meaningful — say, appending to a history array — would silently break it,
-- and nothing would fail.
--
-- The fix is one clause: `FOR UPDATE` on the read that the branch depends on.
-- Concurrent callers for the same `finding_key` then serialise, and the second
-- re-reads the state the first committed. Different findings do not contend,
-- because the lock is per row.
--
-- ─────────────────────────────────────────────────────────────────────────────
-- RES-6 — `detail` is overwritten on every detection
-- ─────────────────────────────────────────────────────────────────────────────
--
-- `record_finding` set `detail = p_detail` each time, so the FIRST observed
-- divergence was lost as soon as the finding recurred with different numbers.
-- For a vault shortfall that grows, the original shortfall was not recoverable
-- from the row — and the original is the one that says when the divergence
-- started and how large it was before anybody looked.
--
-- `first_detail` is added, written once, and made immutable by trigger.
-- `detail` keeps its meaning: the latest observation.
--
-- ─────────────────────────────────────────────────────────────────────────────
-- RES-3 — the audit trail records transitions, not denied attempts
-- ─────────────────────────────────────────────────────────────────────────────
--
-- `audit_log` gets a row per SUCCESSFUL state change. An operator repeatedly
-- trying to suppress a financial finding leaves no trace at all, and
-- "somebody tried to silence this nine times" is information a financial
-- control should keep.
--
-- **This cannot be fixed inside the database alone, and this migration does
-- not pretend otherwise.** A denied transition raises, which aborts the
-- transaction, which rolls back any audit row written in it. PL/pgSQL has no
-- autonomous transactions; writing one would need `dblink` or `pg_background`,
-- i.e. a new extension and an outbound connection from the database — more
-- attack surface than the finding justifies.
--
-- What this migration provides instead is `record_denied_transition()`: an
-- append-only, SECURITY DEFINER sink that the application calls from its own
-- error handler, in a NEW transaction, after the denial has rolled back. The
-- honest consequences, stated rather than buried:
--
--   * a caller that crashes between the denial and the call records nothing.
--     The denial still happened and was still refused — the control is intact;
--     only the trace is lost.
--   * the function cannot verify that the denial it is told about really
--     occurred, so a role that can call it can write a denial that did not
--     happen. It can only ever APPEND, never alter or remove, and only the
--     reconciler and escalator roles may call it.
--
-- RES-3 therefore moves to PARTIALLY RESOLVED. The remaining gap is recorded
-- in the review rather than closed.

BEGIN;

-- ─────────────────────────────────────────────────────────────────────────────
-- 1. RES-6 — first_detail, written once, immutable
-- ─────────────────────────────────────────────────────────────────────────────

ALTER TABLE reconciliation_findings
  ADD COLUMN IF NOT EXISTS first_detail jsonb;

-- Backfill: for rows that have only ever been seen once, the current detail IS
-- the first detail. For rows with detection_count > 1 the original is already
-- gone and cannot be invented, so it stays NULL and the column's absence is
-- itself the honest record.
UPDATE reconciliation_findings
   SET first_detail = detail
 WHERE first_detail IS NULL
   AND detection_count <= 1;

COMMENT ON COLUMN reconciliation_findings.first_detail IS
  'The divergence as first observed. Immutable. NULL means the row predates '
  '0010 and had already recurred, so the original was lost - see RES-6.';
COMMENT ON COLUMN reconciliation_findings.detail IS
  'The divergence as most recently observed. Mutable by design; see '
  'first_detail for the original.';

CREATE OR REPLACE FUNCTION findings_first_detail_immutable()
RETURNS trigger AS $$
BEGIN
  -- Settable exactly once: NULL -> value. Never value -> other value, and
  -- never value -> NULL.
  IF OLD.first_detail IS NOT NULL AND NEW.first_detail IS DISTINCT FROM OLD.first_detail THEN
    RAISE EXCEPTION
      'RES-6: first_detail is immutable on % (it is the divergence as first '
      'observed). Update detail instead.', OLD.finding_key;
  END IF;
  RETURN NEW;
END;
$$ LANGUAGE plpgsql;

REVOKE ALL ON FUNCTION findings_first_detail_immutable() FROM PUBLIC;

DROP TRIGGER IF EXISTS findings_first_detail_trg ON reconciliation_findings;
CREATE TRIGGER findings_first_detail_trg
  BEFORE UPDATE ON reconciliation_findings
  FOR EACH ROW EXECUTE FUNCTION findings_first_detail_immutable();

-- ─────────────────────────────────────────────────────────────────────────────
-- 2. RES-1 + RES-6 — record_finding, now with a row lock and first_detail
-- ─────────────────────────────────────────────────────────────────────────────
--
-- Everything else about this function is unchanged from 0008 §5b. The two
-- differences are marked.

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
     escalation_due_at, next_escalation_at, detail,
     first_detail)                                   -- RES-6
  VALUES
    (p_key, p_position, p_asset, p_code, p_field, p_severity, p_financial,
     due, nxt, p_detail,
     p_detail)                                       -- RES-6
  ON CONFLICT (finding_key) DO NOTHING;

  -- RES-1: FOR UPDATE. The branch below depends on this read, so the read must
  -- hold the row. Concurrent detections of the SAME finding_key now serialise
  -- and the second observes what the first committed; different findings do
  -- not contend, because the lock is per row.
  SELECT state INTO cur
    FROM reconciliation_findings
   WHERE finding_key = p_key
     FOR UPDATE;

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
           -- Self-heal a row created before 0008 §5b.
           next_escalation_at = COALESCE(next_escalation_at, nxt),
           -- RES-6: self-heal a row created before 0010 that has only ever
           -- been seen once. Never overwrites an existing first_detail; the
           -- immutability trigger would refuse it anyway.
           first_detail = COALESCE(first_detail, p_detail)
     WHERE finding_key = p_key
       AND last_detected_at < now();
  END IF;

  SELECT state INTO cur FROM reconciliation_findings WHERE finding_key = p_key;
  RETURN cur;
END;
$$ LANGUAGE plpgsql SECURITY DEFINER SET search_path = public, pg_temp;

REVOKE ALL ON FUNCTION record_finding(text,text,text,text,text,text,boolean,jsonb) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION record_finding(text,text,text,text,text,text,boolean,jsonb)
  TO phew_reconciler;

-- ─────────────────────────────────────────────────────────────────────────────
-- 3. RES-3 (partial) — an append-only sink for denied attempts
-- ─────────────────────────────────────────────────────────────────────────────

CREATE OR REPLACE FUNCTION record_denied_transition(
  p_key       text,
  p_attempted text,
  p_actor     text,
  p_error     text
) RETURNS void AS $$
BEGIN
  IF p_key IS NULL OR p_attempted IS NULL OR p_actor IS NULL THEN
    RAISE EXCEPTION 'RES-3: a denial record needs a finding, an attempted state and an actor';
  END IF;

  INSERT INTO audit_log (actor, action, target, after)
  VALUES (
    p_actor,
    'finding.transition_denied',
    p_key,
    jsonb_build_object(
      'attempted_state', p_attempted,
      'error',           left(coalesce(p_error, ''), 2000),
      -- session_user, NOT current_user. Inside a SECURITY DEFINER function
      -- current_user is the function's OWNER (postgres), which tells a reader
      -- nothing. session_user is the role that actually connected, which is
      -- the fact worth keeping: it distinguishes "the reconciler reported this
      -- denial" from "the escalator did".
      'recorded_by',     session_user,
      'definer',         current_user,
      'recorded_at',     now()
    )
  );
END;
$$ LANGUAGE plpgsql SECURITY DEFINER SET search_path = public, pg_temp;

REVOKE ALL ON FUNCTION record_denied_transition(text,text,text,text) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION record_denied_transition(text,text,text,text)
  TO phew_reconciler, phew_escalator;

COMMENT ON FUNCTION record_denied_transition(text,text,text,text) IS
  'RES-3 (partial). Appends a denied-transition record to audit_log. Called by '
  'the application from its error handler in a NEW transaction, because a '
  'denied transition aborts its own transaction and PostgreSQL has no '
  'autonomous transactions. Append-only; cannot alter or remove. A caller that '
  'crashes before calling it records nothing - the denial still happened and '
  'was still refused, only the trace is lost.';

-- ─────────────────────────────────────────────────────────────────────────────
-- 4. verification
-- ─────────────────────────────────────────────────────────────────────────────

DO $v$
DECLARE
  n integer;
  src text;
BEGIN
  -- RES-1: the lock must actually be in the function body. Asserting the
  -- behaviour would need two sessions, which a migration does not have, so the
  -- source is checked instead and the behaviour is tested by the suite.
  SELECT prosrc INTO src FROM pg_proc
   WHERE proname = 'record_finding'
     AND pronamespace = 'public'::regnamespace;
  IF src IS NULL THEN
    RAISE EXCEPTION 'record_finding is missing';
  END IF;
  IF src !~* 'FOR UPDATE' THEN
    RAISE EXCEPTION
      'RES-1 violation: record_finding has no FOR UPDATE, so two concurrent '
      'detections can both branch on a stale state';
  END IF;

  -- RES-6: the column and its immutability trigger must both exist.
  SELECT count(*) INTO n FROM information_schema.columns
   WHERE table_name = 'reconciliation_findings' AND column_name = 'first_detail';
  IF n <> 1 THEN
    RAISE EXCEPTION 'RES-6: first_detail is missing';
  END IF;

  SELECT count(*) INTO n FROM pg_trigger
   WHERE tgrelid = 'reconciliation_findings'::regclass
     AND tgname = 'findings_first_detail_trg';
  IF n <> 1 THEN
    RAISE EXCEPTION 'RES-6: the first_detail immutability trigger is missing';
  END IF;

  -- RES-3: the sink exists, PUBLIC cannot call it, and the two worker roles can.
  IF has_function_privilege('public', 'public.record_denied_transition(text,text,text,text)', 'EXECUTE') THEN
    RAISE EXCEPTION 'SDF-02: record_denied_transition is executable by PUBLIC';
  END IF;
  IF NOT has_function_privilege('phew_reconciler', 'public.record_denied_transition(text,text,text,text)', 'EXECUTE') THEN
    RAISE EXCEPTION 'RES-3: the reconciler cannot record a denial';
  END IF;

  -- 0009's invariant must still hold after adding two definer functions.
  SELECT count(*) INTO n
    FROM pg_proc p JOIN pg_namespace ns ON ns.oid = p.pronamespace
   WHERE ns.nspname = 'public' AND p.prosecdef
     AND has_function_privilege('public', p.oid, 'EXECUTE');
  IF n > 0 THEN
    RAISE EXCEPTION
      'SDF-02 violation: % SECURITY DEFINER function(s) are PUBLIC-executable '
      'after 0010', n;
  END IF;

  -- And the escalator still must not be able to author a finding.
  IF has_function_privilege('phew_escalator',
       'public.record_finding(text,text,text,text,text,text,boolean,jsonb)', 'EXECUTE') THEN
    RAISE EXCEPTION 'the escalator can create findings; it should only escalate them';
  END IF;

  RAISE NOTICE '0010: RES-1 row lock in place, RES-6 first_detail immutable, RES-3 denial sink installed';
END
$v$;

COMMIT;
