/**
 * Postgres `IndexStore`.
 *
 * ## Which credential this runs as
 *
 * NOT `phew_api_login`. The request path has SELECT on `positions` and nothing
 * more (0004), which is correct — a compromised HTTP handler must not be able
 * to rewrite a position. The reconciler is a different component with a
 * different, narrower-than-owner credential, the same one the indexer uses.
 * Running the reconciler on the API's pool would require granting the API
 * write access to the financial tables, which would undo the whole
 * authorization model to save a connection string.
 *
 * That credential does not exist yet. See O-3: it is a deployment fact no
 * migration can enforce, and `scripts/preflight-runtime-credential.mjs`
 * is what checks it.
 *
 * ## The slot guard
 *
 * Every write is conditional on `updated_slot` being exactly what the sweep
 * read. That single clause is what makes the reconciler safe to run next to a
 * live indexer: if the indexer has written a fresher value in the meantime,
 * the repair matches zero rows and reports itself skipped, rather than
 * overwriting fresh data with a stale snapshot.
 */

import type postgres from 'postgres';

import type { IndexRepair, IndexedNft, IndexedPosition } from './types.ts';
import type { IndexStore } from './service.ts';
import type { Disposition, ProductKind, StoredStatus } from '../../domain/types.ts';

/** Raised when a repair cannot be applied for a reason that is not the guard. */
export class RepairBlockedError extends Error {
  readonly positionPda: string;
  readonly cause_: string;

  constructor(positionPda: string, cause: string) {
    super(`repair blocked on ${positionPda}: ${cause}`);
    this.name = 'RepairBlockedError';
    this.positionPda = positionPda;
    this.cause_ = cause;
  }
}

interface PositionRowRaw {
  position_pda: string;
  asset: string;
  token_mint: string;
  product: ProductKind;
  amount_received: string;
  unlock_ts: string;
  created_ts: string;
  stored_status: StoredStatus;
  disposition: Disposition | null;
  redeemed_ts: string | null;
  redeemed_amount: string | null;
  original_depositor: string;
  vault_ata: string;
  updated_slot: string;
}

interface NftRowRaw {
  asset: string;
  owner: string;
  burned: boolean;
  updated_slot: string;
}

export class PgIndexStore implements IndexStore {
  readonly #sql: postgres.Sql;

  constructor(sql: postgres.Sql) {
    this.#sql = sql;
  }

