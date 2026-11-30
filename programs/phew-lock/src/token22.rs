//! Token-2022 extension gating.
//!
//! Mirrors Raydium's allow-list (blueprint §G.2), which is battle-tested on
//! billions in volume — matching it means anything tradable on Raydium is
//! lockable here.
//!
//! Phew Run is a *custody* protocol, so two extensions are fatal in a way they
//! are not for a swap: `TransferHook` and `Pausable` can make **redemption**
//! fail permanently, which would strand a user's funds forever. Those are
//! rejected unconditionally.

use anchor_lang::prelude::*;
use spl_token_2022::extension::transfer_fee::TransferFeeConfig;
use spl_token_2022::extension::{BaseStateWithExtensions, ExtensionType, StateWithExtensions};
use spl_token_2022::state::Mint as T22Mint;

use crate::errors::PhewError;

/// The only extensions a lockable mint may carry.
pub const ALLOWED: &[ExtensionType] = &[
    // TransferFeeConfig is allow-listed only so that a mint carrying the
    // extension with a PROVABLY ZERO and IMMUTABLE fee can still be locked.
    // `validate_transfer_fee` below rejects every other shape. See R-06.
    ExtensionType::TransferFeeConfig,
    ExtensionType::MetadataPointer,     // decorative
    ExtensionType::TokenMetadata,       // decorative
    ExtensionType::InterestBearingConfig, // display multiplier only
    ExtensionType::ScaledUiAmount,      // display multiplier only
];

/// Extensions that are never admissible, even via the admin override, because
/// they can make redemption impossible rather than merely risky.
pub const NEVER_ALLOWED: &[ExtensionType] = &[
    ExtensionType::TransferHook,        // arbitrary code can block redeem forever
    ExtensionType::NonTransferable,     // tokens cannot leave the vault
    ExtensionType::PermanentDelegate,   // mint authority could drain the vault
    ExtensionType::Pausable,            // transfers can be frozen at will
    ExtensionType::ConfidentialTransferMint, // vault balance unverifiable
    ExtensionType::MintCloseAuthority,  // mint can be re-created with new extensions
];

/// Freeze-authority rejection (T-1b).
///
/// `freeze_authority` is a field on the BASE mint, not an extension, so no
/// extension allow-list can see it — and this program previously contained no
/// reference to freeze at all. The consequence was demonstrated on a plain
/// legacy SPL Token mint with no extensions whatsoever:
///
///   lock accepted, vault holds 200_000
///   freeze authority calls FreezeAccount(vault)
///   redeem -> Custom(17) AccountFrozen, delivered 0
///   position still ACTIVE, so the holder retries forever and always fails
///   200_000 permanently inaccessible
///
/// The destination is equally exposed: freezing the claimant's own token
/// account blocks the transfer too, so an attacker can target the user rather
/// than the protocol.
///
/// This is the mechanism behind what was filed as T-1. `DefaultAccountState`
/// turned out to be the narrower half of the problem — changing the default
/// affects only accounts created afterwards, and Token-2022 refuses
/// `DefaultAccountState = Frozen` on a mint with no freeze authority at all.
/// The freeze authority is the part that strands funds.
///
/// A `None` freeze authority is permanent: `SetAuthority` cannot install one
/// where none exists, so this check at lock time holds for the life of the
/// position.
fn validate_no_freeze_authority(mint_info: &AccountInfo) -> Result<()> {
    let data = mint_info.try_borrow_data()?;
    // The base mint layout is byte-identical between spl-token and
    // spl-token-2022, and `unpack` handles the no-extension case, so one path
    // covers both programs.
    let state = StateWithExtensions::<T22Mint>::unpack(&data)
        .map_err(|_| error!(PhewError::UnsupportedMintState))?;
    if Option::<Pubkey>::from(state.base.freeze_authority).is_some() {
        msg!("mint has a freeze authority; the vault could be frozen after the lock");
        return err!(PhewError::MintHasFreezeAuthority);
    }
    Ok(())
}

