use anchor_lang::prelude::*;

/// Stored position status. **Monotonic: ACTIVE -> REDEEMED only.**
///
/// There is deliberately no `Unlocked` variant. ACTIVE_LOCKED vs UNLOCKED is
/// derived from `unlock_ts` against the clock, so no crank is needed and no
/// stalled job can tell a user they cannot withdraw when in fact they can.
/// See docs/architecture/01-product-domain-model.md §2.2.
#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, PartialEq, Eq, Debug, InitSpace)]
pub enum StoredStatus {
    Active,
    Redeemed,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, PartialEq, Eq, Debug, InitSpace)]
pub enum ProductKind {
    TokenLock,
    LpCpmm,
    LpClmm,
}

/// **INERT LEGACY DATA. Nothing on chain acts on this value.**
///
/// It was originally "what happens to the collectible when the position is
/// redeemed", recorded so that `finalize_nft` would be non-discretionary. That
/// design is **rejected** (owner decision, 2026-12-03):
///
/// > Alice redeems and chooses `Burn`. Alice sells the redeemed NFT to Bob. A
/// > permissionless cranker calls `finalize_nft`. Bob's NFT is burned on
/// > Alice's decision.
///
/// A previous owner's stored preference can never authorise destroying a
/// current owner's asset. Two independent mechanisms now make that impossible:
///
/// 1. **`finalize_nft` cannot reach the asset.** Its account list is
///    `position` (readonly) and `cranker` (signer) — **no asset account and no
///    Core program**, so it cannot CPI to mpl-core at all. Destruction is not
///    forbidden by a check; it has no route. Asserted by
///    `t_finalize_nft_cannot_reach_the_asset`.
/// 2. **`redeem` no longer records a destructive preference.** It accepts the
///    argument for wire compatibility and always stores `Keep`.
///
/// The variants are **not reordered**, because existing accounts hold `Burn`
/// as discriminant `0` and renumbering would silently reinterpret them. The
/// variant is retained and inert, which is why no migration is required — see
/// `docs/security/nft-lifecycle-and-transferability.md` §3.
///
/// If burning is ever supported it must be a **separate instruction requiring
/// the current owner's signature at execution time**.
#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, PartialEq, Eq, Debug, InitSpace)]
pub enum Disposition {
    /// **DEPRECATED and inert.** Discriminant `0`. Held by positions redeemed
    /// before 2026-12-03. Nothing acts on it.
    Burn,
    /// What every redemption records from 2026-12-03 onward.
    Keep,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, PartialEq, Eq, Debug, InitSpace)]
pub enum FinancialTier {
    Bronze,
    Silver,
    Gold,
    Diamond,
}

/// Protocol configuration.
///
/// NOTE what is absent: there is no field here that `redeem` reads. Pausing,
/// fees and caps gate *creation* only. A user's ability to withdraw an
/// unlocked position cannot be influenced by anything in this account.
#[account]
#[derive(InitSpace)]
pub struct GlobalConfig {
    pub bump: u8,
    /// Multisig. Can change fees within bounds, pause creation, allow mints.
    pub authority: Pubkey,
    /// Receives protocol fees. Never receives user principal.
    pub treasury: Pubkey,

    /// Flat SOL fee charged at lock creation. Never taken from principal.
    pub lock_fee_lamports: u64,
    /// Hard ceiling the authority cannot exceed. Set at initialise, immutable.
    pub max_lock_fee_lamports: u64,

    /// Gates `create_*` only. Never `redeem`.
    pub creation_paused: bool,

    /// Launch guard: total positions the protocol will accept. 0 = unlimited.
    pub max_positions: u64,
    pub position_count: u64,

    pub max_lock_seconds: i64,

    /// Pending authority change, applied only after `timelock_slot`.
    pub pending_authority: Option<Pubkey>,
    pub timelock_slot: u64,

    pub _reserved: [u8; 64],
}

/// The position. This account IS the financial instrument.
///
/// PDA: `["position", asset]` — seeding by the Core asset pubkey makes the
/// address itself the proof of binding. A forged asset derives an
/// uninitialised PDA with nothing in it, so substitution is structurally
/// non-exploitable rather than merely checked.
#[account]
#[derive(InitSpace)]
pub struct LockPosition {
    pub bump: u8,
    pub vault_bump: u8,

    /// The Core asset that unlocks this position. Immutable.
    pub asset: Pubkey,
    pub collection: Pubkey,
    pub token_mint: Pubkey,
    pub token_program: Pubkey,
    pub product: ProductKind,

    /// Vault balance measured AFTER the deposit transfer — not the amount
    /// sent. Transfer-fee mints deliver less than the sender debits, and this
    /// is the only honest par value. Redemption pays exactly this.
    pub amount_received: u64,

    /// Immutable for the life of the position. No instruction writes it twice.
    pub unlock_ts: i64,
    pub created_ts: i64,
    pub financial_tier: FinancialTier,

    pub stored_status: StoredStatus,
    pub disposition: Option<Disposition>,
    pub redeemed_ts: i64,
    pub redeemed_amount: u64,

    pub original_depositor: Pubkey,

    pub _reserved: [u8; 64],
}

impl LockPosition {
    /// Derived state. Mirrors `positionState()` in backend/src/domain/state.ts
    /// byte for byte; if the two ever disagree the UI lies about access to
    /// money, so both are kept trivial and tested against the same matrix.
    pub fn is_unlocked(&self, now: i64) -> bool {
        self.stored_status == StoredStatus::Active && now >= self.unlock_ts
    }

    pub fn is_redeemed(&self) -> bool {
        self.stored_status == StoredStatus::Redeemed
    }
}

/// Admin override admitting a specific mint that the static allow-list rejects.
/// Existence of the PDA is the permission. Mirrors Raydium's
/// `SupportMintAssociated` pattern.
#[account]
#[derive(InitSpace)]
pub struct MintAllow {
    pub bump: u8,
    pub mint: Pubkey,
    pub added_by: Pubkey,
    pub added_slot: u64,
    pub note: [u8; 32],
}

pub const CONFIG_SEED: &[u8] = b"config";
pub const POSITION_SEED: &[u8] = b"position";
pub const MINT_ALLOW_SEED: &[u8] = b"mint_allow";

/// Financial tier from the deposited amount. Deterministic, contains no
/// randomness, snapshotted at creation so a later threshold revision cannot
/// reclassify an existing position.
pub fn tier_for(amount: u64, thresholds: &[u64; 4]) -> FinancialTier {
    if amount >= thresholds[3] {
        FinancialTier::Diamond
    } else if amount >= thresholds[2] {
        FinancialTier::Gold
    } else if amount >= thresholds[1] {
        FinancialTier::Silver
    } else {
        FinancialTier::Bronze
    }
}
