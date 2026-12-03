/**
 * The reconciliation runner.
 *
 * Reads authoritative state from the chain, reads the indexed projection from
 * Postgres, compares them with the pure core in `compare.ts`, applies
 * index-side repairs, and records the run.
 *
 * ## Why the chain port is read-only by TYPE, not by discipline
 *
 * `ChainReader` has four methods and all four return data. There is no
 * `send`, no `sign`, no keypair and no instruction builder anywhere in this
 * module's imports. A future change that wanted the reconciler to "just fix
 * the position on chain" would have to add a method to this interface and a
 * dependency to this file, which is a visible, reviewable act rather than a
 * one-line slip. The brief's requirement that reconciliation "must never
 * silently modify authoritative on-chain state" is therefore a property of the
 * types, not a promise in a comment.
 *
 * ## Why it is safe to rerun
 *
 * Three independent reasons, each sufficient:
 *
 *  1. Every repair carries `expectedUpdatedSlot`, and the UPDATE is guarded on
 *     it. A second application of the same report matches nothing and writes
 *     nothing. A concurrent write by the live indexer is never clobbered.
 *  2. Repairs are derived from the chain snapshot, so applying them twice is
 *     writing the same bytes twice.
 *  3. The run record is append-only. A rerun adds a row; it never mutates one.
 */

import { reconcile, worstSeverity } from './compare.ts';
import {
  decodeAssetOwnerOrBurned,
  decodeLockPosition,
  decodeTokenAmount,
} from './decode.ts';
import {
  DEFAULT_OPTIONS,
  type ChainPosition,
  type IndexRepair,
  type IndexedNft,
  type IndexedPosition,
  type ReconcileOptions,
  type ReconcileReport,
} from './types.ts';

/**
 * Everything the reconciler is permitted to learn from the chain.
 *
 * Note what is absent: any way to write. See the module docstring.
 */
export interface ChainReader {
  /** Current slot, used as the observation slot for the whole sweep. */
  headSlot(): Promise<number>;
  /** Every `LockPosition` account owned by the program, with its pubkey. */
  listPositionAccounts(): Promise<ReadonlyArray<{ pubkey: string; data: Uint8Array }>>;
  /** Raw account bytes, or `null` when the account does not exist. */
  account(pubkey: string): Promise<Uint8Array | null>;
  /** The associated token address for (owner, mint, tokenProgram). */
  vaultAddress(positionPda: string, mint: string, tokenProgram: string): Promise<string>;
}

/** The database side. Writes are index-side only. */
export interface IndexStore {
  listPositions(): Promise<readonly IndexedPosition[]>;
  listNfts(): Promise<readonly IndexedNft[]>;
  /**
   * Apply one repair. MUST be guarded on `expectedUpdatedSlot` and MUST
   * return false when the guard does not match, so a stale repair is a no-op
   * rather than a clobber.
   */
  applyRepair(repair: IndexRepair): Promise<boolean>;
  recordRun(run: {
    accountsRead: number;
    driftFound: number;
    driftRepaired: number;
    details: unknown;
  }): Promise<void>;
}

export interface Logger {
  info(obj: unknown, msg: string): void;
  warn(obj: unknown, msg: string): void;
  error(obj: unknown, msg: string): void;
}

const noopLogger: Logger = { info() {}, warn() {}, error() {} };

export interface RunResult {
  readonly report: ReconcileReport;
  readonly repairsApplied: number;
  readonly repairsSkipped: number;
  /**
   * Repairs that could not be applied for a reason that is NOT the slot guard
   * — a foreign key the ingest path has not satisfied, or a database invariant
   * that refused the chain's own value. Distinct from `repairsSkipped` because
   * a guard miss resolves itself on the next sweep and these do not.
   */
  readonly repairsBlocked: readonly { positionPda: string; reason: string }[];
  /** Set when a custody divergence was found. Pages on-call. */
  readonly custodyAlert: boolean;
}

/**
 * Build the authoritative snapshot for one position account.
 *
 * Reads the vault and the Core asset as well, because a position's record
 * alone cannot answer "is the money actually there".
 */
