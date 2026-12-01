/**
 * Postgres store for the S1-3 finding lifecycle.
 *
 * Every mutation is guarded on the **expected current state**, so two
 * concurrent transitions cannot both succeed: the second matches zero rows and
 * is reported as a conflict rather than silently overwriting. That is the same
 * optimistic-concurrency discipline the reconciler's repair path uses with
 * `updated_slot`, for the same reason.
 *
 * Runs under the reconciler/indexer credential, not `phew_api_login` and not
 * the owner. See O-2g — that credential does not exist yet.
 */

import type postgres from 'postgres';

import {
  assertTransition,
  type FindingSeed,
  type FindingState,
  type TransitionFields,
} from './findings.ts';
import type { Severity } from './types.ts';

export class ConcurrentTransitionError extends Error {
  readonly key: string;
  constructor(key: string, expected: FindingState) {
    super(
      `S1-3 conflict: ${key} was not in state ${expected} when the transition was applied; ` +
        'another actor changed it first',
    );
    this.name = 'ConcurrentTransitionError';
    this.key = key;
  }
}

export interface FindingRow {
  readonly findingKey: string;
  readonly positionPda: string;
  readonly code: string;
  readonly field: string | null;
  readonly severity: Severity;
  readonly isFinancial: boolean;
  readonly state: FindingState;
  readonly firstDetectedAt: Date;
  readonly lastDetectedAt: Date;
  readonly detectionCount: number;
  readonly reopenCount: number;
  readonly escalationDueAt: Date;
  readonly assignedOwner: string | null;
  readonly resolutionEvidence: string | null;
  readonly resolutionAuthorizer: string | null;
  readonly suppressionReason: string | null;
  readonly suppressionAuthorizer: string | null;
}

interface RawRow {
  finding_key: string;
  position_pda: string;
  code: string;
  field: string | null;
  severity: Severity;
  is_financial: boolean;
  state: FindingState;
  first_detected_at: Date;
  last_detected_at: Date;
  detection_count: number;
  reopen_count: number;
  escalation_due_at: Date;
  assigned_owner: string | null;
  resolution_evidence: string | null;
  resolution_authorizer: string | null;
  suppression_reason: string | null;
  suppression_authorizer: string | null;
}

const COLS = `finding_key, position_pda, code, field, severity, is_financial, state,
              first_detected_at, last_detected_at, detection_count, reopen_count,
              escalation_due_at, assigned_owner, resolution_evidence,
              resolution_authorizer, suppression_reason, suppression_authorizer`;

function map(r: RawRow): FindingRow {
  return {
    findingKey: r.finding_key,
    positionPda: r.position_pda,
    code: r.code,
    field: r.field,
    severity: r.severity,
    isFinancial: r.is_financial,
    state: r.state,
    firstDetectedAt: r.first_detected_at,
    lastDetectedAt: r.last_detected_at,
    detectionCount: Number(r.detection_count),
    reopenCount: Number(r.reopen_count),
    escalationDueAt: r.escalation_due_at,
    assignedOwner: r.assigned_owner,
    resolutionEvidence: r.resolution_evidence,
    resolutionAuthorizer: r.resolution_authorizer,
    suppressionReason: r.suppression_reason,
    suppressionAuthorizer: r.suppression_authorizer,
  };
}

export class PgFindingStore {
  readonly #sql: postgres.Sql;

  constructor(sql: postgres.Sql) {
    this.#sql = sql;
  }

