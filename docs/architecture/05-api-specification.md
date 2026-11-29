# 05 · API Specification

REST + WebSocket over HTTPS. Fastify, JSON, OpenAPI 3.1 generated from Zod schemas so the spec cannot drift from the implementation.

Base: `https://api.phewrun.io/v1`

---

## 1. Rules that apply to every endpoint

**The API cannot authorise anything.** There is no endpoint that moves funds, approves a redemption, or alters a position. Write endpoints either (a) return an *unsigned* transaction for the wallet to sign, or (b) mutate cosmetic user preferences. Any proposed endpoint that does not fit one of those two shapes is a design error.

| Rule | Detail |
|---|---|
| Pagination | Cursor only. `?cursor=<opaque>&limit=<1..100>`. **`offset` is not accepted** and returns `400`. |
| Response envelope | `{ data, meta }`. `meta` always carries `server_time` and, for chain-derived data, `data_slot`. |
| State | `ACTIVE_LOCKED` / `UNLOCKED` / `REDEEMED` is **computed at response time** from `server_time`. Never stored, never cached across the boundary. |
| Amounts | Token amounts are decimal **strings** in base units (`"12500000000"`) plus `decimals`. Never JSON numbers — `u64` exceeds `Number.MAX_SAFE_INTEGER`. |
| Prices | `price_lamports` as a string. |
| Nulls | `floor_lamports: null` means *no listings*, never `0`. |
| Errors | RFC 9457 problem+json. |
| Idempotency | `Idempotency-Key` header required on `POST /tx/*`; replay returns the original response for 10 min. |
| Caching | `Cache-Control` + `ETag` on all `GET`. Clients must honour `304`. |
| Auth | Public by default. Wallet-scoped endpoints need a JWT from §3. |
| Versioning | URL major version. Additive changes only within a version. |

### Error shape

```json
{
  "type": "https://phewrun.io/errors/position-locked",
  "title": "Position is still locked",
  "status": 409,
  "detail": "Position matures at 2027-03-14T00:00:00Z (472 days remaining).",
  "instance": "/v1/tx/redeem",
  "unlock_ts": 1804032000,
  "server_time": 1764201600
}
```

| Code | Meaning |
|---|---|
| `400` | Validation failure; `errors[]` lists field paths |
| `401` / `403` | Missing or wrong-wallet JWT |
| `404` | Unknown asset/position/collection |
| `409` | Chain-state conflict (locked, already redeemed, listing gone) |
| `422` | Semantically valid but rejected (unsupported mint extension) |
| `429` | Rate limited; `Retry-After` + `X-RateLimit-*` |
| `503` | RPC unavailable; `Retry-After`. Includes `last_known_slot`. |

---

## 2. Shared object shapes

```ts
type Position = {
  position_pda: string;
  asset: string;
  collection_id: string;
  product: 'TOKEN_LOCK' | 'LP_CPMM' | 'LP_CLMM';

  token: { mint: string; symbol: string; name: string; decimals: number; logo_url: string | null };
  amount_received: string;          // base units
  par_lamports: string | null;      // par valued in lamports; null if unpriced

  created_ts: number;
  unlock_ts: number;                // immutable, forever
  state: 'ACTIVE_LOCKED' | 'UNLOCKED' | 'REDEEMED';   // computed
  seconds_to_unlock: number;        // 0 when matured
  redeemable: boolean;              // state === 'UNLOCKED'
  transferable: boolean;            // true unless burned — independent of redeemable
  financial_tier: 'BRONZE' | 'SILVER' | 'GOLD' | 'DIAMOND';

  owner: string;
  original_depositor: string;

  redeemed_ts: number | null;
  disposition: 'BURN' | 'KEEP' | null;

  coupon: { accrued: string; mint_a: string; mint_b: string } | null;  // LP_CLMM only
  amm: { program: string; pool: string; tick_lower: number; tick_upper: number } | null;

  updated_slot: number;
};

type Nft = {
  asset: string;
  collection: { id: string; name: string; avatar_url: string | null };
  owner: string;
  reveal_status: 'PENDING_REVEAL' | 'REVEALED';
  rarity_band: 'COMMON'|'RARE'|'EPIC'|'LEGENDARY'|'MYTHIC' | null;
  rank: number | null;
  image_url: string | null;         // null is valid and must not break the client
  metadata_uri: string | null;
  traits: Array<{ category: string; name: string; share_bps: number }>;
  provenance: { vrf_request: string | null; roll: number | null;
                applicable_bps: number | null; rarity_table_version: number | null;
                draw_attempts: number } | null;
  burned: boolean;
};

type Listing = {
  id: string; asset: string; seller: string; escrow_pda: string;
  price_lamports: string; status: 'OPEN'|'SOLD'|'CANCELLED'|'INVALID';
  deviation_bps: number | null;     // vs par; negative = discount
  created_slot: number;
};

type GridItem = {                   // the denormalised row the grid renders
  asset: string; collection_id: string; token_symbol: string;
  image_url: string | null;
  rarity_band: string | null; rank: number | null;
  state: 'ACTIVE_LOCKED'|'UNLOCKED'|'REDEEMED';
  seconds_to_unlock: number;
  par_lamports: string | null;
  price_lamports: string | null;    // null = not listed
  deviation_bps: number | null;
  last_sale_lamports: string | null;
  financial_tier: string;
  product: string;
};
```

