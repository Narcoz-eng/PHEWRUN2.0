/**
 * Reconciliation core: compare authoritative chain state against the indexed
 * projection and classify every difference.
 *
 * Pure. No database, no clock, no network, no RPC. The function that decides
 * whether someone's money is missing is a total function over two snapshots,
 * so it can be exercised exhaustively — including against corrupted, missing,
 * delayed and duplicated indexer data, which is what `reconcile.test.ts` does.
 *
 * Two hard rules are structural here rather than remembered:
 *
 *  1. **Nothing in this file can write to the chain.** It has no signer, no
 *     client and no instruction builder. The strongest thing it can emit is an
 *     `IndexRepair`, which by its type only ever touches database rows.
 *
 *  2. **A custody divergence never becomes a repair.** `planRepairs` filters on
 *     `CUSTODY_CODES` and asserts the result, so a future edit that tries to
 *     "fix" a vault shortfall by rewriting a row fails a test instead of
 *     erasing the evidence.
 */

import {
  CUSTODY_CODES,
  DEFAULT_OPTIONS,
  IMMUTABLE_CODES,
  type ChainPosition,
  type Divergence,
  type DivergenceCode,
  type IndexRepair,
  type IndexedNft,
  type IndexedPosition,
  type ReconcileOptions,
  type ReconcileReport,
} from './types.ts';

function s(v: unknown): string {
  return v === null || v === undefined ? '∅' : String(v);
}

/**
 * Is the index merely behind, rather than wrong?
 *
 * Only meaningful for fields that legitimately change: status and the
 * redemption details. An immutable term (D4) that differs is a defect at any
 * lag, because no slot ordering can make `unlock_ts` change.
 */
function withinStaleWindow(
  chain: ChainPosition,
  index: IndexedPosition,
  opts: ReconcileOptions,
): boolean {
  const lag = chain.observedSlot - index.updatedSlot;
  return lag > 0 && lag <= opts.staleToleranceSlots;
}

/**
 * Compare one position. The chain record is the reference in every field.
 *
 * Ordering matters: custody checks run on the chain record ALONE, before any
 * index comparison, because a vault shortfall is a finding whether or not the
 * database has ever heard of the position.
 */
