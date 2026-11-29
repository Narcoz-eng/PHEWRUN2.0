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
use spl_token_2022::extension::{BaseStateWithExtensions, ExtensionType, StateWithExtensions};
use spl_token_2022::state::Mint as T22Mint;

use crate::errors::PhewError;

/// The only extensions a lockable mint may carry.
pub const ALLOWED: &[ExtensionType] = &[
    ExtensionType::TransferFeeConfig,   // pool math handles it; we record amount_received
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
    // Legacy SPL Token has no extensions and nothing to check.
    if *token_program_id == spl_token::ID {
        require_keys_eq!(*mint_info.owner, spl_token::ID, PhewError::WrongTokenProgram);
        return Ok(());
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
        return Ok(());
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
    Ok(())
}