`redeemable` and `transferable` ship as **separate booleans**, never collapsed into one status string. The domain treats them as independent axes ([01 §2.3](01-product-domain-model.md)) and the wire format enforces that so no client can conflate them.

---

## 3. Authentication — Sign In With Solana

No passwords, no email, no custody of anything.

| Method | Route | Auth | Purpose |
|---|---|---|---|
| `POST` | `/auth/nonce` | — | `{ wallet }` → `{ nonce, statement, expires_at }` (5 min TTL) |
| `POST` | `/auth/verify` | — | `{ wallet, nonce, signature }` → `{ access_token, expires_in }` |
| `POST` | `/auth/logout` | JWT | Revoke |

JWT: 24 h, `sub = wallet`, HS256 with rotating secret. **A JWT proves wallet ownership for reading private preferences. It authorises nothing on-chain** — every state change still requires a fresh transaction signature.

Nonces are single-use and deleted on verify, which kills signature replay.

---

## 4. Discovery and market

### `GET /items`
The Explore grid. Highest-traffic endpoint in the product.

| Param | Type | Notes |
|---|---|---|
| `collection_id` | string | |
| `band` | enum | repeatable |
| `tier` | enum | repeatable |
| `state` | `locked`\|`unlocked`\|`redeemed` | predicate on `unlock_ts` |
| `listed` | bool | |
| `below_par` | bool | the signature Phew Run filter |
| `product` | enum | `LP_CLMM` ⇒ coupon-bearing |
| `min_price` / `max_price` | lamports string | |
| `traits` | `category:name`, repeatable | |
| `sort` | `price_asc`\|`price_desc`\|`rank_asc`\|`deviation_asc`\|`unlock_asc`\|`recent` | default `price_asc` |
| `cursor`, `limit` | | `limit` ≤ 100, default 48 |

```json
{
  "data": [ /* GridItem[] */ ],
  "meta": {
    "cursor": "eyJwIjoiMTkyMDAwMDAwMCIsImEiOiI3eEtY…",
    "has_more": true,
    "server_time": 1764201600,
    "data_slot": 312884019,
    "facets": { "bands": {"COMMON": 412, "MYTHIC": 3}, "listed": 84, "below_par": 21 }
  }
}
```

`Cache-Control: public, max-age=10, stale-while-revalidate=30`. Facets come from `collection_stats`, not a `COUNT(*)`.

### `GET /collections` · `GET /collections/{id}`

Stats sourced from `collection_stats`. `floor_lamports` is `null` when no listings exist.

```json
{ "data": {
  "id": "vault-apes", "name": "Vault Apes", "tier": "PROJECT",
  "token": { "mint": "DezXAZ8z…", "symbol": "BONK" },
  "core_collection": "8xQp…",
  "supply_model": "OPEN",
  "minted_count": 1284,
  "max_supply": null,
  "supply_note": "Open supply — grows as positions are created. Rarity is proportional, not capped.",
  "listed_count": 84, "owner_count": 742,
  "floor_lamports": "1920000000", "best_offer_lamports": "1840000000",
  "volume_24h": "412000000000", "median_deviation_bps": -480,
  "royalty_bps": 250,
  "commitment": { "version": 1, "trait_config_hash": "a98763b7…",
                  "rarity_table_hash": "8045086c…", "algorithm": "WeightedOpenSupply",
                  "frozen_at": "2026-09-01T00:00:00Z" }
}}
```

`max_supply: null` plus the explicit `supply_note` means a client cannot render a fake cap even by accident.

### `GET /collections/{id}/traits`
Trait categories with per-value `mint_count` and `share_bps`, for the filter rail.

### `GET /nfts/{asset}` · `GET /positions/{pda}`
Full `Nft` / `Position`. `?include=history,listing,offers`.

