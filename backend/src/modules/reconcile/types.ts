/**
 * Reconciliation types.
 *
 * The governing rule, from docs/architecture/07-indexing-and-reconciliation.md
 * §7: **the chain is authoritative and the database is a cache of it.**
 *
 * One refinement this module makes to that doc, deliberately: "the chain always
 * wins, repair and move on" is correct for a *projection* divergence and wrong
 * for a *custody* divergence. If the indexed row disagrees with the account, the
 * row is wrong and is rewritten. If the vault holds less than the position
 * promises, nothing in the database is wrong — the money is missing, and
 * rewriting a row would erase the only evidence of it. Those two cases are
 * separated by `RepairAction` and can never be confused, because the repair
 * planner refuses to emit a write for the second kind.
 */

import type { Disposition, ProductKind, StoredStatus } from '../../domain/types.ts';

/**
 * A position as the CHAIN reports it. This is the authoritative record.
 *
 * `vaultBalance` and `assetOwner` are read from two further accounts (the vault
 * ATA and the Core asset), both at the same slot as the position account, so a
 * comparison is of one consistent observation rather than three times.
 */
export interface ChainPosition {
  readonly positionPda: string;
  readonly asset: string;
  readonly collection: string;
  readonly tokenMint: string;
  readonly tokenProgram: string;
  readonly product: ProductKind;
  readonly amountReceived: bigint;
  readonly unlockTs: number;
  readonly createdTs: number;
  readonly storedStatus: StoredStatus;
  readonly disposition: Disposition | null;
  readonly redeemedTs: number | null;
  readonly redeemedAmount: bigint | null;
  readonly originalDepositor: string;
  readonly vaultAta: string;
  /**
   * Vault token-account balance. `null` means the account does not exist,
   * which is a legitimate post-redemption state only if it was closed — and is
   * a finding on an ACTIVE position.
   */
  readonly vaultBalance: bigint | null;
  /** Current Core asset owner, or `null` if the asset account is gone (burned). */
  readonly assetOwner: string | null;
  /** The slot this observation was taken at. */
  readonly observedSlot: number;
}

/** A position as the DATABASE currently projects it. */
export interface IndexedPosition {
  readonly positionPda: string;
  readonly asset: string;
  readonly tokenMint: string;
  readonly product: ProductKind;
  readonly amountReceived: bigint;
  readonly unlockTs: number;
  readonly createdTs: number;
  readonly storedStatus: StoredStatus;
  readonly disposition: Disposition | null;
  readonly redeemedTs: number | null;
  readonly redeemedAmount: bigint | null;
  readonly originalDepositor: string;
  readonly vaultAta: string;
  readonly updatedSlot: number;
}

/** An NFT row as the database projects it. */
export interface IndexedNft {
  readonly asset: string;
  readonly owner: string;
  readonly burned: boolean;
  readonly updatedSlot: number;
}

/**
 * What a divergence means operationally.
 *
 *   REPAIR_INDEX  the database row is wrong and the chain value replaces it.
 *   ALERT_ONLY    the chain itself is in an unexpected state. There is nothing
 *                 to repair in the database, and writing anything would be
 *                 destroying evidence. Pages a human.
 *   QUARANTINE    the observation cannot be trusted enough to act on (an
 *                 undecodable account, a mid-flight read). Re-read, do not
 *                 write.
 */
export type RepairAction = 'REPAIR_INDEX' | 'ALERT_ONLY' | 'QUARANTINE';

export type Severity = 'CRITICAL' | 'HIGH' | 'MEDIUM' | 'LOW';

export type DivergenceCode =
  /** On chain, absent from the index. The indexer missed a creation. */
  | 'MISSING_IN_INDEX'
  /** In the index, absent from chain. The index invented a position. */
  | 'PHANTOM_IN_INDEX'
  /** Two index rows claim the same position or asset. */
  | 'DUPLICATE_IN_INDEX'
  /** An immutable term (D4) differs. Always an indexer defect. */
  | 'TERMS_MISMATCH'
  /** Recorded principal differs from the on-chain `amount_received`. */
  | 'PRINCIPAL_MISMATCH'
  /** Redemption state differs. */
  | 'STATUS_MISMATCH'
  /** Redemption detail (amount, timestamp, disposition) differs. */
  | 'REDEMPTION_DETAIL_MISMATCH'
  /** NFT ownership differs from the Core account. */
  | 'OWNER_MISMATCH'
  /** The index has an NFT row for an asset with no position on chain. */
  | 'ORPHAN_NFT_IN_INDEX'
  /** The index is behind, but not wrong. Expected and benign. */
  | 'STALE_PROJECTION'
  /** ACTIVE position whose vault holds less than it promises. CUSTODY. */
  | 'VAULT_SHORTFALL'
  /** ACTIVE position whose vault account does not exist at all. CUSTODY. */
  | 'VAULT_MISSING'
  /** REDEEMED position whose vault still holds the principal. CUSTODY. */
  | 'VAULT_NOT_DRAINED'
  /** An on-chain position that violates the program's own invariants. */
  | 'CHAIN_SELF_INCONSISTENT'
  /** The account could not be decoded. Never acted on. */
  | 'UNDECODABLE';

