//! Minimal reproduction of the mpl-core 0.12.1 SBF stack-frame overflow.
//!
//! `cargo build-sbf` must report `Error:` for the three `hooked` symbols and
//! STILL exit 0. Nothing here is Phew Run code; only mpl-core is involved.
use solana_program::{
    account_info::AccountInfo, entrypoint, entrypoint::ProgramResult, pubkey::Pubkey,
};

entrypoint!(process);

pub fn process(_id: &Pubkey, accounts: &[AccountInfo], _d: &[u8]) -> ProgramResult {
    // The single call that drags in hooked::asset::Asset::deserialize and,
    // through it, hooked::plugin::registry_records_to_plugin_list.
    let data = accounts[0].try_borrow_data()?;
    let asset = mpl_core::Asset::deserialize(&data).map_err(|_| {
        solana_program::program_error::ProgramError::InvalidAccountData
    })?;
    solana_program::msg!("owner {}", asset.base.owner);
    Ok(())
}