### `GET /positions/{pda}/history` · `GET /collections/{id}/activity` · `GET /activity`
Cursor-paginated `chain_events`, newest first. `?kind=` repeatable.

### `GET /verify/{asset}` — the buyer-protection primitive

**Uncached, reads the chain directly, never the database.** Public and documented for third-party marketplaces and support teams. This is the mitigation for R13 (a seller redeeming an unlocked position while listed elsewhere).

```json
{ "data": {
  "asset": "7xKX…", "exists": true,
  "state": "UNLOCKED", "redeemable": true,
  "amount_received": "4200000000", "token_mint": "JUPyiwrY…",
  "unlock_ts": 1763596800, "owner": "72hd…92nF",
  "warning": null,
  "verified_at_slot": 312884019, "source": "chain"
}}
```

When `state` is `REDEEMED`, `warning` reads: *"This position has already been redeemed. The NFT no longer carries any claim on underlying assets."*

Rate limit `30/min/IP`, no auth, permissive CORS — it only works as a protection if anyone can call it.

---

## 5. Transaction building

Every route returns an **unsigned** transaction. The browser signs and submits. We never hold a key and never submit on a user's behalf.

```ts
type TxResponse = {
  transaction: string;            // base64 VersionedTransaction
  blockhash: string;
  last_valid_block_height: number;
  expires_at: string;
  simulation: { compute_units: number; logs_url: string | null };
  fees: { protocol_lamports: string; network_lamports: string;
          priority_lamports: string; total_lamports: string };
  disclosures: string[];          // rendered verbatim before the signature prompt
};
```

| Method | Route | Auth | Purpose |
|---|---|---|---|
| `POST` | `/tx/lock` | — | Create a token lock |
| `POST` | `/tx/lp-lock` | — | Create an LP lock (**503 until V1.5**) |
| `POST` | `/tx/redeem` | — | Redeem an unlocked position |
| `POST` | `/tx/finalize-nft` | — | Apply the recorded disposition (permissionless) |
| `POST` | `/tx/claim-coupon` | — | Collect CLMM fees |
| `POST` | `/tx/list` · `/tx/delist` · `/tx/buy` | — | Marketplace escrow |
| `POST` | `/tx/offer` · `/tx/accept-offer` | — | Offers |
| `POST` | `/tx/transfer` | — | Core transfer |
| `POST` | `/tx/track` | JWT | Register a signature for the optimistic overlay |

### `POST /tx/lock`

```json
{ "owner": "72hd…92nF", "token_mint": "DezXAZ8z…",
  "amount": "12500000000", "lock_seconds": 31536000,
  "collection_id": "vault-apes", "disposition_default": "BURN" }
```

Validation, in order, all against chain-sourced state:
1. Mint exists; token program identified.
2. **Token-2022 extensions pass the allow-list** ([blueprint §G.2](../00-master-blueprint.md)) → else `422 unsupported-mint-extension` naming the offending extension.
3. Owner's balance ≥ amount (from chain, not cache).
4. `amount` ≥ the collection's minimum notional.
5. `lock_seconds ≥ 0` — **zero is valid** and produces an immediately-redeemable Vault NFT.
6. Protocol not paused for creation.

`disclosures` is populated and non-negotiable — the client must render each string before prompting for a signature:

```json
["Fees are charged in SOL and never deducted from your deposit.",
 "This unlock date is permanent. Nobody, including Phew Run, can extend or shorten it.",
 "Collectible rarity is cosmetic and cannot change what this position redeems for.",
 "This mint charges a 0.50% transfer fee; the vault will receive 12,437,500,000 base units."]
```

That last line only appears for transfer-fee mints, and the quoted figure is `amount_received` — the honest par value, which is what redemption will pay.

### `POST /tx/redeem`

```json
{ "owner": "72hd…92nF", "asset": "7xKX…", "disposition": "BURN" }
```

| Check | Failure |
|---|---|
| Position exists | `404` |
| `stored_status = ACTIVE` | `409 already-redeemed` |
| `now >= unlock_ts` | `409 position-locked` + `unlock_ts` |
| `asset.owner == owner` | `403 not-asset-owner` |
| Mint extensions still redeemable | `422 unsupported-mint-state` |

The response contains **two transactions**:

```json
{ "data": {
  "transactions": [
    { "step": 1, "label": "Receive your tokens", "critical": true,  "transaction": "…" },
    { "step": 2, "label": "Update the collectible", "critical": false, "transaction": "…" }
  ],
  "disclosures": [
    "Transaction 1 moves your funds. Once it confirms, the tokens are yours.",
    "Transaction 2 is cosmetic. If it fails you can retry it at any time — your funds are already settled."
  ]
}}
```

