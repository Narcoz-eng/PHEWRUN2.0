/**
 * RES-4 — the escalation lifecycle, against a REAL PostgreSQL, as the REAL
 * roles.
 *
 * Every connection here is `phew_reconciler` or `phew_escalator` — LOGIN roles
 * with NOSUPERUSER and NOBYPASSRLS. **Not the superuser.** That matters
 * because the RLS-1 defect in `0007` existed precisely because the earlier
 * suites connected as a superuser, which bypasses RLS and therefore could not
 * observe it.
 *
 * Requires DATABASE_URL (owner, used only to provision and to set up fixtures)
 * plus 0000-0008 applied.
 *   npm run test:escalation
 */

import { after, before, describe, it } from 'node:test';
import assert from 'node:assert/strict';
import postgres from 'postgres';

import {
  FindingsUnreadableError,
  LeaseLostError,
  PgEscalationStore,
} from './escalation-store.ts';
import { PgFindingStore } from './findings-store.ts';
import type { FindingSeed } from './findings.ts';

/**
 * Named DSN, not URL: a module-level `URL` constant shadows the global `URL`
 * class, so `new URL(...)` inside this file would try to construct a string.
 * That shadowing is what made the first run of this suite report 23 cancelled
 * tests with no reason given.
 */
const DSN = process.env.DATABASE_URL;
if (!DSN) {
  console.error('DATABASE_URL is not set. These tests require a real Postgres.');
  process.exit(1);
}

/** Owner connection — fixtures and provisioning only, never the assertions. */
const owner = postgres(DSN, { max: 4, onnotice: () => {} });

const RECON_PW = 'recon_test_pw';
const ESC_PW = 'esc_test_pw';

/** The two identities under test. */
let reconSql: postgres.Sql;
let escSql: postgres.Sql;
let recon: PgFindingStore;
let esc: PgEscalationStore;
let escFindings: PgFindingStore;

const RUN = Math.random().toString(36).slice(2, 8);
let seq = 0;
function seed(over: Partial<FindingSeed> = {}): FindingSeed {
  const k = `P-${RUN}-${++seq}|VAULT_SHORTFALL|vaultBalance`;
  return {
    key: k,
    positionPda: k.split('|')[0]!,
    asset: 'A1',
    code: 'VAULT_SHORTFALL',
    field: 'vaultBalance',
    severity: 'CRITICAL',
    isFinancial: true,
    detail: { note: 'escalation test' },
    ...over,
  };
}

/** Make a finding due for escalation right now. Owner connection. */
async function makeDue(key: string) {
  await owner`UPDATE reconciliation_findings
                 SET next_escalation_at = now() - interval '1 minute'
               WHERE finding_key = ${key}`;
}

function urlAs(user: string, pw: string): string {
  const u = new URL(DSN!);
  u.username = user;
  u.password = pw;
  return u.toString();
}

before(async () => {
  const roles = await owner<{ rolname: string }[]>`
    SELECT rolname FROM pg_roles WHERE rolname IN ('phew_reconciler','phew_escalator')`;
  assert.equal(roles.length, 2, 'apply 0008 first');

  const tbl = await owner<{ n: number }[]>`
    SELECT count(*)::int AS n FROM pg_proc WHERE proname = 'claim_escalations'`;
  assert.equal(tbl[0]?.n, 1, 'claim_escalations missing; apply 0008');

  await owner.unsafe(`ALTER ROLE phew_reconciler WITH PASSWORD '${RECON_PW}'`);
  await owner.unsafe(`ALTER ROLE phew_escalator  WITH PASSWORD '${ESC_PW}'`);

  // Park every PRE-EXISTING finding so only this run's findings are due.
  //
  // The table is append-only and shared across suites, so by now it holds
  // hundreds of findings from earlier runs. Without this, a claim with a
  // bounded LIMIT returns somebody else's leftovers and the assertions below
  // fail for a reason that has nothing to do with the lifecycle. Parking uses
  // a deadline INSIDE the 7-day horizon, so it exercises the guard rather
  // than evading it, and it never resolves or suppresses anything.
  await owner`UPDATE reconciliation_findings
                 SET next_escalation_at = now() + interval '6 days'
               WHERE state IN ('OPEN','ACKNOWLEDGED','INVESTIGATING')
                 AND next_escalation_at <= now() + interval '1 day'`;

  reconSql = postgres(urlAs('phew_reconciler', RECON_PW), { max: 4, onnotice: () => {} });
  escSql = postgres(urlAs('phew_escalator', ESC_PW), { max: 4, onnotice: () => {} });
  recon = new PgFindingStore(reconSql);
  esc = new PgEscalationStore(escSql);
  escFindings = new PgFindingStore(escSql);
});