  /**
   * Record one detection.
   *
   * Idempotent in effect: the first detection inserts, every later one bumps
   * `detection_count` and `last_detected_at` on the SAME row. A divergence
   * that recurs after RESOLVED or SUPPRESSED is reopened by `record_finding`,
   * which is the only case where detection changes state.
   */
  async record(seed: FindingSeed): Promise<FindingState> {
    const [row] = await this.#sql<{ record_finding: FindingState }[]>`
      SELECT record_finding(
        ${seed.key}, ${seed.positionPda}, ${seed.asset}, ${seed.code},
        ${seed.field}, ${seed.severity}, ${seed.isFinancial},
        ${this.#sql.json(JSON.parse(JSON.stringify(seed.detail)))}
      )`;
    return row!.record_finding;
  }

  async get(key: string): Promise<FindingRow | null> {
    const rows = await this.#sql<RawRow[]>`
      SELECT ${this.#sql.unsafe(COLS)} FROM reconciliation_findings
       WHERE finding_key = ${key}`;
    return rows[0] ? map(rows[0]) : null;
  }

  /** Findings past their escalation deadline and still unresolved. */
  async overdue(): Promise<FindingRow[]> {
    const rows = await this.#sql<RawRow[]>`
      SELECT ${this.#sql.unsafe(COLS)} FROM reconciliation_findings
       WHERE state IN ('OPEN', 'ACKNOWLEDGED', 'INVESTIGATING')
         AND now() > escalation_due_at
       ORDER BY severity, escalation_due_at`;
    return rows.map(map);
  }

  /** Unresolved financial findings. These can never be suppressed away. */
  async openFinancial(): Promise<FindingRow[]> {
    const rows = await this.#sql<RawRow[]>`
      SELECT ${this.#sql.unsafe(COLS)} FROM reconciliation_findings
       WHERE is_financial AND state <> 'RESOLVED'
       ORDER BY first_detected_at`;
    return rows.map(map);
  }

  // ───────────────────────────────────────────────────────── transitions ──

  /**
   * Apply a state transition.
   *
   * Validated here by `assertTransition` and again by the database trigger.
   * Guarded on `expected` so a concurrent change makes this a conflict rather
   * than a clobber.
   */
  async #transition(
    key: string,
    expected: FindingState,
    to: FindingState,
    fields: TransitionFields,
    set: (sql: postgres.Sql) => postgres.PendingQuery<RawRow[]>,
  ): Promise<FindingRow> {
    const current = await this.get(key);
    if (!current) throw new Error(`S1-3: unknown finding ${key}`);
    if (current.state !== expected) {
      throw new ConcurrentTransitionError(key, expected);
    }

    // Application-layer validation. The trigger repeats it.
    assertTransition(key, current.state, to, current.isFinancial, fields);

    const rows = await set(this.#sql);
    if (rows.length !== 1) throw new ConcurrentTransitionError(key, expected);
    return map(rows[0]!);
  }

  async acknowledge(
    key: string,
    assignedOwner: string,
    acknowledgedBy: string,
  ): Promise<FindingRow> {
    return this.#transition(
      key,
      'OPEN',
      'ACKNOWLEDGED',
      { assignedOwner, acknowledgedBy },
      (sql) => sql<RawRow[]>`
        UPDATE reconciliation_findings
           SET state = 'ACKNOWLEDGED',
               assigned_owner = ${assignedOwner},
               acknowledged_by = ${acknowledgedBy},
               acknowledged_at = now()
         WHERE finding_key = ${key} AND state = 'OPEN'
        RETURNING ${sql.unsafe(COLS)}`,
    );
  }

  async investigate(key: string, notes: string): Promise<FindingRow> {
    return this.#transition(
      key,
      'ACKNOWLEDGED',
      'INVESTIGATING',
      {},
      (sql) => sql<RawRow[]>`
        UPDATE reconciliation_findings
           SET state = 'INVESTIGATING',
               investigation_notes = ${notes}
         WHERE finding_key = ${key} AND state = 'ACKNOWLEDGED'
        RETURNING ${sql.unsafe(COLS)}`,
    );
  }

  /** Resolution requires evidence AND an authoriser. Both enforced three times. */
  async resolve(
    key: string,
    resolutionEvidence: string,
    resolutionAuthorizer: string,
  ): Promise<FindingRow> {
    return this.#transition(
      key,
      'INVESTIGATING',
      'RESOLVED',
      { resolutionEvidence, resolutionAuthorizer },
      (sql) => sql<RawRow[]>`
        UPDATE reconciliation_findings
           SET state = 'RESOLVED',
               resolution_evidence = ${resolutionEvidence},
               resolution_authorizer = ${resolutionAuthorizer},
               resolved_at = now()
         WHERE finding_key = ${key} AND state = 'INVESTIGATING'
        RETURNING ${sql.unsafe(COLS)}`,
    );
  }

  /**
   * Suppress a NON-FINANCIAL finding.
   *
   * `assertTransition` refuses a financial one before any SQL is issued, and
   * the CHECK constraint plus the trigger refuse it if that check is ever
   * bypassed.
   */
  async suppress(
    key: string,
    from: FindingState,
    suppressionReason: string,
    suppressionAuthorizer: string,
  ): Promise<FindingRow> {
    return this.#transition(
      key,
      from,
      'SUPPRESSED',
      { suppressionReason, suppressionAuthorizer },
      (sql) => sql<RawRow[]>`
        UPDATE reconciliation_findings
           SET state = 'SUPPRESSED',
               suppression_reason = ${suppressionReason},
               suppression_authorizer = ${suppressionAuthorizer},
               suppressed_at = now()
         WHERE finding_key = ${key} AND state = ${from}
        RETURNING ${sql.unsafe(COLS)}`,
    );
  }

  /** Transitions recorded in the append-only ledger, newest first. */
  async auditTrail(key: string): Promise<Array<{ before: unknown; after: unknown; actor: string }>> {
    const rows = await this.#sql<{ before: unknown; after: unknown; actor: string }[]>`
      SELECT actor, before, after FROM audit_log
       WHERE action = 'finding_transition' AND target = ${key}
       ORDER BY id DESC`;
    return rows.map((r) => ({ actor: r.actor, before: r.before, after: r.after }));
  }
}
