# Reconciliation — implementation and results (O-2)

Date: 2026-12-01 · Closes the implementation half of O-2. The on-chain program
state is authoritative; this is the component that detects when the indexed
projection disagrees with it.

**Status: IMPLEMENTED and LOCALLY EXECUTED.** 47 pure tests plus 13 against a
real PostgreSQL 17.6, 0 failures. Not yet run against a live cluster or a
live indexer, because neither exists.

---

## 1. What was built

| File | Role |
|---|---|
| `backend/src/modules/reconcile/types.ts` | the divergence taxonomy, severities and repair actions |
| `backend/src/modules/reconcile/compare.ts` | **pure** comparison core: two snapshots in, findings out |
| `backend/src/modules/reconcile/decode.ts` | `LockPosition`, token account and Core asset decoders |
| `backend/src/modules/reconcile/pda.ts` | PDA derivation via `@solana/kit` |
| `backend/src/modules/reconcile/service.ts` | the runner, the read-only `ChainReader` port, and an RPC implementation |
| `backend/src/modules/reconcile/store.ts` | the Postgres `IndexStore`, with the slot-guarded writes |
| `backend/src/modules/reconcile/reconcile.test.ts` | 47 pure tests |
| `backend/src/modules/reconcile/reconcile-db.test.ts` | 13 tests against real Postgres |

What it compares, per the brief: active `LockPosition` accounts, NFT ownership,
vault balances, recorded principal, redemption state, the indexed projections,
and the accounts' internal consistency.

## 2. The two structural guarantees

### 2.1 It cannot write to the chain — by type, not by discipline

`ChainReader` has four methods and all four return data: `headSlot`,
`listPositionAccounts`, `account`, `vaultAddress`. There is no signer, no
keypair, no instruction builder and no `sendTransaction` anywhere in the
module's dependency graph. The RPC implementation is built on `fetch` and the
local decoders rather than on a Solana client library, specifically so the
capability to submit a transaction is *absent* rather than merely unused.

Making the reconciler able to "just fix it on chain" would require adding a
method to that interface and a dependency to that file — a visible, reviewable
act rather than a one-line slip. A test asserts the port's method set, so
adding `send` or `sign` turns the suite red.

### 2.2 It is safe to rerun — three independent reasons

1. **Guarded writes.** Every repair carries the `updated_slot` it was derived
   from, and the SQL is `WHERE position_pda = $1 AND updated_slot = $expected`.
   A second application of the same report matches zero rows. A concurrent
   write by the live indexer is never clobbered.
2. **Idempotent values.** Repairs carry the chain snapshot, so applying one
   twice writes the same bytes.
3. **Append-only history.** `reconciliation_runs` is inserted, never updated,
   so the record of what the reconciler saw is itself evidence.

Executed against real SQL: a repair whose row moved underneath it writes
nothing and the fresher row survives (`reconcile-db.test.ts`).

## 3. Divergence taxonomy

The four indexer-data pathologies the brief names each get a distinct code
rather than a generic "mismatch", because the right response differs:

| Pathology | Code | Severity | Action |
|---|---|---|---|
| **missing** — on chain, no row | `MISSING_IN_INDEX` | HIGH | repair |
| **corrupted** — immutable term differs | `TERMS_MISMATCH` | CRITICAL | **alert only** (§5) |
| **corrupted** — par differs | `PRINCIPAL_MISMATCH` | CRITICAL | **alert only** (§5) |
| **corrupted** — redemption state differs | `STATUS_MISMATCH` | CRITICAL / HIGH | repair |
| **corrupted** — owner differs | `OWNER_MISMATCH` | HIGH | repair |
| **delayed** — behind but consistent | `STALE_PROJECTION` | LOW | repair |
| **duplicated** — two rows for one position or asset | `DUPLICATE_IN_INDEX` | CRITICAL | **quarantine** |
| inverse of missing — a row with no chain account | `PHANTOM_IN_INDEX` | CRITICAL | reported, **no automatic write** |
| vault short, missing, or not drained | `VAULT_*` | CRITICAL | **alert only** |
| the chain record contradicts itself | `CHAIN_SELF_INCONSISTENT` | CRITICAL | **alert only** |
| account undecodable | `UNDECODABLE` | HIGH | **quarantine** |

