# 00 · System Overview

**Status:** Architecture for review · **Date:** 2026-11-27 · **Depends on:** [master blueprint](../00-master-blueprint.md) v0.3

---

## 1. The one fact that shapes everything

**The Phew Run backend holds no keys and signs nothing.**

It builds *unsigned* transactions for the user's wallet to sign, and it indexes what the chain subsequently says happened. It can never move a user's funds, authorise a redemption, or alter a position. On-chain state is authoritative; the database is a **queryable cache of it**.

That single constraint gives the system an unusually friendly scaling shape:

| | Share of traffic | Nature | Scaling lever |
|---|---|---|---|
| **Reads** (grids, collections, portfolios, NFT pages) | ~95 % | Cacheable, eventually-consistent, derived from chain | Read replicas + Redis + CDN. Scales horizontally almost without limit. |
| **Transaction builds** | ~4 % | Stateless CPU, no DB writes | Add stateless pods. Trivially horizontal. |
| **Indexing** | ~1 % (but 100 % of correctness) | Single-writer, ordered, must not lose events | Partitioned, idempotent, single logical writer per program. Scales *vertically* and by sharding on program. |

There is no "hot write path" competing with reads for the same rows, because users never write to our database directly — the chain does, via the indexer. Designing for high traffic therefore means **making the read path fast and the indexer never wrong**, which are largely independent problems.

---

## 2. System map

```mermaid
flowchart TB
  subgraph chain["Solana — authoritative"]
    LOCK["phew_lock<br/>vaults · positions · redemption"]
    REG["phew_registry<br/>collections · rarity · VRF"]
    MKT["phew_market<br/>escrow · settlement"]
    CORE["mpl-core"]:::ext
    RAY["Raydium CLMM/CPMM"]:::ext
    ORAO["ORAO VRF"]:::ext
  end

  subgraph edge["Edge"]
    CDN["CDN<br/>images · metadata · static"]
    WAF["WAF / rate limit"]
  end

  subgraph api["API tier — stateless, autoscaled"]
    GW["Fastify gateway<br/>REST + WS"]
    TXB["tx-builder<br/>unsigned tx assembly"]
    AUTH["wallet auth<br/>SIWS nonce + JWT"]
  end

  subgraph work["Workers — queue driven"]
    IDX["indexer<br/>Yellowstone gRPC"]:::crit
    REC["reconciler<br/>full-state crawl"]:::crit
    REV["reveal crank"]
    MET["metadata + render"]
    NOT["notifier"]
    AGG["aggregator<br/>stats rollups"]
  end

  subgraph data["Data"]
    PG[("PostgreSQL 16<br/>primary")]
    RR[("read replicas ×2")]
    RD[("Redis<br/>cache · queues · pubsub")]
    S3[("Object store")]
    AR["Arweave"]:::ext
  end

  U["Browser / wallet"] --> WAF --> GW
  U -.->|"signs + submits"| LOCK
  U --> CDN
  GW --> AUTH
  GW --> TXB
  GW --> RR
  GW --> RD
  TXB -.->|"simulate / blockhash"| RPC["RPC pool<br/>Helius → Triton"]:::ext
  IDX <--> RPC
  REC <--> RPC
  LOCK & REG & MKT -->|"events"| IDX
  IDX --> PG
  REC --> PG
  AGG --> PG
  PG --> RR
  MET --> S3 --> CDN
  MET --> AR
  IDX --> RD
  RD -->|"pub/sub fanout"| GW
  NOT --> U

  classDef ext fill:#1e2430,stroke:#3a4356,color:#9aa5b5
  classDef crit stroke:#e0a020,stroke-width:2px
```

---

## 3. Services and their one job

