/**
 * S1-3 — the finding lifecycle, against a REAL PostgreSQL.
 *
 * `findings.test.ts` proves the application refuses invalid transitions. This
 * file proves the DATABASE refuses them too, which is the half that matters
 * if the application is ever bypassed or compromised. Every assertion here
 * issues SQL directly, with no application validation in the path, so what is
 * being tested is the trigger and the CHECK constraints rather than
 * `assertTransition`.
 *
 * Requires DATABASE_URL with 0000-0007 applied.
 *   npm run test:findings
 */

import { after, before, describe, it } from 'node:test';
import assert from 'node:assert/strict';
import postgres from 'postgres';

import { PgFindingStore, ConcurrentTransitionError } from './findings-store.ts';
import { TransitionError, seedFrom, type FindingSeed } from './findings.ts';
import type { Divergence } from './types.ts';

const URL = process.env.DATABASE_URL;
if (!URL) {
  console.error('DATABASE_URL is not set. These tests require a real Postgres.');
  process.exit(1);
}
const sql = postgres(URL, { max: 4, onnotice: () => {} });
const store = new PgFindingStore(sql);

const RUN = Math.random().toString(36).slice(2, 8);
let seq = 0;
function key(tag: string): string {
  return `P-${RUN}-${++seq}|${tag}|f`;
}

/** A seed with a stable, per-test key. */
function seed(tag: string, over: Partial<FindingSeed> = {}): FindingSeed {
  const k = key(tag);
  return {
    key: k,
    positionPda: k.split('|')[0]!,
    asset: 'A1',
    code: 'VAULT_SHORTFALL',
    field: 'vaultBalance',
    severity: 'CRITICAL',
    isFinancial: true,
    detail: { note: tag },
    ...over,
  };
}

/** Assert a raw SQL statement is refused, and for the right reason. */
async function denied(fn: () => Promise<unknown>, match: RegExp, label: string) {
  try {
    await fn();
  } catch (e) {
    const msg = String((e as Error).message);
    assert.match(msg, match, `${label}: wrong error -> ${msg}`);
    return msg;
  }
  assert.fail(`${label}: statement SUCCEEDED but must be refused`);
}

before(async () => {
  const rows = await sql<{ n: number }[]>`
    SELECT count(*)::int AS n FROM pg_class WHERE relname = 'reconciliation_findings'`;
  assert.equal(rows[0]?.n, 1, 'apply 0007 first');
});

after(async () => {
  await sql.end({ timeout: 5 });
});

// ──────────────────────────────── detection, dedup and recurrence ──

describe('repeated detection updates one row', () => {
  it('first detection inserts OPEN', async () => {
    const s = seed('dedup-a');
    assert.equal(await store.record(s), 'OPEN');
    const f = await store.get(s.key);
    assert.equal(f!.detectionCount, 1);
    assert.equal(f!.reopenCount, 0);
    assert.equal(f!.isFinancial, true);
  });

  it('re-detection bumps the counter and creates NO second row', async () => {
    // The whole point of S1-3: an unrepairable divergence must not produce one
    // row and one page per sweep forever.
    const s = seed('dedup-b');
    await store.record(s);
    await sql`UPDATE reconciliation_findings SET last_detected_at = now() - interval '1 minute'
               WHERE finding_key = ${s.key}`;
    await store.record(s);
    await sql`UPDATE reconciliation_findings SET last_detected_at = now() - interval '1 minute'
               WHERE finding_key = ${s.key}`;
    await store.record(s);

    const counted = await sql<{ n: number }[]>`
      SELECT count(*)::int AS n FROM reconciliation_findings WHERE finding_key = ${s.key}`;
    assert.equal(counted[0]?.n, 1, 'exactly one row per finding identity');
    const f = await store.get(s.key);
    assert.equal(f!.detectionCount, 3);
  });

  it('re-detection does NOT reset an acknowledged finding to OPEN', async () => {
    const s = seed('dedup-c');
    await store.record(s);
    await store.acknowledge(s.key, 'alice', 'alice');
    await sql`UPDATE reconciliation_findings SET last_detected_at = now() - interval '1 minute'
               WHERE finding_key = ${s.key}`;
    assert.equal(await store.record(s), 'ACKNOWLEDGED', 'state must survive re-detection');
  });

  it('a unique violation is impossible by construction', async () => {
    const s = seed('dedup-d');
    await store.record(s);
    await denied(
      // next_escalation_at is supplied deliberately: 0008 added a BEFORE
      // INSERT guard that rejects an unresolved finding with a NULL deadline,
      // and it fires BEFORE the unique constraint. Without this the test
      // would pass for the wrong reason and stop proving anything about
      // uniqueness.
      () => sql`INSERT INTO reconciliation_findings
                  (finding_key, position_pda, code, severity, is_financial,
                   escalation_due_at, next_escalation_at)
                VALUES (${s.key}, 'P', 'X', 'LOW', false,
                        now(), now() + interval '1 day')`,
      /duplicate key|unique/i,
      'a second row for one finding_key',
    );
  });
});

