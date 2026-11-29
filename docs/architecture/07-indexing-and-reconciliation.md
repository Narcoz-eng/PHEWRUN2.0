# 07 · Indexing and Reconciliation

The database is a cache of the chain. This document defines how that cache is filled, how it detects that it is wrong, and how it repairs itself without human intervention.

**The governing requirement:** the system must be able to rebuild its entire indexed state from on-chain data alone, with no dependency on any backup, log, or prior database.

---

## 1. Why indexing is the hardest part

Everything else in the backend is stateless or cacheable. The indexer is the only component that must be **ordered, exactly-once in effect, and never silently wrong**. Three properties make that hard:

1. **Streams drop.** WebSocket and gRPC connections die mid-slot. Anything delivered during the gap is simply never seen again unless we go looking.
2. **Solana has forks.** A transaction observed at `confirmed` can vanish. Writing on `confirmed` without a correction path means permanently recording events that never happened.
3. **Retries duplicate.** Any at-least-once transport will redeliver. A position credited twice is a financial misstatement, even if only in our mirror.

The design answers each one structurally rather than with retry logic.

---

## 2. Ingest architecture

```mermaid
flowchart LR
  subgraph src["Sources, in priority order"]
    GY["Yellowstone gRPC<br/>(Geyser) — primary"]
    WS["WS logsSubscribe<br/>— fallback"]
    RPC["getSignaturesForAddress<br/>— backfill + audit"]
  end
  GY --> Q["ordered channel<br/>per program"]
  WS --> Q
  RPC --> Q
  Q --> DEC["decode<br/>Anchor IDL + Core"]
  DEC --> APP["apply<br/>single tx per slot batch"]
  APP --> PG[("positions · nfts · listings<br/>grid_items · chain_events")]
  APP --> WM["watermark<br/>indexer_state"]
  APP --> PUB["Redis pub/sub<br/>→ WebSocket fanout"]
  WM --> GAP["gap detector"]
  GAP -->|"hole found"| RPC
  REC["reconciler<br/>getProgramAccounts"] --> PG
```

**Primary transport: Yellowstone gRPC.** Account updates plus transaction streams with slot and commitment metadata, far better throughput and ordering than `logsSubscribe`, and it delivers **account state** rather than only logs — which matters because account state is what the reconciler compares against.

**Fallback: `logsSubscribe` + `getTransaction`.** Lower fidelity and chattier, kept because it depends on a different provider surface. If Geyser is down at the provider, plain RPC usually is not.

**Single logical writer per program.** Exactly one indexer instance owns writes for `phew_lock`; another owns `phew_market`; another `phew_registry`. Enforced with a Postgres advisory lock, so a misconfigured second pod blocks rather than races:

```sql
SELECT pg_try_advisory_lock(hashtext('indexer:phew_lock'));
```

Concurrency comes from the programs being independent, not from parallelising one stream. Ordering within a program is worth more than throughput we do not need.

---

## 3. Commitment policy

| Commitment | Used for | Written to |
|---|---|---|
| `processed` | never | — |
| `confirmed` | optimistic UI only | Redis overlay, TTL 90 s, `pending: true` |
| **`finalized`** | **all database writes** | Postgres |

**We index on `finalized` and nothing else.** Finalized transactions cannot be rolled back, which eliminates fork handling from the database entirely — there is no "undo" path to write, test, or get wrong. The cost is ~13 s of additional latency on a state change, which is invisible to a product whose shortest meaningful interval is a 30-day lock.

The user's own freshly-signed action is covered by the Redis overlay (§6), so the one case where latency would be felt does not hit the database at all.

**Rejected alternative:** index at `confirmed` with a rollback journal. It roughly doubles the indexer's state machine, adds a class of bug that only manifests during network instability — exactly when you least want to be debugging — and buys 13 seconds.

---

## 4. Idempotency

Three layers, each sufficient on its own:

**1 · Natural key.** `chain_events` is keyed `(signature, instruction_index, block_ts)`. Every insert is `ON CONFLICT DO NOTHING`. Replaying an entire month is a no-op.

**2 · Slot-monotonic application.** Every mutable row carries `updated_slot`. Writes are guarded:

