# Phew Run — Master Blueprint v0.1

**Status:** Research complete, architecture proposed, **not approved for implementation**
**Date:** 2026-11-27
**Owner:** Architecture group
**Supersedes:** nothing

---

## 0. How to read this document

Every technical claim is tagged:

| Tag | Meaning |
|---|---|
| **[V]** | **Verified** against primary documentation or source during research. Citation at end of section. |
| **[A]** | **Assumption** — reasonable, stated explicitly, must be validated before it becomes load-bearing. |
| **[P]** | **Proposed architecture** — our design decision, not an external fact. |
| **[PoC]** | **Requires a proof of concept** before the spec is frozen. |
| **[?]** | **Open question** — logged in §H, must be decided by a named person before the dependent phase starts. |

Rule: no implementation ticket may be opened against a **[?]** or an un-validated **[PoC]**.

---

## A. Understanding of Phew Run

### A.1 What the product actually is

Phew Run is a **custody protocol with a tradable claim ticket**.

Strip away the NFT art and the product is: a program-owned vault holds assets under a time condition, and exactly one bearer instrument authorizes release. The NFT is that bearer instrument. Everything else — the art, the collections, the rarity — is an identity and distribution layer wrapped around it.

That framing drives the whole architecture, and it has one non-negotiable consequence:

> **Rule 1 — The NFT is a key, not a container.**
> The `LockPosition` account is the position. The Core asset is the credential that unlocks it. Art, metadata, traits, and rarity have **zero** authority over amount, unlock time, or redemption rights.

> **Rule 2 — Every NFT is always redeemable the moment its position is not locked.**
> If no active lock restriction remains, the current legitimate asset owner can redeem **immediately** — no waiting period, no admin approval, no discretionary gate, no requirement to sell or list first. A user is never trapped in the Phew Run ecosystem.

> **Rule 3 — Transferability and redeemability are independent properties.**
> A locked position's NFT is freely transferable while its assets stay locked. An unlocked position's NFT is immediately redeemable. The program enforces the two conditions separately and never conflates them.

Rule 2 has a structural consequence that shapes the whole design: **`redeem` has no pause switch and no admin gate of any kind** (§C.6.5). It also means the lock duration may be **zero** — a position can be born unlocked (§C.6.2).

### A.2 What makes it defensible

Three things, in order of durability:

1. **Bearer-instrument liquidity.** A locked position is normally dead capital. Phew Run makes it a transferable asset with a secondary market. That is genuinely useful and not widely available with good UX on Solana.
2. **Identity layer.** Per-project PFP collections turn a boring vault receipt into something a community wants to hold and show. This is the acquisition engine — the reason a project chooses Phew Run over a generic locker. It is a moat because it is *operationally* hard (art pipeline, trait systems, fairness), not technically hard.
3. **Fee-bearing LP positions.** Where the underlying AMM supports it, the NFT also carries a live yield stream. This is the highest-value product and the highest-risk integration.

### A.3 What Phew Run must never claim

These are honesty constraints with direct architectural consequences:

- A **token lock generates no trading fees.** Its NFT must be structurally incapable of displaying a fee stream. Enforced by type, not by UI discipline.
- A **CPMM LP lock has no mid-lock claimable fee stream** — constant-product fees accrue as appreciation of the LP token, realizable only on withdrawal. **[A, PoC]**
- A **CLMM LP lock earns fees only while price is inside its range.** An out-of-range concentrated position earns exactly zero. **[V]**
- **Royalties are not enforceable by default on third-party marketplaces.** Phew Run can only *guarantee* fee capture on settlement paths it controls.

### A.4 Explicit non-goals for V1

- Not a launchpad. Not a token creator. Not a yield aggregator. Not a lending protocol (NFT-as-collateral is a V3 integration target, not a build).
- Not multi-chain. The abstraction boundary exists (§B.6) so a future chain is additive, but no cross-chain code ships in V1.
- Not a generic NFT marketplace. The native marketplace exists to settle *Phew Run positions* with enforced fees, not to compete with Tensor on general NFTs.

---

## B. High-level architecture

### B.1 System map

```mermaid
flowchart TB
    subgraph chain["Solana (authoritative)"]
        LOCK["phew_lock<br/>vaults · positions · redemption"]
        MKT["phew_market<br/>OTC escrow · fee capture"]
        REG["phew_registry<br/>collections · trait roots · randomness"]
        CORE["mpl_core<br/>(external)"]
        RAY["Raydium CLMM / CPMM<br/>(external)"]
        VRF["ORAO VRF<br/>(external)"]
    end

    subgraph svc["Off-chain services"]
        IDX["Indexer<br/>log + account subscribe"]
        RECON["Reconciler<br/>periodic full crawl"]
        PFP["PFP Engine<br/>compose · metadata · upload"]
        CRANK["Reveal crank<br/>permissionless"]
        API["API (Fastify)"]
    end

    subgraph store["Storage"]
        PG[(PostgreSQL)]
        RDS[(Redis)]
        AR["Arweave<br/>layers + metadata"]
        CDN["CDN<br/>rendered composites"]
    end

    WEB["Next.js app"] --> API
    WEB -. "signs tx" .-> LOCK
    WEB -. "signs tx" .-> MKT
    LOCK --> CORE
    LOCK --> RAY
    MKT --> CORE
    REG --> VRF
    CRANK --> REG
    LOCK -->|events| IDX
    MKT -->|events| IDX
    IDX --> PG
    RECON --> PG
    RECON -. "reads" .-> LOCK
    PFP --> AR
    PFP --> CDN
    API --> PG
    API --> RDS
    DAS["DAS RPC (Helius)"] --> IDX
```

### B.2 Program decomposition — and why three, not one

| Program | Responsibility | Why separate |
|---|---|---|
| `phew_lock` | Vault custody, `LockPosition` lifecycle, NFT minting via Core CPI, redemption, AMM adapters | Holds the money. Smallest possible surface, most expensive audit, slowest upgrade cadence. |
| `phew_registry` | `GlobalConfig`, `CollectionRegistry`, trait-root commitments, randomness requests, art-index assignment | Changes often (new collections weekly). Must not require re-auditing the vault program. **Holds no user funds.** |
| `phew_market` | Fixed-price OTC escrow, fee capture on settlement | Independent risk domain. A marketplace bug must not be able to drain vaults. |

**Decision [P]:** three programs. The alternative — one monolith — is cheaper to build and marginally cheaper in CU, but it forces every collection-config change through a vault-program upgrade. For a custody protocol, upgrade frequency on the fund-holding program is itself a security metric. Three programs lets `phew_lock` reach immutability (or a 7-day-timelocked multisig) while `phew_registry` stays agile.

**Cross-program trust:** `phew_lock` reads `phew_registry` accounts (owner-checked, discriminator-checked) but `phew_registry` can never move funds or sign for a vault. One-directional dependency only.

### B.3 The central binding: position ↔ asset

```
LockPosition PDA = find_pda(["position", core_asset_pubkey], phew_lock)
```

**Decision [P]:** seed the position by the Core asset pubkey, not by a sequence number or by the depositor.

Consequences, all good:
- **1:1 by construction.** One asset can key at most one position; one position has exactly one asset. No mapping table, no desync.
- **Fake-NFT attack is structurally dead.** An attacker who mints a lookalike Core asset `X'` can derive `pda(["position", X'])` — which is an empty, uninitialized account. There is nothing to drain. They cannot make `X'` point at a real position because the PDA address *is* the proof of binding.
- **O(1) lookup** from asset → position for the UI and for marketplaces.

The Core asset is created from a **fresh keypair generated client-side** and co-signed in the lock transaction. **[P]** This matters for randomness (§D.5): the asset pubkey is unpredictable to the operator.

### B.4 Ownership verification — the critical path

Redemption must prove *the signer is the current owner of the asset that keys this position*. Three layers, all required:

```rust
// Layer 1 — Anchor typed account: guarantees account.owner == mpl_core::ID
//           and the account discriminator is Asset. Blocks hand-rolled fakes.      [V]
#[account(
    // Layer 2 — PDA binding: guarantees this asset keys THIS position.             [P]
    seeds = [b"position", asset.key().as_ref()],
    bump = position.bump,
    constraint = position.stored_status == StoredStatus::Active @ PhewError::AlreadyRedeemed,
    // Lock condition — the ONLY temporal gate. Derived, not stored (§C.6.1).
    constraint = clock.unix_timestamp >= position.unlock_ts @ PhewError::LockStillActive,
)]
pub position: Account<'info, LockPosition>,

pub asset: Account<'info, BaseAssetV1>,

// Layer 3 — ownership: asset.owner must be the signer.                             [V]
#[account(mut, constraint = asset.owner == claimant.key() @ PhewError::NotAssetOwner)]
pub claimant: Signer<'info>,
```

Plus a fourth, defence-in-depth check in the handler:

```rust
// Collection membership — not needed for authorization (layer 2 is sufficient)
// but catches registry/indexer inconsistency and any future refactor that
// weakens the PDA binding.                                                          [P]
require!(
    matches!(asset.update_authority, UpdateAuthority::Collection(c) if c == position.collection),
    PhewError::WrongCollection
);
```