  async listPositions(): Promise<readonly IndexedPosition[]> {
    const rows = await this.#sql<PositionRowRaw[]>`
      SELECT position_pda, asset, token_mint, product, amount_received,
             unlock_ts, created_ts, stored_status, disposition, redeemed_ts,
             redeemed_amount, original_depositor, vault_ata, updated_slot
        FROM positions`;
    return rows.map((r) => ({
      positionPda: r.position_pda,
      asset: r.asset,
      tokenMint: r.token_mint,
      product: r.product,
      // numeric/u128 arrives as a string; BigInt() is exact where Number() is not.
      amountReceived: BigInt(r.amount_received),
      unlockTs: Number(r.unlock_ts),
      createdTs: Number(r.created_ts),
      storedStatus: r.stored_status,
      disposition: r.disposition,
      redeemedTs: r.redeemed_ts === null ? null : Number(r.redeemed_ts),
      redeemedAmount: r.redeemed_amount === null ? null : BigInt(r.redeemed_amount),
      originalDepositor: r.original_depositor,
      vaultAta: r.vault_ata,
      updatedSlot: Number(r.updated_slot),
    }));
  }

  async listNfts(): Promise<readonly IndexedNft[]> {
    const rows = await this.#sql<NftRowRaw[]>`
      SELECT asset, owner, burned, updated_slot FROM nfts`;
    return rows.map((r) => ({
      asset: r.asset,
      owner: r.owner,
      burned: r.burned,
      updatedSlot: Number(r.updated_slot),
    }));
  }

  async applyRepair(r: IndexRepair): Promise<boolean> {
    try {
      return r.kind === 'UPSERT_NFT_OWNER'
        ? await this.#repairNft(r)
        : await this.#repairPosition(r);
    } catch (e) {
      const msg = String((e as Error).message);
      // A foreign-key violation is NOT a guard miss and must not be reported
      // as one. `positions.collection_id` and `positions.token_mint` reference
      // `collections` and `tokens`, so a position for a collection the indexer
      // has never seen cannot be inserted by the reconciler at all — the
      // ingest path has to create those rows first. Silently returning false
      // here would make a permanently unrepairable position look like a
      // transient race on every single run.
      if (msg.includes('violates foreign key constraint')) {
        throw new RepairBlockedError(
          r.positionPda,
          `foreign key not satisfied (${msg.split('\n')[0]}); the collection or token row ` +
            'does not exist yet, so ingest must run before this can be repaired',
        );
      }
      if (msg.includes('violates check constraint') || msg.includes('D2 violation') ||
          msg.includes('D4 violation')) {
        // A database invariant refused the chain's own value. That is either a
        // decoder bug here or a constraint that does not match the program.
        // Either way a human must look; it is not a race.
        throw new RepairBlockedError(r.positionPda, `database invariant refused the repair: ${msg.split('\n')[0]}`);
      }
      throw e;
    }
  }

  /**
   * Map an on-chain Core collection PUBKEY to the database's collection ID.
   *
   * These are two different namespaces and conflating them was a real bug in
   * the first version of this store: `positions.collection_id` is a text slug
   * (`'coll-house-1'`), while `ChainPosition.collection` is the 32-byte Core
   * collection address. `collections.core_collection` is the join, and it is
   * UNIQUE, so the mapping is exact.
   *
   * A collection the database has never seen is not repairable here. Creating
   * it would mean inventing a slug, a tier, a name and a royalty rate — all
   * product data that is not on chain — so this reports blocked and leaves it
   * to the ingest path.
   */
  async #collectionIdFor(coreCollection: string, positionPda: string): Promise<string> {
    const rows = await this.#sql<{ id: string }[]>`
      SELECT id FROM collections WHERE core_collection = ${coreCollection}`;
    const id = rows[0]?.id;
    if (!id) {
      throw new RepairBlockedError(
        positionPda,
        `no collections row with core_collection = ${coreCollection}; the collection ` +
          'carries product data that is not on chain, so ingest must create it first',
      );
    }
    return id;
  }

  async #repairPosition(r: IndexRepair): Promise<boolean> {
    const c = r.chain;
    const collectionId = await this.#collectionIdFor(c.collection, r.positionPda);

    if (r.expectedUpdatedSlot === null) {
      // Insert. ON CONFLICT DO NOTHING rather than DO UPDATE: if a row has
      // appeared since the sweep read an empty table, the indexer got there
      // first and its value is fresher than ours.
      const res = await this.#sql`
        INSERT INTO positions (
          position_pda, asset, collection_id, token_mint, product,
          amount_received, unlock_ts, created_ts, financial_tier,
          stored_status, disposition, redeemed_ts, redeemed_amount,
          original_depositor, vault_ata, created_slot, updated_slot, first_sig)
        VALUES (
          ${c.positionPda}, ${c.asset}, ${collectionId}, ${c.tokenMint},
          ${c.product}, ${c.amountReceived}, ${c.unlockTs}, ${c.createdTs},
          'BRONZE', ${c.storedStatus}, ${c.disposition}, ${c.redeemedTs},
          ${c.redeemedAmount}, ${c.originalDepositor}, ${c.vaultAta},
          ${r.observedSlot}, ${r.observedSlot}, ${'reconciler:' + r.positionPda.slice(0, 32)})
        ON CONFLICT (position_pda) DO NOTHING`;
      return res.count === 1;
    }

    // Guarded update. `updated_slot = $expected` is the whole safety property.
    //
    // NOTE which columns are absent: asset, token_mint, product,
    // amount_received, unlock_ts and created_ts are all D4 fields, and
    // `positions_guard` raises on any UPDATE that changes one. They are not
    // listed here even with identical values, because including them would
    // mean this statement's success depended on the values happening to match
    // — and a divergence on one of them is reported as ALERT_ONLY and never
    // reaches this method. See IMMUTABLE_CODES in types.ts.
    const res = await this.#sql`
      UPDATE positions SET
        stored_status       = ${c.storedStatus},
        disposition         = ${c.disposition},
        redeemed_ts         = ${c.redeemedTs},
        redeemed_amount     = ${c.redeemedAmount},
        original_depositor  = ${c.originalDepositor},
        vault_ata           = ${c.vaultAta},
        updated_slot        = ${r.observedSlot}
      WHERE position_pda = ${r.positionPda}
        AND updated_slot = ${r.expectedUpdatedSlot}`;
    return res.count === 1;
  }

  async #repairNft(r: IndexRepair): Promise<boolean> {
    const owner = r.chain.assetOwner;
    const burned = owner === null;

    if (r.expectedUpdatedSlot === null) {
      if (owner === null) {
        // Nothing to insert: an asset that is already burned and was never
        // indexed carries no information worth a row.
        return false;
      }
      const collectionId = await this.#collectionIdFor(r.chain.collection, r.positionPda);
      const res = await this.#sql`
        INSERT INTO nfts (asset, collection_id, owner, updated_slot)
        VALUES (${r.asset}, ${collectionId}, ${owner}, ${r.observedSlot})
        ON CONFLICT (asset) DO NOTHING`;
      return res.count === 1;
    }

    const res = await this.#sql`
      UPDATE nfts SET
        owner        = ${owner ?? r.chain.originalDepositor},
        burned       = ${burned},
        updated_slot = ${r.observedSlot}
      WHERE asset = ${r.asset}
        AND updated_slot = ${r.expectedUpdatedSlot}`;
    return res.count === 1;
  }

  async recordRun(run: {
    accountsRead: number;
    driftFound: number;
    driftRepaired: number;
    details: unknown;
  }): Promise<void> {
    // Append-only. A rerun adds a row; it never mutates one, so the history of
    // what the reconciler saw is itself evidence.
    await this.#sql`
      INSERT INTO reconciliation_runs
        (finished_at, accounts_read, drift_found, drift_repaired, details)
      VALUES (now(), ${run.accountsRead}, ${run.driftFound}, ${run.driftRepaired},
              ${this.#sql.json(JSON.parse(JSON.stringify(run.details, bigintSafe)))})`;
  }
}

/** bigint is not JSON-serialisable; the report must not throw on one. */
function bigintSafe(_k: string, v: unknown): unknown {
  return typeof v === 'bigint' ? v.toString() : v;
}
