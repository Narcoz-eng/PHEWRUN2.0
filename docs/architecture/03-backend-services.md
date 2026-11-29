# 03 · Backend Services

---

## 1. Deployment shape: modular monolith, service-shaped

One repository, one container image, `ROLE` selects behaviour at boot.

```
ROLE=gateway      → HTTP + WebSocket, no workers
ROLE=indexer      → stream ingest for PROGRAMS=…, no HTTP except /health
ROLE=worker       → BullMQ consumers for QUEUES=…
ROLE=scheduler    → cron-like triggers, leader-elected
```

**Why not microservices on day one.** The services below share one domain model, one set of invariants, and one database. Splitting them into separately-deployed processes immediately buys network partitions between modules that would otherwise be function calls, distributed transactions where a `BEGIN` would do, and version-skew between six repos — all before there is traffic to justify any of it.

**Why service-shaped anyway.** Each module owns its tables, exposes a typed interface, and never reaches into another module's internals. A module can be lifted into its own deployment the week its scaling profile diverges, without a rewrite. The boundaries are real; only the process count is deferred.

Enforced mechanically:

```
src/modules/<module>/
  index.ts        ← the only legal import path from outside
  service.ts      ← business logic
  repo.ts         ← the ONLY place this module's tables are touched
  schema.ts       ← Zod + Drizzle
```

A lint rule (`no-restricted-imports`) fails CI on any `../other-module/repo` import. Cross-module reads go through the owning module's interface.

| Module | Owns (writes) | Reads |
|---|---|---|
| `catalog` | `tokens`, `collections`, `traits`, `generation_commitments` | — |
| `positions` | `positions`, `nfts`, `grid_items` | catalog |
| `market` | `listings`, `offers`, `trades` | positions, catalog |
| `ledger` | `fee_ledger`, `coupon_claims` | positions |
| `ingest` | `chain_events`, `indexer_state`, `slot_gaps`, **projections into positions/market/grid_items** | all |
| `identity` | `wallets`, `auth_nonces` | — |
| `notify` | `notifications` | positions, market |
| `admin` | `audit_log` | all |

`ingest` is the deliberate exception: it is the single writer of chain-derived truth and therefore holds write access across projection tables. Every other module treats those tables as read-only. This keeps "who can write a position?" answerable in one word.

---

## 2. Gateway

Fastify. Stateless. The only internet-facing component.

**Plugin order matters and is fixed:**

```
requestId → structuredLogger → cors → helmet → rateLimit
  → bodyLimit(64kb) → zodValidation → auth(optional) → cache → route
  → errorSerializer(RFC 9457)
```

Responsibilities, and nothing beyond them:

| Does | Does not |
|---|---|
| Validate input against Zod schemas | Contain business logic |
| Enforce rate limits and auth | Write to any table except via a module interface |
| Read-through Redis cache | Talk to RPC directly (except `/verify`) |
| Compute `state` from `server_time` | Persist computed state |
| Serialise errors | Hold secrets beyond the JWT key |

**Read-through cache with stampede protection.** A trending collection would otherwise send every concurrent miss to the same replica query:

```ts
async function cached<T>(key: string, ttl: number, fn: () => Promise<T>): Promise<T> {
  const hit = await redis.get(key);
  if (hit) return JSON.parse(hit);

  const lock = await redis.set(`lock:${key}`, '1', { NX: true, PX: 5000 });
  if (!lock) {                                   // someone else is computing it
    const stale = await redis.get(`stale:${key}`);
    if (stale) return JSON.parse(stale);         // serve slightly old rather than pile on
    await sleep(60);
    return cached(key, ttl, fn);
  }
  try {
    const v = await fn();
    const s = JSON.stringify(v);
    await redis.multi()
      .setEx(key, ttl, s)
      .setEx(`stale:${key}`, ttl * 10, s)        // stale-while-revalidate backstop
      .exec();
    return v;
  } finally { await redis.del(`lock:${key}`); }
}
```

One database query per key per TTL regardless of concurrency. Under a traffic spike the system serves marginally staler data instead of collapsing — the correct trade for cosmetic read data.

**Replica routing.** Reads go to replicas; the gateway checks `pg_last_xact_replay_timestamp()` every 5 s and evicts any replica lagging > 10 s, falling back to the primary with a counter. Requests carrying a fresh optimistic overlay for that wallet bypass the cache entirely.

---

## 3. tx-builder

Pure function of `(request, chain state) → unsigned transaction`. No database writes.