export function comparePosition(
  chain: ChainPosition,
  index: IndexedPosition | null,
  opts: ReconcileOptions = DEFAULT_OPTIONS,
): Divergence[] {
  const out: Divergence[] = [];
  const base = { positionPda: chain.positionPda, asset: chain.asset };

  // ── 1. the chain record against itself ──────────────────────────────────
  // The program enforces these; if one fails, either the program has a bug or
  // the account was decoded wrongly. Both are ALERT_ONLY — there is no index
  // write that could be the right response.
  if (chain.storedStatus === 'REDEEMED' && chain.redeemedTs === null) {
    out.push({
      ...base,
      code: 'CHAIN_SELF_INCONSISTENT',
      severity: 'CRITICAL',
      action: 'ALERT_ONLY',
      field: 'redeemedTs',
      detail: 'on-chain position is REDEEMED with no redeemed_ts',
    });
  }
  if (chain.storedStatus === 'ACTIVE' && chain.redeemedTs !== null) {
    out.push({
      ...base,
      code: 'CHAIN_SELF_INCONSISTENT',
      severity: 'CRITICAL',
      action: 'ALERT_ONLY',
      field: 'redeemedTs',
      detail: 'on-chain position is ACTIVE but carries a redeemed_ts',
    });
  }
  if (
    chain.storedStatus === 'REDEEMED' &&
    chain.redeemedAmount !== null &&
    chain.redeemedAmount !== chain.amountReceived
  ) {
    // The program pays out exactly `amount_received`, so these must agree. A
    // difference is the signature of the R-06 class of defect: promised more
    // than the redemption path delivered.
    out.push({
      ...base,
      code: 'CHAIN_SELF_INCONSISTENT',
      severity: 'CRITICAL',
      action: 'ALERT_ONLY',
      field: 'redeemedAmount',
      chainValue: s(chain.redeemedAmount),
      indexValue: s(chain.amountReceived),
      detail: 'redeemed amount differs from recorded par on chain',
    });
  }

  // ── 2. custody: does the vault back what the position promises? ─────────
  out.push(...compareVault(chain));

  // ── 3. NFT existence ────────────────────────────────────────────────────
  // An ACTIVE position whose asset no longer exists means the only credential
  // able to redeem it has been destroyed. Nothing in the database can fix that,
  // and the principal is stranded: measured in `burnprobe.rs` (`p8`), the vault
  // still held 300,000, the position still read ACTIVE, and `redeem` failed with
  // `BorshIoError` because `Account<BaseAssetV1>` cannot load a burned account.
  // There is no recovery path.
  //
  // This branch was previously unreachable for a real burn. It keys off
  // `assetOwner === null`, which only happened when the account was ABSENT, and
  // mpl-core 0.12.1 does not close a burned account - it truncates it to one
  // zero byte. `decodeAssetOwnerOrBurned` now maps that measured shape to
  // `null`, so a burn reaches this CRITICAL finding instead of being filed as
  // UNDECODABLE/HIGH.
  if (chain.storedStatus === 'ACTIVE' && chain.assetOwner === null) {
    out.push({
      ...base,
      code: 'CHAIN_SELF_INCONSISTENT',
      severity: 'CRITICAL',
      action: 'ALERT_ONLY',
      field: 'assetOwner',
      detail:
        'ACTIVE position whose Core asset no longer exists (burned or closed). ' +
        'The only credential able to redeem this position has been destroyed ' +
        'and the principal is unreachable. Not repairable from the database.',
    });
  }

  // ── 4. the index ────────────────────────────────────────────────────────
  if (index === null) {
    out.push({
      ...base,
      code: 'MISSING_IN_INDEX',
      severity: 'HIGH',
      action: 'REPAIR_INDEX',
      detail: 'position exists on chain and has no indexed row',
    });
    return out;
  }

  const stale = withinStaleWindow(chain, index, opts);

  // 4a. immutable terms (D4). Lag is not an excuse: these never change.
  const terms: Array<[string, unknown, unknown]> = [
    ['asset', chain.asset, index.asset],
    ['tokenMint', chain.tokenMint, index.tokenMint],
    ['product', chain.product, index.product],
    ['unlockTs', chain.unlockTs, index.unlockTs],
    ['createdTs', chain.createdTs, index.createdTs],
    ['originalDepositor', chain.originalDepositor, index.originalDepositor],
    ['vaultAta', chain.vaultAta, index.vaultAta],
  ];
  for (const [field, c, i] of terms) {
    if (c !== i) {
      out.push({
        ...base,
        code: 'TERMS_MISMATCH',
        severity: 'CRITICAL',
        // NOT repairable: positions_guard refuses an UPDATE to this field.
        // See IMMUTABLE_CODES in types.ts for why alerting is the right
        // answer rather than finding a way around the trigger.
        action: 'ALERT_ONLY',
        field,
        chainValue: s(c),
        indexValue: s(i),
        detail:
          'immutable term differs; D4 says this cannot happen by ordering, and ' +
          'positions_guard refuses to rewrite it — needs an audited correction',
      });
    }
  }

  // 4b. recorded principal. Also immutable, and also financial.
  if (chain.amountReceived !== index.amountReceived) {
    out.push({
      ...base,
      code: 'PRINCIPAL_MISMATCH',
      severity: 'CRITICAL',
      // NOT repairable, same reason: amount_received is a D4 field.
      action: 'ALERT_ONLY',
      field: 'amountReceived',
      chainValue: s(chain.amountReceived),
      indexValue: s(index.amountReceived),
      detail:
        'indexed par differs from on-chain par; positions_guard refuses to rewrite it',
    });
  }

  // 4c. redemption state. This one CAN legitimately lag.
  if (chain.storedStatus !== index.storedStatus) {
    const chainIsAhead = chain.storedStatus === 'REDEEMED' && index.storedStatus === 'ACTIVE';
    if (chainIsAhead && stale) {
      out.push({
        ...base,
        code: 'STALE_PROJECTION',
        severity: 'LOW',
        action: 'REPAIR_INDEX',
        field: 'storedStatus',
        chainValue: chain.storedStatus,
        indexValue: index.storedStatus,
        detail: `index is ${chain.observedSlot - index.updatedSlot} slots behind, within tolerance`,
      });
    } else if (index.storedStatus === 'REDEEMED' && chain.storedStatus === 'ACTIVE') {
      // The index claims a redemption the chain does not have. This direction
      // can never be lag: stored_status is monotonic on chain (D2), so the
      // index cannot be "ahead". It told a user their position was spent.
      out.push({
        ...base,
        code: 'STATUS_MISMATCH',
        severity: 'CRITICAL',
        action: 'REPAIR_INDEX',
        field: 'storedStatus',
        chainValue: chain.storedStatus,
        indexValue: index.storedStatus,
        detail: 'index shows REDEEMED while the chain shows ACTIVE; monotonicity means this is not lag',
      });
    } else {
      out.push({
        ...base,
        code: 'STATUS_MISMATCH',
        severity: 'HIGH',
        action: 'REPAIR_INDEX',
        field: 'storedStatus',
        chainValue: chain.storedStatus,
        indexValue: index.storedStatus,
        detail: `index is ${chain.observedSlot - index.updatedSlot} slots behind, beyond tolerance`,
      });
    }
  } else {
    // Same status: the details must agree too.
    const details: Array<[string, unknown, unknown]> = [
      ['redeemedTs', chain.redeemedTs, index.redeemedTs],
      ['redeemedAmount', chain.redeemedAmount, index.redeemedAmount],
      ['disposition', chain.disposition, index.disposition],
    ];
    for (const [field, c, i] of details) {
      if (c !== i) {
        out.push({
          ...base,
          code: 'REDEMPTION_DETAIL_MISMATCH',
          severity: field === 'disposition' ? 'MEDIUM' : 'HIGH',
          action: 'REPAIR_INDEX',
          field,
          chainValue: s(c),
          indexValue: s(i),
        });
      }
    }
  }

  return out;
}