export interface Divergence {
  readonly code: DivergenceCode;
  readonly severity: Severity;
  readonly action: RepairAction;
  readonly positionPda: string;
  readonly asset?: string;
  /** The field name, where the divergence is field-level. */
  readonly field?: string;
  /** Stringified so a report is JSON-serialisable and bigint-safe. */
  readonly chainValue?: string;
  readonly indexValue?: string;
  readonly detail?: string;
}

/**
 * One index-side write the reconciler is willing to make.
 *
 * Guarded by `expectedUpdatedSlot`: the write applies only if the row has not
 * changed since it was read. That is what makes a rerun safe while the indexer
 * is still running — a concurrent, fresher write by the indexer is never
 * clobbered by a stale repair.
 */
export interface IndexRepair {
  readonly kind: 'UPSERT_POSITION' | 'DELETE_POSITION' | 'UPSERT_NFT_OWNER';
  readonly positionPda: string;
  readonly asset: string;
  readonly observedSlot: number;
  /** `null` for a row that does not exist yet. */
  readonly expectedUpdatedSlot: number | null;
  readonly reason: readonly DivergenceCode[];
  /** The authoritative values to write. */
  readonly chain: ChainPosition;
}

export interface ReconcileReport {
  readonly chainPositionsRead: number;
  readonly indexPositionsRead: number;
  readonly divergences: readonly Divergence[];
  readonly repairs: readonly IndexRepair[];
  /** Divergences needing a human. Non-empty means page on-call. */
  readonly alerts: readonly Divergence[];
  readonly quarantined: readonly Divergence[];
  /** True only when nothing at all diverged. The healthy state. */
  readonly clean: boolean;
}

export interface ReconcileOptions {
  /**
   * How far the index may legitimately lag before a difference stops being
   * `STALE_PROJECTION` and becomes a real mismatch. Reconciliation races the
   * indexer by design; without this every run would report noise.
   *
   * 150 slots ≈ 60 s at ~400 ms/slot, matching the staleness alert threshold
   * in `watermark.ts`.
   */
  readonly staleToleranceSlots: number;
  /**
   * When true, a divergence on an ACTIVE position's vault is reported but the
   * run still completes. There is no option to repair it: see the module
   * docstring.
   */
  readonly continueOnCustodyAlert: boolean;
}

export const DEFAULT_OPTIONS: ReconcileOptions = {
  staleToleranceSlots: 150,
  continueOnCustodyAlert: true,
};

/** Codes that mean money, not display. These are never auto-repaired. */
export const CUSTODY_CODES: readonly DivergenceCode[] = [
  'VAULT_SHORTFALL',
  'VAULT_MISSING',
  'VAULT_NOT_DRAINED',
  'CHAIN_SELF_INCONSISTENT',
];

/**
 * Divergences on fields the database itself declares immutable (D4).
 *
 * These cannot be auto-repaired, and the reason is worth stating plainly
 * because the architecture doc (07 §7) says the opposite — "the chain always
 * wins, repair and page on-call".
 *
 * `positions_guard` in 0002_hardening.sql raises on any UPDATE that changes
 * `unlock_ts`, `amount_received`, `token_mint`, `product`, `created_ts`,
 * `asset` or `position_pda`. An automatic repair of one of those fields is
 * therefore not merely discouraged, it is refused by the database — and that
 * refusal is correct. A row whose par disagrees with the chain was built from
 * a wrong event; the safe response is to alert, because the alternatives are
 * both worse:
 *
 *   * granting the reconciler the right to rewrite immutable financial terms
 *     means something in the system CAN silently rewrite a maturity date,
 *     which is the one bug D4 exists to make impossible; or
 *   * deleting and re-inserting the row to get around the trigger, which
 *     destroys `created_slot`, `first_sig` and the audit trail of how the
 *     wrong value got there.
 *
 * So the reconciler reports and stops. Correcting one of these is a deliberate,
 * audited operation, not a background job. This was found by running the
 * repair against a real Postgres: see docs/security/reconciliation-results.md.
 */
export const IMMUTABLE_CODES: readonly DivergenceCode[] = [
  'TERMS_MISMATCH',
  'PRINCIPAL_MISMATCH',
];