### 3.1 Design decisions worth stating

**A custody divergence is an alarm, never a repair.** The architecture doc
(07 §7) says "the chain always wins, repair and page on-call". That is right
for a *projection* divergence and wrong for a *custody* one. If the vault
holds less than the position promises, nothing in the database is wrong — the
money is missing, and rewriting a row would destroy the only record of it.
`planRepairs` throws if a `CUSTODY_CODES` entry is ever marked repairable, so a
future edit that tries to "fix" a shortfall fails a test instead of erasing
evidence.

**A surplus in the vault is not a finding.** The vault is a plain ATA and
anyone may transfer tokens into it. Redemption pays exactly `amount_received`
either way, so a surplus harms nobody. The comparison is `<`, not `≠`.

**A stale projection is LOW, not a defect.** Reconciliation races the live
indexer by design. Without a tolerance window (150 slots ≈ 60 s, matching the
staleness threshold in `watermark.ts`) every run would report noise, and a
reconciler whose output is never empty is one nobody reads. The boundary is
exact and inclusive, and tested at both sides of it.

**Lag never excuses an immutable field.** `unlock_ts` cannot change on chain,
so no slot ordering explains a disagreement. It is CRITICAL at any lag.

**An index claiming a redemption the chain does not have is CRITICAL, not
lag.** `stored_status` is monotonic on chain (D2), so the index can never
legitimately be *ahead*. That direction told a user their position was already
spent.

**A duplicate is quarantined, not repaired.** Two rows for one position means
the data is not trustworthy enough to act on, and picking a winner would be
arbitrary. The duplicate is reported *and* the fresher row is still
field-compared, so the run stays useful.

**A phantom is reported but never auto-deleted.** A row with no chain account
means the indexer wrote something it invented. Deleting it silently would
remove the evidence of how, and it is a row the API is currently serving.

## 4. 🔴 Finding R-29 — the reconciler cannot repair what the brief assumes

**Found by running the repair against a real Postgres, not by reading the
code.** Severity: design-level. It changes the documented architecture.

`positions_guard` (`drizzle/0002_hardening.sql`) raises on any UPDATE that
changes `unlock_ts`, `amount_received`, `token_mint`, `product`, `created_ts`,
`asset` or `position_pda` — invariant D4. The reconciliation design says the
chain always wins and the row is rewritten.

**Those two statements are incompatible for exactly the fields that matter
most financially.** A `PRINCIPAL_MISMATCH` repair is not merely discouraged;
it is refused by the database:

```
D4 violation: immutable position field modified on 7a7W4f… (asset 557Zm…)
```

Asserted directly in `reconcile-db.test.ts`, so the reason for the design
decision is itself tested rather than only documented.

**Resolution: those divergences are `ALERT_ONLY`.** The alternatives are both
worse:

- grant the reconciler the right to rewrite immutable financial terms — which
  means *something in the system can silently rewrite a maturity date*, the
  one bug D4 exists to make impossible; or
- delete and re-insert the row to get around the trigger — which destroys
  `created_slot`, `first_sig` and the audit trail of how the wrong value got
  there.

So the reconciler reports and stops. Correcting one of these is a deliberate,
audited operation, not a background job. `IMMUTABLE_CODES` in `types.ts`
carries the reasoning, and `planRepairs` throws if one is ever marked
repairable.

## 5. 🟡 Finding R-30 — the chain's collection pubkey is not the database's collection id

Also found by execution. The first version of `store.ts` wrote
`ChainPosition.collection` straight into `positions.collection_id` and failed
on a foreign key.

They are different namespaces: `collection_id` is a text slug
(`coll-house-1`), while the chain's value is the 32-byte Core collection
address. `collections.core_collection` is the join, and it is UNIQUE, so the
mapping is exact. The store now resolves it.

The consequence is worth recording: **a position whose Core collection the
database has never indexed is not repairable by the reconciler at all.** The
collection carries product data — slug, tier, name, royalty — that does not
exist on chain, so the reconciler cannot invent it, and the ingest path must
create it first. That is reported as `RepairBlockedError`, which the runner
counts separately from a slot-guard miss: a guard miss resolves itself on the
next sweep, and this does not.

A `false` return there would have made a permanently broken position look like
a transient race on every single run, forever.

