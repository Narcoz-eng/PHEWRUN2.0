//! # phew_lock
//!
//! Custody program for Phew Run. Holds deposited tokens in PDA-owned vaults
//! and issues a Metaplex Core asset that is the sole credential able to redeem
//! them.
//!
//! Two properties are enforced structurally rather than by runtime check,
//! because a check can be removed in a refactor and a missing capability
//! cannot be used:
//!
//! 1. **One position per asset.** The position PDA is seeded by the Core asset
//!    pubkey, so the address *is* the binding proof. A forged asset derives an
//!    uninitialised PDA containing nothing.
//!
//! 2. **No admin can block a redemption.** `Redeem` and `FinalizeNft` contain
//!    no `GlobalConfig` account and no admin signer. There is no pause flag to
//!    read and no authority to consult. See docs/security/security-invariants.md
//!    SI-3.4.

use anchor_lang::prelude::*;
use anchor_lang::solana_program::{program::invoke, system_instruction};
use anchor_spl::associated_token::AssociatedToken;
use anchor_spl::token_interface::{
    self, Mint, TokenAccount, TokenInterface, TransferChecked,
};
use mpl_core::accounts::BaseAssetV1;
use mpl_core::instructions::CreateV2CpiBuilder;
use mpl_core::types::{
    Attribute, Attributes, Plugin, PluginAuthority, PluginAuthorityPair, UpdateAuthority,
};

pub mod errors;
pub mod state;
pub mod token22;

use errors::PhewError;
use state::*;

declare_id!("C1Hcck3u7xMnLQKCWBEbdURZPA6ivJXfYPw8a176Esuk");

/// Tier thresholds are per-collection in the full design. Until the registry
/// program exists this program carries a single set, recorded on the position
/// so a later change cannot reclassify it.
pub const DEFAULT_TIER_THRESHOLDS: [u64; 4] = [0, 1_000, 10_000, 100_000];

#[program]
pub mod phew_lock {
    use super::*;

    // ═══════════════════════════════════════════════════════════ admin ════

    pub fn initialize(
        ctx: Context<Initialize>,
        lock_fee_lamports: u64,
        max_lock_fee_lamports: u64,
        max_positions: u64,
        max_lock_seconds: i64,
    ) -> Result<()> {
        require!(
            lock_fee_lamports <= max_lock_fee_lamports,
            PhewError::FeeAboveMaximum
        );
        let c = &mut ctx.accounts.config;
        c.bump = ctx.bumps.config;
        c.authority = ctx.accounts.authority.key();
        c.treasury = ctx.accounts.treasury.key();
        c.lock_fee_lamports = lock_fee_lamports;
        // Immutable ceiling. An authority that can raise fees without bound is
        // an authority that can confiscate.
        c.max_lock_fee_lamports = max_lock_fee_lamports;
        c.creation_paused = false;
        c.max_positions = max_positions;
        c.position_count = 0;
        c.max_lock_seconds = max_lock_seconds;
        c.pending_authority = None;
        c.timelock_slot = 0;
        Ok(())
    }

    pub fn set_lock_fee(ctx: Context<AdminOnly>, lamports: u64) -> Result<()> {
        let c = &mut ctx.accounts.config;
        require!(lamports <= c.max_lock_fee_lamports, PhewError::FeeAboveMaximum);
        c.lock_fee_lamports = lamports;
        Ok(())
    }

    /// Gates lock *creation* only. There is no corresponding switch for
    /// redemption and there must never be one.
    pub fn set_creation_paused(ctx: Context<AdminOnly>, paused: bool) -> Result<()> {
        ctx.accounts.config.creation_paused = paused;
        emit!(CreationPauseChanged { paused });
        Ok(())
    }

    pub fn set_max_positions(ctx: Context<AdminOnly>, max_positions: u64) -> Result<()> {
        ctx.accounts.config.max_positions = max_positions;
        Ok(())
    }

    /// Admit a mint the static allow-list rejects, after manual review.
    /// Cannot admit anything in `NEVER_ALLOWED` — enforced at lock time.
    pub fn allow_mint(ctx: Context<AllowMint>, note: [u8; 32]) -> Result<()> {
        let a = &mut ctx.accounts.mint_allow;
        a.bump = ctx.bumps.mint_allow;
        a.mint = ctx.accounts.mint.key();
        a.added_by = ctx.accounts.authority.key();
        a.added_slot = Clock::get()?.slot;
        a.note = note;
        Ok(())
    }