after(async () => {
  await Promise.all([
    reconSql?.end({ timeout: 5 }),
    escSql?.end({ timeout: 5 }),
    owner.end({ timeout: 5 }),
  ]);
});

// ───────────────────────────────── the identities are really the identities ──

describe('the tests run as non-superuser roles, not as the owner', () => {
  it('reconciler is NOSUPERUSER, NOBYPASSRLS, and is who it says', async () => {
    const [r] = await reconSql<{ cur: string; s: boolean; b: boolean }[]>`
      SELECT current_user::text AS cur,
             (SELECT rolsuper FROM pg_roles WHERE rolname = current_user) AS s,
             (SELECT rolbypassrls FROM pg_roles WHERE rolname = current_user) AS b`;
    assert.equal(r!.cur, 'phew_reconciler');
    assert.equal(r!.s, false, 'must not be a superuser');
    assert.equal(r!.b, false, 'must not bypass RLS');
  });

  it('escalator is NOSUPERUSER, NOBYPASSRLS', async () => {
    const [r] = await escSql<{ cur: string; s: boolean; b: boolean }[]>`
      SELECT current_user::text AS cur,
             (SELECT rolsuper FROM pg_roles WHERE rolname = current_user) AS s,
             (SELECT rolbypassrls FROM pg_roles WHERE rolname = current_user) AS b`;
    assert.equal(r!.cur, 'phew_escalator');
    assert.equal(r!.s, false);
    assert.equal(r!.b, false);
  });

  it('the escalator CANNOT create a finding — paging is not authoring', async () => {
    const s = seed();
    await assert.rejects(() => escFindings.record(s), /permission denied/i);
  });

  it('the escalator CANNOT resolve a finding — paging is not closing', async () => {
    // It holds UPDATE on the table, so this is refused by the state machine
    // rather than by a grant: OPEN -> RESOLVED is not a legal transition.
    const s = seed();
    await recon.record(s);
    await assert.rejects(
      () => escSql`UPDATE reconciliation_findings
                      SET state = 'RESOLVED', resolved_at = now(),
                          resolution_evidence = 'x', resolution_authorizer = 'escalator'
                    WHERE finding_key = ${s.key}`,
      /invalid finding transition OPEN -> RESOLVED/,
    );
  });

  it('the escalator cannot suppress a financial finding either', async () => {
    const s = seed();
    await recon.record(s);
    await assert.rejects(
      () => escSql`UPDATE reconciliation_findings
                      SET state = 'SUPPRESSED', suppressed_at = now(),
                          suppression_reason = 'noisy', suppression_authorizer = 'escalator'
                    WHERE finding_key = ${s.key}`,
      /findings_financial_never_suppressed|violates check constraint/i,
    );
  });
});

// ──────────────────────────────────────────── health, not emptiness (§5) ──