export async function snapshotPosition(
  reader: ChainReader,
  pubkey: string,
  data: Uint8Array,
  observedSlot: number,
): Promise<ChainPosition> {
  const p = decodeLockPosition(data);
  const vaultAta = await reader.vaultAddress(pubkey, p.tokenMint, p.tokenProgram);

  const vaultData = await reader.account(vaultAta);
  const assetData = await reader.account(p.asset);

  return {
    positionPda: pubkey,
    asset: p.asset,
    collection: p.collection,
    tokenMint: p.tokenMint,
    tokenProgram: p.tokenProgram,
    product: p.product,
    amountReceived: p.amountReceived,
    unlockTs: p.unlockTs,
    createdTs: p.createdTs,
    storedStatus: p.storedStatus,
    disposition: p.disposition,
    redeemedTs: p.redeemedTs,
    redeemedAmount: p.redeemedAmount,
    originalDepositor: p.originalDepositor,
    vaultAta,
    vaultBalance: vaultData === null ? null : decodeTokenAmount(vaultData),
    // `null` covers BOTH ways an asset can be absent: the account was never
    // there, and the account is present but holds the measured burned shape.
    // A burn does not close the account, so without the second case a burned
    // asset was reported as UNDECODABLE/HIGH rather than
    // CHAIN_SELF_INCONSISTENT/CRITICAL. See decode.ts.
    assetOwner: assetData === null ? null : decodeAssetOwnerOrBurned(assetData),
    observedSlot,
  };
}

/**
 * One reconciliation pass.
 *
 * An account that cannot be decoded is QUARANTINED, never skipped silently and
 * never guessed at: the sweep continues so one bad account does not hide the
 * rest, and the undecodable one is reported with its pubkey.
 */
export async function runReconciliation(
  reader: ChainReader,
  store: IndexStore,
  opts: ReconcileOptions = DEFAULT_OPTIONS,
  log: Logger = noopLogger,
): Promise<RunResult> {
  const observedSlot = await reader.headSlot();
  const accounts = await reader.listPositionAccounts();

  const chainPositions: ChainPosition[] = [];
  const undecodable: Array<{ pubkey: string; error: string }> = [];

  for (const a of accounts) {
    try {
      chainPositions.push(await snapshotPosition(reader, a.pubkey, a.data, observedSlot));
    } catch (e) {
      undecodable.push({ pubkey: a.pubkey, error: (e as Error).message });
    }
  }

  const [indexPositions, indexNfts] = await Promise.all([
    store.listPositions(),
    store.listNfts(),
  ]);

  const report = reconcile(chainPositions, indexPositions, indexNfts, opts);

  // Fold undecodable accounts into the report rather than carrying them
  // separately, so a consumer cannot read `clean` and miss them.
  const divergences = [
    ...report.divergences,
    ...undecodable.map((u) => ({
      code: 'UNDECODABLE' as const,
      severity: 'HIGH' as const,
      action: 'QUARANTINE' as const,
      positionPda: u.pubkey,
      detail: u.error,
    })),
  ];
  const full: ReconcileReport = {
    ...report,
    divergences,
    quarantined: divergences.filter((d) => d.action === 'QUARANTINE'),
    clean: divergences.length === 0,
  };

  const custodyAlert = full.alerts.length > 0;
  if (custodyAlert) {
    // Loudest line this module can emit. A vault shortfall means the protocol
    // promised money it cannot pay, which is the one failure that cannot be
    // fixed later by re-indexing.
    log.error(
      { alerts: full.alerts, worst: worstSeverity(full.alerts) },
      'reconciler: CUSTODY DIVERGENCE — on-chain state does not back the recorded position',
    );
    if (!opts.continueOnCustodyAlert) {
      await store.recordRun({
        accountsRead: accounts.length,
        driftFound: divergences.length,
        driftRepaired: 0,
        details: full.divergences,
      });
      return {
        report: full,
        repairsApplied: 0,
        repairsSkipped: full.repairs.length,
        repairsBlocked: [],
        custodyAlert,
      };
    }
  }

  let applied = 0;
  let skipped = 0;
  const blocked: { positionPda: string; reason: string }[] = [];
  for (const r of full.repairs) {
    let ok: boolean;
    try {
      ok = await store.applyRepair(r);
    } catch (e) {
      // A blocked repair is reported and the sweep continues: one position the
      // reconciler cannot fix must not stop it from fixing the others, and it
      // must not be reported as a transient race either.
      const reason = (e as Error).message;
      blocked.push({ positionPda: r.positionPda, reason });
      log.error({ positionPda: r.positionPda, reason }, 'reconciler: repair BLOCKED, needs intervention');
      continue;
    }
    if (ok) applied++;
    else {
      skipped++;
      // Not a failure: the row moved under us, which means the indexer wrote a
      // fresher value than the one this sweep read. The next sweep will see it.
      log.info(
        { positionPda: r.positionPda, expectedUpdatedSlot: r.expectedUpdatedSlot },
        'reconciler: repair skipped, row changed since it was read',
      );
    }
  }

  await store.recordRun({
    accountsRead: accounts.length,
    driftFound: divergences.length,
    driftRepaired: applied,
    details: full.divergences,
  });

  if (full.clean) {
    // Recorded on purpose. A reconciler that stops reporting is itself a
    // failure, so a zero-drift run is evidence and not silence.
    log.info({ accountsRead: accounts.length, observedSlot }, 'reconciler: clean');
  } else {
    log.warn(
      {
        accountsRead: accounts.length,
        driftFound: divergences.length,
        repaired: applied,
        skipped,
        blocked: blocked.length,
        worst: worstSeverity(divergences),
      },
      'reconciler: drift found',
    );
  }

  return {
    report: full,
    repairsApplied: applied,
    repairsSkipped: skipped,
    repairsBlocked: blocked,
    custodyAlert,
  };
}