## 6. Executed results

### 6.1 Pure comparison core — 47 tests, PostgreSQL not required

| Group | Tests |
|---|---|
| healthy system reconciles to nothing | 4 |
| missing indexer data | 4 |
| corrupted indexer data | 7 |
| delayed indexer data | 6 |
| duplicated indexer data | 4 |
| custody divergence is an alarm, never a repair | 11 |
| rerun behaviour, undecodable accounts, port shape | 7 |
| strict decoding and base58 | 4 |
| **total** | **47 passed, 0 failed** |

### 6.2 Against real PostgreSQL 17.6 — 13 tests

| # | Assertion |
|---|---|
| 1 | inserts a position the index was missing |
| 2 | a guarded update applies when `updated_slot` matches exactly |
| 3 | **`positions_guard` refuses an UPDATE to a D4 field even from the reconciler** (R-29) |
| 4 | a guarded update whose expected slot is stale writes **nothing**, and the fresher row survives |
| 5 | an insert whose row appeared in the meantime is a no-op, not a clobber |
| 6 | applying the same report twice writes once |
| 7 | an unknown Core collection raises `RepairBlockedError` (R-30) |
| 8 | the D2 trigger refuses a `REDEEMED → ACTIVE` repair, surfaced as blocked, terminal state stands |
| 9 | **u128 par survives the round trip exactly** — `u64::MAX` through `numeric(39,0)`, unrounded |
| 10 | `recordRun` appends and serialises bigint details without throwing |
| 11 | a clean run is recorded too |
| 12 | end to end: repairs on the first pass, **clean on the second** |
| 13 | a vault shortfall alerts, writes nothing, and the run is still recorded |

**13 passed, 0 failed.** Host: Windows 11, Node 24.12.0, PostgreSQL 17.6,
migrations 0000–0006 applied.

### 6.3 A defect the tests found in the reconciler itself

The first version marked `OWNER_MISMATCH` repairable but `planRepairs` only
ever emitted a position upsert — and a position upsert does not touch `nfts`.
The second run therefore found the same owner divergence, and would have done
so forever. Caught by the "clean on the second run" test, which is in the
suite precisely because a reconciler whose output never goes quiet is one
nobody reads. Fixed with a separate `UPSERT_NFT_OWNER` repair, ordered after
the position upsert so the `nfts.asset → positions.asset` foreign key is
satisfiable.

## 7. Limitations

| ID | Limitation |
|---|---|
| **O-2a** | **No runner.** There is no scheduler, no 15-minute cron, no incremental `updated_slot` cursor and no paging. `runReconciliation` does a full sweep when called, and nothing calls it. |
| **O-2b** | **Never run against a live cluster.** `RpcChainReader` is implemented and type-checked; it has not been pointed at a validator. The `ChainReader` tests use an in-memory reader that encodes the real byte layout. |
| **O-2c** | **Never run against a live indexer.** The pathologies are injected, not observed, because there is no indexer producing real drift yet. |
| **O-2d** | No metrics and no paging integration. `custodyAlert` is returned and logged; nothing escalates it. The policy that a custody divergence pages on-call is unimplemented. |
| **O-2e** | `getProgramAccounts` is unpaged and unfiltered by slot. Fine at current scale, and a full sweep over a large account set will need the cursor in O-2a. |
| **O-2f** | The position discriminator is passed in as a base58 string rather than derived; a wrong value yields an empty sweep that looks clean. It should be derived and asserted at startup. |
| **O-2g** | The reconciler's database credential does not exist. It needs write access to `positions` and `nfts`, which `phew_api` deliberately does not have. See O-3b. |
| **O-2h** | Approach B for Token-2022 would make `compareVault` alert on every healthy fee-bearing position, since the vault would legitimately hold the gross while par is the net. Tracked as P-11 in `token-2022-policy.md`. |

**O-2 is therefore partially closed:** the comparison logic and the storage
layer are implemented and executed, including against a real database. The
operational component — scheduled, running, paging a human — is not built.

## 8. Reproducing

```bash
cd backend
npm test                 # 158, includes the 47 reconciliation core tests

export DATABASE_URL=postgres://user@host:port/db   # 0000-0006 applied
npm run test:reconcile   # 13
```