describe('a zero-row read is never mistaken for a healthy empty table', () => {
  it('both worker roles see the sentinel and report HEALTHY', async () => {
    const h = await esc.health();
    assert.equal(h.role, 'phew_escalator');
    assert.equal(h.canSelect, true);
    assert.equal(h.seesSentinel, true);
    assert.equal(h.healthy, true);
    assert.match(h.verdict, /^HEALTHY/);
  });

  it('claiming refuses to run when health is broken', async () => {
    // The scenario: the GRANT is present, the RLS policy is not. A raw count
    // returns 0 with no error, which is indistinguishable from "nothing due".
    await owner`DROP POLICY IF EXISTS findings_escalator_read ON reconciliation_findings`;
    try {
      const raw = await escSql<{ n: string }[]>`
        SELECT count(*)::text AS n FROM reconciliation_findings`;
      assert.equal(raw[0]!.n, '0', 'the silent-empty read is the hazard being guarded');

      const h = await esc.health();
      assert.equal(h.seesSentinel, false);
      assert.equal(h.healthy, false);
      assert.match(h.verdict, /BROKEN: sentinel invisible/);

      await assert.rejects(
        () => esc.claim('w-health'),
        (e: Error) => {
          assert.ok(e instanceof FindingsUnreadableError, `wrong type: ${e.name}`);
          assert.match(e.message, /MUST NOT be treated as "no findings"/);
          return true;
        },
      );
    } finally {
      await owner`CREATE POLICY findings_escalator_read ON reconciliation_findings
                    FOR SELECT TO phew_escalator USING (true)`;
    }
    assert.equal((await esc.health()).healthy, true, 'policy restored');
  });

  it('the request-path role is denied outright, not shown zero rows', async () => {
    // A hard error is better than an empty set: it cannot be misread.
    //
    // The password is set here rather than assumed: `test:role` rotates
    // phew_api_login's password to a random value, so a fixed literal made
    // this test pass or fail depending on suite order.
    const API_PW = 'api_probe_pw';
    await owner.unsafe(`ALTER ROLE phew_api_login WITH PASSWORD '${API_PW}'`);
    const api = postgres(urlAs('phew_api_login', API_PW), { max: 1, onnotice: () => {} });
    try {
      await assert.rejects(
        () => api`SELECT count(*) FROM reconciliation_findings`,
        /permission denied/i,
      );
      await assert.rejects(
        () => api`SELECT count(*) FROM findings_overdue`,
        /permission denied/i,
      );
    } finally {
      await api.end({ timeout: 5 });
    }
  });

  it('the sentinel cannot be closed', async () => {
    await assert.rejects(
      () => owner`UPDATE reconciliation_findings
                     SET state = 'SUPPRESSED', suppressed_at = now(),
                         suppression_reason = 'tidy up', suppression_authorizer = 'ops'
                   WHERE finding_key = '__sentinel__'`,
      /sentinel must remain OPEN/,
    );
  });
});

// ────────────────────────────────────── the invariant that blocks silencing ──

describe('an unresolved finding always has a future deadline', () => {
  it('next_escalation_at cannot be nulled while unresolved', async () => {
    const s = seed();
    await recon.record(s);
    await assert.rejects(
      () => owner`UPDATE reconciliation_findings SET next_escalation_at = NULL
                   WHERE finding_key = ${s.key}`,
      /must always have a next_escalation_at/,
    );
  });

  it('next_escalation_at cannot be pushed beyond the 7-day horizon', async () => {
    // "Resolve" by deferring to the year 3000 — refused.
    const s = seed();
    await recon.record(s);
    await assert.rejects(
      () => owner`UPDATE reconciliation_findings
                     SET next_escalation_at = now() + interval '365 days'
                   WHERE finding_key = ${s.key}`,
      /beyond the .* horizon/,
    );
  });

  it('a terminal finding carries no deadline, set automatically', async () => {
    const s = seed({ code: 'OWNER_MISMATCH', severity: 'HIGH', isFinancial: false });
    await recon.record(s);
    await recon.suppress(s.key, 'OPEN', 'cosmetic', 'bob');
    const [r] = await owner<{ n: Date | null }[]>`
      SELECT next_escalation_at AS n FROM reconciliation_findings WHERE finding_key = ${s.key}`;
    assert.equal(r!.n, null);
  });

  it('escalation_count is monotonic', async () => {
    const s = seed();
    await recon.record(s);
    await assert.rejects(
      () => owner`UPDATE reconciliation_findings SET escalation_count = -1
                   WHERE finding_key = ${s.key}`,
      /escalation_count is monotonic|violates check/i,
    );
  });
});