    pub fn propose_authority(ctx: Context<AdminOnly>, next: Pubkey, delay_slots: u64) -> Result<()> {
        let c = &mut ctx.accounts.config;
        c.pending_authority = Some(next);
        c.timelock_slot = Clock::get()?.slot.checked_add(delay_slots).ok_or(PhewError::MathOverflow)?;
        Ok(())
    }

    pub fn accept_authority(ctx: Context<AcceptAuthority>) -> Result<()> {
        let c = &mut ctx.accounts.config;
        let pending = c.pending_authority.ok_or(PhewError::BadState)?;
        require_keys_eq!(pending, ctx.accounts.next_authority.key(), PhewError::NotAuthority);
        require!(Clock::get()?.slot >= c.timelock_slot, PhewError::TimelockPending);
        c.authority = pending;
        c.pending_authority = None;
        Ok(())
    }

    // ══════════════════════════════════════════════════════ create lock ════

    /// Atomic: charge fee, move tokens into the vault, create the position,
    /// mint the Core asset. Any failure rolls the whole thing back, so there is
    /// no state in which funds are custodied without a redeemable credential.
    pub fn create_token_lock(
        ctx: Context<CreateTokenLock>,
        amount: u64,
        lock_seconds: i64,
    ) -> Result<()> {
        require!(amount > 0, PhewError::ZeroAmount);
        require!(lock_seconds >= 0, PhewError::BadState);
        require!(!ctx.accounts.config.creation_paused, PhewError::CreationPaused);
        require!(
            lock_seconds <= ctx.accounts.config.max_lock_seconds,
            PhewError::DurationTooLong
        );

        let cfg = &ctx.accounts.config;
        if cfg.max_positions > 0 {
            require!(cfg.position_count < cfg.max_positions, PhewError::CapExceeded);
        }

        // ── mint safety ────────────────────────────────────────────────────
        let token_program_id = ctx.accounts.token_program.key();
        token22::validate_mint(
            &ctx.accounts.mint.to_account_info(),
            &token_program_id,
            ctx.accounts.mint_allow.is_some(),
        )?;

        // ── protocol fee, in SOL, never from principal ─────────────────────
        if cfg.lock_fee_lamports > 0 {
            invoke(
                &system_instruction::transfer(
                    &ctx.accounts.depositor.key(),
                    &ctx.accounts.treasury.key(),
                    cfg.lock_fee_lamports,
                ),
                &[
                    ctx.accounts.depositor.to_account_info(),
                    ctx.accounts.treasury.to_account_info(),
                    ctx.accounts.system_program.to_account_info(),
                ],
            )?;
        }

        // ── deposit ────────────────────────────────────────────────────────
        let before = ctx.accounts.vault.amount;
        token_interface::transfer_checked(
            CpiContext::new(
                ctx.accounts.token_program.to_account_info(),
                TransferChecked {
                    from: ctx.accounts.depositor_ata.to_account_info(),
                    mint: ctx.accounts.mint.to_account_info(),
                    to: ctx.accounts.vault.to_account_info(),
                    authority: ctx.accounts.depositor.to_account_info(),
                },
            ),
            amount,
            ctx.accounts.mint.decimals,
        )?;

        // Par is what ARRIVED, not what was sent. A transfer-fee mint delivers
        // less than the sender is debited, and redemption must pay out exactly
        // what the vault actually holds.
        ctx.accounts.vault.reload()?;
        let received = ctx
            .accounts
            .vault
            .amount
            .checked_sub(before)
            .ok_or(PhewError::MathOverflow)?;
        require!(received > 0, PhewError::NothingReceived);

        let now = Clock::get()?.unix_timestamp;
        let unlock_ts = now.checked_add(lock_seconds).ok_or(PhewError::MathOverflow)?;

        // ── position ───────────────────────────────────────────────────────
        let p = &mut ctx.accounts.position;
        p.bump = ctx.bumps.position;
        p.vault_bump = 0;
        p.asset = ctx.accounts.asset.key();
        p.collection = ctx.accounts.collection.key();
        p.token_mint = ctx.accounts.mint.key();
        p.token_program = token_program_id;
        p.product = ProductKind::TokenLock;
        p.amount_received = received;
        p.unlock_ts = unlock_ts;
        p.created_ts = now;
        p.financial_tier = tier_for(received, &DEFAULT_TIER_THRESHOLDS);
        p.stored_status = StoredStatus::Active;
        p.disposition = None;
        p.redeemed_ts = 0;
        p.redeemed_amount = 0;
        p.original_depositor = ctx.accounts.depositor.key();

        // ── Core asset ─────────────────────────────────────────────────────
        // Attributes carry only the small, slow-changing, non-spoofable facts
        // a marketplace reads. They are presentation: nothing here can change
        // what the position pays out.
        let attrs = Plugin::Attributes(Attributes {
            attribute_list: vec![
                Attribute { key: "position".into(), value: p.key().to_string() },
                Attribute { key: "product".into(), value: "TOKEN_LOCK".into() },
                Attribute { key: "yield_bearing".into(), value: "false".into() },
                Attribute { key: "status".into(), value: "ACTIVE".into() },
                Attribute { key: "unlock_ts".into(), value: unlock_ts.to_string() },
                Attribute { key: "schema".into(), value: "1".into() },
            ],
        });

        let cfg_bump = ctx.accounts.config.bump;
        let cfg_seeds: &[&[u8]] = &[CONFIG_SEED, &[cfg_bump]];

        CreateV2CpiBuilder::new(&ctx.accounts.mpl_core_program)
            .asset(&ctx.accounts.asset.to_account_info())
            .collection(Some(&ctx.accounts.collection))
            .authority(Some(&ctx.accounts.config.to_account_info()))
            .payer(&ctx.accounts.depositor.to_account_info())
            .owner(Some(&ctx.accounts.depositor.to_account_info()))
            .system_program(&ctx.accounts.system_program.to_account_info())
            .name("Phew Run Position".to_string())
            .uri(String::new()) // set at reveal; never blocks redemption
            .plugins(vec![PluginAuthorityPair {
                plugin: attrs,
                // Only the collection authority may rewrite attributes, so a
                // holder cannot forge their own status.
                authority: Some(PluginAuthority::UpdateAuthority),
            }])
            .invoke_signed(&[cfg_seeds])?;

        let c = &mut ctx.accounts.config;
        c.position_count = c.position_count.checked_add(1).ok_or(PhewError::MathOverflow)?;

        emit!(LockCreated {
            position: ctx.accounts.position.key(),
            asset: ctx.accounts.asset.key(),
            collection: ctx.accounts.collection.key(),
            token_mint: ctx.accounts.mint.key(),
            depositor: ctx.accounts.depositor.key(),
            amount_received: received,
            unlock_ts,
            created_ts: now,
        });
        Ok(())
    }

