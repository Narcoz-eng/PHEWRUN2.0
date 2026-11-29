# 01 · Product Domain Model

The canonical vocabulary. Every table, endpoint, type and UI label derives from this document. If a term is not here, it does not exist.

---

## 1. Identity rules — non-negotiable

| Rule | Reason |
|---|---|
| A **token** is identified by its **mint address**, never by symbol or name | Symbols are not unique. Two tokens can both be `BONK`; they cannot share a mint. |
| A **collection** is keyed by the **token mint** it serves | Blueprint §D.2. The house collection is the single exception and uses a reserved sentinel. |
| A **position** is keyed by the **Core asset pubkey** that unlocks it | Blueprint §B.3. `position_pda = find_pda(["position", asset])` — the address *is* the binding proof. |
| A **chain event** is keyed by `(signature, instruction_index)` | The only tuple guaranteed unique and stable across retries and reorgs. |
| Display names are **never** identifiers, in any table, cache key, or URL | A renamed collection must not orphan its data. |

Public URLs use the asset pubkey, not a sequence number. `/nft/<asset>` is stable forever; `/nft/4790` is not.

---

## 2. Core entities

```mermaid
erDiagram
  WALLET ||--o{ POSITION : "currently owns (via NFT)"
  WALLET ||--o{ LISTING : creates
  TOKEN  ||--o{ POSITION : "is locked in"
  TOKEN  ||--o| COLLECTION : "has a dedicated"
  COLLECTION ||--o{ NFT : contains
  COLLECTION ||--|| GENERATION_COMMITMENT : "frozen config"
  NFT    ||--|| POSITION : "unlocks exactly one"
  NFT    ||--o{ LISTING : "may be listed as"
  NFT    ||--o| RARITY_ASSIGNMENT : "revealed into"
  POSITION ||--o{ POSITION_EVENT : "has history"
  POSITION ||--o{ COUPON_CLAIM : "accrues (CLMM only)"
  LISTING ||--o| TRADE : "settles into"
  CHAIN_EVENT }o--|| POSITION : "mutates"
```

### 2.1 `Position` — the product

The financial instrument. Everything else is presentation or logistics.

| Field | Source | Mutable after creation? |
|---|---|---|
| `asset` (Core pubkey) | chain | never |
| `position_pda` | derived from `asset` | never |
| `token_mint` | chain | never |
| `amount_received` | chain — **vault balance after transfer**, not amount sent | never |
| `unlock_ts` | chain | **never** — no instruction can write it |
| `created_ts` | chain | never |
| `product` | `TOKEN_LOCK` \| `LP_CPMM` \| `LP_CLMM` | never |
| `stored_status` | chain | `Active → Redeemed`, one way only |
| `disposition` | chain, set at redeem | once |
| `financial_tier` | derived at creation from `amount_received` | never |
| `collection_id` | chain | never (pending PoC-5) |
| `current_owner` | **chain — `asset.owner`** | on every transfer |

**`amount_received`, not `amount_sent`.** With a Token-2022 transfer-fee mint the vault receives less than the user sent. The vault's actual post-transfer balance is the only honest par value, and it is what redemption pays out.

### 2.2 The state machine

Two states are stored. Three are observed. This distinction is the single most important modelling decision in the system.

```mermaid
stateDiagram-v2
  [*] --> ACTIVE_LOCKED: create_lock, unlock_ts > now
  [*] --> UNLOCKED: create_lock, unlock_ts <= now (Vault NFT)
  ACTIVE_LOCKED --> UNLOCKED: clock passes unlock_ts
  ACTIVE_LOCKED --> ACTIVE_LOCKED: NFT transfer (terms unchanged)
  UNLOCKED --> UNLOCKED: NFT transfer (still redeemable)
  UNLOCKED --> REDEEMED: redeem()
  REDEEMED --> [*]
```