**[V]** `mpl-core` exposes `BaseAssetV1` with Anchor's `Account<'info, T>` when the crate is built with `features = ["anchor"]` (or `["anchor", "anchor-0-32"]` for anchor-lang 0.32.x), `default-features = false`, Rust ≥ 1.89.0. Without `default-features = false` the default `borsh-v1` feature conflicts with the Anchor integration.

**[PoC-1]** Confirm that `BaseAssetV1` deserialization is correct and total for assets that carry plugins. Core stores plugin data *after* the base struct in the same account; `BaseAssetV1::from_bytes` / the Anchor `Account` impl must tolerate trailing plugin bytes without error and without mis-reading `owner`. This is the single most security-critical deserialization in the protocol. Test matrix: asset with 0 plugins, with Attributes, with Royalties + PermanentFreezeDelegate, with an external plugin adapter, and with max-size Attributes.

### B.5 Atomicity — one transaction or two?

**[V]** Core asset creation costs ~**17,000 CU** (vs ~205,000 for Token Metadata) and ~**0.003 SOL** (~0.0015 rent + ~0.0015 protocol fee).

Budget for `create_token_lock`:

| Step | CU (est.) |
|---|---|
| Anchor entry + account validation | ~8,000 |
| Init `LockPosition` (~256 B) | ~6,000 |
| Init vault ATA (if needed) | ~20,000 |
| SPL `transfer_checked` CPI | ~10,000 |
| Fee transfer to treasury | ~5,000 |
| `CreateV2CpiBuilder` (Core mint + 2 plugins) | ~25,000 |
| Event emit + slack | ~10,000 |
| **Total** | **~84,000** |

**Decision [P]:** fully atomic in one transaction, with a 200,000 CU request. Comfortably under the 1.4 M per-tx ceiling. Account count ~19, well under transaction-size limits. **No two-phase state machine is needed for the money path** — which eliminates the entire class of "funds stranded between phases" bugs.

Art *reveal* is deliberately asynchronous (§D.5), but the asset exists and is owned by the user from transaction one, with placeholder metadata. **At no point do funds exist without a redeemable key.**

### B.6 Multi-chain seam (design only, no V1 code)

One abstraction, drawn now, costs nothing: the **`ChainAdapter` interface in the backend and the `ammKind` enum in the program**. Position records carry `chain_id` (always `solana` in V1) in the database. The PFP engine, trait schema, metadata schema, and API are chain-agnostic already. Nothing else is abstracted — speculative cross-chain plumbing in V1 is forbidden by the engineering rules.

**Sources:** [Using Core in Anchor](https://www.metaplex.com/docs/smart-contracts/core/using-core-in-anchor) · [Core overview](https://www.metaplex.com/docs/smart-contracts/core) · [Core mint cost](https://www.alchemii.io/blog/free-mint-solana-token) · [Core single-account design](https://devrels.xyz/articles/metaplex-core-nft-standard)

---

## C. Token Lock vs LP Lock

### C.1 The product matrix — three products, not two

Research forced a split of "LP Lock" into two genuinely different products, because the underlying AMMs behave differently.

| | **Token Lock** | **CPMM LP Lock** | **CLMM LP Lock** |
|---|---|---|---|
| Custodied object | SPL / T22 tokens | Fungible LP tokens | Position NFT (supply-1 mint) |
| Custody mechanism | PDA-owned ATA | PDA-owned ATA | PDA-owned ATA holding the NFT |
| Principal at risk | No (nominal, same tokens out) | Yes (impermanent loss) | Yes (IL + range risk) |
| **Mid-lock fee claim** | **None. Structurally impossible.** | **None in V1** | **Yes — the flagship** |
| Fee mechanics | n/a | Accrues as LP-token appreciation, realized only on withdraw **[A, PoC]** | Separately claimable via `decrease_liquidity(0)` **[V]** |
| Earns while out of range | n/a | Always in range (full curve) | **Zero** |
| Phew Run ships in | V1 | V1.5 | V1.5 |
| NFT attribute `yield_bearing` | `false` | `false` | `true` |

**Decision [P]:** `yield_bearing` is a first-class on-chain attribute written by the program, not a backend field. A token-lock NFT cannot display a fee panel because the chain says it has none.

### C.2 Token Lock

**Shape.** User deposits `amount` of `mint` for `duration`. Program creates `LockPosition { mint, amount, unlock_ts, status: Active }`, moves tokens into `pda(["vault", position])`, mints the Core asset to the user. At or after `unlock_ts`, the current asset owner calls `redeem`, tokens go to their ATA, position → `Redeemed`.

**Deliberate V1 restrictions, each with a reason:**

| Restriction | Reason |
|---|---|
| **No partial redemption** | Partial redemption lets a seller drain value *after* a buyer has priced the NFT. Either principal becomes mutable mid-flight (rug vector) or the asset must split (two-asset complexity). Out of V1. Vesting schedules (§C.2.1) are the V2 answer. |
| **No early unlock, no extension, ever** | An extendable lock is not a lock. An admin-shortenable lock is not a lock. Both destroy the product's only promise. |
| **Strict mint allow-list** | §G.2. |
| ~~Minimum lock duration~~ **REMOVED** | Previously proposed (1 h) as NFT-mint-spam protection. **Deleted — it violates Rule 2.** A zero-duration position is a first-class product (§C.6.2). Anti-spam moves entirely to the flat SOL creation fee + minimum notional, which are economic, not temporal. |
| **Minimum notional** | The *only* remaining spam defence alongside the fee. Prevents dust-minting NFTs and diluting collection floors. Denominated in the locked token's units per registry entry, not USD (no oracle dependency in V1). **[?D-9]** |
| **Position account never closed** | Replay safety. Keeping it alive with `stored_status: Redeemed` makes double-redemption impossible by construction. Cost: ~0.0018 SOL of permanently locked rent per position, paid by the user and disclosed. |

#### C.2.1 Vesting (V2, specified now because it changes the account layout)

To avoid a migration later, `LockPosition` reserves fields for a release schedule from day one:

```rust
pub enum ReleaseSchedule {
    Cliff,                                        // V1: 100% at unlock_ts
    Linear { start_ts: i64, end_ts: i64 },        // V2
    Steps { /* in a side account */ },             // V2
}
```

V1 writes `Cliff` and rejects anything else. V2 enables `Linear` *with* an on-chain `claimed_amount` field so a buyer can always compute remaining value from chain state. The NFT attributes must then expose `remaining_claimable`, refreshed by the reveal/update crank.

### C.3 CPMM LP Lock

Raydium CPMM (`CPMMoo8L3F4NbTegBCKVNunggL7H1ZpdTHKxQB5qKP1C`) **[V]** issues fungible LP tokens. Custody is trivial — it is the same code path as Token Lock with a different registry gate.

The interesting question is fees. In a constant-product pool, swap fees are added to the pool reserves, which raises the redemption value of each LP token. There is no separate "fees owed" ledger to claim from. Raydium's own Burn & Earn achieves "claimable fees on a locked CPMM position" by burning the *specific quantity* of LP tokens that represents accrued growth since lock, keeping the principal quantity locked forever.

**[PoC-2]** Read `raydium-cp-swap` and the lock program (`LockrWmn6K5twhz3y9w1dQERbmgSaRkfnTeTKbpofwE`) **[V]** source and determine whether that fee-skim math can be replicated safely for a **time-limited** lock (Raydium's is permanent, which simplifies the accounting considerably).

**Decision [P]:** V1.5 ships CPMM LP Lock as **principal-only, no mid-lock claim**. `yield_bearing: false`. The UI states plainly: "LP tokens are returned at unlock. Their value includes accrued trading fees and is subject to impermanent loss." Fee-skimming moves to V2 only if PoC-2 proves the math is safe. Shipping an approximate fee-skim on someone else's AMM math is exactly the kind of risk this protocol must not take.

### C.4 CLMM LP Lock — the flagship

This is where research paid off most.

**[V]** Raydium CLMM (`CAMMCzo5YL8w4VFF8KVHrK22GGUsp5VTaW7grrKgrWqK`):
- Each position is a supply-1 mint; `PersonalPositionState` is a PDA at seeds `["position", nft_mint]`.
- **Authorization is keyed to the current holder of the position NFT's associated token account balance, not to a pubkey stored in program state.**
- Fees and rewards are collected by calling `decrease_liquidity` with `liquidity = 0`; this settles `token_fees_owed_{0,1}` and `reward_amount_owed` and transfers them out. It is the *only* way to collect either.
- Increase/decrease liquidity and fee/reward collection continue to work when the NFT owner signs — including for frozen restricted-issuer position NFTs.

**Why this is the enabling fact:** because authorization follows the ATA balance, a **PDA-owned ATA can hold the position NFT and the PDA can sign fee collection via CPI.** Phew Run gets full custody *and* live fee access. No trust assumptions, no off-chain keeper with keys.

**Architecture [P]:**

```
vault_authority = pda(["vault_auth", position])          // signs CLMM CPIs
position_nft_ata = ATA(vault_authority, clmm_position_nft_mint)
```

- `create_lp_lock_clmm`: user transfers the position NFT into `position_nft_ata`; program reads `PersonalPositionState` (owner-checked against CLMM program ID, PDA-verified against `["position", nft_mint]`), snapshots `liquidity`, `tick_lower/upper`, `pool_id` into `LockPosition`, mints the Phew Run asset.
- `collect_clmm_fees`: callable by the current Phew Run asset owner at any time during the lock. CPI `decrease_liquidity(liquidity=0)` → fees land in a `fee_escrow` PDA ATA pair → protocol fee split → remainder to the caller's ATAs. Fully atomic; nothing is custodied between.
- `redeem_lp_lock_clmm`: after `unlock_ts`, collect final fees, then transfer the CLMM position NFT to the asset owner's ATA. Phew Run never calls `decrease_liquidity` with non-zero liquidity and never calls `close_position`. The user's capital is never removed from the pool by us.

**Hard gates [P]:**

| Gate | Reason |
|---|---|
| **Full-range positions only in V1.5** | **[V]** Raydium's own docs: a tight-range permanent lock "is almost always a mistake" — once price exits the range, fee accrual stops permanently. For a *tradable* locked position the problem is worse: the NFT's advertised yield can go to zero with no recourse for the buyer. Narrow ranges are a V2 feature gated behind an explicit, signed risk acknowledgement. |
| **Reject frozen restricted-issuer position NFTs at lock time** | **[V]** Such NFTs cannot be transferred into escrow. Detect and fail with a clear error rather than a cryptic CPI failure. |
| **Reject AMM v4 (legacy) entirely** | Raydium's own locking product does not support it. |
| **Both pool mints must pass the Phew Run T22 allow-list** | §G.2. |
| **Tick-array accounts resolved client-side, verified on-chain** | **[V]** `decrease_liquidity` may require the `TickArrayState` accounts for the position's range endpoints. The adapter must derive and pass them; the program must verify their PDAs rather than trusting client input. |

**Deferred AMMs:** Orca Whirlpools (position is also an NFT — most likely next adapter), Meteora DLMM (positions are program accounts keyed by owner pubkey, a structurally different adapter). Both V2, both behind the same `AmmAdapter` trait.

### C.5 NFT rights model — which of the four options

The brief asked which model to use. Answer: **model 2 (position + fee rights in one NFT), with model 3 explicitly rejected.**

- **Model 1** (position only) throws away the CLMM product's whole value.
- **Model 2** (one NFT = principal claim + fee-collection right) — **chosen.** One asset, one owner, one set of rights. A buyer gets exactly what they see. No composition ambiguity.
- **Model 3** (separate transferable fee-rights NFT) — **rejected for V1 and V2.** It doubles the asset count, creates a market where principal and fee NFTs are priced against each other, and introduces the question "who collects if the two are held by different parties mid-block." The complexity is real and the demand is speculative.
- **Model 4** (per-AMM models) — **partially adopted**, but only as *capability flags on one model*, not as different NFT shapes. `yield_bearing: true/false` is the only variation. One NFT shape across all products is a major simplification for the marketplace, the indexer, and the user.

### C.6 Position state machine and redemption

#### C.6.1 Two stored states, three observed states

The critical design choice: **`ACTIVE_LOCKED` and `UNLOCKED` are *derived*, never stored.** **[P]**

```rust
/// STORED on-chain. Monotonic, one-way, exactly two values.
pub enum StoredStatus { Active = 0, Redeemed = 1 }

/// DERIVED. Never written anywhere. Computed by the program and by every client.
pub enum PositionState { ActiveLocked, Unlocked, Redeemed }

pub fn state(p: &LockPosition, now: i64) -> PositionState {
    match p.stored_status {
        StoredStatus::Redeemed                        => PositionState::Redeemed,
        StoredStatus::Active if now < p.unlock_ts     => PositionState::ActiveLocked,
        StoredStatus::Active                          => PositionState::Unlocked,
    }
}
```

**Why derivation rather than a stored `Unlocked` flag.** A stored third state would need a transaction to flip `Active → Unlocked` at expiry. That transaction is a crank, and a crank is a liveness dependency. If it stalls, an unlocked position becomes unredeemable — which is precisely the artificial restriction Rule 2 and §6 of the requirement forbid. Deriving from `Clock` makes unlock an *event in time*, not an *event in the transaction log*. There is nothing to stall, nothing to operate, nobody to trust.

```mermaid
stateDiagram-v2
    [*] --> ACTIVE_LOCKED: create_lock (unlock_ts > now)
    [*] --> UNLOCKED: create_lock (unlock_ts <= now) — zero-duration vault
    ACTIVE_LOCKED --> UNLOCKED: clock reaches unlock_ts (no tx, no crank, no admin)
    ACTIVE_LOCKED --> ACTIVE_LOCKED: NFT transfer — terms unchanged
    ACTIVE_LOCKED --> ACTIVE_LOCKED: collect_clmm_fees (CLMM only)
    UNLOCKED --> UNLOCKED: NFT transfer — still immediately redeemable
    UNLOCKED --> UNLOCKED: collect_clmm_fees (CLMM only)
    UNLOCKED --> REDEEMED: redeem — by current asset owner, unconditional
    REDEEMED --> [*]
    note right of ACTIVE_LOCKED
        redeem() REJECTED: LockStillActive
        transfer ALLOWED
    end note
    note right of REDEEMED
        terminal + irreversible
        stored_status = Redeemed
        account never closed
    end note
```

**There is no transition out of `REDEEMED` and no transition from `UNLOCKED` back to `ACTIVE_LOCKED`.** No instruction, admin or otherwise, can write `unlock_ts`, so an unlocked position can never be re-locked and a locked one can never be extended or shortened.

#### C.6.2 Zero-duration positions — a product, not an edge case

Requirement §2A ("if a position has no active lock") plus test §8.1 ("mint NFT with no lock: immediate redemption") means `unlock_ts <= creation_ts` must be valid. This is not a degenerate case to tolerate; it is a clean fourth product:

**Vault NFT** — wrap tokens into a Phew Run PFP that is redeemable at any moment. Useful for gifting (send one NFT instead of a token transfer plus an explanation), for treasury presentation, and as the lowest-friction on-ramp into a project's collection. `lock_duration = 0`, `yield_bearing = false`, state `UNLOCKED` from birth.

Consequences accepted deliberately:
- The removed minimum lock duration (§C.2) was the anti-spam lever. It is gone. Spam defence is now **flat SOL creation fee + minimum notional** only — economic, not temporal, and therefore Rule-2-compatible.
- A Vault NFT can be minted and redeemed in consecutive blocks, reclaiming the vault ATA rent but **not** the Core asset fee or the position rent. Cost of a spam mint ≈ 0.0049 SOL + the creation fee. **[A]** That is the economic floor; verify it is high enough against the chosen fee in Phase 1.
- UI must label these distinctly. "Unlocked" is a positive, not a failure state.

#### C.6.3 The `redeem` instruction — minimal by mandate

Requirement §7 invariant 8 ("metadata or artwork failure cannot prevent an otherwise valid redemption") forces a specific decomposition. **If a Core CPI sits inside `redeem`, a Core-side failure reverts the whole transaction and blocks redemption.** Solana has no catchable CPI failure that is safe to rely on here. Therefore:

**`redeem` contains no Core CPI at all.** It touches only our own accounts and the token program.

```
redeem(disposition: CollectibleDisposition)

  accounts: position(mut, seeds=["position", asset]), asset(BaseAssetV1, readonly),
            claimant(Signer), vault(mut), claimant_token_account(mut),
            mint, token_program, clock

  1. assert position.stored_status == Active                   -> AlreadyRedeemed
  2. assert now >= position.unlock_ts                          -> LockStillActive
  3. assert asset.owner == claimant.key()                      -> NotAssetOwner
  4. assert collection binding (defence in depth)              -> WrongCollection
  5. re-validate mint extensions (§G.2 rule 2)                 -> UnsupportedMintState
  6. position.stored_status = Redeemed            <-- state change BEFORE transfer
  7. position.disposition   = disposition         <-- recorded, non-discretionary
  8. position.redeemed_at   = now
  9. token::transfer_checked(vault -> claimant, position.amount_received)
 10. close vault ATA, rent -> claimant
 11. emit PositionRedeemed { position, asset, claimant, amount, disposition }

  NO Core CPI. NO pause check. NO admin authority in the account list.
