//! Phew Run PoC-1 — Metaplex Core ownership verification from Anchor.
//!
//! Proves blueprint §B.3 / §B.4: that an Anchor program can reliably establish
//! "this signer is the current owner of the Core asset that keys this position".
//!
//! The four layers, in the order they defeat an attack:
//!
//!   L1  Account<'info, BaseAssetV1>  -> account.owner == mpl_core::ID and the
//!       discriminator is Asset. Defeats a hand-rolled fake account.
//!   L2  seeds = ["position", asset]  -> the PDA address IS the binding proof.
//!       A lookalike asset derives an uninitialised PDA with nothing to drain.
//!   L3  asset.owner == claimant      -> defeats replay by a previous owner.
//!   L4  update_authority == Collection(expected) -> defence in depth; catches
//!       registry drift and any future refactor that weakens L2.
//!
//! NOTHING here is production code. It exists to answer one question: do the
//! types, the CPI surface, and the deserialisation behave as documented?

use anchor_lang::prelude::*;
use mpl_core::accounts::BaseAssetV1;
use mpl_core::types::UpdateAuthority;

declare_id!("Fg6PaFpoGXkYsidMpWTK6W2BeZ7FEfcYkg476zPFsLnS");

#[program]
pub mod phew_core_poc {
    use super::*;

    /// Create the position record bound to a Core asset. Mirrors the binding in
    /// `create_token_lock` without moving any tokens.
    pub fn bind_position(ctx: Context<BindPosition>, unlock_ts: i64) -> Result<()> {
        let asset = &ctx.accounts.asset;
        let p = &mut ctx.accounts.position;

        p.bump = ctx.bumps.position;
        p.asset = asset.key();
        p.collection = collection_of(asset).ok_or(PoCError::AssetHasNoCollection)?;
        p.unlock_ts = unlock_ts;
        p.stored_status = StoredStatus::Active;
        p.original_depositor = ctx.accounts.payer.key();

        emit!(PositionBound {
            position: p.key(),
            asset: p.asset,
            collection: p.collection,
            unlock_ts,
        });
        Ok(())
    }

    /// The security-critical path. No token transfer here — PoC-2 adds that.
    ///
    /// Deliberately contains NO Core CPI, mirroring blueprint §C.6.3: a
    /// metadata failure must never be able to block a redemption.
    pub fn redeem(ctx: Context<Redeem>) -> Result<()> {
        let asset = &ctx.accounts.asset;
        let p = &mut ctx.accounts.position;

        // L3 — current ownership. The decisive check.
        require_keys_eq!(asset.owner, ctx.accounts.claimant.key(), PoCError::NotAssetOwner);

        // L4 — collection membership, defence in depth.
        let coll = collection_of(asset).ok_or(PoCError::AssetHasNoCollection)?;
        require_keys_eq!(coll, p.collection, PoCError::WrongCollection);

        // Lock condition — derived from the clock, never stored (§C.6.1).
        let now = Clock::get()?.unix_timestamp;
        require!(now >= p.unlock_ts, PoCError::LockStillActive);

        // Terminal state written BEFORE any value would move.
        p.stored_status = StoredStatus::Redeemed;
        p.redeemed_at = now;

        emit!(PositionRedeemed {
            position: p.key(),
            asset: p.asset,
            claimant: ctx.accounts.claimant.key(),
            redeemed_at: now,
        });
        Ok(())
    }
}

/// Core stores update authority as an enum; only `Collection` is a membership claim.
fn collection_of(asset: &BaseAssetV1) -> Option<Pubkey> {
    match asset.update_authority {
        UpdateAuthority::Collection(c) => Some(c),
        _ => None,
    }
}

// ---------------------------------------------------------------- accounts

#[derive(Accounts)]
pub struct BindPosition<'info> {
    #[account(
        init,
        payer = payer,
        space = 8 + LockPosition::INIT_SPACE,
        // L2 — the binding is the address.
        seeds = [b"position", asset.key().as_ref()],
        bump,
    )]
    pub position: Account<'info, LockPosition>,

    // L1 — typed Core account. Anchor enforces owner == mpl_core::ID.
    pub asset: Account<'info, BaseAssetV1>,

    #[account(mut)]
    pub payer: Signer<'info>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct Redeem<'info> {
    #[account(
        mut,
        seeds = [b"position", asset.key().as_ref()],
        bump = position.bump,
        constraint = position.stored_status == StoredStatus::Active @ PoCError::AlreadyRedeemed,
    )]
    pub position: Account<'info, LockPosition>,

    pub asset: Account<'info, BaseAssetV1>,

    // NOTE: no admin authority, no config account, no pause flag in this struct.
    // That absence IS invariant I9 (§C.6.5) and is asserted by a test.
    pub claimant: Signer<'info>,
}

// ------------------------------------------------------------------- state

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, PartialEq, Eq, Debug, InitSpace)]
pub enum StoredStatus {
    Active,
    Redeemed,
}

#[account]
#[derive(InitSpace)]
pub struct LockPosition {
    pub bump: u8,
    pub asset: Pubkey,
    pub collection: Pubkey,
    pub original_depositor: Pubkey,
    pub unlock_ts: i64,
    pub redeemed_at: i64,
    pub stored_status: StoredStatus,
}

// ------------------------------------------------------------------ events

#[event]
pub struct PositionBound {
    pub position: Pubkey,
    pub asset: Pubkey,
    pub collection: Pubkey,
    pub unlock_ts: i64,
}

#[event]
pub struct PositionRedeemed {
    pub position: Pubkey,
    pub asset: Pubkey,
    pub claimant: Pubkey,
    pub redeemed_at: i64,
}

// ------------------------------------------------------------------ errors

#[error_code]
pub enum PoCError {
    #[msg("signer is not the current owner of the Core asset")]
    NotAssetOwner,
    #[msg("asset does not belong to the expected collection")]
    WrongCollection,
    #[msg("asset has no collection update authority")]
    AssetHasNoCollection,
    #[msg("lock has not expired yet")]
    LockStillActive,
    #[msg("position has already been redeemed")]
    AlreadyRedeemed,
}