```ts
// Stored. Monotonic. Exactly two values.
type StoredStatus = 'ACTIVE' | 'REDEEMED';

// Observed. Never persisted — computed everywhere, identically.
type PositionState = 'ACTIVE_LOCKED' | 'UNLOCKED' | 'REDEEMED';

export function positionState(p: Position, nowTs: number): PositionState {
  if (p.storedStatus === 'REDEEMED') return 'REDEEMED';
  return nowTs >= p.unlockTs ? 'UNLOCKED' : 'ACTIVE_LOCKED';
}
```

**Why `UNLOCKED` is never a stored value.** Persisting it would require a job to flip rows at expiry. A stalled job would then make a matured position *look* unredeemable, and a buyer would price it wrong. Maturity is an event in *time*, not in the transaction log — so it is computed, never written. There is no cron, no backlog, and no way for the backend to be wrong about it.

This rule is load-bearing in three places and must survive every refactor:
1. The DB has **no `state` column** — only `stored_status` and `unlock_ts`.
2. Filtering by state uses a predicate on `unlock_ts`, supported by the partial indexes in [04](04-database-schema.md).
3. The API computes state from `now()` at response time and returns `server_time` so clients agree.

### 2.3 Transferability vs redeemability — independent axes

| | `ACTIVE_LOCKED` | `UNLOCKED` | `REDEEMED` |
|---|---|---|---|
| NFT transferable | ✅ | ✅ | ✅ if kept, n/a if burned |
| Underlying redeemable | ❌ `LockStillActive` | ✅ immediately | ❌ `AlreadyRedeemed` |
| Listable on Phew Run | ✅ | ✅ | ❌ rejected at settlement |
| Coupon claimable (CLMM) | ✅ | ✅ | ❌ |
| Terms alterable | ❌ | ❌ | ❌ |

Conflating these two axes is the most likely domain bug in the product. They get separate fields, separate API properties (`transferable`, `redeemable`), and separate UI indicators.

### 2.4 `NFT` (Core asset)

Presentation plus the authorisation credential. Carries **no financial authority of its own** — it is the key, the position is the lock.

| Field | Notes |
|---|---|
| `asset` | PK. Also the join key to `positions`. |
| `collection_id` | Verified Core collection |
| `owner` | Mirrors `asset.owner`; updated by the indexer on transfer |
| `reveal_status` | `PENDING_REVEAL` \| `REVEALED` |
| `rarity_band`, `financial_tier` | Written on-chain into the Attributes plugin |
| `rank`, `rarity_score` | Derived, recomputed by `aggregator` |
| `image_url`, `metadata_uri`, `traits` | Cosmetic. Nullable. **Never blocks anything.** |

### 2.5 `Collection`

| Field | Notes |
|---|---|
| `id` | slug, stable |
| `token_mint` | canonical key; `__HOUSE__` sentinel for the house collection |
| `core_collection` | on-chain Core collection pubkey |
| `tier` | `HOUSE` \| `PROJECT` \| `PREMIUM` |
| `supply_model` | `OPEN` (V1) \| `CAPPED` (V2) |
| `commitment_id` | → frozen `generation_commitment` |

**Supply is not a fixed number under `OPEN`.** It equals the count of positions ever minted against that mint and only grows. The API exposes `minted_count`, never a `max_supply`, and the UI must not imply a cap. See blueprint §D.6.4.

### 2.6 `GenerationCommitment` — immutable once frozen

`trait_config_hash`, `rarity_table_hash`, `rarity_table_version`, `tier_thresholds`, `generator_hash`, `algorithm`, `frozen_at`. Mirrors the on-chain account. **Append-only: a new version is a new row, never an update.** Each NFT pins the `commitment_id` that applied at its mint, so a later table revision cannot retroactively change a past reveal.

### 2.7 Market entities