describe('recurrence after resolution reopens', () => {
  it('RESOLVED -> detected again -> OPEN, with reopen_count incremented', async () => {
    const s = seed('reopen-a');
    await store.record(s);
    await store.acknowledge(s.key, 'alice', 'alice');
    await store.investigate(s.key, 'checked the vault');
    await store.resolve(s.key, 'audit_log#1; reconciled clean', 'bob');

    let f = await store.get(s.key);
    assert.equal(f!.state, 'RESOLVED');
    assert.equal(f!.reopenCount, 0);

    // The divergence comes back. A fix that did not hold is worse than one
    // never attempted, so this must not be silently ignored.
    assert.equal(await store.record(s), 'OPEN');
    f = await store.get(s.key);
    assert.equal(f!.state, 'OPEN');
    assert.equal(f!.reopenCount, 1);
    assert.equal(f!.resolutionEvidence, null, 'stale resolution must be cleared');
    assert.equal(f!.resolutionAuthorizer, null);
  });

  it('a suppressed non-financial finding also reopens', async () => {
    const s = seed('reopen-b', { code: 'OWNER_MISMATCH', severity: 'HIGH', isFinancial: false });
    await store.record(s);
    await store.suppress(s.key, 'OPEN', 'known upstream display lag', 'bob');
    assert.equal((await store.get(s.key))!.state, 'SUPPRESSED');

    assert.equal(await store.record(s), 'OPEN');
    const f = await store.get(s.key);
    assert.equal(f!.reopenCount, 1);
    assert.equal(f!.suppressionReason, null, 'stale suppression must be cleared');
  });
});

// ─────────────────────────────── the database enforces the transitions ──