```
validate input (Zod)
  → fetch authoritative accounts from RPC (never from our DB)
  → run domain validation (extensions, balance, lock state, ownership)
  → build instructions
  → compress with an Address Lookup Table
  → simulate → capture compute units, surface program errors as problem+json
  → set compute budget = simulated × 1.2
  → set priority fee from the recent-fee oracle
  → attach recent blockhash + last_valid_block_height
  → serialise, return with fee breakdown and disclosures
```

Four decisions worth stating:

**Validation reads the chain, not our database.** The DB may be stale; a transaction built on stale state fails at the wallet with an opaque error. One extra RPC round-trip buys a clean, specific `409`/`422` before the user is asked to sign.

**Simulation is mandatory.** It catches the failure at our boundary where we can explain it, instead of at the wallet where the user sees `0x1771`.

**Priority fees come from a live oracle.** `getRecentPrioritizationFees` over the writable accounts the transaction touches, 75th percentile, floored and capped. A fixed fee is either wasteful or fails during congestion.

**Address Lookup Tables are not optional.** A lock transaction touches ~19 accounts; the Core mint and Raydium adapters push LP locks well past comfortable limits. One ALT per program, created at deploy, versioned in config.

Stateless and CPU-bound, so it scales on replica count. It is also the only path that hits RPC per request, which is why it carries the tightest rate limit.

---

## 4. Workers

BullMQ on Redis. Every job is idempotent, bounded, and retried with exponential backoff.

| Queue | Concurrency | Attempts | Backoff | Priority |
|---|---|---|---|---|
| `backfill` | 2 | ∞ | 2s → 5 min | **critical** |
| `reconcile` | 1 | 5 | 30s → 10 min | **critical** |
| `reveal` | 2 | 20 | 10s → 5 min | high |
| `aggregate` | 4 | 3 | 5s | normal |
| `metadata` | 8 | 10 | 30s → 1 h | low |
| `render` | 4 | 5 | 1 min | low |
| `notify` | 8 | 5 | 10s | low |

**Backpressure policy — shed cosmetics, never correctness.** When Redis queue depth crosses thresholds the scheduler degrades in a fixed order:

```
depth > 10k   → pause `render`, `metadata`
depth > 25k   → pause `notify`, `aggregate`   (stats go stale; nothing breaks)
depth > 50k   → alert, stop accepting new `metadata` jobs at the producer
never paused  → `backfill`, `reconcile`
```

Art can lag for an hour with zero financial consequence. Indexing cannot lag for a minute without the product lying about position states.

### 4.1 reveal-crank

The only worker holding a keypair — a hot wallet funded with a small SOL float, rotated monthly, with a balance alarm.

```
collect PENDING_REVEAL positions, ordered by seq, batch ≤ 64
  → request ORAO VRF for the batch
  → await fulfilment (poll, timeout 5 min → retry)
  → submit reveal tx (on-chain Fisher–Yates assignment)
  → indexer picks up the REVEALED event → enqueue metadata + render
```

**Leader-elected** via Redis `SET NX PX` with a 30 s lease, renewed every 10 s. Two cranks racing would waste VRF requests, not corrupt anything — assignment is on-chain and idempotent — but waste is still worth preventing.

**Liveness is a product guarantee, not an SLA promise.** The on-chain reveal instruction is permissionless. If our crank dies permanently, any user can reveal their own position, and a `PENDING_REVEAL` asset is fully transferable and fully redeemable regardless. A crank outage is a cosmetic incident by construction ([blueprint §D.5](../00-master-blueprint.md)).

### 4.2 metadata and render

Consumes `REVEALED`, writes the JSON, renders or ingests the image, uploads, invalidates CDN, updates `nfts`.

