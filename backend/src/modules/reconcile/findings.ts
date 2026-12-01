/**
 * S1-3 — the reconciliation finding lifecycle.
 *
 * F-11 established that a divergence on a D4-protected financial field cannot
 * be auto-repaired. That makes it `ALERT_ONLY`, and an ALERT_ONLY finding with
 * no lifecycle pages on-call on every sweep until a human mutes the alert —
 * at which point the next genuine divergence is muted too. This module is what
 * stops that.
 *
 * ## The rules live in two places on purpose
 *
 * The transition table below is enforced here AND by the `findings_guard`
 * trigger in `drizzle/0007_reconciliation_findings.sql`. Not redundancy for
 * its own sake: the application is not the only thing that can issue an
 * UPDATE, and a control that only exists in the layer an attacker has already
 * compromised is not a control. `findings-db.test.ts` asserts the database
 * refuses what this module refuses.
 *
 * ## One rule is stronger than "authorised"
 *
 * A **financial** finding can never be `SUPPRESSED` — not suppressed with a
 * reason, not suppressed with an authoriser, not at all. Suppression exists
 * for noisy cosmetic findings. A discrepancy about money stays visible until
 * it is formally resolved with evidence. Enforced here, by a CHECK constraint,
 * and by the trigger.
 */

import { CUSTODY_CODES, IMMUTABLE_CODES, type Divergence, type DivergenceCode, type Severity } from './types.ts';

export type FindingState =
  | 'OPEN'
  | 'ACKNOWLEDGED'
  | 'INVESTIGATING'
  | 'RESOLVED'
  | 'SUPPRESSED';

/**
 * Valid transitions. Mirrors `findings_guard()` exactly.
 *
 * Note what is ABSENT: `OPEN -> RESOLVED`. A finding cannot go straight to
 * resolved; it must be acknowledged and investigated first, so that "resolved"
 * always has an owner and a trail behind it. A one-step path from detection to
 * resolved is how a financial discrepancy gets closed by whoever was annoyed
 * by the alert.
 */
export const TRANSITIONS: Readonly<Record<FindingState, readonly FindingState[]>> = {
  OPEN: ['ACKNOWLEDGED', 'SUPPRESSED'],
  ACKNOWLEDGED: ['INVESTIGATING', 'SUPPRESSED'],
  INVESTIGATING: ['RESOLVED', 'SUPPRESSED'],
  // Recurrence reopens, from either terminal state.
  RESOLVED: ['OPEN'],
  SUPPRESSED: ['OPEN'],
};

/** Escalation deadline per severity. Mirrors `record_finding()`. */
export const ESCALATION_MS: Readonly<Record<Severity, number>> = {
  CRITICAL: 15 * 60_000,
  HIGH: 60 * 60_000,
  MEDIUM: 24 * 60 * 60_000,
  LOW: 10 * 24 * 60 * 60_000,
};

/**
 * Above this many affected positions in one sweep, stop the indexer.
 *
 * Carried forward unchanged from `reconciliation-architecture.md` §5.3. A
 * systemic divergence is an indexer defect, and letting it keep writing makes
 * the blast radius grow while the queue is triaged.
 */
export const STOP_INDEXER_THRESHOLD = 10;

export function shouldStopIndexer(affectedPositions: number): boolean {
  return affectedPositions > STOP_INDEXER_THRESHOLD;
}

/**
 * A finding's stable identity.
 *
 * `(position_pda, code, field)` — so the same divergence re-detected on the
 * next sweep updates one row rather than creating another. Without this, a
 * permanently unrepairable position produces one row per sweep forever.
 */
export function findingKey(d: Pick<Divergence, 'positionPda' | 'code' | 'field'>): string {
  return `${d.positionPda}|${d.code}|${d.field ?? ''}`;
}

/**
 * Is this a discrepancy about money?
 *
 * Custody codes (the vault does not back the position) and immutable-field
 * codes (the recorded par or maturity disagrees with the chain). Both are
 * ALERT_ONLY and both are un-suppressible.
 */