describe('the DATABASE refuses invalid transitions, not just the application', () => {
  it('refuses OPEN -> RESOLVED via raw SQL', async () => {
    // No application validation in this path at all.
    const s = seed('raw-a');
    await store.record(s);
    await denied(
      () => sql`UPDATE reconciliation_findings
                   SET state = 'RESOLVED', resolved_at = now(),
                       resolution_evidence = 'x', resolution_authorizer = 'y'
                 WHERE finding_key = ${s.key}`,
      /invalid finding transition OPEN -> RESOLVED/,
      'OPEN -> RESOLVED by raw SQL',
    );
  });

  it('refuses RESOLVED -> ACKNOWLEDGED via raw SQL', async () => {
    const s = seed('raw-b');
    await store.record(s);
    await store.acknowledge(s.key, 'alice', 'alice');
    await store.investigate(s.key, 'n');
    await store.resolve(s.key, 'e', 'bob');
    await denied(
      () => sql`UPDATE reconciliation_findings
                   SET state = 'ACKNOWLEDGED', assigned_owner = 'alice', acknowledged_at = now()
                 WHERE finding_key = ${s.key}`,
      /invalid finding transition RESOLVED -> ACKNOWLEDGED/,
      'RESOLVED -> ACKNOWLEDGED',
    );
  });

  it('refuses RESOLVED without evidence, by CHECK constraint', async () => {
    const s = seed('raw-c');
    await store.record(s);
    await store.acknowledge(s.key, 'alice', 'alice');
    await store.investigate(s.key, 'n');
    await denied(
      () => sql`UPDATE reconciliation_findings SET state = 'RESOLVED'
                 WHERE finding_key = ${s.key}`,
      /findings_resolved_needs_evidence|violates check constraint/i,
      'RESOLVED with no evidence',
    );
  });

  it('refuses ACKNOWLEDGED with no owner, by CHECK constraint', async () => {
    const s = seed('raw-d');
    await store.record(s);
    await denied(
      () => sql`UPDATE reconciliation_findings SET state = 'ACKNOWLEDGED'
                 WHERE finding_key = ${s.key}`,
      /findings_ack_needs_owner|violates check constraint/i,
      'ACKNOWLEDGED with no owner',
    );
  });
});

// ─────────────────── the financial suppression ban, in the database ──

describe('a financial finding cannot be suppressed, even by raw SQL', () => {
  it('the CHECK constraint refuses it with a full reason and authoriser', async () => {
    // This is the control that matters: an operator with database access, a
    // reason and an authoriser still cannot silence a money discrepancy.
    const s = seed('fin-a');
    await store.record(s);
    await denied(
      () => sql`UPDATE reconciliation_findings
                   SET state = 'SUPPRESSED', suppressed_at = now(),
                       suppression_reason = 'too noisy',
                       suppression_authorizer = 'operator'
                 WHERE finding_key = ${s.key}`,
      /findings_financial_never_suppressed|violates check constraint/i,
      'suppressing a financial finding',
    );
    assert.equal((await store.get(s.key))!.state, 'OPEN', 'it stays visible');
  });

  it('the application refuses it before any SQL is issued', async () => {
    const s = seed('fin-b');
    await store.record(s);
    await assert.rejects(
      () => store.suppress(s.key, 'OPEN', 'too noisy', 'operator'),
      (e: Error) => {
        assert.ok(e instanceof TransitionError, `wrong type: ${e.name}`);
        assert.match(e.message, /FINANCIAL finding can never be suppressed/);
        return true;
      },
    );
  });

  it('is_financial cannot be flipped to route around the ban', async () => {
    // Without this, "suppress a financial finding" becomes two statements.
    const s = seed('fin-c');
    await store.record(s);
    await denied(
      () => sql`UPDATE reconciliation_findings SET is_financial = false
                 WHERE finding_key = ${s.key}`,
      /is_financial is immutable/,
      'flipping is_financial',
    );
  });

  it('a non-financial finding CAN be suppressed, so the ban is specific', async () => {
    const s = seed('fin-d', { code: 'STALE_PROJECTION', severity: 'LOW', isFinancial: false });
    await store.record(s);
    const f = await store.suppress(s.key, 'OPEN', 'cosmetic lag', 'bob');
    assert.equal(f.state, 'SUPPRESSED');
  });
});

// ───────────────────────────────────────── immutability and audit trail ──