Per [the brief's §11](../00-master-blueprint.md), this module **does not generate collection artwork**. It is an ingestion and composition pipeline with a pluggable provider:

```ts
interface ArtProvider {
  readonly collectionId: string;
  resolve(input: { seq: number; band: RarityBand; traits: TraitSet }):
    Promise<{ imageUrl: string; traits: TraitSet; width: number; height: number }>;
}
```

Three implementations ship: `PrecomputedPoolProvider` (a finished collection uploaded by an external art pipeline — the expected production path), `LayerCompositionProvider` (composes from a trait library), and `PlaceholderProvider` (procedural, dev only). **The backend never assumes how an image was made.** Swapping in a professionally-produced collection is a config change and an asset upload, not a code change.

### 4.3 aggregator

Incremental rollups. Delta updates inline with the indexer transaction where exact (`listed_count`, `minted_count`); debounced recomputation where windowed (`volume_24h`, `median_deviation_bps`, ranks). Nightly exact recount of `owner_count` to correct any accumulated delta drift.

---

## 5. RPC layer

Shared client used by `tx-builder`, `indexer`, `reconciler`.

```ts
const pool = new RpcPool([
  { name: 'helius',  url: HELIUS,  weight: 70, capabilities: ['das','geyser','archive'] },
  { name: 'triton',  url: TRITON,  weight: 30, capabilities: ['das','geyser','archive'] },
  { name: 'public',  url: PUBLIC,  weight: 0,  capabilities: [] },   // emergency only
]);
```

- **Health scoring** on rolling error rate and p95 latency; a provider below threshold is removed for 60 s then probed.
- **Circuit breaker** per provider — 5 consecutive failures opens it.
- **Hedged requests** on latency-critical reads: fire the second provider at p95, take the first answer. Used for `/verify` and tx building, not for bulk indexing.
- **Capability routing** — DAS queries and Geyser only to providers that advertise them.
- Per-provider rate limiting so we do not get ourselves banned during a backfill storm.

Two providers is a deliberate minimum. A single-provider outage must not be able to take the product down, and it is the most common real-world Solana incident.

---

## 6. Caching layers

| Layer | Holds | TTL | Invalidated by |
|---|---|---|---|
| CDN | images, metadata JSON, static | immutable (content-hashed) | new URL |
| CDN | `GET /collections`, `/items` | 10 s, SWR 30 s | TTL |
| Redis | list responses | 10–30 s | TTL + event-driven purge |
| Redis | `collection_stats` | 30 s | aggregator write |
| Redis | per-wallet optimistic overlay | 90 s | indexer finalisation |
| Redis | rate-limit buckets | window | — |
| Postgres | `grid_items` read model | — | indexer |

**Event-driven purge.** When the indexer applies a listing change it publishes to `cache:purge`, and gateways drop the affected collection keys. TTL is the floor on staleness; purge usually beats it.

**Images are content-hashed and immutable** (`/i/<sha256>.webp`), so the heaviest bytes in the product never revalidate and never need purging.

---

## 7. Configuration and secrets

| | |
|---|---|
| Config | Env vars validated by a Zod schema **at boot**; the process refuses to start on a malformed value |
| Secrets | Cloud secret manager, injected at runtime. Never in env files, images, or the repo. |
| Program IDs, ALTs, cluster | Per-environment config files, committed, reviewed |
| Crank keypair | Secret manager, 30-day rotation, balance alarm, **hard cap on holdings** |
| JWT signing key | Rotating pair (current + previous) so rotation never invalidates live sessions |

Nothing signing-capable is ever exposed to the gateway process. The crank keypair exists only in the `scheduler` role's memory.

---

## 8. Health, readiness, shutdown

```
GET /health   → 200 always if the process is alive (liveness)
GET /ready    → 200 only if: DB reachable, Redis reachable,
                             ≥1 RPC healthy, replica lag < 10 s      (readiness)
GET /metrics  → Prometheus (internal only)
```

**Graceful shutdown** on `SIGTERM`: stop accepting connections → drain in-flight requests (max 25 s) → let BullMQ finish active jobs → release advisory locks and the crank lease → close pools. Kubernetes `terminationGracePeriodSeconds: 40`.

The indexer's shutdown matters most: it must **commit or abandon the current slot batch atomically**, never partially. Since each batch is a single Postgres transaction, an abrupt kill rolls back cleanly and the watermark simply replays that slot on restart.

---

## 9. Scaling profile

| Component | Bottleneck | Scale by | Ceiling before redesign |
|---|---|---|---|
| gateway | CPU (JSON serialisation) | replicas | ~none |
| tx-builder | RPC latency | replicas + hedging | provider rate limits |
| indexer | Single writer, Postgres write throughput | vertical; shard by program | ~5k events/s |
| reconciler | `getProgramAccounts` cost | paging, off-peak scheduling | ~2 M accounts/sweep |
| Postgres primary | Write IOPS | bigger instance, then partition | ~10 k writes/s |
| Read replicas | Connections | more replicas | ~none |
| Redis | Memory | cluster mode | ~50 GB |
| render | CPU | replicas | ~none (19 ms/image measured) |

The first thing to break at genuine scale is the **single-writer indexer**, and the planned answer is sharding by program — already possible because each program has an independent watermark and advisory lock. Sharding further (by position PDA range) is possible but unnecessary below roughly 100× the V1 target.

**V1 capacity target:** 2,000 req/s read, 50 req/s tx-build, 500 concurrent WebSocket clients, 10 M events, 500 k positions. Load-tested before launch with k6 against a seeded mainnet-fork fixture; results recorded in the runbook.