/**
 * Vault custody, derived from the chain record alone.
 *
 * `>=` not `==` on an ACTIVE vault: the vault is a plain ATA and anyone may
 * transfer tokens INTO it. A surplus is somebody's donation and is not a
 * finding — redemption pays exactly `amount_received` either way. A deficit is
 * the one thing that makes a position unredeemable, and it is CRITICAL.
 */
export function compareVault(chain: ChainPosition): Divergence[] {
  const out: Divergence[] = [];
  const base = { positionPda: chain.positionPda, asset: chain.asset };

  if (chain.storedStatus === 'ACTIVE') {
    if (chain.vaultBalance === null) {
      out.push({
        ...base,
        code: 'VAULT_MISSING',
        severity: 'CRITICAL',
        action: 'ALERT_ONLY',
        field: 'vaultBalance',
        chainValue: '∅',
        indexValue: s(chain.amountReceived),
        detail: 'ACTIVE position whose vault token account does not exist',
      });
    } else if (chain.vaultBalance < chain.amountReceived) {
      out.push({
        ...base,
        code: 'VAULT_SHORTFALL',
        severity: 'CRITICAL',
        action: 'ALERT_ONLY',
        field: 'vaultBalance',
        chainValue: s(chain.vaultBalance),
        indexValue: s(chain.amountReceived),
        detail:
          `vault holds ${chain.vaultBalance} against a promised ${chain.amountReceived}; ` +
          `shortfall ${chain.amountReceived - chain.vaultBalance}`,
      });
    }
  } else if (
    chain.storedStatus === 'REDEEMED' &&
    chain.vaultBalance !== null &&
    chain.redeemedAmount !== null &&
    chain.vaultBalance >= chain.redeemedAmount &&
    chain.redeemedAmount > 0n
  ) {
    // Marked redeemed, yet the vault still holds at least the full payout.
    // Either the transfer did not happen (and the position is now
    // unredeemable, because the status write is terminal) or somebody refilled
    // it. The first is a total loss for the holder, so it alerts.
    out.push({
      ...base,
      code: 'VAULT_NOT_DRAINED',
      severity: 'CRITICAL',
      action: 'ALERT_ONLY',
      field: 'vaultBalance',
      chainValue: s(chain.vaultBalance),
      indexValue: s(chain.redeemedAmount),
      detail: 'position is REDEEMED but the vault still holds the full payout',
    });
  }

  return out;
}