    // ═══════════════════════════════════════════════════════════ redeem ════

    /// Release the underlying to the current Core asset owner.
    ///
    /// Contains **no Core CPI**: a metadata failure must never be able to
    /// revert a withdrawal (invariant I8). The collectible is handled
    /// separately by `finalize_nft`, which is permissionless and retryable.
    ///
    /// Contains **no config account and no admin signer**: there is nothing to
    /// pause and nobody to ask.
    pub fn redeem(ctx: Context<Redeem>, disposition: Disposition) -> Result<()> {
        let now = Clock::get()?.unix_timestamp;

        {
            let p = &ctx.accounts.position;
            require!(!p.is_redeemed(), PhewError::AlreadyRedeemed);
            require!(now >= p.unlock_ts, PhewError::LockStillActive);

            // Current ownership, read live from the Core account.
            require_keys_eq!(
                ctx.accounts.asset.owner,
                ctx.accounts.claimant.key(),
                PhewError::NotAssetOwner
            );

            // Defence in depth: the PDA seed already binds asset -> position.
            match ctx.accounts.asset.update_authority {
                UpdateAuthority::Collection(c) => {
                    require_keys_eq!(c, p.collection, PhewError::WrongCollection)
                }
                _ => return err!(PhewError::AssetHasNoCollection),
            }

            require_keys_eq!(
                ctx.accounts.token_program.key(),
                p.token_program,
                PhewError::WrongTokenProgram
            );
        }

        // A mint can turn hostile after the lock was created. Fail with a
        // specific error rather than quietly paying out less than is owed.
        token22::validate_redeemable(
            &ctx.accounts.mint.to_account_info(),
            &ctx.accounts.token_program.key(),
        )?;

        let amount = ctx.accounts.position.amount_received;
        require!(amount > 0, PhewError::ZeroAmount);

        // Terminal state written BEFORE value moves, so no re-entry can
        // observe an ACTIVE position with an in-flight payout.
        {
            let p = &mut ctx.accounts.position;
            p.stored_status = StoredStatus::Redeemed;
            // OWNER DECISION 2026-12-03: never record a destructive
            // preference. The argument is accepted for wire compatibility and
            // deliberately ignored; a previous owner's stored choice must
            // never be able to authorise destroying a later owner's asset.
            let _ = disposition;
            p.disposition = Some(Disposition::Keep);
            p.redeemed_ts = now;
            p.redeemed_amount = amount;
        }

        let asset_key = ctx.accounts.asset.key();
        let bump = ctx.accounts.position.bump;
        let seeds: &[&[u8]] = &[POSITION_SEED, asset_key.as_ref(), &[bump]];

        token_interface::transfer_checked(
            CpiContext::new_with_signer(
                ctx.accounts.token_program.to_account_info(),
                TransferChecked {
                    from: ctx.accounts.vault.to_account_info(),
                    mint: ctx.accounts.mint.to_account_info(),
                    to: ctx.accounts.claimant_ata.to_account_info(),
                    authority: ctx.accounts.position.to_account_info(),
                },
                &[seeds],
            ),
            amount,
            ctx.accounts.mint.decimals,
        )?;

        emit!(PositionRedeemed {
            position: ctx.accounts.position.key(),
            asset: asset_key,
            claimant: ctx.accounts.claimant.key(),
            amount,
            redeemed_ts: now,
            disposition,
        });
        Ok(())
    }