```

Step 6 precedes step 9 deliberately: the terminal state is written before value moves, so even an exotic re-entry cannot find `Active`.

**`finalize_nft(asset)` — separate, permissionless, idempotent.** Applies the disposition recorded at step 7. Callable by anyone: the user, our crank, a third party. Retryable forever. Can fail and be retried without any financial consequence, because the money already moved and `stored_status` is already terminal.

The UI submits `redeem` and `finalize_nft` as **two sequential transactions, never bundled in one**. Bundling would reintroduce exactly the failure coupling invariant 8 prohibits — a `finalize_nft` failure in a shared transaction would revert the redemption too.

**The resulting gap is cosmetic and bounded.** Between `redeem` landing and `finalize_nft` landing (seconds, typically one block), the chain says `REDEEMED` while the NFT metadata may still say `ACTIVE`. On-chain state is authoritative, our own settlement rails read it directly (§C.6.6), and no double redemption is possible. The only exposure is third-party-marketplace display, covered as risk R14.

#### C.6.4 Terms are immutable across transfer

Requirement §2B. Satisfied structurally rather than by a check: **no instruction in `phew_lock` writes `unlock_ts`, `amount_received`, `mint`, `position_type`, `created_at`, or `collection` after `create_*_lock`.** These fields have no mutating code path. A transfer of the Core asset changes `asset.owner` inside the mpl-core account and touches nothing in `LockPosition`. There is no "reset on transfer" logic to get wrong because there is no transfer handler at all — Phew Run is not in the transfer path.

This is also why the Oracle external plugin adapter is **not** used for ordinary positions (§C.6.7): putting Phew Run in the transfer path would create the very coupling this property depends on avoiding.

#### C.6.5 No pause on redemption — and the cost of that

Requirement §7 invariant 9 ("no administrator can arbitrarily block redemption of an unlocked position") is incompatible with a global pause that covers `redeem`. Scoped pausing **[P]**:

| Instruction | Pausable | Rationale |
|---|---|---|
| `create_token_lock`, `create_lp_lock_*` | ✅ | The emergency lever: stop new funds entering |
| `collect_clmm_fees` | ✅ per-adapter | A Raydium incident must be containable |
| `phew_market` list / buy | ✅ | Independent risk domain |
| Registry: collection create, reveal | ✅ | Cosmetic, no funds |
| **`redeem`** | ❌ **never** | Rule 2 / invariant 9 |
| **`finalize_nft`** | ❌ never | Must always be able to follow a redemption |

**Name the trade-off plainly:** if an exploit is ever found *in the redemption path itself*, there is no switch to stop it. We are choosing user sovereignty over operator control, which is the correct choice for a custody protocol but is not a free one. The compensating controls are therefore load-bearing, not optional: on-chain TVL caps raised on a published schedule, independent audit before any mainnet funds, the invariant suite in CI, and a 24/7 on-call rota. **[?D-13]** records the alternative (a 72-hour auto-expiring multisig halt) and recommends against it.

#### C.6.6 Marketplace and settlement validation

| Venue | Protection | Mechanism |
|---|---|---|
| **Phew Run OTC / marketplace** | **Structural** | Escrow-based: listing transfers the asset to `pda(["escrow", listing])`, so `asset.owner != seller` and the seller **cannot redeem while listed** — the buyer-rug vector is closed by construction. Settlement re-reads `LockPosition` live and refuses any `REDEEMED` position. |
| **Magic Eden / Tensor** | **Best-effort, disclosed** | Depends on their listing model — **[PoC-8]**. If escrow-based, the same structural protection applies. If delegate-based (owner retains the asset), the seller *can* redeem while listed and the buyer receives an emptied NFT. |

We cannot close the third-party hole, and we must not try: blocking `redeem` when a transfer delegate is present would let any delegate lock a user out of their own funds, violating invariant 3. **The exposure is irreducible and is therefore disclosed, not mitigated.** Our countermeasures are informational: a public `GET /verify/:asset` endpoint returning live on-chain state, prominent "verify before buying" guidance, and a non-blocking warning to the seller at redeem time if an active listing is detected.

This is a genuine reason for the native marketplace to exist, and it should be marketed as one: *on Phew Run, the buyer is protected by construction.*

#### C.6.7 Post-redemption NFT handling — the full answer

Requirement §5 asks for verified behaviour, not assumptions. Here is what research established, and it **reverses the recommendation in v0.1 of this document**.

**Verified facts [V]:**

| Fact | Consequence |
|---|---|
| A frozen Core asset **rejects burn**, even when a BurnDelegate approves. Unfreezing must happen first. | Permanent freeze and burn are **mutually exclusive**, not interchangeable. A permanently frozen asset can never be destroyed. |
| `PermanentFreezeDelegate` can only be added at creation. Its authority **can thaw** — unless authority is set to `None`, after which there is "no way to unfreeze". | Either we retain a standing thaw power over every user's asset forever (a discretionary admin power), or we set `None` and the asset is irreversibly immobile. There is no middle option. |
| `BurnV1` refunds the asset account's rent **to the transaction payer**. Core shrinks the account to 1 byte (`Key::Uninitialized`) and leaves ~0.00089784 SOL so **the address can never be reused**. | Burn is cheap, returns value to the user, and *strengthens* our `pda(["position", asset])` replay safety — a burned asset's address can never key a new position. |
| `Attributes` is an **authority-managed** plugin: it persists through transfer and only the collection update authority (a Phew Run PDA) can write it. | The right place for a non-spoofable `status = REDEEMED` flag that marketplaces and DAS consumers read. |
| Oracle external plugin adapters can reject `create`/`transfer`/`burn`/`update` and may be PDAs of another program. | Technically capable of gating transfers on live position state — but see the compatibility problem below. |
| **Unverified [PoC-6]** | Whether a frozen asset can still be **updated** (name/URI). Docs are silent. Determines the mandatory ordering of flip-then-freeze. |

**Decision [P] — `redeem` takes an explicit user election, default Burn:**

```rust
pub enum CollectibleDisposition {
    Burn,            // DEFAULT
    Keep,            // opt-in, marked, still transferable
}
```

**`Burn` (default).** `finalize_nft` burns the asset; rent returns to the user; the address becomes permanently unusable. Zero scam surface, zero marketplace-compatibility risk, no plugin complexity, and no dependence on anyone's metadata cache being fresh. The artwork is not lost in any meaningful sense: the image stays on CDN and its inputs stay on Arweave, the deterministic renderer is published, and the `PositionRedeemed` event is a permanent on-chain record of having held the position. Phew Run's own profile page renders a user's redemption history from events.

**`Keep` (opt-in).** `finalize_nft` writes `Attributes.status = REDEEMED`, renames to `… (Redeemed)`, and flips the URI to a REDEEMED-stamped artwork variant. **No freeze.** The asset stays fully transferable, fully burnable, and fully portable between the user's wallets. If **[PoC-5]** passes, it is additionally re-parented into a separate `Phew Run — Redeemed` Core collection, which is the strongest available display enforcement: a different collection means a different marketplace page with its own floor, so a redeemed asset literally cannot be listed inside the live collection.

**Rejected: permanent freeze.** Full reasoning in §I, because the brief asks for it explicitly.

**Rejected: Oracle-plugin transfer gating.** Technically the cleanest dynamic enforcement, but an Oracle adapter is consulted on *every* transfer and its account must be supplied in the transfer instruction. Whether Magic Eden's and Tensor's transfer builders resolve and append external plugin adapter accounts for Core assets is unverified **[PoC-7]**, and if they do not, **every** transfer fails — breaking the stated product goal of external tradability for all positions, not just redeemed ones. The downside is catastrophic and the upside is incremental. Not worth it. Revisit in V2 only if PoC-7 is unambiguously green.

**Sources:** [CLMM accounts](https://docs.raydium.io/products/clmm/accounts) · [Burn & Earn](https://docs.raydium.io/user-flows/burn-and-earn) · [Raydium program addresses](https://docs.raydium.io/reference/program-addresses) · [CLMM restricted-issuer freeze changelog](https://docs.raydium.io/reference/changelog/2026-08-17-clmm-restricted-position-nft-freeze) · [CPMM](https://docs.raydium.io/products/cpmm) · [Core: Burning Assets](https://www.metaplex.com/docs/smart-contracts/core/burn) · [PermanentFreezeDelegate](https://metaplex.com/docs/core/plugins/permanent-freeze-delegate) · [Core plugins](https://metaplex.com/docs/core/plugins)

---

## D. PFP Collection Engine

### D.1 Economic objective

Pay for art once. Generate forever at ~zero marginal cost. Never call an image model per mint.

| Model | Marginal cost / NFT | Verdict |
|---|---|---|
| AI generation per NFT | $0.02 – $0.08 | **Rejected.** 5,000–20,000× the chosen model, non-deterministic, unauditable, no trait semantics, unbounded style drift. |
| **Pre-generated trait composition (chosen)** | **~$0.000004 CPU + ~$0.0001 storage** | Deterministic, auditable, reproducible, trait-semantic. |
| Batch pre-render at collection creation | same CPU, + full storage upfront | Used for *committed pools* (§D.5). |
| On-demand render + CDN cache | lowest storage | Used for serving; layers are the permanent record. |

A 10-layer composite at 1024×1024 in Pillow is ~60–120 ms of CPU. At ~$0.04/vCPU-hour that is ~**$0.000004 per image**. The cost of this subsystem is the art commission, not the compute. **[A]**

### D.2 Collection tiering — lazy by design

Creating a Core collection per random token is wasteful and dilutes quality. Three tiers **[P]**:

| Tier | Core collection | Art | Trigger | Who pays |
|---|---|---|---|---|
| **House** | One shared `Phew Run Genesis` collection per archetype family (3 families in V1) | Generic but genuinely good; token ticker/logo rendered into an emblem layer so it still feels specific | Default for any lock on an unregistered mint | Nobody (protocol absorbs ~0.003 SOL/asset) |
| **Project** | Dedicated Core collection per **token mint** | Custom palette + emblem + 1–2 exclusive traits over a licensed archetype | Project applies and pays, or crosses a TVL threshold | Project (one-time fee) |
| **Premium** | Dedicated | Bespoke archetype, optionally 3D/Blender-rendered | Negotiated | Project (service fee) |

**Decision [P]:** the canonical collection identifier is the **token mint address**. Ticker symbols are not unique and must never key anything. `CollectionRegistry` PDA = `["collection", token_mint]`.

**[?D-3]** Can a Core asset's collection be changed after creation (House → Project migration)? `UpdateV1` can modify update authority, but whether an asset can be re-parented into a different verified collection — and whether marketplaces re-index correctly — is unverified. **If not possible:** House assets stay in House forever, and the UI must set that expectation at mint time ("this lock mints into Phew Run Genesis"). Do not promise migration until verified.

### D.3 Trait architecture

```jsonc
// Trait definition — the unit of the library
{
  "id": "hw_crown_gold",              // immutable, globally unique
  "name": "Gilded Crown",
  "category": "headwear",
  "layer": 70,                        // paint order, ascending
  "asset": "ar://<txid>",             // 2048px PNG, RGBA, permanent
  "sha256": "…",                      // integrity, part of the committed root
  "weight": 12,                       // relative, within category
  "requires":  { "base": ["ape_a", "ape_b"] },   // whitelist
  "excludes":  { "headwear": ["*"], "eyes": ["eyes_laser"] },
  "optional": true,
  "variants": { "base:ape_b": "ar://<txid2>" }   // per-base art override
}
```

Categories (**examples, per-collection configurable**): `background` (10) · `base` (20) · `body` (30) · `eyes` (40) · `mouth` (50) · `clothing` (60) · `headwear` (70) · `accessory` (80) · `special` (85) · `effect` (90) · `emblem` (95) · `frame` (99).

**Compatibility is a constraint graph, not a flat exclusion list.** Validation happens twice:
1. **Build time** — a `validate-collection` CLI that enumerates/samples the space, reports the *real* valid combination count, flags any category whose options are all excluded under some base (an unsatisfiable configuration), and fails CI if the valid count < declared supply.
2. **Generation time** — assert the produced combination satisfies all constraints; a violation is a hard error, never a silent fallback.

**Decision [P]:** publish the **real post-constraint valid combination count**, computed by the validator, not the naive product of category sizes. Marketing copy that multiplies category sizes is a lie this product cannot afford.

#### Archetype families, V1

Three original families, enough variety to not look like one collection, small enough to execute at quality:
1. **Creature** — animal-mascot, thick-line, high-saturation.
2. **Humanoid** — stylized human/cyborg, cel-shaded.
3. **Geometric** — abstract/architectural, for projects wanting no character.

All artwork original and commissioned work-for-hire with full assignment. No derivative, trade-dress-adjacent, or style-cloned work from BAYC/Azuki/Pudgy Penguins — the brief's reference to those is about *category success*, not about their designs. Legal review of the art brief is a Phase-5 gate. **[?D-6]**

### D.4 Metadata schema

```jsonc
{
  "name": "Phew Run $BONK Lock #1482",
  "symbol": "PHEWLOCK",
  "description": "Bearer credential for Phew Run lock position …",
  "image": "https://cdn.phewrun.io/a/<asset>/1024.png",
  "animation_url": null,
  "external_url": "https://phewrun.io/position/<asset>",
  "attributes": [
    // --- presentation (rarity-bearing) ---
    { "trait_type": "Background", "value": "Vault Teal" },
    { "trait_type": "Base",       "value": "Creature A" },
    { "trait_type": "Headwear",   "value": "Gilded Crown" },
    // --- position mirror (DISPLAY ONLY, chain is authoritative) ---
    { "trait_type": "Position Type",  "value": "TOKEN_LOCK" },
    { "trait_type": "Yield Bearing",  "value": "false" },
    { "trait_type": "Locked Mint",    "value": "DezX…263" },
    { "trait_type": "Unlock Date",    "value": "2027-06-01" },
    { "trait_type": "Status",         "value": "ACTIVE" }
  ],
  "properties": {
    "phewrun": {
      "schema_version": 1,
      "position": "<LockPosition pda>",
      "asset": "<core asset pubkey>",
      "authoritative_source": "on-chain LockPosition account; this file is a cached projection",
      "generation": {
        "collection_root": "<merkle root>",
        "assigned_index": 1482,
        "randomness_source": "orao-vrf",
        "vrf_request": "<pubkey>",
        "proof_path": ["…"]
      }
    }
  }
}
```

Two rules, enforced in code and in review:
- Every position field in `attributes` carries `"DISPLAY ONLY"` in the schema docs and is reproducible from chain state by a public verifier script.
- The on-chain **Attributes plugin** carries only the small, slow-changing set: `position_type`, `yield_bearing`, `status`, `schema_version`. **[V]** Attributes is an authority-managed plugin — it persists through transfer and only the collection update authority (a Phew Run PDA) can change it. That makes it the right place for the non-spoofable bits a marketplace reads.

### D.5 Randomness and fairness — the design that matters most

Two adversaries, both real:

- **Operator** — could pre-generate, inspect, and keep the rares; could reorder; could edit weights after mint.
- **Minter** — if assignment is a public deterministic function of inputs they control (e.g. the asset keypair), they grind keypairs off-chain until they find a rare. **This defeats naive `hash(seed || asset_pubkey)` schemes.** Any design that does not address minter grinding is broken.

> **⚠ CORRECTION, v0.3.** v0.1 of this section specified a **committed fixed-supply pool** with a Merkle root over `N` pre-generated assets. **That design was wrong for Phew Run**, and the value-weighted rarity requirement exposed why: a Phew Run collection's supply is *not* a number we choose — it equals the number of locks created against that token mint, which is demand-driven and unknowable in advance. Pre-committing `N` means either guessing low (and having to **stop accepting locks**, blocking the core product) or guessing high (and paying for art, rendering, and storage that is never minted). The corrected design commits **the generator, not the pool**. Full reasoning and the supply comparison are in §D.6.4. The committed-pool algorithm is retained, scoped to V2 limited-edition drops only.

**Chosen design [P]: committed *generator* + batched VRF reveal.**

**Step 1 — commit (before minting opens, once per collection).**
Off-chain, author and validate the trait library and the rarity configuration. Upload trait layers to Arweave. Then write to `CollectionRegistry` and set `frozen = true`:

```rust
pub struct GenerationCommitment {
    pub trait_config_hash:   [u8; 32],  // canonical trait library JSON (ids, layers, weights, rules, asset hashes)
    pub rarity_table_hash:   [u8; 32],  // the per-tier probability matrix (§D.6.2)
    pub rarity_table_version: u16,
    pub tier_thresholds:     [u64; 4],  // financial tier boundaries, in this token's units
    pub generator_hash:      [u8; 32],  // hash of the published deterministic composition algorithm
    pub generator_version:   u16,
    pub algorithm:           GenAlgorithm, // WeightedOpenSupply (V1) | CommittedPool { root, supply } (V2)
    pub frozen:              bool,
}
```

**After `frozen`, the registry rejects any change to any field above — enforced on-chain, not by policy.** Publish the full trait config, the rarity tables, the validator output, and the generator source publicly, with hashes matching the on-chain commitment. Supply is *not* committed under `WeightedOpenSupply`, and the UI must say so (§D.6.4).

**Step 2 — mint (atomic, user-facing). The commitment moment.**
Core asset minted immediately with placeholder metadata and Attributes `status = PENDING_REVEAL`. The program computes the **financial tier** from authoritative on-chain data and **snapshots the full derivation context** into the position, *before any randomness exists*:

```rust
pub struct ArtCommitment {
    pub seq:                  u64,   // monotonic per collection
    pub financial_tier:       Tier,  // derived from position.amount_received + frozen thresholds
    pub rarity_table_version: u16,   // pinned — later table changes cannot apply to this mint
    pub trait_config_hash:    [u8; 32],
    pub generator_version:    u16,
}
```

**The user holds a valid, redeemable key from this transaction.** Art is cosmetic and can lag; money cannot.

**Step 3 — reveal (batched, permissionless crank).**
A crank requests ORAO VRF **[V]** (`VRFzZoJdhFWL8rkvu87LpKM3RbcVezpMEc6X5GVDr7y`, devnet + mainnet, ~0.001 SOL) for a batch of up to 64 pending reveals. On fulfilment, for each pending reveal in `seq` order, derive a per-mint seed and split it into **independent sub-streams** with a published DRBG (HMAC-SHA256, domain-separated):

```
seed_i    = H(vrf_randomness || seq_i)
r_rarity  = HMAC(seed_i, "phewrun:v1:rarity")     // -> rarity band, via the SNAPSHOTTED tier's CDF
r_traits  = HMAC(seed_i, "phewrun:v1:traits")     // -> trait selection, conditioned on the band
r_retry   = HMAC(seed_i, "phewrun:v1:retry:" || attempt)  // collision-only re-draw, §D.6.5
```

Domain separation matters: it guarantees the rarity draw is statistically independent of the trait draw, so trait-level collision handling can never shift the rarity distribution (§D.6.5).

Under `WeightedOpenSupply` (V1) there is **no pool and no index** — the rarity band is drawn directly from the published CDF, so the realized distribution *is* the published table by construction (§D.6.3). Only `CommittedPool` (V2) needs index assignment, and for that the on-chain partial Fisher–Yates is retained:

```
// V2 / CommittedPool only — uniform, duplicate-free, O(1) per mint, no pre-shuffle
j           = r_i mod remaining
index       = swap_map.get(j).unwrap_or(j)
swap_map[j] = swap_map.get(remaining - 1).unwrap_or(remaining - 1)
remaining  -= 1
```

**Why this beats the alternatives:**

| Property | Per-mint VRF | **Batched VRF (chosen)** | Commit–reveal (operator nonce) | Deterministic hash |
|---|---|---|---|---|
| Minter grinding resistance | ✅ | ✅ (seed unknown at mint, `seq` already fixed) | ✅ | ❌ **fatal** |
| Operator manipulation resistance | ✅ | ✅ (root frozen pre-mint; assignment on-chain) | ⚠️ operator can abort an unfavourable reveal | ✅ |
| Duplicate-free | needs map | ✅ same map | ✅ | ❌ |
| Cost / NFT | ~0.001 SOL | **~0.0000156 SOL** (0.001 ÷ 64) | ~0 | 0 |
| Instant art | 2 tx | ❌ delayed (minutes) | ❌ | ✅ |
| Liveness if crank dies | user-driven | needs crank SLA + public fallback | operator-dependent | n/a |

**Decision [P]:** batched VRF as the default. Offer **per-mint VRF** as a paid "instant reveal" option — same assignment algorithm, same fairness, user pays the 0.001 SOL. Both use identical on-chain assignment, so there is exactly one code path to audit.

**Liveness guarantee [P]:** the crank is permissionless and the reveal instruction is callable by anyone. If the protocol's crank stops, any user can pay to reveal their own batch. Additionally: a `PENDING_REVEAL` asset is fully transferable and fully redeemable. A reveal outage is a cosmetic incident, never a financial one.

**Explicitly forbidden** as randomness sources, in code review and in the audit checklist: `Clock::unix_timestamp`, slot number, blockhash, `Math.random()`, any account data the caller can influence in the same transaction. `SlotHashes` may be used only as an *additional* mixin, never as the sole source.

**On-chain vs off-chain split:**

| On-chain (trust-critical) | Off-chain (reproducible) |
|---|---|
| `merkle_root`, `supply`, `remaining`, `frozen` | Image composition |
| VRF request + fulfilment | Metadata JSON authoring |
| Index assignment (Fisher–Yates) | Arweave upload |
| Attributes plugin writes | Rarity ranking / UI |
| `trait_config_hash` | Trait library storage |

Anyone can download the trait config and the pool, re-run the committed generator, reproduce every hash, and verify the root. That is the fairness claim, and it is checkable.

### D.6 Value-weighted rarity engine

#### D.6.1 Two orthogonal dimensions

```
Financial Tier  ──  deterministic, from on-chain amount.     Bronze │ Silver │ Gold │ Diamond
Collectible Rarity ─ VRF-drawn, from the tier's CDF.         Common │ Rare │ Epic │ Legendary │ Mythic
```

Independence is enforced structurally, not by convention:

| Property | Mechanism |
|---|---|
| Tier cannot be influenced by randomness | Computed in `create_lock` from `position.amount_received` against frozen thresholds, **before** the VRF request exists |
| Rarity cannot be influenced by the operator or the backend | Drawn **on-chain** in `reveal` from `r_rarity` and the snapshotted tier's CDF; written by a program PDA |
| Every tier can reach every rarity | On-chain invariant: every cell of every committed table is `> 0` (§D.6.2) |
| Rarity cannot touch financial rights | `rarity_band` lives in a presentation field; no redemption, fee, or amount code path reads it (§D.6.6) |

A Bronze position can draw Mythic. A Diamond position can draw Common. Neither outcome changes a single financial field.

#### D.6.2 Probability tables — integer-exact, on-chain, immutable

Stored as **basis points as `u16`, never floats**, with the sum enforced on-chain at commit time:

```rust
pub const RARITY_BANDS: usize = 5;
pub const BPS_TOTAL: u16 = 10_000;