```sql
UPDATE positions
   SET stored_status = $2, redeemed_ts = $3, updated_slot = $4
 WHERE position_pda = $1
   AND updated_slot < $4;        -- an older observation can never overwrite a newer one
```

Out-of-order delivery becomes harmless rather than something the transport must prevent.

**3 · Monotonic domain transitions.** The `positions_guard` trigger ([04 §4](04-database-schema.md)) rejects `REDEEMED → ACTIVE` outright. Even a correctly-ordered but logically wrong write fails loudly.

Each slot batch is applied in **one Postgres transaction** covering the normalised rows, `grid_items`, and the watermark. There is no window in which `grid_items` disagrees with `positions`.

---

## 5. Gap detection and backfill

The watermark is the only thing standing between a dropped connection and silent data loss.

```ts
async function applyBatch(stream: string, slot: number, events: Decoded[]) {
  await db.transaction(async tx => {
    const st = await tx.selectWatermark(stream);            // SELECT … FOR UPDATE
    if (slot <= st.lastSlot) return;                        // already applied
    if (slot > st.lastSlot + 1) {
      await tx.recordGap(stream, st.lastSlot + 1, slot - 1); // never skip silently
    }
    await tx.insertEvents(events);                           // ON CONFLICT DO NOTHING
    await tx.applyProjections(events);                       // positions, nfts, grid_items
    await tx.setWatermark(stream, slot);
  });
}
```

A recorded gap is a work item, not a log line. The backfill worker drains `slot_gaps` with `getSignaturesForAddress(program, {minSlot, maxSlot})`, fetches each transaction, and pushes it through the identical decode-and-apply path. **There is no separate backfill code path** — one implementation means one set of bugs and one set of tests.

Gaps arise from: stream disconnects, pod restarts and deploys, provider incidents, and our own crashes. All four are routine. The system treats them as expected rather than exceptional.

**Startup is just a large gap.** A fresh indexer with `last_slot = 0` records a gap from the program's deployment slot to head, and the backfiller walks it. Cold start and incident recovery are the same code.

---

## 6. Read-your-writes without compromising the cache

A user who just signed needs to see their action immediately; ~13 s of finalization latency would feel broken.

```
POST /tx/track { signature }
  → gateway writes Redis:  pending:{wallet} → [{signature, kind, optimisticRow, expiresAt}]
  → TTL 90 s
```

Rules that keep this safe:
- The overlay is **merged only into responses for that wallet**, never into shared cache entries.
- Overlaid rows carry `pending: true` and the UI renders them visibly provisional.
- When the indexer finalises the signature it publishes to Redis and the overlay entry is dropped.
- If the transaction never lands, the TTL expires it and the UI reverts. No cleanup job, no stuck state.
- **The overlay can never produce a redeemable amount or authorise anything.** It is display sugar.

---

## 7. Reconciliation — the component that makes staleness survivable

Event streams can be wrong in ways event streams cannot detect: a decoder bug, a missed instruction variant, a silently truncated backfill. The only reliable check is to re-derive state from accounts and compare.

```ts
// Every 15 minutes, paged, bounded
for await (const page of getProgramAccountsPaged(PHEW_LOCK, {
  filters: [{ memcmp: { offset: 0, bytes: LOCK_POSITION_DISCRIMINATOR }}],
  dataSlice: undefined,
  pageSize: 1000,
})) {
  for (const acct of page) {
    const chain = decodeLockPosition(acct.data);
    const row   = await db.getPosition(chain.pda);
    const diff  = compare(chain, row);           // field-by-field, typed
    if (diff.length) {
      await db.repair(chain, diff);              // chain always wins
      metrics.drift.inc({ field: diff[0].field });
      log.error({ pda: chain.pda, diff }, 'reconciler drift');
    }
  }
}
```

| Property | Decision |
|---|---|
| Frequency | Every 15 min incremental (`updated_slot` cursor); **full sweep nightly** |
| Authority | **The chain always wins.** The reconciler never writes to the chain and never asks a human first. |
| Drift on a financial field | Repair, then **page on-call immediately** — it means the indexer has a bug |
| Drift on a cosmetic field | Repair, log, aggregate into a daily report |
| Zero-drift runs | Recorded too — a reconciler that stops reporting is itself a failure |