/** Compare the Core asset owner against the indexed NFT row. */
export function compareOwnership(
  chain: ChainPosition,
  nft: IndexedNft | null,
  opts: ReconcileOptions = DEFAULT_OPTIONS,
): Divergence[] {
  const base = { positionPda: chain.positionPda, asset: chain.asset };

  if (chain.assetOwner === null) {
    // Asset burned. An index row that still shows it unburned is cosmetic.
    if (nft !== null && !nft.burned) {
      return [{
        ...base,
        code: 'OWNER_MISMATCH',
        severity: 'LOW',
        action: 'REPAIR_INDEX',
        field: 'burned',
        chainValue: 'burned',
        indexValue: 'false',
      }];
    }
    return [];
  }

  if (nft === null) {
    return [{
      ...base,
      code: 'MISSING_IN_INDEX',
      severity: 'MEDIUM',
      action: 'REPAIR_INDEX',
      field: 'owner',
      chainValue: chain.assetOwner,
      indexValue: '∅',
      detail: 'Core asset exists with no indexed nft row',
    }];
  }

  if (nft.owner !== chain.assetOwner) {
    const lag = chain.observedSlot - nft.updatedSlot;
    const stale = lag > 0 && lag <= opts.staleToleranceSlots;
    return [{
      ...base,
      code: stale ? 'STALE_PROJECTION' : 'OWNER_MISMATCH',
      // Ownership decides who may redeem. Showing the wrong owner does not let
      // the wrong person redeem — the program reads the Core account, not us —
      // so this is display, not custody. HIGH rather than CRITICAL, and only
      // because a marketplace acting on it would mislead a buyer (R4).
      severity: stale ? 'LOW' : 'HIGH',
      action: 'REPAIR_INDEX',
      field: 'owner',
      chainValue: chain.assetOwner,
      indexValue: nft.owner,
      // Spread rather than `detail: undefined`: the project compiles with
      // exactOptionalPropertyTypes, so an explicitly-undefined optional is a
      // type error, not a shorthand for absent.
      ...(stale ? { detail: `${lag} slots behind, within tolerance` } : {}),
    }];
  }

  return [];
}

/**
 * Full sweep over a set of chain accounts and the indexed rows.
 *
 * Handles the four indexer-data pathologies the brief names, each as its own
 * code rather than as a generic "mismatch":
 *
 *   missing     a chain position with no row            -> MISSING_IN_INDEX
 *   corrupted   a row whose fields disagree             -> TERMS/PRINCIPAL/STATUS
 *   delayed     a row that is behind but consistent     -> STALE_PROJECTION
 *   duplicated  two rows for one position or one asset  -> DUPLICATE_IN_INDEX
 *
 * plus the inverse of missing — a row with no chain account at all, which is
 * the most dangerous projection bug of the set because the API would serve a
 * position that does not exist.
 */
