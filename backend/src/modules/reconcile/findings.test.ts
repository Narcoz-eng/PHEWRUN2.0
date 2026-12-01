/**
 * S1-3 — the finding lifecycle, pure layer.
 *
 * `findings-db.test.ts` asserts the DATABASE refuses what this module refuses.
 * Both exist because the application is not the only thing that can issue an
 * UPDATE, and a rule enforced only in the layer an attacker has already
 * compromised is not a rule.
 */

import { describe, it } from 'node:test';
import assert from 'node:assert/strict';

import {
  ESCALATION_MS,
  STOP_INDEXER_THRESHOLD,
  TRANSITIONS,
  TransitionError,
  assertTransition,
  canTransition,
  escalationDueAt,
  findingKey,
  isFinancialCode,
  isOverdue,
  seedFrom,
  shouldStopIndexer,
  type FindingState,
} from './findings.ts';
import { CUSTODY_CODES, IMMUTABLE_CODES, type Divergence } from './types.ts';

const ALL: FindingState[] = ['OPEN', 'ACKNOWLEDGED', 'INVESTIGATING', 'RESOLVED', 'SUPPRESSED'];

const ack = { assignedOwner: 'alice', acknowledgedBy: 'alice' };
const res = { resolutionEvidence: 'audit_log#123, reconciled clean', resolutionAuthorizer: 'bob' };
const sup = { suppressionReason: 'cosmetic, known upstream', suppressionAuthorizer: 'bob' };

// ─────────────────────────────────────────────────────── the transition table ──

describe('valid transitions', () => {
  it('follows the documented lifecycle', () => {
    assert.deepEqual(TRANSITIONS.OPEN, ['ACKNOWLEDGED', 'SUPPRESSED']);
    assert.deepEqual(TRANSITIONS.ACKNOWLEDGED, ['INVESTIGATING', 'SUPPRESSED']);
    assert.deepEqual(TRANSITIONS.INVESTIGATING, ['RESOLVED', 'SUPPRESSED']);
    assert.deepEqual(TRANSITIONS.RESOLVED, ['OPEN']);
    assert.deepEqual(TRANSITIONS.SUPPRESSED, ['OPEN']);
  });

  it('refuses OPEN -> RESOLVED, so resolution always has an owner behind it', () => {
    // The shortcut that would let whoever was annoyed by the alert close it.
    assert.equal(canTransition('OPEN', 'RESOLVED'), false);
    assert.throws(
      () => assertTransition('k', 'OPEN', 'RESOLVED', false, res),
      (e: Error) => e instanceof TransitionError && /invalid transition/.test(e.message),
    );
  });

  it('refuses every transition not in the table', () => {
    let refused = 0;
    for (const from of ALL) {
      for (const to of ALL) {
        if (from === to) continue;
        if (TRANSITIONS[from].includes(to)) continue;
        assert.equal(canTransition(from, to), false, `${from} -> ${to} must be invalid`);
        refused++;
      }
    }
    // 5 states -> 20 ordered pairs excluding self-transitions. 8 are valid
    // (2+2+2+1+1), so exactly 12 must be refused.
    const valid = Object.values(TRANSITIONS).reduce((n, t) => n + t.length, 0);
    assert.equal(valid, 8, 'the table should declare 8 valid transitions');
    assert.equal(refused, 20 - valid);
  });

  it('allows the full happy path', () => {
    assertTransition('k', 'OPEN', 'ACKNOWLEDGED', true, ack);
    assertTransition('k', 'ACKNOWLEDGED', 'INVESTIGATING', true, {});
    assertTransition('k', 'INVESTIGATING', 'RESOLVED', true, res);
  });

  it('allows reopening from both terminal states', () => {
    assertTransition('k', 'RESOLVED', 'OPEN', true, {});
    assertTransition('k', 'SUPPRESSED', 'OPEN', false, {});
  });
});

// ───────────────────────────────────── the financial suppression ban ──

describe('a financial finding can never be suppressed', () => {
  it('refuses suppression even WITH a reason and an authoriser', () => {
    // Not "suppression requires authorisation" — forbidden outright. A
    // discrepancy about money stays visible until formally resolved.
    for (const from of ['OPEN', 'ACKNOWLEDGED', 'INVESTIGATING'] as const) {
      assert.throws(
        () => assertTransition('k', from, 'SUPPRESSED', true, sup),
        (e: Error) =>
          e instanceof TransitionError &&
          /FINANCIAL finding can never be suppressed/.test(e.message),
        `${from} -> SUPPRESSED must be refused for a financial finding`,
      );
    }
  });

  it('allows suppression of a non-financial finding, with a reason and an authoriser', () => {
    assertTransition('k', 'OPEN', 'SUPPRESSED', false, sup);
  });

  it('refuses suppression without a reason', () => {
    assert.throws(
      () => assertTransition('k', 'OPEN', 'SUPPRESSED', false, { suppressionAuthorizer: 'bob' }),
      /suppression requires a reason/,
    );
  });

  it('refuses suppression without an authoriser', () => {
    assert.throws(
      () => assertTransition('k', 'OPEN', 'SUPPRESSED', false, { suppressionReason: 'noisy' }),
      /suppression requires an authoriser/,
    );
  });

  it('classifies every custody and immutable code as financial', () => {
    for (const c of [...CUSTODY_CODES, ...IMMUTABLE_CODES]) {
      assert.equal(isFinancialCode(c), true, `${c} must be financial`);
    }
    // And a display-only code is not.
    assert.equal(isFinancialCode('STALE_PROJECTION'), false);
    assert.equal(isFinancialCode('OWNER_MISMATCH'), false);
  });
});