| Service | Job | Stateful? | Scale by |
|---|---|---|---|
| `gateway` | REST + WebSocket, auth, validation, caching, rate limits | No | Replicas |
| `tx-builder` | Assemble unsigned versioned transactions, simulate, price priority fees | No | Replicas |
| `indexer` | Ingest chain events → canonical rows. **Single logical writer.** | Yes (watermark) | One per program; vertical |
| `reconciler` | Periodically re-derive DB from `getProgramAccounts`; repair drift | Yes (cursor) | Scheduled |
| `reveal-crank` | Request ORAO VRF, submit batched reveal txs | Yes (keypair) | Single, leader-elected |
| `metadata` | Compose/ingest artwork, write metadata, upload, invalidate CDN | No | Queue depth |
| `aggregator` | Incremental rollups: floor, volume, counts, rarity ranks | Yes | Scheduled + event-driven |
| `notifier` | Push/email/WS alerts from events | No | Queue depth |

**Deployment shape: modular monolith, service-shaped.** One repo, one deployable image, `ROLE` env var selects which workers run. Clean module boundaries and no shared DB writes across modules, so any module can be extracted into its own deployment the day its scaling profile diverges — without a rewrite. Extracting on day one would buy distributed-systems problems before we have the traffic to justify them.

---

## 4. The three request paths

### 4.1 Read (95 % of traffic)

```
Browser → CDN (static/images)
        → WAF → gateway
            → Redis  (hit: ~1 ms, return)
            → read replica (miss: 2–15 ms)
            → Redis SETEX
```

Rules, enforced in review:
- **Every list endpoint is cursor-paginated.** `OFFSET` is banned — it degrades linearly and breaks under concurrent inserts.
- **No aggregate is computed at read time.** Floor price, listed count, volume, owner count and rarity rank are all *columns* maintained by the `aggregator`, never `COUNT(*)`/`MIN()` over a live table.
- **No N+1.** List endpoints return denormalised rows; the grid needs zero joins.
- Reads go to replicas. The primary serves the indexer and nothing else except read-your-writes cases (§4.2).

### 4.2 Write-ish (transaction building, ~4 %)

The user is the writer; we only prepare. Flow:

```
POST /tx/lock  → validate inputs against chain-sourced state
               → build versioned tx (ALT-compressed)
               → simulate (compute units, error surfacing)
               → attach priority fee from recent-fee oracle
               → return base64 unsigned tx + expiry slot
Browser        → wallet signs → submits to RPC directly
POST /tx/track → we record the signature for optimistic UI only
```

We never submit on the user's behalf in V1. The browser submitting directly removes us from the critical path of their money.

**Read-your-writes:** after a user signs, their own UI needs to see the result before the indexer catches up. Solved with an **optimistic overlay** in Redis keyed by wallet, TTL 90 s, merged into that user's responses only, and clearly flagged `pending: true`. It never enters the shared cache and never affects another user's view.

### 4.3 Ingest (1 % of traffic, 100 % of correctness)

Covered in [07 · Indexing and reconciliation](07-indexing-and-reconciliation.md). The short version: ordered ingest with a slot watermark, idempotent upserts keyed by `(signature, instruction_index)`, gap detection, and a reconciler that can rebuild the entire database from chain state alone.

---

## 5. Consistency model — stated plainly

| Data | Source of truth | Freshness target | If stale |
|---|---|---|---|
| Position terms, status, ownership | **Chain** | p95 < 2 s after finalisation | UI shows `last_verified_slot`; redemption unaffected (reads chain at signing) |
| Listings, offers, escrow | **Chain** | p95 < 2 s | Settlement re-validates on-chain; a stale listing fails safely |
| Floor, volume, counts | Derived | < 30 s | Cosmetic |
| Rarity rank | Derived, deterministic | Recomputed on supply change | Cosmetic |
| Images, metadata | Our pipeline | Minutes | Cosmetic — never blocks redemption (blueprint I8) |

**The rule that makes this safe:** nothing the backend can get wrong is allowed to affect whether, when, or how much a user can redeem. The worst a total backend failure can do is make the site unhelpful.

---

## 6. High-traffic design decisions