pub struct RarityTable { pub rows: [[u16; RARITY_BANDS]; 4] }  // one row per tier

// Enforced in commit_rarity_table, before `frozen` can be set:
for row in table.rows.iter() {
    require!(row.iter().copied().map(u32::from).sum::<u32>() == BPS_TOTAL as u32, SumNot100);
    require!(row.iter().all(|&p| p > 0), ZeroProbabilityCell);  // <-- the floor guarantee
}
```

`SumNot100` makes "distributions total exactly 100%" a *compile-to-chain* guarantee rather than a test assertion. `ZeroProbabilityCell` makes "small positions always retain non-zero probability of every rarity" structurally impossible to violate — including by a future config update, since the table is frozen and version-pinned per mint.

**Recommended V1 values [P]** — the brief's illustrative table compressed. Its Diamond:Bronze Mythic ratio was 15:1; this is 6:1:

| Tier | Common | Rare | Epic | Legendary | Mythic |
|---|---|---|---|---|---|
| Bronze | 68.00 % | 24.00 % | 6.50 % | 1.25 % | **0.25 %** |
| Silver | 60.00 % | 27.00 % | 9.00 % | 3.40 % | 0.60 % |
| Gold | 52.00 % | 29.00 % | 12.00 % | 6.00 % | 1.00 % |
| Diamond | 44.00 % | 30.00 % | 15.00 % | 9.50 % | **1.50 %** |

Why compress the spread: a 15:1 advantage reads as "whales buy rarity", which is both a community-perception problem for a protocol selling trust and an aggravating factor in the regulatory analysis (§D.6.7). A 6:1 spread still makes tiers meaningfully desirable while keeping the floor credible. **[?D-16]** needs the final numbers signed off by product plus counsel.

**Draw procedure** — CDF walk over basis points:

```
x = (r_rarity as u128) % 10_000      // modulo bias <= 10_000 / 2^128  ~=  3e-35, documented and negligible
acc = 0
for band in [Common, Rare, Epic, Legendary, Mythic]:
    acc += table.rows[tier][band]
    if x < acc: return band