| Entity | Notes |
|---|---|
| `Listing` | Escrow-backed. While listed, `asset.owner = escrow_pda`, so **the seller cannot redeem out from under a live listing** — the buyer-rug vector is closed structurally. |
| `Offer` | Bid with escrowed SOL, expiry, optional collection-wide |
| `Trade` | Settled sale: price, fee, royalty, buyer, seller, signature |
| `CouponClaim` | CLMM fee collection: amounts per mint, protocol cut, signature |

---

## 3. Derived values — defined once, computed everywhere identically

These appear across the API, the UI and the indexer. A single shared module owns them so three implementations cannot drift.

```ts
/** Par: what the vault will pay out. Authoritative, on-chain. */
par(p) = p.amountReceived                      // in token base units

/** Market: what someone is asking. An opinion, not a guarantee. */
market(l) = l?.priceLamports ?? null

/** Premium (+) or discount (−) of market to par. Null when unlisted. */
deviation(p, l) = l ? (marketUsd(l) / parUsd(p) - 1) : null

/** Yield to unlock — annualised, only meaningful at a discount. */
ytu(p, l, now) =
  (!l || marketUsd(l) >= parUsd(p)) ? null
  : daysTo(p.unlockTs, now) <= 0 ? Infinity     // instant arbitrage
  : (parUsd(p) / marketUsd(l)) ** (365 / daysTo(p.unlockTs, now)) - 1

/** Financial tier — from on-chain amount against frozen thresholds. */
tier(p, c) = highestThresholdMet(p.amountReceived, c.tierThresholds)
```

**Par and market are never summed.** No field anywhere is called `value` without a qualifier. Portfolio totals are reported as two separate figures — `par_total` and `market_total` — because adding an obligation to an opinion produces a number that means nothing.

---

## 4. Invariants the backend must preserve

Mirrors of the on-chain invariants (blueprint §G.4), enforced here as DB constraints and monitors. **These are detection, not enforcement** — the chain enforces; we alarm when our mirror disagrees.

| # | Invariant | Mechanism |
|---|---|---|
| D1 | One position per asset | `UNIQUE (asset)` on `positions` |
| D2 | `stored_status` is monotonic | Trigger rejects `REDEEMED → ACTIVE` |
| D3 | No row has a `state` column | Schema review; CI grep |
| D4 | `unlock_ts`, `amount_received`, `token_mint`, `product` immutable after insert | Trigger rejects UPDATE on those columns |
| D5 | `redeemed_at` set ⟺ `stored_status = 'REDEEMED'` | `CHECK` constraint |
| D6 | Every `position` row traces to a `(signature, instruction_index)` | FK to `chain_events` |
| D7 | Reconciler finds zero drift | Scheduled job; any drift pages on-call |
| D8 | No backend code path computes a redeemable amount | CI grep over `services/tx-builder` |

---

## 5. Glossary — the words we use in UI, API and code

| Term | Means | Never say |
|---|---|---|
| **Position** | The on-chain financial instrument | "stake", "deposit", "vault" (ambiguous) |
| **Par** | What the position redeems for | "value", "worth" |
| **Market** | Current asking price | "price" unqualified |
| **Locked** | `now < unlock_ts` | "vesting", "pending" |
| **Unlocked** | Matured, redeemable now | "available", "claimable" (reserved for coupons) |
| **Redeemed** | Underlying paid out, claim consumed | "closed", "burned" (burn is the NFT, not the position) |
| **Coupon** | Claimable AMM fees — CLMM only | "yield", "APY", "rewards" |
| **Financial tier** | Bronze/Silver/Gold/Diamond, from amount | "level", "rank" (rank means rarity rank) |
| **Collectible rarity** | Common…Mythic, from VRF | "tier" |
| **Maturity / unlock date** | The fixed timestamp | "expiry" (nothing expires) |

**Forbidden in all public surfaces:** "guaranteed return", "APY" on a token lock, "floor price" where no listings exist, "only N exist" for an `OPEN` collection, and any claim that a token lock earns trading fees.