// ──────────────────────────────────────────── multiple escalation cycles ──

describe('multiple escalation cycles', () => {
  it('escalates repeatedly, backing off, and never goes silent', async () => {
    const s = seed();
    await recon.record(s);

    const gaps: number[] = [];
    for (let cycle = 1; cycle <= 3; cycle++) {
      await makeDue(s.key);
      const batch = await esc.claim(`w-cycle`, 60, 500);
      assert.ok(
        batch.some((c) => c.findingKey === s.key),
        `cycle ${cycle}: the finding must be claimable once due`,
      );
      const level = await esc.recordDelivered(s.key, 'w-cycle');
      assert.equal(level, cycle, `cycle ${cycle}: level must advance`);

      const [r] = await owner<{ gap: string; cnt: number; at: Date }[]>`
        SELECT extract(epoch from (next_escalation_at - now()))::text AS gap,
               escalation_count AS cnt, escalated_at AS at
          FROM reconciliation_findings WHERE finding_key = ${s.key}`;
      assert.equal(r!.cnt, cycle, 'lifetime count tracks every escalation');
      assert.ok(r!.at instanceof Date, 'escalated_at is written');
      gaps.push(Number(r!.gap));
    }

    // Back-off: each gap at least as large as the last, and all positive.
    assert.ok(gaps.every((g) => g > 0), `all deadlines in the future: ${gaps}`);
    assert.ok(gaps[1]! > gaps[0]!, `gap grows: ${gaps}`);
    assert.ok(gaps[2]! > gaps[1]!, `gap keeps growing: ${gaps}`);
  });

  it('a finding not yet due is not claimable', async () => {
    const s = seed();
    await recon.record(s);
    const batch = await esc.claim('w-notdue', 60, 500);
    assert.ok(!batch.some((c) => c.findingKey === s.key));
  });
});

// ───────────────────────────────── concurrency, duplicates, crashes ──

describe('concurrent workers and duplicate schedulers', () => {
  it('two workers claiming at once get DISJOINT batches', async () => {
    const keys: string[] = [];
    for (let i = 0; i < 6; i++) {
      const s = seed();
      await recon.record(s);
      await makeDue(s.key);
      keys.push(s.key);
    }

    const [a, b] = await Promise.all([
      esc.claim('w-A', 120, 500),
      esc.claim('w-B', 120, 500),
    ]);
    const setA = new Set(a.map((c) => c.findingKey).filter((k) => keys.includes(k)));
    const setB = new Set(b.map((c) => c.findingKey).filter((k) => keys.includes(k)));
    const overlap = [...setA].filter((k) => setB.has(k));

    assert.deepEqual(overlap, [], 'no finding may be claimed by both workers');
    assert.equal(setA.size + setB.size, keys.length, 'every due finding claimed exactly once');
  });

  it('a duplicate scheduler run claims nothing — no double page', async () => {
    const s = seed();
    await recon.record(s);
    await makeDue(s.key);

    const first = await esc.claim('w-sched', 300, 500);
    assert.ok(first.some((c) => c.findingKey === s.key));

    const second = await esc.claim('w-sched-dup', 300, 500);
    assert.ok(
      !second.some((c) => c.findingKey === s.key),
      'a second scheduler run must not re-claim a leased finding',
    );
  });

  it('a crashed worker loses its lease and the finding is retried', async () => {
    const s = seed();
    await recon.record(s);
    await makeDue(s.key);

    // Worker claims, then "crashes" — never records, never releases.
    const claimed = await esc.claim('w-crash', 300, 500);
    assert.ok(claimed.some((c) => c.findingKey === s.key));

    // Nobody else can take it while the lease is live.
    let retry = await esc.claim('w-rescue', 300, 500);
    assert.ok(!retry.some((c) => c.findingKey === s.key), 'live lease blocks others');

    // Lease expires.
    await owner`UPDATE reconciliation_findings
                   SET escalation_claimed_until = now() - interval '1 second'
                 WHERE finding_key = ${s.key}`;

    retry = await esc.claim('w-rescue', 300, 500);
    assert.ok(
      retry.some((c) => c.findingKey === s.key),
      'an expired lease must make the finding claimable again',
    );
    assert.equal(await esc.recordDelivered(s.key, 'w-rescue'), 1);
  });

  it('a worker without a live lease cannot record an escalation', async () => {
    const s = seed();
    await recon.record(s);
    await makeDue(s.key);
    await esc.claim('w-holder', 300, 500);

    await assert.rejects(
      () => esc.recordDelivered(s.key, 'w-impostor'),
      (e: Error) => {
        assert.ok(e instanceof LeaseLostError, `wrong type: ${e.name}`);
        assert.match(e.message, /does not hold a live lease/);
        return true;
      },
    );
  });

  it('a live lease cannot be stolen by a direct UPDATE', async () => {
    const s = seed();
    await recon.record(s);
    await makeDue(s.key);
    await esc.claim('w-owner-of-lease', 300, 500);

    await assert.rejects(
      () => owner`UPDATE reconciliation_findings
                     SET escalation_claimed_by = 'w-thief',
                         escalation_claimed_until = now() + interval '5 minutes'
                   WHERE finding_key = ${s.key}`,
      /cannot steal it/,
    );
  });
});