| Concern | Decision | Why |
|---|---|---|
| Pagination | Keyset/cursor only, `(sort_key, id)` tuples | Constant-time at any depth |
| Aggregates | Incrementally maintained columns + `collection_stats` table | A 9,420-item collection must not `COUNT(*)` per request |
| Hot grid query | Covering index on `(collection_id, status, price_lamports, nft_id)` | Index-only scans for the busiest query in the product |
| Event volume | `events` and `activity` **partitioned monthly**, detached and archived after 13 months | Keeps indexes small and vacuum cheap |
| Cache | Redis, 5–30 s TTL on list endpoints, keyed by normalised query | Absorbs the thundering herd on a trending collection |
| Cache stampede | `SETNX` lock + stale-while-revalidate | One DB query per key per TTL, not N |
| WebSocket | Redis pub/sub fanout; gateway holds sockets, workers publish | Gateways stay stateless and horizontally scalable |
| Images | Pre-rendered to object store, served via CDN, immutable URLs with content hash | Zero origin traffic for the heaviest bytes |
| Rate limits | Token bucket in Redis, per-IP and per-wallet, stricter on `tx/*` | Transaction building is the only CPU-expensive path |
| RPC | Provider pool with health scoring and automatic failover | Single-provider outage must not take the product down |
| Connection pooling | PgBouncer in transaction mode; app pool ≤ 20/pod | Postgres dies of connection count long before CPU |
| Backpressure | BullMQ with bounded queues; shed metadata work before indexing work | Degrade cosmetics, never correctness |

**Capacity target for V1:** 2,000 req/s sustained read, 50 req/s transaction builds, 500 concurrent WebSocket clients, 10 M indexed events, 500 k positions. Sized in [13 · Infrastructure](13-infrastructure-and-deployment.md).

---

## 7. Failure posture

| Failure | Blast radius | Behaviour |
|---|---|---|
| Redis down | Reads slower | Bypass cache, serve from replicas, shed non-essential endpoints |
| Replica lag > 10 s | Stale reads | Serve with explicit `X-Data-Slot` header + UI banner |
| Primary down | No new indexing | Reads continue from replicas; indexer buffers and replays |
| Indexer down | Growing staleness | Watermark gap detected on restart; automatic backfill |
| Both RPCs down | No new data, no tx builds | UI shows last verified slot; **redemption still works** — the wallet talks to the chain, not to us |
| Metadata pipeline down | Placeholder art | Positions fully functional; reveal is cosmetic and retried |
| Entire backend down | Site unavailable | **Funds unaffected and still redeemable** via any Solana client against the program directly |

That last row is the architecture's whole point, and it should be documented publicly.

---

## 8. Document index

| # | Document | Status |
|---|---|---|
| 00 | System overview | this |
| 01 | [Product domain model](01-product-domain-model.md) | ✅ |
| 02 | Smart contract architecture | covered in [blueprint §B/C](../00-master-blueprint.md) — to be extracted |
| 03 | [Backend services](03-backend-services.md) | ✅ |
| 04 | [Database schema](04-database-schema.md) | ✅ |
| 05 | [API specification](05-api-specification.md) | ✅ |
| 06 | Solana infrastructure | pending |
| 07 | [Indexing and reconciliation](07-indexing-and-reconciliation.md) | ✅ |
| 08 | NFT lifecycle | pending |
| 09 | Collection registry | pending |
| 10 | Rarity and randomness | covered in [blueprint §D.5/D.6](../00-master-blueprint.md) |
| 11 | Marketplace architecture | pending |
| 12 | Security threat model | covered in [blueprint §E](../00-master-blueprint.md) — to be extended |
| 13 | Infrastructure and deployment | pending |
| 14 | Testing strategy | covered in [blueprint §G.3–G.6](../00-master-blueprint.md) |
| 15 | Observability and operations | pending |
| 16 | Implementation roadmap | pending |