// ───────────────────────────────────────────────────── RPC implementation ──

/**
 * `ChainReader` over plain JSON-RPC.
 *
 * Deliberately built on `fetch` and the two decoders in `decode.ts` rather
 * than on a Solana client library: this file must not be able to construct or
 * submit a transaction, and the simplest way to guarantee that is for the
 * capability to be absent from the dependency graph.
 */
export class RpcChainReader implements ChainReader {
  // Written out longhand rather than as constructor parameter properties:
  // Node's --experimental-strip-types runs in strip-only mode and rejects
  // that syntax outright, so the whole module would fail to load.
  readonly #endpoint: string;
  readonly #programId: string;
  readonly #positionDiscriminatorB58: string;
  readonly #ataProgramId: string;

  constructor(
    endpoint: string,
    programId: string,
    positionDiscriminatorB58: string,
    ataProgramId = 'ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL',
  ) {
    this.#endpoint = endpoint;
    this.#programId = programId;
    this.#positionDiscriminatorB58 = positionDiscriminatorB58;
    this.#ataProgramId = ataProgramId;
  }

  private async call(method: string, params: unknown[]): Promise<unknown> {
    const res = await fetch(this.#endpoint, {
      method: 'POST',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify({ jsonrpc: '2.0', id: 1, method, params }),
    });
    if (!res.ok) throw new Error(`${method}: HTTP ${res.status}`);
    const body = (await res.json()) as { result?: unknown; error?: unknown };
    if (body.error) throw new Error(`${method}: ${JSON.stringify(body.error)}`);
    return body.result;
  }

  async headSlot(): Promise<number> {
    return Number(await this.call('getSlot', [{ commitment: 'finalized' }]));
  }

  async listPositionAccounts(): Promise<ReadonlyArray<{ pubkey: string; data: Uint8Array }>> {
    const result = (await this.call('getProgramAccounts', [
      this.#programId,
      {
        encoding: 'base64',
        commitment: 'finalized',
        filters: [{ memcmp: { offset: 0, bytes: this.#positionDiscriminatorB58 } }],
      },
    ])) as Array<{ pubkey: string; account: { data: [string, string] } }>;

    return result.map((e) => ({
      pubkey: e.pubkey,
      data: new Uint8Array(Buffer.from(e.account.data[0], 'base64')),
    }));
  }

  async account(pubkey: string): Promise<Uint8Array | null> {
    const r = (await this.call('getAccountInfo', [
      pubkey,
      { encoding: 'base64', commitment: 'finalized' },
    ])) as { value: { data: [string, string] } | null };
    if (!r?.value) return null;
    return new Uint8Array(Buffer.from(r.value.data[0], 'base64'));
  }

  async vaultAddress(positionPda: string, mint: string, tokenProgram: string): Promise<string> {
    // Derived locally — the ATA address is a pure function of its seeds, and
    // asking an RPC node for it would make the reconciler trust the node on a
    // value it can compute itself.
    const { findProgramAddress } = await import('./pda.ts');
    return findProgramAddress(
      [positionPda, tokenProgram, mint],
      this.#ataProgramId,
    );
  }
}