export function reconcile(
  chainPositions: readonly ChainPosition[],
  indexPositions: readonly IndexedPosition[],
  indexNfts: readonly IndexedNft[],
  opts: ReconcileOptions = DEFAULT_OPTIONS,
): ReconcileReport {
  const divergences: Divergence[] = [];

  // ── duplicates, detected before anything is keyed by pda or asset ───────
  // A Map would silently keep the last of a duplicate pair, so the duplicate
  // must be found while the list is still a list. `positions.position_pda` is
  // a primary key and `asset` is UNIQUE, so a duplicate here means the rows did
  // not come from that table, or the constraint is missing — either way it is
  // reported rather than swallowed.
  const byPda = new Map<string, IndexedPosition>();
  const seenAssets = new Map<string, string>();
  for (const row of indexPositions) {
    const prior = byPda.get(row.positionPda);
    if (prior) {
      divergences.push({
        code: 'DUPLICATE_IN_INDEX',
        severity: 'CRITICAL',
        action: 'QUARANTINE',
        positionPda: row.positionPda,
        asset: row.asset,
        field: 'positionPda',
        detail:
          `two indexed rows for one position (updated_slot ${prior.updatedSlot} ` +
          `and ${row.updatedSlot}); the primary key should make this impossible`,
      });
      // Keep the fresher of the two for the field comparison, so the run still
      // produces useful output instead of stopping at the duplicate.
      if (row.updatedSlot <= prior.updatedSlot) continue;
    }
    const assetOwnerPda = seenAssets.get(row.asset);
    if (assetOwnerPda && assetOwnerPda !== row.positionPda) {
      divergences.push({
        code: 'DUPLICATE_IN_INDEX',
        severity: 'CRITICAL',
        action: 'QUARANTINE',
        positionPda: row.positionPda,
        asset: row.asset,
        field: 'asset',
        detail:
          `asset is claimed by two positions (${assetOwnerPda} and ${row.positionPda}); ` +
          'D1 says one position per asset',
      });
    }
    seenAssets.set(row.asset, row.positionPda);
    byPda.set(row.positionPda, row);
  }

  const nftByAsset = new Map<string, IndexedNft>();
  for (const n of indexNfts) {
    if (nftByAsset.has(n.asset)) {
      divergences.push({
        code: 'DUPLICATE_IN_INDEX',
        severity: 'HIGH',
        action: 'QUARANTINE',
        positionPda: '∅',
        asset: n.asset,
        field: 'nft.asset',
        detail: 'two indexed nft rows for one asset',
      });
      continue;
    }
    nftByAsset.set(n.asset, n);
  }

  // ── chain-driven comparison ─────────────────────────────────────────────
  const chainPdas = new Set<string>();
  const chainAssets = new Set<string>();
  for (const chain of chainPositions) {
    chainPdas.add(chain.positionPda);
    chainAssets.add(chain.asset);
    divergences.push(...comparePosition(chain, byPda.get(chain.positionPda) ?? null, opts));
    divergences.push(...compareOwnership(chain, nftByAsset.get(chain.asset) ?? null, opts));
  }

  // ── index rows with no chain account ────────────────────────────────────
  for (const row of byPda.values()) {
    if (!chainPdas.has(row.positionPda)) {
      divergences.push({
        code: 'PHANTOM_IN_INDEX',
        severity: 'CRITICAL',
        action: 'REPAIR_INDEX',
        positionPda: row.positionPda,
        asset: row.asset,
        detail:
          'indexed position has no on-chain account; the API would serve a position ' +
          'that does not exist',
      });
    }
  }
  for (const n of nftByAsset.values()) {
    if (!chainAssets.has(n.asset)) {
      divergences.push({
        code: 'ORPHAN_NFT_IN_INDEX',
        severity: 'MEDIUM',
        action: 'REPAIR_INDEX',
        positionPda: '∅',
        asset: n.asset,
        detail: 'indexed nft row whose asset has no position on chain',
      });
    }
  }

  const alerts = divergences.filter((d) => d.action === 'ALERT_ONLY');
  const quarantined = divergences.filter((d) => d.action === 'QUARANTINE');

  return {
    chainPositionsRead: chainPositions.length,
    indexPositionsRead: indexPositions.length,
    divergences,
    repairs: planRepairs(chainPositions, byPda, divergences, nftByAsset),
    alerts,
    quarantined,
    clean: divergences.length === 0,
  };
}

/**
 * Turn repairable divergences into at most one write per position.
 *
 * Idempotent by construction: the repair carries the chain values and the
 * `expectedUpdatedSlot` it was derived from, so applying the same report twice
 * writes the same bytes the first time and is refused the second time (the
 * guard no longer matches). That is what makes the service safe to rerun.
 */