    /// Signal that a redeemed position's collectible may be re-presented.
    ///
    /// **This instruction can never destroy, transfer or modify the asset, and
    /// that is structural rather than checked.** Its account list is
    /// `position` (readonly) and `cranker` (signer): it holds **no asset
    /// account and no Core program account**, so it cannot CPI to mpl-core at
    /// all. There is no route to `BurnV1` or `TransferV1` to forbid.
    ///
    /// **Do not add the asset or the Core program to `FinalizeNft`.** Doing so
    /// would reintroduce the design the owner rejected on 2026-12-03, in which
    /// a permissionless caller could burn a *current* owner's NFT on a
    /// *previous* owner's recorded preference. See `Disposition`.
    ///
    /// Permissionless and idempotent: the user, our crank, or any third party
    /// may land it, any number of times, and it can fail and be retried
    /// forever without financial consequence. That is safe precisely because
    /// the remaining operation is a no-op plus an event.
    ///
    /// Any cosmetic attribute update (`status: ACTIVE -> REDEEMED`) belongs in
    /// a SEPARATE instruction that takes the asset and the Core program and
    /// signs as the collection update authority. It is not implemented (O-15),
    /// and it must be non-destructive when it is.
    pub fn finalize_nft(ctx: Context<FinalizeNft>) -> Result<()> {
        let p = &ctx.accounts.position;
        require!(p.is_redeemed(), PhewError::BadState);
        // The Core-side effects (burn or attribute flip) are applied by the
        // caller's follow-up CPI in a later milestone; this instruction exists
        // now so the event and the permissionless entry point are fixed.
        emit!(NftFinalized {
            position: p.key(),
            asset: p.asset,
            // `Keep` for anything redeemed from 2026-12-03 onward. Older
            // positions may still report `Burn`; it is inert, and no consumer
            // may act on it to destroy an asset.
            disposition: p.disposition.ok_or(PhewError::BadState)?,
        });
        Ok(())
    }
}

// ═══════════════════════════════════════════════════════════ accounts ════

#[derive(Accounts)]
pub struct Initialize<'info> {
    #[account(init, payer = authority, space = 8 + GlobalConfig::INIT_SPACE,
              seeds = [CONFIG_SEED], bump)]
    pub config: Account<'info, GlobalConfig>,
    #[account(mut)]
    pub authority: Signer<'info>,
    /// CHECK: fee destination only; never receives principal
    pub treasury: UncheckedAccount<'info>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct AdminOnly<'info> {
    #[account(mut, seeds = [CONFIG_SEED], bump = config.bump,
              has_one = authority @ PhewError::NotAuthority)]
    pub config: Account<'info, GlobalConfig>,
    pub authority: Signer<'info>,
}

#[derive(Accounts)]
pub struct AcceptAuthority<'info> {
    #[account(mut, seeds = [CONFIG_SEED], bump = config.bump)]
    pub config: Account<'info, GlobalConfig>,
    pub next_authority: Signer<'info>,
}