```

**Tier thresholds are per-token-mint, denominated in that token's units, with no oracle.** A consequence that must be surfaced in the UI: **tiers are not comparable across collections.** Diamond on a low-supply token is not economically equivalent to Diamond elsewhere. Cross-token comparability would require a price oracle, which is explicitly out of V1 (it would put an oracle in the path of an NFT attribute — new dependency, new manipulation surface, no proportionate benefit).

**[?D-17]** Should lock duration contribute to tier? **Recommendation: no in V1 — amount only.** Duration-weighting is defensible (it is a real commitment signal) but it interacts awkwardly with zero-duration Vault NFTs (§C.6.2), needs a second dimension of thresholds, and doubles the tier-logic audit surface for a marginal gain. V2 can add a published `commitment_score = f(amount, duration)` once the simple version has shipped.

#### D.6.3 Why a random index into a pool does *not* produce the intended distribution

The brief's warning is the crux of this design, and it is correct. Spelling out the failure:

Suppose a 10,000-asset pool containing exactly 20 Mythics, and a uniform random index per mint. Then **every** minter has the same `20/10,000 = 0.2 %` Mythic chance, regardless of tier. Uniform indexing *cannot* express per-tier odds at all. To get per-tier odds you must instead draw *within tier-specific sub-pools*, and that is where it breaks:

1. **Per-tier odds become inventory-dependent, not published.** Once the 20 Mythics are gone, Mythic probability is 0 % for everyone — violating the floor guarantee permanently.
2. **Realized odds depend on arrival order.** If Diamond positions mint first, they consume the Mythic inventory and later Bronze minters face worse-than-published odds. The published table becomes a claim about the past.
3. **Reserving inventory to protect the floor is itself a bias.** Holding back Mythics for later minters means early minters got worse-than-published odds. There is no allocation rule that satisfies both fixed counts and fixed per-tier probabilities for an unknown arrival sequence.

**`WeightedOpenSupply` sidesteps all three by having no inventory.** The band is drawn directly from the tier's CDF, so realized probability equals published probability for every mint, independently, forever — a sequence of independent categorical draws, not a sampling-without-replacement problem. Scarcity becomes **proportional and permanent** (Mythic is always ~0.25–1.5 % of mints) rather than **absolute and exhaustible**.

Traits are then drawn *conditioned on the band*: the band unlocks a `signature` trait set (Mythic → a guaranteed signature trait such as an animated aura or a mythic frame; Common → none), with the remaining categories drawn from the general weighted pool. This keeps rarity **visually legible** — a Mythic must look Mythic for the collectible market to price it — while preserving a large combinatorial space.

#### D.6.4 Supply model comparison (the brief's §4)

| | **A. `WeightedOpenSupply` (V1)** | **B. `CommittedPool` (V2, limited editions)** |
|---|---|---|
| Published per-tier odds exact? | ✅ Exactly, for every mint, forever | ❌ Conditional on remaining inventory; drift as it depletes |
| Absolute scarcity claim | ❌ Proportional only ("~0.25 % of mints") | ✅ Real ("exactly 20 exist") |
| Floor guarantee holds forever | ✅ | ❌ Fails on exhaustion |
| Fits demand-driven, unbounded supply | ✅ | ❌ **Requires knowing `N` upfront — Phew Run does not** |
| Pre-generation cost | ✅ Nothing wasted | ❌ Art + render + storage paid for unminted supply |
| Must ever block new locks | ✅ Never | ❌ Yes, on exhaustion — unacceptable for the core product |
| Duplicate prevention | Deterministic collision re-draw (§D.6.5) | Free — pool is pre-deduplicated |
| Manipulation resistance | ✅ Commit generator + VRF | ✅ Commit root + VRF |
| On-chain complexity | Lower (CDF walk, no assignment map) | Higher (swap map, per-band remaining counts, exhaustion paths) |

**Decision [P]: A for V1.** The decisive point is the row in bold — a Phew Run collection's supply equals the number of locks against that mint, which is demand-driven. Committing `N` upfront would eventually force the protocol to **refuse new locks** on a popular token, which is a worse product failure than any scarcity-marketing benefit it buys.

**B ships in V2 for explicitly capped drops** — a project paying for a 1,000-piece limited collection where fixed scarcity *is* the product. There, the UI shows live conditional odds and a remaining-inventory counter rather than a static table.

**Anti-fiction rules [P]:**
- Under A, the UI and all marketing state **"proportional rarity — Mythic is ~0.25–1.5 % of all mints, and supply grows with the collection"**. The words "only N exist" are forbidden for open-supply collections.
- Under B, the UI must show remaining count per band and state plainly that **bands can run out**, including what happens to odds when they do.
- `algorithm` is on-chain and surfaced on every NFT page and API response, so a holder can always tell which model produced their asset (brief §6).

#### D.6.5 No rerolls, no selective retries

| Attack | Defence |
|---|---|
| Operator reroll after an unfavourable result | `reveal` is idempotent and one-shot: it requires `art.rarity_band == None` and writes the band in the same instruction. A second call fails `AlreadyRevealed`. The VRF request is bound to `seq`, so there is no second randomness to consume. |
| Operator skips/reorders unfavourable mints | Reveals are processed in `seq` order; `seq` is assigned at mint time, before randomness exists. A gap is detectable by any observer from public state. |
| Operator changes the table after the fact | `rarity_table_version` is snapshotted per mint at step 2; `reveal` uses the snapshotted version, not the current one. Tables are frozen anyway. |
| Operator picks a favourable VRF | ORAO fulfilment is oracle-side and unpredictable; the batch covers already-committed `seq` values, so there is nothing to select. |
| Minter grinds the asset keypair | The outcome depends on `vrf_randomness`, which does not exist at mint time. Nothing to grind against. |
| Minter retries by cancelling an unfavourable lock | A lock cannot be cancelled before reveal; and after reveal the user can of course redeem (Rule 2) — but the **creation fee is non-refundable**, so re-rolling costs a full fee each time. Note honestly: a determined user *can* mint-redeem-repeat to farm rarity, paying the fee each round. This is economically self-limiting by design, and the fee must be set with it in mind (R15, **[?D-15]**). It is not preventable without a holding period, which Rule 2 forbids. |
| Trait collision handling used to shift rarity | The retry sub-stream is domain-separated from `r_rarity`, and **only the trait draw is re-run — never the band**. `draw_attempts` is recorded in metadata and the verifier reproduces it. |

#### D.6.6 Financial independence (the brief's §5)

Enforced by absence of code paths, the same technique as §C.6.4:

```
rarity_band / financial_tier are written ONCE by `reveal` into ArtCommitment
and mirrored into the Attributes plugin.

NO instruction reads rarity_band or financial_tier:
  redeem()              — reads stored_status, unlock_ts, asset.owner, amount_received
  collect_clmm_fees()   — reads position.amm_*, asset.owner
  finalize_nft()        — reads stored_status, disposition
  phew_market::settle() — reads stored_status, unlock_ts