/// Transfer-fee integrity (R-06).
///
/// Two separate, demonstrated defects made the previous handling unsafe:
///
///  1. **Outbound-fee shortfall, on ANY fee-bearing mint.** `amount_received`
///     records what ARRIVED in the vault, and redemption transfers exactly
///     that amount back out — but the outbound transfer is itself taxed. On a
///     static, honest 5 % mint the vault held 95_000, the position promised
///     95_000, and the claimant received **90_250**. The protocol promised
///     more than its redemption path can deliver.
///
///  2. **Total confiscation, when the fee authority is mutable.** The
///     `transfer_fee_config_authority` may call `SetTransferFee` with
///     `MAX_FEE_BASIS_POINTS` (10_000 = 100 %) and an unbounded `maximum_fee`.
///     The change activates at `current_epoch + 2`, so any lock longer than
///     two epochs can be re-priced. Executed: a position promising 99_000 was
///     redeemed successfully, the vault drained to zero, and the claimant
///     received **0**. The NFT is consumed and the principal is gone.
///
/// The invariant is that Phew Run must never promise a redeemable amount its
/// redemption path cannot deliver. Until par is recorded net of the outbound
/// fee, the only shape that satisfies it is a fee that is zero and provably
/// unchangeable:
///
///   * `transfer_fee_config_authority == None` makes `SetTransferFee` fail
///     with `NoAuthorityExists`, so the configuration is immutable forever.
///   * both the older and newer fee entries must be zero, because a change
///     scheduled before the authority was dropped would still activate later.
///
/// This is a deliberately conservative policy, not a silent one: see
/// docs/security/token-2022-validation.md for the alternative that admits
/// fee-bearing mints by recording par net of the fee, and the exact code it
/// needs.
fn validate_transfer_fee(state: &StateWithExtensions<T22Mint>) -> Result<()> {
    let cfg = match state.get_extension::<TransferFeeConfig>() {
        Ok(c) => c,
        Err(_) => return Ok(()), // extension absent, nothing to check
    };

    if Option::<Pubkey>::from(cfg.transfer_fee_config_authority).is_some() {
        msg!("transfer-fee authority present: fee could be raised to 100% after lock");
        return err!(PhewError::MutableTransferFee);
    }

    let older_bps = u16::from(cfg.older_transfer_fee.transfer_fee_basis_points);
    let newer_bps = u16::from(cfg.newer_transfer_fee.transfer_fee_basis_points);
    if older_bps != 0 || newer_bps != 0 {
        msg!("non-zero transfer fee (older {} bps, newer {} bps)", older_bps, newer_bps);
        return err!(PhewError::NonZeroTransferFee);
    }
    Ok(())
}

/// Validate a mint for custody.
///
/// `override_present` reflects an admin `MintAllow` PDA. It can admit an
/// *unreviewed* extension after manual review, but it can never admit one from
/// `NEVER_ALLOWED` — an admin must not be able to approve a mint that could
/// trap user funds.
pub fn validate_mint(
    mint_info: &AccountInfo,
    token_program_id: &Pubkey,
    override_present: bool,
) -> Result<()> {
    // Legacy SPL Token has no extensions — but it DOES have a freeze
    // authority, which is why this path can no longer return early without
    // looking at the mint (T-1b).
    if *token_program_id == spl_token::ID {
        require_keys_eq!(*mint_info.owner, spl_token::ID, PhewError::WrongTokenProgram);
        return validate_no_freeze_authority(mint_info);
    }

    require_keys_eq!(*token_program_id, spl_token_2022::ID, PhewError::WrongTokenProgram);
    require_keys_eq!(*mint_info.owner, spl_token_2022::ID, PhewError::WrongTokenProgram);

    let data = mint_info.try_borrow_data()?;
    let state = StateWithExtensions::<T22Mint>::unpack(&data)
        .map_err(|_| error!(PhewError::UnsupportedMintExtension))?;
    let found = state
        .get_extension_types()
        .map_err(|_| error!(PhewError::UnsupportedMintExtension))?;

    for ext in found.iter() {
        if NEVER_ALLOWED.contains(ext) {
            msg!("mint carries forbidden extension {:?}", ext);
            return err!(PhewError::UnsupportedMintExtension);
        }
        if !ALLOWED.contains(ext) && !override_present {
            msg!("mint carries non-allow-listed extension {:?}", ext);
            return err!(PhewError::UnsupportedMintExtension);
        }
    }

    // Checked AFTER the allow-list, and deliberately NOT subject to
    // `override_present`: an admin must not be able to admit a mint that can
    // confiscate principal or strand it, exactly as with NEVER_ALLOWED.
    validate_transfer_fee(&state)?;
    validate_no_freeze_authority(mint_info)?;
    Ok(())
}

/// Re-validate at redemption.
///
/// A mint can acquire hostile state *after* a lock is created — a transfer fee
/// raised to 100 %, a pause engaged. Checking only at lock time would let a
/// position silently become unredeemable. Failing here with a specific error is
/// better than transferring less than the user is owed.
pub fn validate_redeemable(
    mint_info: &AccountInfo,
    token_program_id: &Pubkey,
) -> Result<()> {
    if *token_program_id == spl_token::ID {
        return validate_no_freeze_authority(mint_info);
    }
    let data = mint_info.try_borrow_data()?;
    let state = StateWithExtensions::<T22Mint>::unpack(&data)
        .map_err(|_| error!(PhewError::UnsupportedMintState))?;
    let found = state
        .get_extension_types()
        .map_err(|_| error!(PhewError::UnsupportedMintState))?;

    for ext in found.iter() {
        if NEVER_ALLOWED.contains(ext) {
            msg!("mint acquired forbidden extension {:?} after lock", ext);
            return err!(PhewError::UnsupportedMintState);
        }
    }

    // Re-checked at redemption, not only at lock time. With an immutable
    // authority this cannot change, but re-reading it costs nothing and means
    // a mint that somehow acquires a fee cannot quietly shortchange a
    // withdrawal that the program has already committed to paying.
    validate_transfer_fee(&state)?;
    validate_no_freeze_authority(mint_info)?;
    Ok(())
}