describe('history cannot be erased', () => {
  it('findings cannot be DELETEd', async () => {
    const s = seed('imm-a');
    await store.record(s);
    await denied(
      () => sql`DELETE FROM reconciliation_findings WHERE finding_key = ${s.key}`,
      /append-only/,
      'deleting a finding',
    );
  });

  it('finding_key and first_detected_at are immutable', async () => {
    const s = seed('imm-b');
    await store.record(s);
    await denied(
      () => sql`UPDATE reconciliation_findings SET finding_key = 'other'
                 WHERE finding_key = ${s.key}`,
      /finding_key is immutable/,
      'rewriting the identity',
    );
    await denied(
      () => sql`UPDATE reconciliation_findings SET first_detected_at = now()
                 WHERE finding_key = ${s.key}`,
      /first_detected_at is immutable/,
      'rewriting the first detection time',
    );
  });

  it('detection_count is monotonic', async () => {
    const s = seed('imm-c');
    await store.record(s);
    await denied(
      () => sql`UPDATE reconciliation_findings SET detection_count = 0
                 WHERE finding_key = ${s.key}`,
      /detection_count is monotonic/,
      'lowering the detection count',
    );
  });

  it('every transition is written to the append-only audit ledger', async () => {
    const s = seed('audit-a');
    await store.record(s);
    await store.acknowledge(s.key, 'alice', 'alice');
    await store.investigate(s.key, 'looked at the vault');
    await store.resolve(s.key, 'audit_log#9; clean sweep', 'bob');

    const trail = await store.auditTrail(s.key);
    assert.equal(trail.length, 3, 'three transitions, three ledger rows');
    // Newest first.
    assert.equal((trail[0]!.after as { state: string }).state, 'RESOLVED');
    assert.equal((trail[0]!.before as { state: string }).state, 'INVESTIGATING');
    assert.equal(trail[0]!.actor, 'bob', 'the authoriser is recorded, not "reconciler"');
    assert.equal((trail[2]!.after as { state: string }).state, 'ACKNOWLEDGED');
  });

  it('suppression is recorded in the ledger rather than hidden', async () => {
    const s = seed('audit-b', { code: 'OWNER_MISMATCH', severity: 'HIGH', isFinancial: false });
    await store.record(s);
    await store.suppress(s.key, 'OPEN', 'upstream display lag, ticket OPS-12', 'bob');
    const trail = await store.auditTrail(s.key);
    assert.equal(trail.length, 1);
    const after = trail[0]!.after as { state: string; reason: string };
    assert.equal(after.state, 'SUPPRESSED');
    assert.match(after.reason, /OPS-12/, 'the reason is preserved as evidence');
  });
});

// ───────────────────────────────────────────── concurrency and rollback ──

describe('concurrent transitions cannot both succeed', () => {
  it('the second acknowledgement is a conflict, not a clobber', async () => {
    const s = seed('conc-a');
    await store.record(s);

    const [a, b] = await Promise.allSettled([
      store.acknowledge(s.key, 'alice', 'alice'),
      store.acknowledge(s.key, 'carol', 'carol'),
    ]);
    const fulfilled = [a, b].filter((r) => r.status === 'fulfilled');
    const rejected = [a, b].filter((r) => r.status === 'rejected');
    assert.equal(fulfilled.length, 1, 'exactly one must succeed');
    assert.equal(rejected.length, 1);
    assert.ok(
      (rejected[0] as PromiseRejectedResult).reason instanceof ConcurrentTransitionError ||
        /invalid finding transition/.test(String((rejected[0] as PromiseRejectedResult).reason)),
      `unexpected rejection: ${(rejected[0] as PromiseRejectedResult).reason}`,
    );

    const f = await store.get(s.key);
    assert.equal(f!.state, 'ACKNOWLEDGED');
    assert.ok(['alice', 'carol'].includes(f!.assignedOwner!), 'one owner, not a mixture');
  });

  it('a transition from the wrong expected state is refused', async () => {
    const s = seed('conc-b');
    await store.record(s);
    await store.acknowledge(s.key, 'alice', 'alice');
    // Try to acknowledge again: the store expects OPEN and finds ACKNOWLEDGED.
    await assert.rejects(
      () => store.acknowledge(s.key, 'carol', 'carol'),
      (e: Error) => e instanceof ConcurrentTransitionError,
    );
  });

  it('a failed transition rolls back and leaves no partial state', async () => {
    const s = seed('conc-c');
    await store.record(s);
    const before = await store.get(s.key);

    // A transaction that transitions and then fails must leave nothing.
    await assert.rejects(
      () =>
        sql.begin(async (tx) => {
          await tx`UPDATE reconciliation_findings
                      SET state = 'ACKNOWLEDGED', assigned_owner = 'alice',
                          acknowledged_by = 'alice', acknowledged_at = now()
                    WHERE finding_key = ${s.key}`;
          throw new Error('deliberate rollback');
        }),
      /deliberate rollback/,
    );

    const afterRow = await store.get(s.key);
    assert.equal(afterRow!.state, before!.state, 'state must be unchanged');
    assert.equal(afterRow!.assignedOwner, null);
    // And the audit row written by the trigger rolled back with it.
    assert.equal((await store.auditTrail(s.key)).length, 0, 'no orphan ledger row');
  });
});

