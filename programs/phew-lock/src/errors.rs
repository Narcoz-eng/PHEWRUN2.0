use anchor_lang::prelude::*;

#[error_code]
pub enum PhewError {
    // ── authorisation ─────────────────────────────────────────────────────
    #[msg("signer is not the current owner of the Core asset")]
    NotAssetOwner,
    #[msg("asset does not belong to the expected collection")]
    WrongCollection,
    #[msg("asset carries no collection update authority")]
    AssetHasNoCollection,
    #[msg("caller is not the protocol authority")]
    NotAuthority,

    // ── lock state ────────────────────────────────────────────────────────
    #[msg("the lock has not expired yet")]
    LockStillActive,
    #[msg("this position has already been redeemed")]
    AlreadyRedeemed,
    #[msg("position is not in the expected state")]
    BadState,

    // ── amounts ───────────────────────────────────────────────────────────
    #[msg("amount must be greater than zero")]
    ZeroAmount,
    #[msg("vault received nothing; the mint may take a 100% transfer fee")]
    NothingReceived,
    #[msg("amount is below the configured minimum notional")]
    BelowMinimum,
    #[msg("arithmetic overflow")]
    MathOverflow,
    #[msg("lock duration exceeds the configured maximum")]
    DurationTooLong,

    // ── mint safety ───────────────────────────────────────────────────────
    #[msg("mint uses a Token-2022 extension that is not on the allow-list")]
    UnsupportedMintExtension,
    #[msg("mint state changed and redemption would be impaired")]
    UnsupportedMintState,
    #[msg("token program does not match the mint's owner")]
    WrongTokenProgram,
    #[msg("vault token account is not owned by the position PDA")]
    BadVaultAuthority,

    // ── protocol ──────────────────────────────────────────────────────────
    #[msg("lock creation is paused")]
    CreationPaused,
    #[msg("protocol TVL cap reached")]
    CapExceeded,
    #[msg("fee exceeds the configured on-chain maximum")]
    FeeAboveMaximum,
    #[msg("timelock has not elapsed")]
    TimelockPending,

    // ── transfer-fee integrity (R-06) ─────────────────────────────────────
    #[msg("mint has a mutable transfer-fee authority; the fee could be raised to 100% after the lock and confiscate the principal")]
    MutableTransferFee,
    #[msg("mint charges a non-zero transfer fee; redemption would deliver less than the recorded par")]
    NonZeroTransferFee,
    #[msg("mint has a live freeze authority; it could freeze the vault after the lock and strand the principal forever")]
    MintHasFreezeAuthority,
}
