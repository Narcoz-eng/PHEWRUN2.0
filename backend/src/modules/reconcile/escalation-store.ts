/**
 * RES-4 — the escalation worker's database interface.
 *
 * Separate from `findings-store.ts` because it runs under a **different
 * identity** with deliberately narrower rights: `phew_escalator` can read
 * findings, claim an escalation and record that it was delivered. It cannot
 * create a finding, resolve one, or suppress one.
 *
 * That separation is the point. Delivering a page must not carry the authority
 * to close the thing it is paging about.
 *
 * ## Leases, not reads
 *
 * `claim_escalations` takes a lease with `FOR UPDATE SKIP LOCKED`. Three
 * properties follow, and all three are tested against a real database:
 *
 *   concurrent workers   get DISJOINT batches instead of racing
 *   duplicate scheduler  claims nothing, because everything due is leased
 *   crashed worker       loses its lease on expiry and the row is retried
 *
 * ## Health, not emptiness
 *
 * `health()` must be consulted before an empty result is believed. With RLS
 * enabled and no policy, a reader sees **zero rows rather than an error**, so
 * "no findings" and "cannot see findings" are indistinguishable from the row
 * count alone. The sentinel distinguishes them.
 */

import type postgres from 'postgres';

export interface EscalationCandidate {
  readonly findingKey: string;
  readonly positionPda: string;
  readonly code: string;
  readonly severity: string;
  readonly isFinancial: boolean;
  readonly state: string;
  readonly escalationLevel: number;
  readonly escalationCount: number;
  readonly firstDetectedAt: Date;
  readonly detectionCount: number;
}

export interface FindingsHealth {
  readonly role: string;
  readonly canSelect: boolean;
  readonly seesSentinel: boolean;
  readonly visibleRows: number;
  readonly verdict: string;
  readonly healthy: boolean;
}

/** Raised when the findings table is unreadable or misconfigured. */
export class FindingsUnreadableError extends Error {
  readonly health: FindingsHealth;
  constructor(h: FindingsHealth) {
    super(
      `RES-4/§5: the findings table is not readable by ${h.role}: ${h.verdict}. ` +
        'An empty result MUST NOT be treated as "no findings".',
    );
    this.name = 'FindingsUnreadableError';
    this.health = h;
  }
}

export class LeaseLostError extends Error {
  constructor(key: string, worker: string, cause: string) {
    super(`RES-4: ${worker} cannot record an escalation for ${key}: ${cause}`);
    this.name = 'LeaseLostError';
  }
}

export class PgEscalationStore {
  readonly #sql: postgres.Sql;

  constructor(sql: postgres.Sql) {
    this.#sql = sql;
  }

  /**
   * Is the findings table actually readable by this identity?
   *
   * Call this **before** acting on an empty sweep. The sentinel row is a
   * permanent finding every authorised reader must see; if it is invisible,
   * access is broken and the row count means nothing.
   */
  async health(): Promise<FindingsHealth> {
    const rows = await this.#sql<
      {
        role_name: string;
        can_select: boolean;
        sees_sentinel: boolean;
        visible_rows: string;
        verdict: string;
      }[]
    >`SELECT * FROM findings_health()`;
    const r = rows[0]!;
    return {
      role: r.role_name,
      canSelect: r.can_select,
      seesSentinel: r.sees_sentinel,
      visibleRows: Number(r.visible_rows),
      verdict: r.verdict,
      healthy: r.can_select && r.sees_sentinel,
    };
  }

  /**
   * Claim a batch of escalations due now.
   *
   * Refuses to run at all if health is broken, because "claimed nothing" from
   * a blinded reader is indistinguishable from "nothing is due" — which is
   * the exact failure this module exists to prevent.
   */
  async claim(
    worker: string,
    leaseSeconds = 300,
    limit = 50,
  ): Promise<EscalationCandidate[]> {
    const h = await this.health();
    if (!h.healthy) throw new FindingsUnreadableError(h);

    const rows = await this.#sql<
      {
        finding_key: string;
        position_pda: string;
        code: string;
        severity: string;
        is_financial: boolean;
        state: string;
        escalation_level: number;
        escalation_count: number;
        first_detected_at: Date;
        detection_count: number;
      }[]
    >`SELECT * FROM claim_escalations(${worker}, make_interval(secs => ${leaseSeconds}), ${limit})`;

    return rows.map((r) => ({
      findingKey: r.finding_key,
      positionPda: r.position_pda,
      code: r.code,
      severity: r.severity,
      isFinancial: r.is_financial,
      state: r.state,
      escalationLevel: Number(r.escalation_level),
      escalationCount: Number(r.escalation_count),
      firstDetectedAt: r.first_detected_at,
      detectionCount: Number(r.detection_count),
    }));
  }

  /**
   * Confirm an escalation was delivered. Arms the next rung in the same
   * statement, so there is no window in which a finding has escalated but
   * carries no future deadline.
   *
   * Only the lease holder may call it; an expired or released lease raises.
   */
  async recordDelivered(key: string, worker: string): Promise<number> {
    try {
      const rows = await this.#sql<{ record_escalation: number }[]>`
        SELECT record_escalation(${key}, ${worker})`;
      return Number(rows[0]!.record_escalation);
    } catch (e) {
      const msg = String((e as Error).message);
      if (msg.includes('does not hold a live lease')) {
        throw new LeaseLostError(key, worker, msg.split('\n')[0]!);
      }
      throw e;
    }
  }

  /** What a pager should read: due, unresolved, and not already leased. */
  async overdue(): Promise<EscalationCandidate[]> {
    const h = await this.health();
    if (!h.healthy) throw new FindingsUnreadableError(h);

    const rows = await this.#sql<
      {
        finding_key: string;
        position_pda: string;
        code: string;
        severity: string;
        is_financial: boolean;
        state: string;
        escalation_level: number;
        escalation_count: number;
        first_detected_at: Date;
        detection_count: number;
      }[]
    >`SELECT finding_key, position_pda, code, severity, is_financial, state,
             escalation_level, escalation_count, first_detected_at, detection_count
        FROM findings_overdue ORDER BY severity, next_escalation_at`;
    return rows.map((r) => ({
      findingKey: r.finding_key,
      positionPda: r.position_pda,
      code: r.code,
      severity: r.severity,
      isFinancial: r.is_financial,
      state: r.state,
      escalationLevel: Number(r.escalation_level),
      escalationCount: Number(r.escalation_count),
      firstDetectedAt: r.first_detected_at,
      detectionCount: Number(r.detection_count),
    }));
  }
}