// ──────────────────────────── being worked, and reopening ──

describe('findings actively being worked', () => {
  it('acknowledging buys time but does NOT silence', async () => {
    // RES-4's core complaint: 0007 left an acknowledged finding permanently
    // overdue. It must now get a fresh deadline, in the future, bounded.
    const s = seed();
    await recon.record(s);
    await makeDue(s.key);

    let due = await esc.overdue();
    assert.ok(due.some((c) => c.findingKey === s.key), 'overdue before acknowledgement');

    await recon.acknowledge(s.key, 'alice', 'alice');

    due = await esc.overdue();
    assert.ok(
      !due.some((c) => c.findingKey === s.key),
      'an acknowledged finding must not still be overdue',
    );

    const [r] = await owner<{ gap: string }[]>`
      SELECT extract(epoch from (next_escalation_at - now()))::text AS gap
        FROM reconciliation_findings WHERE finding_key = ${s.key}`;
    assert.ok(Number(r!.gap) > 0, 'a future deadline exists');
    assert.ok(Number(r!.gap) < 7 * 24 * 3600, 'and it is inside the horizon');
  });

  it('acknowledging does not erase escalation history', async () => {
    const s = seed();
    await recon.record(s);
    await makeDue(s.key);
    await esc.claim('w-hist', 60, 500);
    await esc.recordDelivered(s.key, 'w-hist');

    await recon.acknowledge(s.key, 'alice', 'alice');
    const [r] = await owner<{ cnt: number; at: Date | null }[]>`
      SELECT escalation_count AS cnt, escalated_at AS at
        FROM reconciliation_findings WHERE finding_key = ${s.key}`;
    assert.equal(r!.cnt, 1, 'the lifetime count survives acknowledgement');
    assert.ok(r!.at instanceof Date, 'and so does escalated_at');
  });

  it('an acknowledged finding still escalates when its new deadline passes', async () => {
    const s = seed();
    await recon.record(s);
    await recon.acknowledge(s.key, 'alice', 'alice');
    await makeDue(s.key);
    const batch = await esc.claim('w-again', 60, 500);
    assert.ok(
      batch.some((c) => c.findingKey === s.key),
      'buying time is not the same as going silent',
    );
  });

  it('reopening resets the level but never the lifetime count', async () => {
    const s = seed({ code: 'STATUS_MISMATCH', severity: 'HIGH', isFinancial: false });
    await recon.record(s);
    await makeDue(s.key);
    await esc.claim('w-reopen', 60, 500);
    await esc.recordDelivered(s.key, 'w-reopen');

    await recon.acknowledge(s.key, 'alice', 'alice');
    await recon.investigate(s.key, 'checked');
    await recon.resolve(s.key, 'audit_log#7', 'bob');

    // Recurrence.
    assert.equal(await recon.record(s), 'OPEN');
    const [r] = await owner<{ lvl: number; cnt: number; gap: string }[]>`
      SELECT escalation_level AS lvl, escalation_count AS cnt,
             extract(epoch from (next_escalation_at - now()))::text AS gap
        FROM reconciliation_findings WHERE finding_key = ${s.key}`;
    assert.equal(r!.lvl, 0, 'a recurrence is a new occurrence, so the ladder restarts');
    assert.equal(r!.cnt, 1, 'but the lifetime count is not erased');
    assert.ok(Number(r!.gap) > 0, 'and it has a fresh future deadline');
  });
});