**Drift is an alarm, not a feature.** A healthy system reconciles zero rows. The metric to watch is not "drift repaired" trending down — it is "drift repaired" being flatly zero, and any non-zero value being investigated as an indexer defect.

### Full rebuild

The same machinery, unbounded:

```
pnpm indexer rebuild --from-genesis --programs all
```

1. `TRUNCATE` the derived tables (`positions`, `nfts`, `grid_items`, `chain_events`, `collection_stats`).
2. Record one gap from each program's deployment slot to current head.
3. Let the backfiller run.
4. Run a full reconciliation sweep.
5. Compare row counts and checksums against `getProgramAccounts` totals.

Measured on every release against a mainnet-fork fixture, and the wall-clock time is published in the runbook. **If that number is not known, disaster recovery is a hope rather than a plan.**

---

## 8. Derived data: aggregates and ranks

Maintained incrementally by the `aggregator`, never computed at read time.

| Aggregate | Trigger | Method |
|---|---|---|
| `listed_count`, `floor_lamports` | listing created/cancelled/sold | Delta update inside the same transaction |
| `volume_24h/7d` | trade | Rolling window job every 60 s over `trades` |
| `owner_count` | transfer | Delta on owner change; exact recount nightly |
| `minted_count` | lock created | Increment |
| `median_deviation_bps` | listing change | Recompute per collection every 60 s |
| `rank`, `rarity_score` | reveal | Recompute the affected collection; debounced 30 s |
| `par_lamports`, `deviation_bps` | price feed or listing | Refresh every 60 s |

**Floor is nullable and stays nullable.** Deriving it as `MIN(price) WHERE status='OPEN'` over zero rows yields `NULL`, which the API returns and the UI renders as "No listings". It is never coerced to zero.

**Rank recomputation is debounced, not per-event.** An `OPEN` collection's ranks shift whenever supply grows; recomputing on every mint during a busy hour would be pure waste. A 30-second debounce makes rank eventually-correct and cosmetic — which it is.

---

## 9. Failure matrix

| Failure | Detected by | Response | User impact |
|---|---|---|---|
| Geyser stream drops | Heartbeat timeout 30 s | Reconnect; gap recorded and backfilled | Seconds of staleness |
| Provider fully down | Health scoring | Failover to secondary; then WS fallback | Seconds |
| Both providers down | All sources failing | Indexer parks; `/health` degraded; UI shows last verified slot | Stale display; **redemption unaffected** |
| Decoder bug on new variant | Decode error metric | Event quarantined to `chain_events` raw payload, never half-applied; alert | That event invisible until patched |
| Indexer crash loop | Liveness probe | Restart; watermark resumes; gap backfilled | Minutes of staleness |
| Postgres primary down | Write errors | Indexer buffers and retries with backoff; reads continue on replicas | Stale display |
| Silent drift | Reconciler | Auto-repair + page | Brief wrong display |
| Total data loss | — | Full rebuild from chain (§7) | Extended outage; **no funds affected** |

The invariant across every row: **a backend failure can degrade what we show, never what a user can do with their money.** Redemption signs against the program directly, so it works even if every component in this document is down.

---

## 10. What we monitor

```
indexer_lag_slots{stream}              -- alert > 150 (~60 s)
indexer_lag_seconds{stream}            -- alert > 60
indexer_events_applied_total{kind}
indexer_decode_errors_total{program}   -- alert on any
slot_gaps_open                         -- alert > 0 for 5 min
reconciler_drift_total{field}          -- PAGE on any financial field
reconciler_last_success_timestamp      -- alert if > 45 min
grid_items_vs_positions_delta          -- invariant check, alert on any
rpc_provider_health{provider}
replica_lag_seconds
```

Two SLOs the on-call rota is judged on:

- **Freshness:** p95 position state reflects chain within **30 s** of finalisation.
- **Correctness:** reconciler drift on financial fields is **zero**, measured daily. Any non-zero day is an incident with a written post-mortem.