Grep-level invariant, asserted in CI: no file under instructions/{redeem,collect,settle}
may reference `rarity_band`, `financial_tier`, or any art module symbol.
```

That CI check is cheap and it makes invariant I18 mechanically verifiable rather than reviewer-dependent.

#### D.6.7 Regulatory exposure — flagged, not buried

**This is the single largest non-technical risk introduced by this requirement, and it needs counsel before launch, not after.**

A mechanic where a user commits capital, pays a fee, and receives a randomised outcome with secondary-market value — with **better odds for larger payments** — has the three classic elements regulators look for: *prize* (a tradable NFT with market value), *chance* (VRF), and *consideration* (the creation fee). Loot-box mechanics are already restricted or under active review in multiple jurisdictions.

**Materially mitigating factors, which should be preserved as design constraints:**

| Factor | Why it helps | Keep it |
|---|---|---|
| **Principal is always returned in full** | There is no stake at risk. The user's capital is custodied and redeemable under Rule 2, not wagered. This is the strongest distinguishing fact and it moves the analysis much closer to a fee-for-service with a promotional element than to a wager. | **Non-negotiable** |
| Odds fully published, on-chain, frozen, and independently verifiable | Disclosure regimes (where they exist) are satisfied by construction | Yes |
| Rarity is purely cosmetic | No financial right varies with outcome (§D.6.6) | Yes |
| No paid rerolls, no burn-to-reroll, no extra-roll purchases | These are the mechanics that draw the most regulatory attention | **Never add** |
| Tiers derive from a lock the user wanted anyway | The capital commitment has an independent purpose | Yes |

**Required actions [P]:** counsel review as a **launch blocker** for this feature specifically (not for Token Lock); geofencing assessment; and a **marketing-language prohibition** — the words "casino", "gamble", "jackpot", "odds of winning", and lottery framing must not appear in any public Phew Run material, regardless of how the mechanic is described internally. The brief's own framing is the correct public one: *a collectible distribution mechanism, not a financial return mechanism*. **[?D-18]**

If counsel's view is adverse, the fallback is a **deterministic tier-to-rarity mapping** (Diamond always gets the Diamond art set) which removes chance entirely and can ship as a config flag — `algorithm: DeterministicByTier`. Designing that escape hatch in now costs nothing and is logged as **[?D-18]**.

#### D.6.8 Scope

**V1:** `WeightedOpenSupply`, 4 tiers from amount only, 5 bands, on-chain integer tables with sum and floor invariants, on-chain band draw, off-chain verifiable trait draw, signature-trait sets per band, published verifier, reveal UX.
**V2:** `CommittedPool` limited editions with live conditional odds; duration in the tier function; cross-token USD tiers if an oracle is ever justified.
**Never:** paid rerolls, burn-to-reroll, extra rolls, rarity affecting any financial field, retroactive table changes.

**Sources:** [ORAO Solana VRF](https://orao.network/solana-vrf) · [Switchboard On-Demand randomness](https://www.quicknode.com/guides/solana-development/legacy/generate-onchain-random-numbers-with-switchboard-vrf) · [Core plugins](https://metaplex.com/docs/core/plugins)

---

## E. Technical risks

Top risks only; the full register (28 entries, scored) is in `docs/21-threat-model.md` once Phase 1 opens.

| # | Risk | Sev | Lik | Impact | Mitigation | Test |
|---|---|---|---|---|---|---|
| R1 | `BaseAssetV1` deserialization wrong for plugin-bearing assets → ownership misread | **Critical** | Med | Total vault loss | PDA-by-asset binding makes a misread non-exploitable by substitution; **PoC-1** matrix; typed Anchor account; belt-and-braces owner check in handler | Unit matrix over all plugin shapes; fuzz the account bytes |
| R2 | Malicious Token-2022 extension on a locked mint (permanent delegate drains vault; transfer hook blocks redemption; pausable freezes it) | **Critical** | **High** | Vault loss or permanent lockout | Strict 5-extension allow-list (§G.2) mirroring Raydium's; re-validate extensions **at redeem**, not only at lock; admin per-mint registry for case-by-case onboarding | Integration tests with a hostile T22 mint per extension |
| R3 | Raydium CLMM/CPMM program upgrade breaks our CPI | High | Med | LP product outage; fees unclaimable | `AmmAdapter` trait isolating all Raydium calls; pin + verify IDL in CI daily; mainnet-fork integration suite; circuit-breaker pause per adapter | Daily CI against mainnet fork |
| R4 | Redeemed NFT resold to a buyer who believes it is live | High | **High** | Buyer funds lost, reputational | **Revised in v0.2.** Default disposition is **Burn** — a burned asset cannot be sold at all, which removes the risk for the default path entirely. Opt-in `Keep` is triple-marked (Attributes `status=REDEEMED`, name suffix, stamped art) and, if **PoC-5** passes, re-parented into a separate `Phew Run — Redeemed` collection so it cannot appear on the live collection page. Native settlement reads chain state live. Permanent freeze **rejected** — §I. | E2E per disposition; verify DAS surfaces the Attributes flag; attempt to list a redeemed asset on ME + Tensor devnet |
| R5 | Fee/royalty not enforced on third-party marketplaces | Med | **Certain** | Revenue shortfall | Treat third-party royalties as best-effort, model revenue without them (§F); enforce on native OTC/marketplace; optional per-collection `GATED` mode | Measure realized vs nominal royalty rate monthly |
| R6 | Upgrade-authority or admin abuse | **Critical** | Low | Total loss | Squads multisig + **timelock** on `phew_lock`; no instruction can move vault funds to a non-position-derived destination; publish the "admin cannot" list; path to immutability | Negative tests: every admin instruction attempts a vault drain and must fail |
| R7 | CLMM position goes out of range → advertised yield → 0 | High | **High** | Buyer harmed | Full-range-only in V1.5; on-chain `tick_lower/upper` snapshot; UI shows live in-range status and 7/30-day realized fees, never an APR projection | Simulate price exit in fork tests |
| R8 | Indexer divergence → UI shows wrong position state | Med | High | Trust damage, bad trades | On-chain authoritative; reconciler full-crawls every 15 min and on every missed-slot gap; `last_verified_slot` surfaced in the UI; marketplace listings validate on-chain state at settlement time, not from the DB | Chaos test: kill WS for 1 h, assert convergence |
| R9 | PDA seed collision / position re-initialization replay | High | Low | Double redemption | Position accounts are **never closed**; `status` is a monotonic state machine; seeds are fixed-length pubkeys (no user-controlled variable-length seed anywhere) | Property test: no instruction sequence yields two payouts |
| R10 | Rarity grinding (minter or operator) | Med | Med | Fairness collapse, legal exposure | §D.5 — batched VRF, pre-frozen root, on-chain assignment | Statistical test over 100k simulated mints vs declared weights (χ²) |
| R11 | Core protocol fee or Core program itself changes | Med | Low | Cost/compat drift | Abstract all Core calls behind one module; monitor Metaplex releases; cost assumptions re-validated per release | Cost regression test in CI |
| R12 | `ProgramAllowList` royalty enforcement behaves unexpectedly | Med | Med | Collections become untradeable | **PoC-4**: validate against a known open issue ([mpl-core#251](https://github.com/metaplex-foundation/mpl-core/issues/251)) before any collection ships `GATED` | Devnet: list/buy on ME + Tensor under each ruleset |
| **R13** | **Seller redeems an UNLOCKED position while its NFT is listed on a third-party marketplace; buyer purchases an emptied NFT** | **High** | Med | Buyer loses the full purchase price | **Irreducible on third-party venues and therefore disclosed, not mitigated.** Blocking `redeem` when a transfer delegate is present would let any delegate lock a user out of their own funds — a direct violation of invariant 3. Native marketplace is escrow-based, so `asset.owner != seller` and redemption-while-listed is structurally impossible there. Public `GET /verify/:asset`; non-blocking seller warning at redeem; **[PoC-8]** to determine whether ME/Tensor Core listings are escrow- or delegate-based | PoC-8; E2E on devnet: list → redeem → attempt purchase, and record the observed outcome per venue |
| **R14** | `finalize_nft` lands late or never; chain says `REDEEMED` while NFT metadata still reads `ACTIVE` | Med | Med | Short-lived display inconsistency; feeds R13 | Permissionless and idempotent, so the user, our crank, or any third party can land it; retried with backoff; **a `finalize_nft` outage is cosmetic — never financial**, because `stored_status` is already terminal and all native settlement reads chain state. Alert if the pending-finalize queue exceeds 60 s | Chaos test: disable the crank, assert redemption still succeeds and finalize converges on restart |
| **R15** | Zero-duration Vault NFTs used to spam-mint collection supply (minimum lock duration was removed to satisfy Rule 2) | Med | Med | Collection floors diluted, House art devalued | Economic-only defence: flat SOL creation fee + per-tier minimum notional. Spam floor ≈ 0.0049 SOL + fee per mint **[A]**. Per-collection supply caps enforced on-chain in `CollectionRegistry`. Rate limit per wallet in the API (UX only, never a redemption gate) | Phase 1: verify the fee × expected spam volume exceeds attacker value; monitor mint-to-redeem dwell-time distribution |

### E.1 Process rules derived from the above

1. **`phew_lock` gets an independent audit before any mainnet deployment.** Non-negotiable. Budget 3–5 weeks and a second reviewer or public contest.
2. **No mainnet funds until R1, R2, R6, R9 are closed with tests in CI.**
3. **Mainnet launch is capped.** A per-mint and global TVL cap, raised on a published schedule. The cap is in `GlobalConfig` and enforced on-chain.
4. **Every AMM adapter has an independent pause flag.** A Raydium incident must not take down token locks.

**Sources:** [Neodyme: Token-2022 extensions](https://neodyme.io/en/blog/token-2022/) · [Raydium T22 support matrix](https://docs.raydium.io/reference/token-2022-support) · [Token-2022 security practices](https://blog.offside.io/p/token-2022-security-best-practices-part-1) · [mpl-core#251](https://github.com/metaplex-foundation/mpl-core/issues/251)

---

## F. Recommended V1 scope

### F.1 In / out

**V1 — in:**
- `phew_lock`: initialize, `create_token_lock` (including **zero-duration Vault NFTs**, §C.6.2), **`redeem` (no pause, no admin gate)**, **`finalize_nft` (permissionless, idempotent)**, scoped pause/resume, admin config, mint allow-list registry.
- `phew_registry`: global config, collection registry, trait-root commit/freeze, VRF request, batched index assignment.
- `phew_market`: **fixed-price OTC escrow only** (list / buy / cancel), protocol fee enforced on-chain. ~2 weeks of work, 100% enforceable fees, and it is the only way to charge for secondary trading in V1.
- Core NFT integration: create asset + Attributes + Royalties + PermanentFreezeDelegate; update on reveal; permanent freeze on redeem.
- PFP engine: 3 archetype families, House collection + paid Project collections, batched VRF reveal, validator CLI, public verifier script.
- Backend: indexer, reconciler, reveal crank, render service, API.
- Frontend: landing, connect, dashboard, create token lock, position detail, portfolio, collection page, NFT page, OTC list/buy, tx history, docs.
- External tradability on Magic Eden / Tensor via standard Core transfers (**[V]** both "Complete" for Core).

**V1.5 (+8–10 weeks after V1) — LP locks:**
- CLMM LP Lock (full-range only) + `collect_clmm_fees`.
- CPMM LP Lock (principal-only).
- Fee-collection UI, realized-fee analytics.

**V2:**
- Native marketplace with bids/offers/collection sweeps.
- Vesting/linear release schedules.
- CPMM fee-skim (only if PoC-2 passes).
- Orca Whirlpools adapter.
- Narrow-range CLMM with risk acknowledgement.
- `GATED` collection mode (only if PoC-4 passes).

**V3+:** Meteora DLMM, NFT-as-collateral integrations, additional chains, 3D/Blender premium tier.

**Explicitly rejected (not "later" — rejected):** separate fee-rights NFT (§C.5), partial redemption of a cliff lock, admin early-unlock, extendable locks, AI-generation per mint, AMM v4 support.

### F.2 Why LP Lock is not in V1

It is the most valuable product and the user asked for it, so this needs a reason, not a preference. Three:

1. **It depends on an external program's upgrade cadence.** Token Lock's risk surface is Phew Run plus SPL Token. CLMM Lock adds Raydium CLMM, its tick arrays, its reward accounting, and its upgrade authority. Auditing both at once roughly doubles audit scope and lengthens the critical path to *any* mainnet revenue.
2. **It is the only part that needs mainnet-fork infrastructure** to test meaningfully. That infrastructure is Phase-6 work.
3. **Token Lock validates everything shared.** Vault custody, the NFT-as-key model, PoC-1, the PFP engine, the indexer, the OTC escrow, the fee rails — all of it ships and gets battle-tested with the simpler product. LP Lock then becomes an adapter on proven foundations instead of a simultaneous bet.

V1.5 is a short, scheduled follow-on — not an indefinite deferral. The `AmmAdapter` trait and `ammKind` enum ship in V1 so V1.5 is additive.

### F.3 Revenue model (V1 rows only; full model in `docs/20-revenue-model.md`)

| Stream | Payer | When | Calculation | On-chain enforced | Release |
|---|---|---|---|---|---|
| Lock creation fee | Depositor | At `create_*_lock` | **Flat SOL** (proposed 0.05–0.15 SOL), + pass-through of Core mint (~0.003) and VRF (~0.0000156) | ✅ | V1 |
| OTC settlement fee | Buyer (or split) | At settlement | 1.0–2.5 % of sale price | ✅ **fully** | V1 |
| Project collection fee | Project | At collection creation | Flat SOL or stablecoin, tiered | ✅ | V1 |
| Premium art service | Project | Off-protocol contract | Negotiated | ❌ (invoice) | V1 |
| Third-party royalty | Buyer, via marketplace | On ME/Tensor sale | Royalties plugin bps (proposed 2–5 %) | ❌ **best-effort only** | V1, modelled at 0 |
| **Share of collected CLMM fees** | Position owner | At `collect_clmm_fees` | **Disclosed % of fees only — never of principal** (proposed 8–15 %) | ✅ | V1.5 |
| Native marketplace fee | Buyer | At settlement | 1.0–2.5 % | ✅ | V2 |

**Hard rules [P]:**
- **The protocol never takes a fee from locked principal.** Lock fees are charged in SOL, separately, before the deposit, and shown as a line item. The amount deposited equals the amount redeemable, always.
- **No redemption fee in V1** (**[?D-14]**). Every fee a user will ever pay is disclosed on the create-position screen, before they sign — requirement §6. There is no fee, toll, or condition attached to exiting an unlocked position.
- **Revenue must not depend on users staying locked in.** Rule 2 means anyone can leave at any time once unlocked, so the model is built on creation fees, settlement fees, and collection services — all charged at the moment of service, none dependent on captive TVL.
- All fee parameters live in `GlobalConfig` with on-chain **maximum bounds** that admin cannot exceed, and a timelock on changes. An admin who can raise fees arbitrarily is an admin who can confiscate.
- Revenue projections in any investor or public material must set third-party royalty income to **zero** and label it upside.

### F.4 Technical stack — decisions and the alternatives rejected

| Layer | Choice | Rejected alternative | Why |
|---|---|---|---|
| Program framework | **Anchor** (latest stable; pin to the version matching the `mpl-core` anchor feature **[V]**) | Pinocchio / raw | Anchor's typed accounts and discriminator checks eliminate whole bug classes. Our CU budget (§B.5) has ~15× headroom, so the overhead buys safety we want. Pinocchio only if a hot path ever needs it. |
| NFT standard | **Metaplex Core** | Token Metadata; cNFTs | **[V]** ~0.003 vs ~0.022 SOL, 17k vs 205k CU, one account vs 3+, plugin system (Attributes, PermanentFreezeDelegate, Royalties, Oracle) that this product genuinely needs, and "Complete" support across Tensor/ME/Phantom/Solflare/Backpack/Helius/Triton/QuickNode/Shyft. cNFTs rejected: cheap but proof-dependent, and a financial credential must not depend on an off-chain proof being available to transfer. |
| Token support | SPL Token + **5-extension T22 allow-list** | Full T22 | §G.2 |
| Randomness | **ORAO VRF**, batched | Switchboard On-Demand; commit-reveal | Cost (**[V]** ~0.001 vs ~0.002–0.007 SOL), simpler integration, mature Solana-native crate. Design keeps the VRF provider behind one module — Switchboard On-Demand is a drop-in fallback if ORAO degrades. |
| Frontend | **Next.js (App Router) + React + TS + Tailwind + Radix** | SvelteKit; Vite SPA | Ecosystem gravity for Solana tooling; server components for fast position/collection pages; Vercel edge caching for NFT images. |
| Wallet | **Wallet Standard via `@solana/wallet-adapter`**, plus Phantom/Solflare deeplinks for mobile | wallet-adapter only | **[?D-8]** Confirm current recommended integration path before Phase 7. |
| Backend | **Fastify + TypeScript**, BullMQ workers | NestJS; Go | Fastify is thin and fast; the heavy lifting is in workers and Postgres, not the HTTP layer. Go rejected: the team's Solana tooling is TS, and a second language is a tax without a payoff here. |
| DB | **PostgreSQL 16 + Drizzle** | Prisma | Drizzle's SQL-first model fits financial reconciliation queries; smaller runtime; better control over indexes and partial indexes. |
| Cache/queue | **Redis** (cache, rate limit) + **BullMQ** (render, reveal, upload, reconcile jobs) | SQS; Temporal | Redis is already needed for caching; BullMQ is sufficient for this job volume. Temporal reconsidered in V2 if job graphs get deep. |
| RPC | **Helius primary + Triton failover**, both DAS-capable | Single provider | **[V]** Both "Complete" for Core. Single-provider dependency is an availability risk for an app whose core promise is correct state display. |
| Permanent storage | **Arweave via Irys** for trait layers + metadata; **CDN for composites** | IPFS pinning; S3 only | Layers + metadata permanent and hash-committed (the fairness claim depends on it). Composites are deterministically re-derivable from layers, so paying for permanent storage of every composite is waste — but we must publish the renderer and the recipe so anyone can reproduce them. **[?D-5]** |
| Image composition | **Python + Pillow** workers, TS orchestration | Sharp (Node); ImageMagick | Pillow's RGBA compositing and palette control are well-trodden for PFP pipelines; the artists' tooling is Python-adjacent. Sharp is faster — revisit if throughput ever binds (it will not: §D.1). |
| 3D (Premium only) | **Blender headless + Cycles**, batch-rendered to layer sets | Real-time 3D in browser | 3D is pre-rendered into 2D layers so the runtime path stays identical. No special-casing. |
| IaC / deploy | **Terraform + Docker**, managed Postgres/Redis, autoscaled workers | Kubernetes | Our service count (≈6) does not justify k8s operational cost. |
| Monitoring | **Grafana + Prometheus + Sentry**, plus a **chain-vs-DB divergence alert** as a first-class SLO | APM only | The divergence metric is the single most important operational signal this system has. |

---

## G. Development roadmap

### G.1 Phases

Reordered from the brief's suggestion. Four substantive changes, each with a reason:

- **Backend/indexing (brief Phase 6) moves earlier**, to run in parallel from Phase 3. Nothing can be tested end-to-end or debugged without it.
- **PFP Engine (brief Phase 5) starts in parallel at Phase 1**, because art commissioning is a **long-lead, non-engineering dependency** (6–10 weeks of external artist time) and is the #1 schedule risk. Starting it late delays launch by exactly its duration.
- **OTC escrow pulled into V1** from brief Phase 8, because it is small and it is the only enforceable secondary-revenue mechanism.
- **AMM integration (brief Phase 9) moves out of V1** into V1.5. Rationale in §F.2.

| Ph | Name | Dur | Parallel with | Key deliverables | Exit criteria |
|---|---|---|---|---|---|
| **0** | Research & definition | **done** | — | This document | A–H accepted; §H decisions assigned owners |
| **1** | Specs + PoCs + art kickoff | **3–4 w** | — | 26 deliverable docs; **PoC-1..8 results**; frozen account layouts; state-machine spec; art brief signed + artists contracted | All eight PoCs resolved; D-4, D-13, D-14, D-15 signed off; no **[?]** blocking Phase 2; legal sign-off on art brief |
| **2** | Program foundation | **3 w** | 5a, 6a | `phew_lock` + `phew_registry` skeletons, PDAs, GlobalConfig, access control, pause, mint allow-list, error taxonomy, event schema, local-validator harness | 100 % instruction coverage on happy+error paths; `anchor test` green in CI |
| **3** | Token Lock + **redemption state machine** | **4–5 w** (+1 w) | 5, 6 | create (incl. zero-duration), **derived state machine, `redeem`, `finalize_nft`**, vault custody, T22 allow-list validation (at lock **and** redeem), scoped pause, caps, fee charging | **Full T1–T18 matrix green (§G.6); I3/I8/I9 property tests green**; hostile-T22 suite green; no instruction can move funds to a non-position destination; `redeem`'s account list contains no admin authority |
| **4** | Core NFT integration | **2–3 w** | 5, 6 | Core CPI module, asset+plugins at mint, Attributes writes, **`finalize_nft` dispositions (Burn / Keep)**, atomic single-tx lock | Atomic lock+mint on devnet under 200k CU; **both dispositions verified end-to-end; `redeem` proven to succeed with the Core program made to fail (T9)**; DAS surfaces `status=REDEEMED` for `Keep` |
| **5** | PFP Engine | **8–10 w** (starts Ph 1) | 2,3,4,6 | Trait schema, validator CLI, composer, metadata builder, Arweave pipeline, Merkle commit, VRF reveal + Fisher–Yates, public verifier, 3 archetype families | χ² rarity test passes; validator reports real valid-combination count; third party reproduces the root from published config |
| **6** | Backend & indexing | **5–6 w** (starts Ph 2) | all | Indexer, reconciler, reveal crank, render service, API, DB schema, idempotency, retry, divergence SLO | Chaos test: 1 h WS outage → full convergence; divergence alert fires and clears |
| **7** | Frontend | **6–7 w** | 6, 8 | Design system + all V1 screens and states | All documented states implemented incl. error/empty/pending; Lighthouse ≥ 90 mobile; a11y audit passed |
| **8** | OTC escrow | **2 w** | 7 | `phew_market` list/buy/cancel, on-chain fee, settlement-time state validation | Cannot settle against a non-Active or frozen position; fee always routed; cancel always available to lister |
| **9** | Audit & testnet | **5–7 w** | — | Independent audit of all three programs, fuzz + invariant campaign, public devnet with real users, bug bounty live | All Critical/High resolved and re-reviewed; invariant suite green; 2 weeks incident-free on public devnet |
| **10** | Mainnet V1 | **2 w** | — | Capped launch, monitoring, runbooks, incident process | Caps enforced on-chain; runbooks rehearsed; on-call rota staffed |
| **11** | V1.5 LP locks | **8–10 w** | — | `AmmAdapter`, CLMM lock + fee collection, CPMM principal lock, fee UI | Mainnet-fork suite green incl. out-of-range and frozen-NFT cases; adapter audit complete |

**Critical path:** Ph1 → Ph2 → Ph3 → Ph4 → Ph9 → Ph10 ≈ **19–26 weeks to mainnet V1** (+1 week vs v0.1, absorbed entirely by the expanded Phase 3), with Ph5 (10 w) and Ph7 (7 w) in parallel. **Ph5 remains the schedule risk** — if art slips past week 14, V1 launches House-only with Project collections following.

### G.2 The Token-2022 allow-list (needed from Phase 3, specified now)

Mirror Raydium's allow-list **[V]** — it is battle-tested on billions in volume, and matching it means any token tradable on Raydium is lockable on Phew Run:

**Permitted:** `TransferFeeConfig` · `MetadataPointer` · `TokenMetadata` · `InterestBearingConfig` · `ScaledUiAmount`

**Blocked (and why it matters for a locker specifically):**

| Extension | Why fatal for locking |
|---|---|
| `PermanentDelegate` | Mint authority can drain the vault directly. Unconditional reject. |
| `TransferHook` | Arbitrary code on every transfer; can make **redemption** fail permanently — the user's funds become unrecoverable. Reentrancy/call-depth exhaustion risks. |
| `NonTransferable` | Tokens cannot enter or leave the vault. |
| `ConfidentialTransfer` | Vault balances unverifiable. |
| `MintCloseAuthority` | A closed mint can be re-initialized at the same address with different extensions — our stored validation becomes a lie. |
| `DefaultAccountState(Frozen)` | Vault ATA frozen; redemption blocked. |
| `Group`/`Member` pointers | Unreviewed surface; reject by default. |

**Additional Phew Run-specific rules beyond Raydium's [P]:**
1. **`TransferFeeConfig` is permitted but the position records `amount_received`, not `amount_sent`.** The vault's actual post-transfer balance is authoritative. The UI must disclose the haircut at lock time and again at redemption.
2. **Extensions are re-validated at redemption.** A mint can gain state (e.g. transfer fee raised to 100 %, pausable engaged) after the lock is created. If redemption would be impaired, fail with a specific, actionable error rather than silently transferring less than expected.
3. **Per-mint admin override registry**, mirroring Raydium's `SupportMintAssociated` pattern **[V]** — a PDA at `["mint_allow", mint]` that admits a specific mint after manual review. Override additions are timelocked and logged.
4. **Mint freeze authority is recorded** at lock time and surfaced in the NFT attributes and the UI. A mint with a live freeze authority can freeze the vault ATA. This is not blockable (it is standard SPL), so it must be **disclosed** — it is material information for anyone buying the NFT.

### G.3 Testing strategy

| Layer | Tool | Gate |
|---|---|---|
| Unit | `anchor test` / `solana-program-test` | Every instruction, every error branch. Merge-blocking. |
| Integration | LiteSVM + local validator | Full lifecycles incl. Core CPI. Merge-blocking. |
| Hostile tokens | Custom T22 mints, one per blocked extension | Must reject at lock; must not strand funds. Merge-blocking. |
| Fuzz | `trident` or `honggfuzz-rs` | Nightly, 8 h. Any crash blocks release. |
| Invariant / property | `proptest` + custom harness | See G.4. Merge-blocking. |
| Mainnet fork | `solana-test-validator --clone` of Raydium programs + live pools | Phase 11 gate. |
| Adversarial | Internal red team, then external audit | Phase 9 gate. |
| Statistical | χ² on 100k simulated reveals vs declared weights | Phase 5 gate. |
| Chaos | WS kill, RPC failover, crank outage, Arweave outage | Phase 6 gate. |

### G.4 Invariants (asserted in tests, monitored in production)

`[REQ-n]` maps to the mandated invariant list in the instant-redemption requirement §7.

| # | Invariant | Maps to |
|---|---|---|
| **I1** | **Binding:** `pda(["position", position.asset]) == position.key()` for every position, and no asset keys more than one position | REQ-1 |
| **I2** | **Sole owner:** for every non-redeemed position, exactly one pubkey (`asset.owner`) is authorized; the set of authorized redeemers has cardinality 1 | REQ-2 |
| **I3** | **Immediate redeemability:** for every position where `stored_status == Active && now >= unlock_ts`, `redeem` by `asset.owner` **succeeds** — under every `GlobalConfig` value, every pause flag combination, every reveal state, and every `finalize_nft` backlog | **REQ-3, REQ-9** |
| **I4** | **Lock honoured:** for every position where `now < unlock_ts`, `redeem` fails with `LockStillActive` for every signer including all admin authorities | REQ-4 |
| **I5** | **Terms immutable:** no instruction sequence changes `unlock_ts`, `amount_received`, `mint`, `position_type`, `created_at`, or `collection` after creation. Asset transfer changes `asset.owner` and nothing in `LockPosition` | REQ-5 |
| **I6** | **Key exclusivity:** after transfer, the original depositor's `redeem` fails with `NotAssetOwner` | REQ-6 |
| **I7** | **Single redemption:** `stored_status` is monotonic `Active → Redeemed`; no instruction sequence produces two payouts for one position | REQ-7 |
| **I8** | **Metadata independence:** `redeem` contains no Core CPI and no read of any metadata or off-chain field. A total `finalize_nft`, Core, Arweave, CDN, indexer, and RPC-index outage leaves `redeem` succeeding | **REQ-8** |
| **I9** | **No admin block:** no instruction callable by any admin authority prevents, delays, or conditions the redemption of an unlocked position. `redeem`'s account list contains no admin authority and no config account that can gate it | **REQ-9** |
| **I10** | **On-chain accounting:** the redeemed amount equals `position.amount_received` (the vault's actual post-transfer balance at lock time), never a backend-supplied or recomputed figure | **REQ-10** |
| **I11** | **Conservation:** `tokens_paid_out ≤ amount_received` per position; summed vault balances ≥ summed unredeemed `amount_received` | — |
| **I12** | **No admin exit:** no admin-callable instruction moves vault tokens to an address not derived from the position's own owner | — |
| **I13** | **Fee bounds:** every fee ≤ the on-chain maximum in `GlobalConfig`; no fee is ever deducted from `amount_received` | REQ §6 |
| **I14** | **Reveal uniqueness:** no art index is assigned twice; `remaining` decreases monotonically by exactly 1 per reveal | — |
| **I15** | **Immutability post-freeze:** after `CollectionRegistry.frozen`, no instruction changes `merkle_root`, `supply`, or trait weights | — |
| **I16** | **Disposition fidelity:** `finalize_nft` applies exactly the disposition recorded at `redeem`; it has no discretion and no authority parameter | REQ §5 |
| **I17** | **No re-lock:** no instruction transitions `UNLOCKED → ACTIVE_LOCKED` or `REDEEMED → anything` | REQ §4 |

**I3, I8, and I9 are the highest-value tests in the suite** and must be property-based rather than example-based: generate arbitrary admin action sequences, arbitrary pause-flag states, arbitrary reveal/finalize backlogs, and arbitrary external-service failure injections, then assert redemption of an unlocked position still succeeds. A single counterexample is a launch blocker.

### G.6 Redemption test matrix (requirement §8, mapped)

| ID | Scenario | Expected | Asserts |
|---|---|---|---|
| T1 | Mint with `lock_duration = 0`, redeem in the next block | Succeeds | I3, §C.6.2 |
| T2 | Mint with a past `unlock_ts`, redeem immediately | Succeeds | I3 |
| T3 | Mint with a future `unlock_ts`, redeem | Fails `LockStillActive` | I4 |
| T4 | Transfer while locked, new owner redeems before expiry | Fails `LockStillActive` | I4, I5 |
| T5 | Transfer while locked, warp past `unlock_ts`, new owner redeems | Succeeds, exact original terms | I3, I5 |
| T6 | Transfer while unlocked, new owner redeems immediately | Succeeds | I3, I5 |
| T7 | Original depositor redeems after transferring | Fails `NotAssetOwner` | I6 |
| T8 | Redeem twice | Second fails `AlreadyRedeemed` | I7 |
| T9 | Core program made to fail / `finalize_nft` never submitted | `redeem` still succeeds; assets received | **I8** |
| T10 | Indexer, DAS, Arweave, CDN all down; DB reports stale `ACTIVE` | `redeem` still succeeds; paid amount from chain state | **I8, I10** |
| T11 | Hand-rolled fake Core asset; asset from another collection; asset owned by a third party | All fail (`AccountOwnedByWrongProgram` / `WrongCollection` / `NotAssetOwner`) | I1, I2 |
| T12 | Redeemed NFT surfaced to a marketplace | `Burn`: asset gone. `Keep`: DAS reports `status=REDEEMED`, name suffix, stamped art, separate collection if PoC-5 passes | REQ §8.12, R4 |
| T13 | Every pause flag set; admin attempts to block an unlocked redemption by every available means | Redemption succeeds; no admin path exists | **I9** |
| T14 | Redeem while the asset is listed on the native marketplace | Fails `NotAssetOwner` (escrow holds it) — buyer protected structurally | R13, C.6.6 |
| T15 | Redeem while listed on a third-party venue | Succeeds; non-blocking warning shown; outcome recorded per venue in PoC-8 | R13 (disclosed) |
| T16 | Redeem a position whose mint gained a hostile extension after locking | Fails `UnsupportedMintState` with an actionable error, funds not stranded | §G.2 rule 2 |
| T17 | Redeem in `PENDING_REVEAL` | Succeeds | I8, §D.5 |
| T18 | CLMM: collect fees in `ACTIVE_LOCKED`, then in `UNLOCKED`, then redeem | All succeed; fees claimable in both non-terminal states | §C.4 |

### G.5 Cost estimates

**Assumptions, labelled:** SOL = **$140** **[A]** (all primary figures are SOL-denominated; USD is illustrative only); Arweave ≈ **$8/GB** **[A]**; compute ≈ **$0.04/vCPU-hour** **[A]**; 10,000 positions in year one **[A]**.

**Per token-lock, on-chain:**

| Item | SOL |
|---|---|
| Core asset (rent + protocol fee) **[V]** | 0.003 |
| `LockPosition` rent (~256 B, never reclaimed) | ~0.0018 |
| Vault ATA rent (reclaimable on redeem) | ~0.00204 |
| Batched VRF share (0.001 ÷ 64) **[V]** | ~0.0000156 |
| Tx fees + priority (2 tx) | ~0.00002 |
| **Total protocol cost** | **~0.0069 SOL (~$0.97)** |
| **+ lock creation fee (revenue)** | +0.05–0.15 SOL |

**Per asset, off-chain:**

| Item | USD |
|---|---|
| Render (Pillow, 10 layers @1024) | ~$0.000004 |
| Metadata JSON on Arweave (~1.2 KB) | ~$0.00001 |
| CDN delivery | ~$0.00002 |
| **Total** | **≈ $0.00004** |

Versus AI-per-NFT at $0.02–0.08: **~500–2,000× cheaper**, and deterministic.

**Per collection, one-time:**

| Item | Cost |
|---|---|
| Core collection account | ~0.003–0.005 SOL |
| `CollectionRegistry` + assignment map | ~0.005–0.02 SOL (scales with supply) |
| Trait layers on Arweave (150 layers × 2048px ≈ 120 MB) | ~$1.00 |
| Art commission — House family | **$8k–25k** per family (dominant cost) |
| Art commission — Project tier | **$1.5k–6k** |
| Art commission — Premium (3D) | **$15k–60k** |

**One-time project costs:**

| Item | Range |
|---|---|
| Independent audit, `phew_lock` + `phew_registry` + `phew_market` | **$45k–130k** |
| Second review / public contest | **$15k–40k** |
| Bug bounty float (Immunefi-style) | **$50k–250k** committed |
| Art (3 House families + tooling) | **$30k–80k** |
| Legal (art IP, product structure, disclosures) | **$15k–50k** |

**Monthly infra at launch scale:**

| Item | USD/mo |
|---|---|
| RPC (Helius business + Triton failover, DAS) | $600–2,500 |
| Managed Postgres | $120–450 |
| Redis | $50–150 |
| Render + job workers | $100–350 |
| CDN + object storage | $50–250 |
| Monitoring / Sentry / logs | $100–300 |
| **Total** | **$1,020–4,000** |

All figures are ranges on labelled assumptions and must be re-derived in Phase 1 against live prices.

---

## H. Decisions required before implementation

### H.1 Proofs of concept — must complete in Phase 1

| # | Question | Blocks | If it fails |
|---|---|---|---|
| **PoC-1** | Does `BaseAssetV1` deserialize correctly and totally for assets carrying plugins (Attributes, Royalties, PermanentFreezeDelegate, external adapters, max-size Attributes)? Is `owner` read correctly in every case? | Phase 4, and the whole ownership model | Fall back to manual byte-offset parsing with an explicit, audited layout check; if even that is unsafe, Core is not viable and we re-evaluate Token Metadata. |
| **PoC-2** | Can CPMM accrued-fee skimming be computed safely for a **time-limited** lock? (Read `raydium-cp-swap` + `LockrWmn…` source.) | CPMM fee feature (V2 only) | CPMM stays principal-only permanently. No V1/V1.5 impact. |
| **PoC-3** | Can a PDA-owned ATA holding a CLMM position NFT successfully CPI `decrease_liquidity(liquidity=0)` and receive fees, on a mainnet fork, including correct `TickArrayState` resolution? | V1.5 CLMM product | The entire fee-bearing LP product is off the table. Must be known before V1.5 is committed publicly. |
| **PoC-4** | Does the Royalties `ProgramAllowList` ruleset behave as documented on current ME and Tensor? (See [mpl-core#251](https://github.com/metaplex-foundation/mpl-core/issues/251).) | `GATED` mode (V2) | `GATED` is dropped; all collections are `OPEN` and third-party royalties remain best-effort. No V1 impact. |
| **PoC-5** | Can a Core asset's verified collection be changed post-creation, and do ME/Tensor/DAS re-index correctly? | House → Project migration story; **and the `Phew Run — Redeemed` collection** (§C.6.7) | No migration, and redeemed `Keep` assets stay in the live collection relying on attributes + name + art only. Residual R4 exposure rises; revisit D-4. |
| **PoC-6** | Can a frozen Core asset still be **updated** (name, URI)? Docs are silent. | Ordering of operations in `finalize_nft` if any freeze is ever used; closes the §5 "do not assume these are interchangeable" question | Mandates flip-then-freeze ordering. Does not affect the recommended design, which uses no freeze. |
| **PoC-7** | Do Magic Eden's and Tensor's transfer builders resolve and append **external plugin adapter** accounts for Core assets? | Any future use of the Oracle plugin | Oracle gating is permanently off the table — a missing oracle account fails **every** transfer, not just redeemed ones. |
| **PoC-8** | Are ME/Tensor Core listings **escrow-based** (asset moves to a marketplace PDA) or **delegate-based** (owner retains the asset)? | The severity of R13 | If delegate-based, R13 is live and irreducible on those venues. Disclosure copy, the `/verify/:asset` endpoint, and native-marketplace positioning all become launch-blocking deliverables rather than nice-to-haves. |

### H.2 Product decisions — need a human owner

| # | Decision | Options | Recommendation |
|---|---|---|---|
| D-1 | V1 product scope | (a) Token Lock only (b) Token + CLMM | **(a)** — §F.2 |
| D-2 | Lock creation fee | Flat SOL / % of notional / tiered | **Flat SOL, 0.05–0.15.** Never % of principal. Needs a number. |
| D-3 | Collection strategy | Per-mint always / lazy tiers | **Lazy tiers** (§D.2), pending PoC-5 |
| D-4 | Redeemed-NFT handling | Burn / permanent freeze / keep-and-mark / user election | **REVISED in v0.2: user election, default `Burn`, opt-in `Keep` unfrozen and triple-marked** (§C.6.7). Permanent freeze rejected on verified grounds — §I. Needs a product call only on the default and on the `Keep` consent copy. |
| D-5 | Composite image permanence | Arweave all / CDN + re-derivable | **CDN + published deterministic renderer.** Needs sign-off that this is acceptable for the NFT-permanence narrative. |
| D-6 | Art IP & licensing | Work-for-hire assignment / licence | **Full assignment, written, before any art is produced.** Needs counsel. |
| D-7 | Upgrade authority model | EOA / multisig / multisig + timelock / immutable | **Squads multisig + timelock on `phew_lock`**, published "admin cannot" list, documented path to immutability. Needs signer set named. |
| D-8 | Wallet integration path | wallet-adapter / Wallet Standard direct / both | **Verify current recommended path before Phase 7** — this ecosystem moves. |
| D-9 | Minimum notional per lock | Fixed in token units / USD via oracle / none | **Token units per registry entry.** Avoids an oracle dependency in V1. Needs per-tier values. |
| D-10 | Launch caps | Values for per-position and global TVL cap, plus the raise schedule | Needs numbers from product + risk. |
| D-11 | Royalty bps + ruleset default | 0–10 % · Open / DenyList / AllowList | **2–5 %, `OPEN`.** Since external tradability on ME/Tensor is a stated product goal, `OPEN` is the default and third-party royalty revenue is modelled at zero. |
| D-12 | CLMM protocol fee share | % of collected fees | **8–15 %, of fees only.** Needs a number and a disclosure string. |
| **D-13** | Emergency control over redemption | No pause ever / 72 h auto-expiring multisig halt / standard pause | **No pause on `redeem`, ever** (§C.6.5). Invariant 9 admits no exception, and for a custody protocol unstoppable withdrawal is the correct property. **Name the cost:** an exploit in the redemption path cannot be halted. Compensating controls (TVL caps, audit, invariant CI, on-call) become load-bearing. Needs explicit sign-off that this risk is accepted. |
| **D-14** | Redemption fee | None / flat SOL / % of principal | **None in V1.** The creation fee already covers the lifecycle, and a redemption fee on an unlocked position reads as an exit toll — against the spirit of requirement §6. If one is ever added it must be flat SOL, disclosed **before** position creation, and never deducted from principal (I13). |
| **D-15** | Zero-duration Vault NFT positioning | Hide it / ship it as a named product / allow but discourage | **Ship it as a named product** (§C.6.2). It is a required capability under Rule 2 regardless, so it is better presented deliberately than left as a confusing edge case. Needs a product name and the anti-spam fee/notional numbers (R15). |

### H.3 Open questions carrying no owner yet

- Does any jurisdiction treat a transferable locked-position NFT as a security or a transferable deposit receipt? This is a **material legal question**, not a technical one, and it deserves counsel before mainnet. Logged, not answered here.
- What is the intended behaviour if a locked mint's freeze authority freezes the vault ATA mid-lock? Funds are not lost but are unredeemable until thawed. Proposed: detect at lock, disclose in attributes, surface prominently in the UI, and document that Phew Run cannot override it.
- Who operates the reveal crank, with what SLA, and what is the public fallback UX when it is down?

---

## I. Permanent freeze — direct answer, and the rest of the stack

### I.1 Is permanent freeze compatible with "the user retains their collectible"?

**Partly, in the narrowest sense — and not in the sense that matters. We are dropping it.**

It *is* true that a permanently frozen asset stays in the wallet, renders in Phantom, and remains visible as proof of a former position. If "retain" means "still appears in my wallet", permanent freeze satisfies it.

But three verified facts turn it into a worse outcome than burning:

**1. A frozen asset cannot be burned. [V]** Core rejects a burn on a frozen asset even when a BurnDelegate approves it; unfreezing must happen first. So a permanently frozen asset is permanently undeletable. The user cannot clean up their wallet, cannot reclaim the asset's rent, and has an object they can never dispose of. Burning, by contrast, **returns the rent to the user** and leaves the address permanently unusable. The "keep it" option is the one that destroys value here.

**2. "Permanent" forces a choice between two bad governance outcomes. [V]** `PermanentFreezeDelegate`'s authority *can* thaw — unless the authority is set to `None`, after which there is no way to unfreeze. There is no middle setting. So either:
- we keep the authority, and Phew Run holds a standing, discretionary power over every user's asset forever — exactly the kind of privileged capability §C.6.5 and invariant I9 are built to eliminate; or
- we set it to `None`, and **a user who loses access to their wallet, rotates keys after a compromise, or upgrades hardware loses the collectible permanently.** Wallet rotation is routine, and after a key compromise it is mandatory. Freezing makes the collectible the one thing a victim cannot rescue.

**3. It creates a penalty for redeeming, which contradicts the requirement it was meant to serve.** Requirement §1 says users must never be forced to remain in the ecosystem. Under permanent freeze, redeeming converts a liquid, transferable, possibly-rare collectible into an immobile object. The rarer the art, the larger the penalty. That is a soft financial disincentive to exercise the exact right Rule 2 guarantees — and it falls hardest on the users holding the most valuable NFTs.

### I.2 Marketplace and UX problems permanent freeze would cause

| | Problem |
|---|---|
| **Listing failures** | A frozen asset cannot transfer, so listing it fails. Whether ME or Tensor surfaces a clean "this asset is frozen" message or a cryptic signature error is entirely outside our control, and the user will blame Phew Run either way. |
| **Collection statistics pollution** | Frozen assets remain collection members. They count toward supply and appear in rarity rankings while being permanently unlistable. Over time a growing share of every collection becomes un-ownable phantom inventory, distorting floor price, listed count, and volume — the metrics projects judge us by. |
| **Rarity grief** | The holder of a top-rarity NFT faces a real choice between their principal and their collectible's liquidity. Some will delay redemption to preserve it. A protocol whose central promise is unconditional redemption should not be manufacturing reasons to hesitate. |
| **Wallet hygiene** | Undeletable assets accumulate. Users expect to be able to burn junk and reclaim rent; Solana has a whole tooling category for it. We would be shipping assets that opt out of it. |
| **Support load** | "Why can't I move my NFT" becomes a permanent support category with no resolution we can offer. |
| **Unverified update path** | **[PoC-6]** — whether a frozen asset can still be updated is undocumented. If it cannot, the REDEEMED name and art flip must land *before* the freeze, making `finalize_nft` an ordered multi-step operation whose partial failure leaves an asset frozen while still displaying as ACTIVE: the worst of both worlds. |

### I.3 What replaces it

**`redeem(disposition)` — the user chooses, and `Burn` is the default.**

- **`Burn`** — the asset is destroyed, rent returns to the user, and the address can never be reused (which *strengthens* the `pda(["position", asset])` replay guarantee). Zero scam surface, zero marketplace-compatibility risk, no plugin complexity, no dependence on anyone's metadata cache. The art itself is not lost in any meaningful way: the image stays on CDN, its inputs stay on Arweave, the renderer is published, and the `PositionRedeemed` event is a permanent on-chain record that Phew Run renders as a redemption history on the user's profile.
- **`Keep`** — the asset survives, **unfrozen**: fully transferable, fully burnable later, fully portable across the user's wallets. It is marked in three independent ways — `Attributes.status = REDEEMED` (authority-managed, survives transfer, only a Phew Run PDA can write it **[V]**, exposed via DAS), a `… (Redeemed)` name suffix, and REDEEMED-stamped artwork. If **[PoC-5]** passes it is also re-parented into a separate `Phew Run — Redeemed` collection, which is the strongest display enforcement available: a different collection page, a different floor, structurally unable to appear among live positions.

This genuinely satisfies "retain the collectible" — the user keeps something they own and control, rather than something they are stuck with.

**Residual risk, stated plainly:** `Keep` leaves a transferable redeemed asset in circulation, and a determined scammer will always elect `Keep`. We accept this because every alternative is worse — burn-only removes user choice, freeze causes the harms above, and Oracle gating risks breaking all external transfers (**[PoC-7]**). The exposure is bounded by three unmissable on-chain markers, closed entirely on our own settlement rails, and is the same risk every bearer instrument in DeFi carries. It is R4, scored, owned, and disclosed — not hidden.

### I.4 Backend and indexing consequences

- **Never store a computed `state`.** The DB stores `stored_status`, `unlock_ts`, and `redeemed_at`; `ACTIVE_LOCKED`/`UNLOCKED` is computed at read time from the request clock, exactly as the program does. A materialized state column would need a scheduled job to flip at expiry, reintroducing the liveness dependency §C.6.1 exists to remove — and a stalled job would make the UI tell users they cannot withdraw when they can.
- **`finalize_nft` worker:** idempotent BullMQ job keyed by asset pubkey, driven by `PositionRedeemed` events, exponential backoff, unbounded retries. Alert if the pending queue exceeds 60 s (R14). It must be safe to run twice and safe to never run.
- **Reconciler** additionally asserts, for every position it crawls: `stored_status` matches the chain, and no DB row claims `REDEEMED` while the chain says `Active` (or vice versa). Any divergence on a *redemption* is a page-the-on-call event, not a log line.
- **`GET /verify/:asset`** — public, uncached, reads the chain directly (not the DB), returns derived state, amount, unlock timestamp, and disposition. This is the buyer-protection primitive for R13 and must be documented for third-party integrators and marketplace support teams.
- The API never computes a redeemable amount. It reads `amount_received` from chain state (I10). No code path exists for the backend to influence a payout.

### I.5 Frontend consequences

- **Three position states, three visual treatments**, never ambiguous: `ACTIVE_LOCKED` (countdown + "transferable now, redeemable at …"), `UNLOCKED` (prominent **Redeem** as the primary action + "redeemable immediately"), `REDEEMED` (muted, stamped, no financial figures presented as live).
- **Transferability and redeemability are shown as two separate indicators**, never merged into one status chip — the UI must reflect Rule 3 structurally so the distinction is unmissable.
- **Buy-side state card.** Every marketplace and position page shows live derived state with a `last_verified_slot` and a one-click re-verify that hits `/verify/:asset`. A `REDEEMED` or near-unlock position shows an explicit warning before any purchase action.
- **Redeem flow** is two transactions by design (§C.6.3), presented as one task: "1/2 Receiving your assets ✓ · 2/2 Finalizing your NFT…". If step 2 stalls, the UI says plainly that **the assets are already yours and the chain is authoritative**, with a retry button. It must never imply the redemption is incomplete.
- **Disposition choice** is presented at redeem with `Burn` preselected, plain-language consequences for each, and a note that `Keep` NFTs are permanently marked as redeemed.
- **Zero-duration Vault NFTs** are labelled as their own product, not as a lock with a broken timer.
- **Seller warning, non-blocking:** if an active third-party listing is detected at redeem time, warn that the buyer would receive an emptied NFT — then let the user proceed. Rule 2 means we inform; we never block.

## Appendix — Deliverable document index (Phase 1)

| # | Document | Depends on |
|---|---|---|
| 1 | Executive product specification | this |
| 2 | PRD | 1 |
| 3 | Functional requirements | 2 |
| 4 | Non-functional requirements | 2 |
| 5 | System architecture | §B |
| 6 | Smart contract architecture | §B, PoC-1 |
| 7 | PDA & account design | 6 |
| 8 | Token Lock specification | 6, 7 |
| 9 | LP Lock specification | 6, 7, PoC-2, PoC-3 |
| 10 | Metaplex Core integration spec | PoC-1, PoC-4, PoC-5 |
| 11 | PFP Collection Engine spec | §D |
| 12 | Trait & metadata schema | 11 |
| 13 | Randomness & rarity spec | §D.5 |
| 14 | Backend architecture | 5 |
| 15 | Database schema | 14 |
| 16 | API specification | 14, 15 |
| 17 | Frontend page & component architecture | 3, 16 |
| 18 | User journey diagrams | 17 |
| 19 | Marketplace & OTC spec | 6, D-11 |
| 20 | Revenue model | §F.3, D-2, D-12 |
| 21 | Security threat model | all |
| 22 | Testing & audit plan | §G.3, §G.4 |
| 23 | Infrastructure & deployment plan | 14 |
| 24 | Development roadmap | §G.1 |
| 25 | Cost estimates | §G.5 |
| 26 | Open questions & decisions register | §H |