export function isFinancialCode(code: DivergenceCode): boolean {
  return CUSTODY_CODES.includes(code) || IMMUTABLE_CODES.includes(code);
}

export class TransitionError extends Error {
  readonly from: FindingState;
  readonly to: FindingState;
  readonly key: string;

  constructor(key: string, from: FindingState, to: FindingState, why: string) {
    super(`S1-3 violation: ${why} (${from} -> ${to} on ${key})`);
    this.name = 'TransitionError';
    this.key = key;
    this.from = from;
    this.to = to;
  }
}

export function canTransition(from: FindingState, to: FindingState): boolean {
  return TRANSITIONS[from].includes(to);
}

/** Fields a transition requires. Mirrors the table's CHECK constraints. */
export interface TransitionFields {
  readonly assignedOwner?: string | null;
  readonly acknowledgedBy?: string | null;
  readonly resolutionEvidence?: string | null;
  readonly resolutionAuthorizer?: string | null;
  readonly suppressionReason?: string | null;
  readonly suppressionAuthorizer?: string | null;
}

/**
 * Validate a transition, including its evidence requirements.
 *
 * Throws rather than returning false: a rejected transition is a programming
 * or authorisation error, not an expected branch, and the caller should not be
 * able to ignore it by forgetting to check a boolean.
 */
export function assertTransition(
  key: string,
  from: FindingState,
  to: FindingState,
  isFinancial: boolean,
  f: TransitionFields = {},
): void {
  if (!canTransition(from, to)) {
    throw new TransitionError(key, from, to, 'invalid transition');
  }

  if (to === 'SUPPRESSED') {
    if (isFinancial) {
      throw new TransitionError(
        key,
        from,
        to,
        'a FINANCIAL finding can never be suppressed; it stays visible until formally resolved',
      );
    }
    if (!f.suppressionReason) {
      throw new TransitionError(key, from, to, 'suppression requires a reason');
    }
    if (!f.suppressionAuthorizer) {
      throw new TransitionError(key, from, to, 'suppression requires an authoriser');
    }
  }

  if (to === 'RESOLVED') {
    if (!f.resolutionEvidence) {
      throw new TransitionError(key, from, to, 'resolution requires evidence');
    }
    if (!f.resolutionAuthorizer) {
      throw new TransitionError(key, from, to, 'resolution requires an authoriser');
    }
  }

  if (to === 'ACKNOWLEDGED') {
    if (!f.assignedOwner) {
      throw new TransitionError(key, from, to, 'acknowledgement requires an assigned owner');
    }
    if (!f.acknowledgedBy) {
      throw new TransitionError(key, from, to, 'acknowledgement requires an acknowledger');
    }
  }
}

/** Is this finding past its escalation deadline? */
export function isOverdue(
  state: FindingState,
  escalationDueAt: Date,
  now: Date,
): boolean {
  if (state === 'RESOLVED' || state === 'SUPPRESSED') return false;
  return now.getTime() > escalationDueAt.getTime();
}

export function escalationDueAt(severity: Severity, detectedAt: Date): Date {
  return new Date(detectedAt.getTime() + ESCALATION_MS[severity]);
}

/**
 * Turn a divergence into the row a detection records.
 *
 * `isFinancial` is derived from the code here and set once. The trigger makes
 * it immutable, because flipping it would be a route around the suppression
 * ban.
 */
export interface FindingSeed {
  readonly key: string;
  readonly positionPda: string;
  readonly asset: string | null;
  readonly code: DivergenceCode;
  readonly field: string | null;
  readonly severity: Severity;
  readonly isFinancial: boolean;
  readonly detail: unknown;
}

export function seedFrom(d: Divergence): FindingSeed {
  return {
    key: findingKey(d),
    positionPda: d.positionPda,
    asset: d.asset ?? null,
    code: d.code,
    field: d.field ?? null,
    severity: d.severity,
    isFinancial: isFinancialCode(d.code),
    detail: {
      chainValue: d.chainValue ?? null,
      indexValue: d.indexValue ?? null,
      detail: d.detail ?? null,
      action: d.action,
    },
  };
}