export function planRepairs(
  chainPositions: readonly ChainPosition[],
  byPda: ReadonlyMap<string, IndexedPosition>,
  divergences: readonly Divergence[],
  nftByAsset: ReadonlyMap<string, IndexedNft> = new Map(),
): IndexRepair[] {
  const chainByPda = new Map(chainPositions.map((c) => [c.positionPda, c]));
  /** Keyed by `<pda>|position` or `<pda>|nft`, so one position can need both. */
  const grouped = new Map<string, DivergenceCode[]>();

  for (const d of divergences) {
    if (d.action !== 'REPAIR_INDEX') continue;
    // Defence in depth against a future edit: a custody code must never
    // arrive here, and if one does the run fails loudly rather than writing.
    if (CUSTODY_CODES.includes(d.code)) {
      throw new Error(
        `refusing to plan a repair for custody divergence ${d.code} on ${d.positionPda}: ` +
          'the chain is authoritative and there is nothing in the database to fix',
      );
    }
    if (IMMUTABLE_CODES.includes(d.code)) {
      throw new Error(
        `refusing to plan a repair for immutable-field divergence ${d.code} on ` +
          `${d.positionPda}: positions_guard (D4) forbids rewriting it, and working ` +
          'around that trigger is exactly the capability D4 exists to deny',
      );
    }
    const key = `${d.positionPda}|${targetOf(d)}`;
    const list = grouped.get(key) ?? [];
    list.push(d.code);
    grouped.set(key, list);
  }

  const repairs: IndexRepair[] = [];
  for (const [key, codes] of grouped) {
    const sep = key.lastIndexOf('|');
    const pda = key.slice(0, sep);
    const target = key.slice(sep + 1);
    const chain = chainByPda.get(pda);
    if (!chain) {
      // PHANTOM_IN_INDEX and ORPHAN_NFT_IN_INDEX: there is no chain record to
      // copy, so the repair would be a deletion. Deliberately NOT emitted as
      // an automatic write — removing a row the API is serving is destructive,
      // and a phantom position means the indexer wrote something it invented,
      // which a human should see before it disappears.
      continue;
    }

    if (target === 'nft') {
      // The NFT row is repaired separately from the position. Without this the
      // reconciler would report the same owner divergence on every run
      // forever, because the position upsert does not touch `nfts` — a
      // reconciler whose output never goes quiet is one nobody reads.
      repairs.push({
        kind: 'UPSERT_NFT_OWNER',
        positionPda: pda,
        asset: chain.asset,
        observedSlot: chain.observedSlot,
        expectedUpdatedSlot: nftByAsset.get(chain.asset)?.updatedSlot ?? null,
        reason: [...new Set(codes)],
        chain,
      });
      continue;
    }

    repairs.push({
      kind: 'UPSERT_POSITION',
      positionPda: pda,
      asset: chain.asset,
      observedSlot: chain.observedSlot,
      expectedUpdatedSlot: byPda.get(pda)?.updatedSlot ?? null,
      reason: [...new Set(codes)],
      chain,
    });
  }
  // Positions first. `nfts.asset` references `positions.asset`, so an nft
  // repair for a position that is itself missing can only succeed if the
  // position row is written first. Relying on Map iteration order for that
  // would make a foreign-key failure depend on the order divergences happened
  // to be appended in.
  repairs.sort((a, b) => (a.kind === 'UPSERT_POSITION' ? -1 : 1) - (b.kind === 'UPSERT_POSITION' ? -1 : 1));
  return repairs;
}

/**
 * Which table a divergence is about. Ownership and burn state live in `nfts`;
 * everything else lives in `positions`.
 */
function targetOf(d: Divergence): 'position' | 'nft' {
  if (d.code === 'ORPHAN_NFT_IN_INDEX') return 'nft';
  return d.field === 'owner' || d.field === 'burned' || d.field === 'nft.asset'
    ? 'nft'
    : 'position';
}

/** Highest severity present, for a one-line run summary. */
export function worstSeverity(divergences: readonly Divergence[]): string {
  for (const level of ['CRITICAL', 'HIGH', 'MEDIUM', 'LOW'] as const) {
    if (divergences.some((d) => d.severity === level)) return level;
  }
  return 'NONE';
}