// ──────────────────────────────────────────────────────────── escalation ──

describe('escalation', () => {
  it('an overdue unresolved finding is listed', async () => {
    const s = seed('esc-a');
    await store.record(s);
    await sql`UPDATE reconciliation_findings
                 SET escalation_due_at = now() - interval '5 minutes'
               WHERE finding_key = ${s.key}`;
    const overdue = await store.overdue();
    assert.ok(overdue.some((f) => f.findingKey === s.key), 'must appear in the overdue list');
  });

  it('a resolved finding is never overdue, however old', async () => {
    const s = seed('esc-b');
    await store.record(s);
    await store.acknowledge(s.key, 'alice', 'alice');
    await store.investigate(s.key, 'n');
    await store.resolve(s.key, 'e', 'bob');
    await sql`UPDATE reconciliation_findings
                 SET escalation_due_at = now() - interval '100 days'
               WHERE finding_key = ${s.key}`;
    const overdue = await store.overdue();
    assert.ok(!overdue.some((f) => f.findingKey === s.key));
  });

  it('a CRITICAL finding gets a 15-minute deadline', async () => {
    const s = seed('esc-c');
    await store.record(s);
    const f = await store.get(s.key);
    const delta = f!.escalationDueAt.getTime() - f!.firstDetectedAt.getTime();
    // Allow a second of clock slack between the two now() reads.
    assert.ok(Math.abs(delta - 15 * 60_000) < 2_000, `expected ~15min, got ${delta}ms`);
  });

  it('unresolved financial findings remain listable until formally resolved', async () => {
    const s = seed('esc-d');
    await store.record(s);
    const open = await store.openFinancial();
    assert.ok(open.some((f) => f.findingKey === s.key));
  });
});

// ─────────────────────────────────────────────── seeding from divergences ──

describe('seeding from a real divergence', () => {
  it('a custody divergence becomes a financial finding', async () => {
    const d: Divergence = {
      code: 'VAULT_SHORTFALL',
      severity: 'CRITICAL',
      action: 'ALERT_ONLY',
      positionPda: `P-${RUN}-seed`,
      asset: 'A1',
      field: 'vaultBalance',
      chainValue: '40000',
      indexValue: '100000',
    };
    const s = seedFrom(d);
    assert.equal(await store.record(s), 'OPEN');
    const f = await store.get(s.key);
    assert.equal(f!.isFinancial, true);
    assert.equal(f!.severity, 'CRITICAL');
    // And it cannot be suppressed.
    await assert.rejects(() => store.suppress(s.key, 'OPEN', 'r', 'a'), TransitionError);
  });

  it('a stale-projection divergence becomes a suppressible finding', async () => {
    const d: Divergence = {
      code: 'STALE_PROJECTION',
      severity: 'LOW',
      action: 'REPAIR_INDEX',
      positionPda: `P-${RUN}-seed2`,
      field: 'storedStatus',
    };
    const s = seedFrom(d);
    await store.record(s);
    assert.equal(s.isFinancial, false);
    const f = await store.suppress(s.key, 'OPEN', 'expected lag', 'bob');
    assert.equal(f.state, 'SUPPRESSED');
  });
});