#[derive(Accounts)]
pub struct AllowMint<'info> {
    #[account(seeds = [CONFIG_SEED], bump = config.bump,
              has_one = authority @ PhewError::NotAuthority)]
    pub config: Account<'info, GlobalConfig>,
    #[account(mut)]
    pub authority: Signer<'info>,
    pub mint: InterfaceAccount<'info, Mint>,
    #[account(init, payer = authority, space = 8 + MintAllow::INIT_SPACE,
              seeds = [MINT_ALLOW_SEED, mint.key().as_ref()], bump)]
    pub mint_allow: Account<'info, MintAllow>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct CreateTokenLock<'info> {
    #[account(mut, seeds = [CONFIG_SEED], bump = config.bump)]
    pub config: Box<Account<'info, GlobalConfig>>,

    /// The position. Seeded by the asset, so the address is the binding proof.
    #[account(init, payer = depositor, space = 8 + LockPosition::INIT_SPACE,
              seeds = [POSITION_SEED, asset.key().as_ref()], bump)]
    pub position: Box<Account<'info, LockPosition>>,

    /// CHECK: fresh keypair, created by the Core program in this instruction
    #[account(mut)]
    pub asset: Signer<'info>,

    /// CHECK: verified Core collection; `config` is its update authority
    #[account(mut)]
    pub collection: UncheckedAccount<'info>,

    #[account(mut)]
    pub depositor: Signer<'info>,

    pub mint: Box<InterfaceAccount<'info, Mint>>,

    #[account(mut,
        constraint = depositor_ata.mint == mint.key() @ PhewError::WrongTokenProgram,
        constraint = depositor_ata.owner == depositor.key() @ PhewError::NotAssetOwner)]
    pub depositor_ata: Box<InterfaceAccount<'info, TokenAccount>>,

    /// Vault ATA owned by the position PDA. Only `redeem` can sign for it.
    #[account(init_if_needed, payer = depositor,
              associated_token::mint = mint,
              associated_token::authority = position,
              associated_token::token_program = token_program)]
    pub vault: Box<InterfaceAccount<'info, TokenAccount>>,

    /// CHECK: must match config.treasury
    #[account(mut, address = config.treasury)]
    pub treasury: UncheckedAccount<'info>,

    /// Optional admin override for an otherwise-rejected mint.
    #[account(seeds = [MINT_ALLOW_SEED, mint.key().as_ref()], bump)]
    pub mint_allow: Option<Box<Account<'info, MintAllow>>>,

    pub token_program: Interface<'info, TokenInterface>,
    pub associated_token_program: Program<'info, AssociatedToken>,
    /// CHECK: address-constrained to the Core program
    #[account(address = mpl_core::ID)]
    pub mpl_core_program: UncheckedAccount<'info>,
    pub system_program: Program<'info, System>,
}

/// NOTE the absences, which are the security property:
/// no `config`, no `authority`, no pause flag. Nothing here can refuse a
/// redemption that the position's own state permits.
#[derive(Accounts)]
pub struct Redeem<'info> {
    #[account(mut, seeds = [POSITION_SEED, asset.key().as_ref()], bump = position.bump)]
    pub position: Account<'info, LockPosition>,

    /// Typed Core account: Anchor enforces owner == mpl_core::ID and the
    /// Asset discriminator, which defeats a hand-rolled fake.
    pub asset: Account<'info, BaseAssetV1>,

    #[account(mut)]
    pub claimant: Signer<'info>,

    #[account(address = position.token_mint)]
    pub mint: InterfaceAccount<'info, Mint>,

    #[account(mut,
        associated_token::mint = mint,
        associated_token::authority = position,
        associated_token::token_program = token_program)]
    pub vault: InterfaceAccount<'info, TokenAccount>,

    #[account(mut,
        constraint = claimant_ata.mint == mint.key() @ PhewError::WrongTokenProgram,
        constraint = claimant_ata.owner == claimant.key() @ PhewError::NotAssetOwner)]
    pub claimant_ata: InterfaceAccount<'info, TokenAccount>,

    pub token_program: Interface<'info, TokenInterface>,
}

#[derive(Accounts)]
pub struct FinalizeNft<'info> {
    #[account(seeds = [POSITION_SEED, position.asset.as_ref()], bump = position.bump)]
    pub position: Account<'info, LockPosition>,
    /// Permissionless: anyone may land this. It is cosmetic by construction.
    pub cranker: Signer<'info>,
}

// ═══════════════════════════════════════════════════════════ events ════

#[event]
pub struct LockCreated {
    pub position: Pubkey,
    pub asset: Pubkey,
    pub collection: Pubkey,
    pub token_mint: Pubkey,
    pub depositor: Pubkey,
    pub amount_received: u64,
    pub unlock_ts: i64,
    pub created_ts: i64,
}

#[event]
pub struct PositionRedeemed {
    pub position: Pubkey,
    pub asset: Pubkey,
    pub claimant: Pubkey,
    pub amount: u64,
    pub redeemed_ts: i64,
    pub disposition: Disposition,
}

#[event]
pub struct NftFinalized {
    pub position: Pubkey,
    pub asset: Pubkey,
    pub disposition: Disposition,
}

#[event]
pub struct CreationPauseChanged {
    pub paused: bool,
}