Two separate transactions, never bundled. Bundling would let a metadata failure revert the withdrawal, violating invariant I8 ([blueprint §G.4](../00-master-blueprint.md)). The `critical` flag drives UI copy so the user is never told a completed withdrawal failed.

**There is no pause check and no admin authority anywhere in this endpoint**, mirroring the on-chain guarantee.

---

## 6. Wallet-scoped

| Method | Route | Purpose |
|---|---|---|
| `GET` | `/portfolio/{wallet}` | Positions grouped by computed state + totals |
| `GET` | `/portfolio/{wallet}/upcoming` | Next maturities with elapsed fraction |
| `GET` | `/portfolio/{wallet}/history` | Lifetime events for that wallet |
| `GET` | `/me/preferences` · `PATCH` | JWT. Cosmetic only. |
| `GET` | `/me/notifications` · `POST /me/notifications/read` | JWT |

Portfolio totals are reported as two figures, never summed:

```json
{ "totals": {
  "par_lamports": "28360000000",
  "market_lamports": "26110000000",
  "deviation_bps": -793,
  "redeemable_par_lamports": "1980000000",
  "coupon_accrued_lamports": "400000000",
  "position_count": 5, "redeemable_count": 1 }}
```

`par` is the vaults' obligation; `market` is an aggregate of opinions. Adding them would produce a number with no meaning, so the API makes it impossible.

---

## 7. WebSocket

`wss://api.phewrun.io/v1/ws` — Redis pub/sub fanout, gateways stay stateless.

```json
{ "op": "subscribe", "channels": ["activity:global", "collection:vault-apes", "wallet:72hd…92nF"] }
```

| Channel | Emits |
|---|---|
| `activity:global` | Every indexed event (throttled to 10/s, batched) |
| `collection:{id}` | Listings, sales, mints, reveals |
| `wallet:{address}` | That wallet's events + maturity notifications |
| `position:{pda}` | State changes for one position |

```json
{ "channel": "wallet:72hd…92nF", "kind": "POSITION_MATURED",
  "data": { "position_pda": "9fQa…", "asset": "7xKX…", "state": "UNLOCKED", "redeemable": true },
  "slot": 312884019, "server_time": 1764201600 }
```

Limits: 20 channels and 5 connections per IP; server heartbeat every 30 s; clients must reconnect with backoff and **re-fetch over REST on reconnect** rather than assuming no events were missed.

---

## 8. Rate limits

| Class | Anonymous | Authenticated |
|---|---|---|
| `GET` read | 120/min/IP | 600/min/wallet |
| `GET /verify/*` | 30/min/IP | 30/min/IP |
| `POST /tx/*` | 10/min/IP | 30/min/wallet |
| `POST /auth/*` | 10/min/IP | — |
| WebSocket | 5 conn/IP | 10 conn/wallet |

Token bucket in Redis, sliding window. `429` carries `Retry-After`. `/tx/*` is tightest because it is the only CPU-expensive path (build + simulate) and the only one that touches RPC per request.

---

## 9. Admin

Mounted on a separate internal hostname, mutual-TLS, IP-allowlisted, **never routable from the public edge**. Every call writes to `audit_log` with actor, before and after.

| Route | Purpose |
|---|---|
| `POST /admin/collections` | Register a collection, upload trait config |
| `POST /admin/collections/{id}/freeze` | Build the freeze transaction (**multisig signs, not us**) |
| `POST /admin/tokens/{mint}/allow` | Manual mint allow-list override (timelocked on-chain) |
| `POST /admin/reconcile` | Trigger an out-of-band sweep |
| `GET` | `/admin/health/indexer` · `/admin/drift` |

Admin endpoints **build transactions for a multisig to sign**; they never execute privileged on-chain actions directly. The backend has no authority to delegate.

---

## 10. Endpoints that will never exist

Recorded so nobody proposes them later:

| Not building | Why |
|---|---|
| `POST /positions/{pda}/unlock` | No backend may shorten a lock. No such instruction exists on-chain. |
| `POST /positions/{pda}/extend` | An extendable lock is not a lock. |
| `POST /admin/positions/{pda}/freeze` | Violates invariant I9 — no admin can block redemption. |
| `POST /tx/redeem-for-user` | We would need a key. We do not have one and will not. |
| `GET /positions/{pda}/apy` | A token lock has no yield. Publishing a number here would be a lie. |
| Anything accepting a redeemable amount from the client | Amount comes from chain state only (invariant I10). |