// ─────────────────────────────────── resolution and acknowledgement ──

describe('resolution requires evidence and an authoriser', () => {
  it('refuses resolution without evidence', () => {
    assert.throws(
      () => assertTransition('k', 'INVESTIGATING', 'RESOLVED', true, { resolutionAuthorizer: 'bob' }),
      /resolution requires evidence/,
    );
  });

  it('refuses resolution without an authoriser', () => {
    assert.throws(
      () => assertTransition('k', 'INVESTIGATING', 'RESOLVED', true, { resolutionEvidence: 'x' }),
      /resolution requires an authoriser/,
    );
  });

  it('refuses acknowledgement with no owner — the missing-owner case', () => {
    assert.throws(
      () => assertTransition('k', 'OPEN', 'ACKNOWLEDGED', true, { acknowledgedBy: 'alice' }),
      /requires an assigned owner/,
    );
  });

  it('refuses acknowledgement with no acknowledger', () => {
    assert.throws(
      () => assertTransition('k', 'OPEN', 'ACKNOWLEDGED', true, { assignedOwner: 'alice' }),
      /requires an acknowledger/,
    );
  });
});

// ─────────────────────────────────────────────────── identity and dedup ──

describe('finding identity', () => {
  it('is stable across detections of the same divergence', () => {
    const d = { positionPda: 'P1', code: 'VAULT_SHORTFALL' as const, field: 'vaultBalance' };
    assert.equal(findingKey(d), findingKey({ ...d }));
    assert.equal(findingKey(d), 'P1|VAULT_SHORTFALL|vaultBalance');
  });

  it('distinguishes different fields on one position', () => {
    // Otherwise a par mismatch and a maturity mismatch would collapse into one
    // finding and resolving either would appear to resolve both.
    const a = findingKey({ positionPda: 'P1', code: 'TERMS_MISMATCH', field: 'unlockTs' });
    const b = findingKey({ positionPda: 'P1', code: 'TERMS_MISMATCH', field: 'createdTs' });
    assert.notEqual(a, b);
  });

  it('distinguishes the same code on different positions', () => {
    assert.notEqual(
      findingKey({ positionPda: 'P1', code: 'VAULT_SHORTFALL' }),
      findingKey({ positionPda: 'P2', code: 'VAULT_SHORTFALL' }),
    );
  });

  it('seeds a financial finding from a custody divergence', () => {
    const d: Divergence = {
      code: 'VAULT_SHORTFALL',
      severity: 'CRITICAL',
      action: 'ALERT_ONLY',
      positionPda: 'P1',
      asset: 'A1',
      field: 'vaultBalance',
      chainValue: '40000',
      indexValue: '100000',
      detail: 'shortfall 60000',
    };
    const s = seedFrom(d);
    assert.equal(s.key, 'P1|VAULT_SHORTFALL|vaultBalance');
    assert.equal(s.isFinancial, true);
    assert.equal(s.severity, 'CRITICAL');
    assert.deepEqual(s.detail, {
      chainValue: '40000',
      indexValue: '100000',
      detail: 'shortfall 60000',
      action: 'ALERT_ONLY',
    });
  });
});

// ─────────────────────────────────────────────────────────── escalation ──

describe('escalation deadlines', () => {
  it('is tighter for higher severity', () => {
    assert.ok(ESCALATION_MS.CRITICAL < ESCALATION_MS.HIGH);
    assert.ok(ESCALATION_MS.HIGH < ESCALATION_MS.MEDIUM);
    assert.ok(ESCALATION_MS.MEDIUM < ESCALATION_MS.LOW);
    assert.equal(ESCALATION_MS.CRITICAL, 15 * 60_000);
  });

  it('computes the deadline from detection time', () => {
    const t = new Date('2026-12-01T12:00:00Z');
    assert.equal(escalationDueAt('CRITICAL', t).toISOString(), '2026-12-01T12:15:00.000Z');
  });

  it('an unresolved finding past its deadline is overdue', () => {
    const due = new Date('2026-12-01T12:15:00Z');
    assert.equal(isOverdue('OPEN', due, new Date('2026-12-01T12:16:00Z')), true);
    assert.equal(isOverdue('ACKNOWLEDGED', due, new Date('2026-12-01T12:16:00Z')), true);
    assert.equal(isOverdue('INVESTIGATING', due, new Date('2026-12-01T12:16:00Z')), true);
  });

  it('is not overdue before the deadline', () => {
    const due = new Date('2026-12-01T12:15:00Z');
    assert.equal(isOverdue('OPEN', due, new Date('2026-12-01T12:14:59Z')), false);
  });

  it('a resolved or suppressed finding is never overdue', () => {
    const due = new Date('2026-01-01T00:00:00Z'); // long past
    const now = new Date('2026-12-01T12:00:00Z');
    assert.equal(isOverdue('RESOLVED', due, now), false);
    assert.equal(isOverdue('SUPPRESSED', due, now), false);
  });
});

// ──────────────────────────────────────────── the stop-indexer threshold ──

describe('stop-indexer threshold is unchanged', () => {
  it('stops above 10 affected positions in one run', () => {
    assert.equal(STOP_INDEXER_THRESHOLD, 10);
    assert.equal(shouldStopIndexer(10), false, 'exactly 10 is not "above 10"');
    assert.equal(shouldStopIndexer(11), true);
    assert.equal(shouldStopIndexer(0), false);
  });

  it('a systemic divergence stops the writer rather than growing the blast radius', () => {
    // Carried forward from reconciliation-architecture.md §5.3 verbatim; this
    // test exists so a refactor cannot quietly raise or drop the rule.
    assert.equal(shouldStopIndexer(50), true);
  });
});