// ════════════════════════════════════════════════════════════════════════════
// The grant posture of the lifecycle's own functions.
//
// These assert the CATALOG, not behaviour, and that is the point. 0008 §5b made
// `findings_guard` SECURITY DEFINER so its audit write would succeed for a
// non-superuser role — correct and necessary — but PostgreSQL had already
// granted EXECUTE on it to PUBLIC by default, and an ALTER does not revoke
// anything. The result was a PUBLIC-executable definer-rights function.
//
// None of the 24 escalation tests or 28 findings tests could catch it: the
// lifecycle behaves identically whether or not PUBLIC holds EXECUTE. Only
// `scripts/preflight-runtime-credential.mjs` check SDF-02 caught it, and only
// when run as `phew_api_login`. Migration 0009 fixes it and refuses to apply
// if it ever recurs; these two tests make it a test failure as well, because a
// property only one tool checks is a property that stops being checked.
// ════════════════════════════════════════════════════════════════════════════
describe('no SECURITY DEFINER function is executable by PUBLIC', () => {
  it('finds no PUBLIC-executable definer function anywhere in the schema', async () => {
    const rows = await owner<{ sig: string }[]>`
      SELECT p.proname || '(' || pg_get_function_identity_arguments(p.oid) || ')' AS sig
        FROM pg_proc p
        JOIN pg_namespace n ON n.oid = p.pronamespace
       WHERE n.nspname = 'public'
         AND p.prosecdef
         AND has_function_privilege('public', p.oid, 'EXECUTE')
       ORDER BY 1`;
    assert.deepEqual(
      rows.map((r) => r.sig),
      [],
      'a SECURITY DEFINER function executable by PUBLIC is a privilege-escalation ' +
        'surface; REVOKE ALL ... FROM PUBLIC and grant EXECUTE to named roles',
    );
  });

  it('keeps findings_guard both SECURITY DEFINER and attached', async () => {
    // The revoke must not have been achieved by undoing 0008 §5b, and must not
    // have detached the trigger. Either would turn a hardening change into the
    // removal of the invariant it protects.
    const [g] = await owner<{ secdef: boolean; attached: boolean }[]>`
      SELECT p.prosecdef AS secdef,
             EXISTS (SELECT 1 FROM pg_trigger t
                      WHERE t.tgrelid = 'reconciliation_findings'::regclass
                        AND NOT t.tgisinternal
                        AND t.tgfoid = p.oid) AS attached
        FROM pg_proc p
        JOIN pg_namespace n ON n.oid = p.pronamespace
       WHERE n.nspname = 'public' AND p.proname = 'findings_guard'`;
    assert.ok(g, 'findings_guard must exist');
    assert.equal(g!.secdef, true, 'findings_guard must stay SECURITY DEFINER (0008 §5b)');
    assert.equal(g!.attached, true, 'findings_guard must stay attached to the table');
  });
});
