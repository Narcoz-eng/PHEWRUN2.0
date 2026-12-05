//! Instruction encodings and PDA derivations.
//!
//! These are byte-for-byte the same encodings as
//! `tests/integration/src/lib.rs`. They are duplicated rather than shared,
//! deliberately: making the LiteSVM harness depend on this crate (or the
//! reverse) would merge two dependency graphs that are kept apart on purpose,
//! and one of them contains litesvm — the exact shape of R26.
//!
//! The duplication is a real risk: the two could drift and the validator suite
//! could then "pass" against encodings the LiteSVM suite never used. That risk
//! is contained by `tests/encoding_parity.rs`, which pins every discriminator,
//! PDA and account-order fact in this file to a hard-coded golden vector. If
//! either harness changes an encoding, that test fails.

use solana_address::Address;
use solana_instruction::{account_meta::AccountMeta, Instruction};
use std::str::FromStr;

pub const CORE_ID: &str = "CoREENxT6tW1HoK8ypY1SxRMZTcVPm7R94rH4PZNhX7d";
pub const LOCK_ID: &str = "C1Hcck3u7xMnLQKCWBEbdURZPA6ivJXfYPw8a176Esuk";
pub const TOKEN_ID: &str = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA";
pub const TOKEN22_ID: &str = "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb";
pub const ATA_ID: &str = "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL";
pub const SYSTEM_ID: &str = "11111111111111111111111111111111";

pub const CONFIG_SEED: &[u8] = b"config";
pub const POSITION_SEED: &[u8] = b"position";
pub const MINT_ALLOW_SEED: &[u8] = b"mint_allow";

/// `PhewError` discriminants. Anchor numbers custom errors from 6000 in
/// declaration order, so these are positional facts about `errors.rs` and are
/// asserted against the source in `encoding_parity.rs`.
pub mod err {
    pub const NOT_ASSET_OWNER: u32 = 6000;
    pub const WRONG_COLLECTION: u32 = 6001;
    pub const ASSET_HAS_NO_COLLECTION: u32 = 6002;
    pub const NOT_AUTHORITY: u32 = 6003;
    pub const LOCK_STILL_ACTIVE: u32 = 6004;
    pub const ALREADY_REDEEMED: u32 = 6005;
    pub const BAD_STATE: u32 = 6006;
    pub const ZERO_AMOUNT: u32 = 6007;
    pub const NOTHING_RECEIVED: u32 = 6008;
    pub const MATH_OVERFLOW: u32 = 6010;
    pub const DURATION_TOO_LONG: u32 = 6011;
    pub const UNSUPPORTED_MINT_EXTENSION: u32 = 6012;
    pub const UNSUPPORTED_MINT_STATE: u32 = 6013;
    pub const WRONG_TOKEN_PROGRAM: u32 = 6014;
    pub const CREATION_PAUSED: u32 = 6016;
    pub const CAP_EXCEEDED: u32 = 6017;
    pub const MUTABLE_TRANSFER_FEE: u32 = 6020;
    pub const NON_ZERO_TRANSFER_FEE: u32 = 6021;
    pub const MINT_HAS_FREEZE_AUTHORITY: u32 = 6022;
}

pub fn addr(s: &str) -> Address {
    Address::from_str(s).unwrap_or_else(|e| panic!("bad address {s}: {e}"))
}

/// Anchor instruction discriminator: sha256("global:<handler>")[..8].
pub fn disc(name: &str) -> [u8; 8] {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(format!("global:{name}").as_bytes());
    let o = h.finalize();
    let mut d = [0u8; 8];
    d.copy_from_slice(&o[..8]);
    d
}

pub fn lock_id() -> Address {
    addr(LOCK_ID)
}
pub fn config_pda() -> (Address, u8) {
    Address::find_program_address(&[CONFIG_SEED], &lock_id())
}
pub fn position_pda(asset: &Address) -> (Address, u8) {
    Address::find_program_address(&[POSITION_SEED, asset.as_ref()], &lock_id())
}
pub fn mint_allow_pda(mint: &Address) -> (Address, u8) {
    Address::find_program_address(&[MINT_ALLOW_SEED, mint.as_ref()], &lock_id())
}

/// Associated token address: `[owner, token_program, mint]`.
pub fn ata(owner: &Address, mint: &Address, token_program: &Address) -> Address {
    Address::find_program_address(
        &[owner.as_ref(), token_program.as_ref(), mint.as_ref()],
        &addr(ATA_ID),
    )
    .0
}

fn put_str(buf: &mut Vec<u8>, s: &str) {
    buf.extend_from_slice(&(s.len() as u32).to_le_bytes());
    buf.extend_from_slice(s.as_bytes());
}

// ───────────────────────────────────────────────────────────────── system ──

/// `SystemInstruction::CreateAccount` = variant 0 (u32 LE).
pub fn create_account_ix(
    payer: &Address,
    new_account: &Address,
    lamports: u64,
    space: u64,
    owner: &Address,
) -> Instruction {
    let mut data = vec![0u8, 0, 0, 0];
    data.extend_from_slice(&lamports.to_le_bytes());
    data.extend_from_slice(&space.to_le_bytes());
    data.extend_from_slice(owner.as_ref());
    Instruction {
        program_id: addr(SYSTEM_ID),
        accounts: vec![
            AccountMeta::new(*payer, true),
            AccountMeta::new(*new_account, true),
        ],
        data,
    }
}

// ───────────────────────────────────────────────────────── SPL / Token-2022 ──

/// `InitializeMint2` = 20: decimals, mint_authority, COption<freeze_authority>.
pub fn initialize_mint2_ix(
    token_program: &Address,
    mint: &Address,
    decimals: u8,
    mint_authority: &Address,
    freeze_authority: Option<&Address>,
) -> Instruction {
    let mut data = vec![20u8, decimals];
    data.extend_from_slice(mint_authority.as_ref());
    match freeze_authority {
        None => data.push(0),
        Some(f) => {
            data.push(1);
            data.extend_from_slice(f.as_ref());
        }
    }
    Instruction {
        program_id: *token_program,
        accounts: vec![AccountMeta::new(*mint, false)],
        data,
    }
}

/// ATA program `CreateIdempotent` = 1.
pub fn create_ata_ix(
    payer: &Address,
    owner: &Address,
    mint: &Address,
    token_program: &Address,
) -> Instruction {
    let a = ata(owner, mint, token_program);
    Instruction {
        program_id: addr(ATA_ID),
        accounts: vec![
            AccountMeta::new(*payer, true),
            AccountMeta::new(a, false),
            AccountMeta::new_readonly(*owner, false),
            AccountMeta::new_readonly(*mint, false),
            AccountMeta::new_readonly(addr(SYSTEM_ID), false),
            AccountMeta::new_readonly(*token_program, false),
        ],
        data: vec![1u8],
    }
}

/// `MintTo` = 7 (identical encoding in SPL Token and Token-2022).
pub fn mint_to_ix(
    token_program: &Address,
    mint: &Address,
    dest: &Address,
    authority: &Address,
    amount: u64,
) -> Instruction {
    let mut data = vec![7u8];
    data.extend_from_slice(&amount.to_le_bytes());
    Instruction {
        program_id: *token_program,
        accounts: vec![
            AccountMeta::new(*mint, false),
            AccountMeta::new(*dest, false),
            AccountMeta::new_readonly(*authority, true),
        ],
        data,
    }
}

/// `FreezeAccount` = 10, `ThawAccount` = 11.
pub fn freeze_ix(
    token_program: &Address,
    account: &Address,
    mint: &Address,
    freeze_authority: &Address,
    freeze: bool,
) -> Instruction {
    Instruction {
        program_id: *token_program,
        accounts: vec![
            AccountMeta::new(*account, false),
            AccountMeta::new_readonly(*mint, false),
            AccountMeta::new_readonly(*freeze_authority, true),
        ],
        data: vec![if freeze { 10u8 } else { 11u8 }],
    }
}

/// Token-2022 mint extension initialisers. Only the shapes the validator
/// suites exercise are carried here; the full matrix lives in the LiteSVM
/// harness, which can create them far more cheaply.
pub enum T22Ext {
    /// NEVER_ALLOWED: the delegate could drain the vault.
    PermanentDelegate { delegate: Address },
    /// NEVER_ALLOWED: arbitrary code can block redemption forever.
    TransferHook { program: Address },
    /// ALLOWED, display multiplier only.
    MetadataPointer { metadata: Address },
    /// Fee-bearing with a mutable authority — rejected 6020.
    TransferFee { bps: u16, max_fee: u64 },
    /// Fee-bearing, immutable authority, non-zero fee — rejected 6021.
    TransferFeeImmutable { bps: u16, max_fee: u64 },
    /// Immutable authority AND zero fee — the one fee shape that is accepted.
    TransferFeeImmutableZero,
}

fn copt(k: Option<&Address>) -> Vec<u8> {
    match k {
        Some(a) => {
            let mut v = vec![1u8];
            v.extend_from_slice(a.as_ref());
            v
        }
        None => vec![0u8],
    }
}

impl T22Ext {
    /// On-chain TLV payload length. Token-2022's `InitializeMint2` requires the
    /// account length to match the declared extensions EXACTLY.
    pub fn tlv_len(&self) -> u64 {
        match self {
            T22Ext::PermanentDelegate { .. } => 32,
            T22Ext::TransferHook { .. } => 64,
            T22Ext::MetadataPointer { .. } => 64,
            T22Ext::TransferFee { .. }
            | T22Ext::TransferFeeImmutable { .. }
            | T22Ext::TransferFeeImmutableZero => 108,
        }
    }

    pub fn data(&self, authority: &Address) -> Vec<u8> {
        match self {
            T22Ext::PermanentDelegate { delegate } => {
                let mut d = vec![35u8];
                d.extend_from_slice(delegate.as_ref());
                d
            }
            T22Ext::TransferHook { program } => {
                let mut d = vec![36u8, 0];
                d.extend_from_slice(authority.as_ref()); // OptionalNonZeroPubkey
                d.extend_from_slice(program.as_ref());
                d
            }
            T22Ext::MetadataPointer { metadata } => {
                let mut d = vec![39u8, 0];
                d.extend_from_slice(authority.as_ref());
                d.extend_from_slice(metadata.as_ref());
                d
            }
            T22Ext::TransferFee { bps, max_fee } => {
                let mut d = vec![26u8, 0];
                d.extend_from_slice(&copt(Some(authority)));
                d.extend_from_slice(&copt(Some(authority)));
                d.extend_from_slice(&bps.to_le_bytes());
                d.extend_from_slice(&max_fee.to_le_bytes());
                d
            }
            T22Ext::TransferFeeImmutable { bps, max_fee } => {
                let mut d = vec![26u8, 0];
                d.extend_from_slice(&copt(None)); // no config authority
                d.extend_from_slice(&copt(Some(authority)));
                d.extend_from_slice(&bps.to_le_bytes());
                d.extend_from_slice(&max_fee.to_le_bytes());
                d
            }
            T22Ext::TransferFeeImmutableZero => {
                let mut d = vec![26u8, 0];
                d.extend_from_slice(&copt(None));
                d.extend_from_slice(&copt(Some(authority)));
                d.extend_from_slice(&0u16.to_le_bytes());
                d.extend_from_slice(&0u64.to_le_bytes());
                d
            }
        }
    }

    pub fn ix(&self, mint: &Address, authority: &Address) -> Instruction {
        Instruction {
            program_id: addr(TOKEN22_ID),
            accounts: vec![AccountMeta::new(*mint, false)],
            data: self.data(authority),
        }
    }
}

/// Account length for a Token-2022 mint carrying `exts`.
pub fn t22_mint_space(exts: &[T22Ext]) -> u64 {
    if exts.is_empty() {
        82
    } else {
        166 + exts.iter().map(|e| 4 + e.tlv_len()).sum::<u64>()
    }
}

/// Token-2022 `SetTransferFee` (instruction 26, sub-instruction 5).
pub fn set_transfer_fee_ix(
    mint: &Address,
    authority: &Address,
    bps: u16,
    maximum_fee: u64,
) -> Instruction {
    let mut data = vec![26u8, 5];
    data.extend_from_slice(&bps.to_le_bytes());
    data.extend_from_slice(&maximum_fee.to_le_bytes());
    Instruction {
        program_id: addr(TOKEN22_ID),
        accounts: vec![
            AccountMeta::new(*mint, false),
            AccountMeta::new_readonly(*authority, true),
        ],
        data,
    }
}

// ─────────────────────────────────────────────────────────────── mpl-core ──

/// mpl-core `CreateCollectionV2` (discriminator 21).
pub fn create_collection_ix(
    collection: &Address,
    update_authority: &Address,
    payer: &Address,
    name: &str,
) -> Instruction {
    let mut data = vec![21u8];
    put_str(&mut data, name);
    put_str(&mut data, "https://phew.run/c.json");
    data.push(0); // plugins: None
    data.push(0); // external_plugin_adapters: None
    Instruction {
        program_id: addr(CORE_ID),
        accounts: vec![
            AccountMeta::new(*collection, true),
            AccountMeta::new_readonly(*update_authority, false),
            AccountMeta::new(*payer, true),
            AccountMeta::new_readonly(addr(SYSTEM_ID), false),
        ],
        data,
    }
}

/// mpl-core `TransferV1` (discriminator 14). Absent optional accounts are
/// passed as the Core program id, the convention its generated client uses.
pub fn transfer_asset_ix(
    asset: &Address,
    collection: &Address,
    payer: &Address,
    current_owner: &Address,
    new_owner: &Address,
) -> Instruction {
    let core = addr(CORE_ID);
    Instruction {
        program_id: core,
        accounts: vec![
            AccountMeta::new(*asset, false),
            AccountMeta::new_readonly(*collection, false),
            AccountMeta::new(*payer, true),
            AccountMeta::new_readonly(*current_owner, true),
            AccountMeta::new_readonly(*new_owner, false),
            AccountMeta::new_readonly(addr(SYSTEM_ID), false),
            AccountMeta::new_readonly(core, false), // log_wrapper: absent
        ],
        data: vec![14u8, 0], // compression_proof: None
    }
}

// ───────────────────────────────────────────────────────── phew_lock ──

pub fn initialize_ix(
    authority: &Address,
    treasury: &Address,
    fee: u64,
    max_fee: u64,
    max_positions: u64,
    max_lock_seconds: i64,
) -> Instruction {
    let mut data = disc("initialize").to_vec();
    data.extend_from_slice(&fee.to_le_bytes());
    data.extend_from_slice(&max_fee.to_le_bytes());
    data.extend_from_slice(&max_positions.to_le_bytes());
    data.extend_from_slice(&max_lock_seconds.to_le_bytes());
    Instruction {
        program_id: lock_id(),
        accounts: vec![
            AccountMeta::new(config_pda().0, false),
            AccountMeta::new(*authority, true),
            AccountMeta::new_readonly(*treasury, false),
            AccountMeta::new_readonly(addr(SYSTEM_ID), false),
        ],
        data,
    }
}

pub fn allow_mint_ix(authority: &Address, mint: &Address) -> Instruction {
    let mut data = disc("allow_mint").to_vec();
    data.extend_from_slice(&[0u8; 32]); // note
    Instruction {
        program_id: lock_id(),
        accounts: vec![
            AccountMeta::new_readonly(config_pda().0, false),
            AccountMeta::new(*authority, true),
            AccountMeta::new_readonly(*mint, false),
            AccountMeta::new(mint_allow_pda(mint).0, false),
            AccountMeta::new_readonly(addr(SYSTEM_ID), false),
        ],
        data,
    }
}

/// `create_token_lock`. Account order mirrors `CreateTokenLock<'info>` exactly;
/// an absent optional Anchor account is passed as the program's own id.
#[allow(clippy::too_many_arguments)]
pub fn create_token_lock_ix(
    asset: &Address,
    collection: &Address,
    depositor: &Address,
    mint: &Address,
    depositor_ata: &Address,
    treasury: &Address,
    token_program: &Address,
    mint_allow: Option<&Address>,
    amount: u64,
    lock_seconds: i64,
) -> Instruction {
    let (position, _) = position_pda(asset);
    let vault = ata(&position, mint, token_program);
    let mut data = disc("create_token_lock").to_vec();
    data.extend_from_slice(&amount.to_le_bytes());
    data.extend_from_slice(&lock_seconds.to_le_bytes());

    Instruction {
        program_id: lock_id(),
        accounts: vec![
            AccountMeta::new(config_pda().0, false),
            AccountMeta::new(position, false),
            AccountMeta::new(*asset, true),
            AccountMeta::new(*collection, false),
            AccountMeta::new(*depositor, true),
            AccountMeta::new_readonly(*mint, false),
            AccountMeta::new(*depositor_ata, false),
            AccountMeta::new(vault, false),
            AccountMeta::new(*treasury, false),
            AccountMeta::new_readonly(*mint_allow.unwrap_or(&lock_id()), false),
            AccountMeta::new_readonly(*token_program, false),
            AccountMeta::new_readonly(addr(ATA_ID), false),
            AccountMeta::new_readonly(addr(CORE_ID), false),
            AccountMeta::new_readonly(addr(SYSTEM_ID), false),
        ],
        data,
    }
}

/// `redeem`. Seven accounts: no config, no authority, no pause flag — the
/// absences are the security property (SI-3.4 / I8).
#[allow(clippy::too_many_arguments)]
pub fn redeem_ix(
    position: &Address,
    asset: &Address,
    claimant: &Address,
    mint: &Address,
    vault: &Address,
    claimant_ata: &Address,
    token_program: &Address,
    disposition: u8,
) -> Instruction {
    let mut data = disc("redeem").to_vec();
    data.push(disposition);
    Instruction {
        program_id: lock_id(),
        accounts: vec![
            AccountMeta::new(*position, false),
            AccountMeta::new_readonly(*asset, false),
            AccountMeta::new(*claimant, true),
            AccountMeta::new_readonly(*mint, false),
            AccountMeta::new(*vault, false),
            AccountMeta::new(*claimant_ata, false),
            AccountMeta::new_readonly(*token_program, false),
        ],
        data,
    }
}

pub fn finalize_nft_ix(position: &Address, cranker: &Address) -> Instruction {
    Instruction {
        program_id: lock_id(),
        accounts: vec![
            AccountMeta::new_readonly(*position, false),
            AccountMeta::new_readonly(*cranker, true),
        ],
        data: disc("finalize_nft").to_vec(),
    }
}

// ──────────────────────────────────────────────────────── account decoding ──

/// `LockPosition`, decoded from raw account bytes. Offsets follow the
/// declaration order in `programs/phew-lock/src/state.rs`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Position {
    pub bump: u8,
    pub asset: Address,
    pub collection: Address,
    pub token_mint: Address,
    pub token_program: Address,
    pub product: u8,
    pub amount_received: u64,
    pub unlock_ts: i64,
    pub created_ts: i64,
    pub financial_tier: u8,
    pub stored_status: u8,
    pub disposition: Option<u8>,
    pub redeemed_ts: i64,
    pub redeemed_amount: u64,
    pub original_depositor: Address,
}

impl Position {
    pub const ACTIVE: u8 = 0;
    pub const REDEEMED: u8 = 1;

    pub fn is_redeemed(&self) -> bool {
        self.stored_status == Self::REDEEMED
    }
}

fn key_at(d: &[u8], off: usize) -> Address {
    let mut b = [0u8; 32];
    b.copy_from_slice(&d[off..off + 32]);
    Address::from(b)
}

pub fn decode_position(d: &[u8]) -> Result<Position, String> {
    if d.len() <= 230 {
        return Err(format!("position account too small: {} bytes", d.len()));
    }
    let disposition_tag = d[165];
    let (disposition, after) = if disposition_tag == 0 {
        (None, 166usize)
    } else {
        (Some(d[166]), 167usize)
    };
    Ok(Position {
        bump: d[8],
        asset: key_at(d, 10),
        collection: key_at(d, 42),
        token_mint: key_at(d, 74),
        token_program: key_at(d, 106),
        product: d[138],
        amount_received: u64::from_le_bytes(d[139..147].try_into().unwrap()),
        unlock_ts: i64::from_le_bytes(d[147..155].try_into().unwrap()),
        created_ts: i64::from_le_bytes(d[155..163].try_into().unwrap()),
        financial_tier: d[163],
        stored_status: d[164],
        disposition,
        redeemed_ts: i64::from_le_bytes(d[after..after + 8].try_into().unwrap()),
        redeemed_amount: u64::from_le_bytes(d[after + 8..after + 16].try_into().unwrap()),
        original_depositor: key_at(d, after + 16),
    })
}

/// SPL / Token-2022 token account balance: u64 LE at offset 64.
pub fn decode_token_amount(d: &[u8]) -> Result<u64, String> {
    if d.len() < 72 {
        return Err(format!("not a token account: {} bytes", d.len()));
    }
    Ok(u64::from_le_bytes(d[64..72].try_into().unwrap()))
}

/// SPL token account state byte at offset 108. 0=Uninitialized 1=Initialized 2=Frozen.
pub fn decode_token_state(d: &[u8]) -> Result<u8, String> {
    if d.len() <= 108 {
        return Err(format!("not a token account: {} bytes", d.len()));
    }
    Ok(d[108])
}

/// `BaseAssetV1.owner`. Layout: 1 byte key discriminator, then owner[32].
pub fn decode_asset_owner(d: &[u8]) -> Result<Address, String> {
    if d.len() < 33 {
        return Err(format!("not a Core asset: {} bytes", d.len()));
    }
    Ok(key_at(d, 1))
}

/// Extension discriminants present on a Token-2022 mint.
pub fn decode_mint_extensions(d: &[u8]) -> Vec<u16> {
    let mut out = Vec::new();
    if d.len() <= 166 {
        return out;
    }
    let mut i = 166usize;
    while i + 4 <= d.len() {
        let t = u16::from_le_bytes([d[i], d[i + 1]]);
        let l = u16::from_le_bytes([d[i + 2], d[i + 3]]) as usize;
        if t == 0 {
            break;
        }
        out.push(t);
        i += 4 + l;
    }
    out
}

/// Mint `freeze_authority`, from the base mint layout (COption at offset 46).
pub fn decode_mint_freeze_authority(d: &[u8]) -> Option<Address> {
    if d.len() < 82 {
        return None;
    }
    let tag = u32::from_le_bytes(d[46..50].try_into().unwrap());
    if tag == 0 {
        return None;
    }
    Some(key_at(d, 50))
}

/// `GlobalConfig.position_count`, used by the reconciliation cross-check.
/// Layout: 8 disc | bump 1 | authority 32 | treasury 32 | lock_fee 8 |
/// max_lock_fee 8 | creation_paused 1 | max_positions 8 | position_count 8
pub fn decode_config_position_count(d: &[u8]) -> Result<u64, String> {
    if d.len() < 106 {
        return Err(format!("config account too small: {} bytes", d.len()));
    }
    Ok(u64::from_le_bytes(d[98..106].try_into().unwrap()))
}

// ───────────────────────────────────────────────────── error classification ──

/// Which mechanism rejected a transaction. Collapsing `RuntimeDedup` into
/// `ProgramAlreadyRedeemed` would be the easiest way to fake a passing
/// double-redemption result, so they are distinct variants here exactly as in
/// the LiteSVM harness.
#[derive(Debug, PartialEq, Eq, Clone)]
pub enum Reject {
    /// The runtime deduplicated an identical transaction. Proves nothing about
    /// the program.
    RuntimeDedup,
    /// A `PhewError` the program itself raised.
    Program(u32),
    /// A non-Phew custom error from a CPI'd program (Token-2022, Core).
    ForeignCustom(u32),
    /// An Anchor framework constraint (2000-range) or account error (3000-range).
    Anchor(u32),
    BlockhashExpired,
    Other(String),
}

/// Classify a landed transaction's error, or an RPC-side rejection string.
///
/// The JSON shape from `getTransaction` is `{"InstructionError":[0,{"Custom":6005}]}`;
/// preflight returns the same structure nested under `err`.
pub fn classify(raw: &str) -> Reject {
    if raw.contains("AlreadyProcessed") || raw.contains("already been processed") {
        return Reject::RuntimeDedup;
    }
    if raw.contains("BlockhashNotFound") {
        return Reject::BlockhashExpired;
    }
    if let Some(code) = extract_custom(raw) {
        return match code {
            6000..=6999 => Reject::Program(code),
            2000..=3999 => Reject::Anchor(code),
            _ => Reject::ForeignCustom(code),
        };
    }
    Reject::Other(raw.to_string())
}

/// Pull the integer out of `"Custom":6005` / `Custom(6005)`.
fn extract_custom(raw: &str) -> Option<u32> {
    for pat in ["\"Custom\":", "Custom(", "Custom\": "] {
        if let Some(i) = raw.find(pat) {
            let tail = &raw[i + pat.len()..];
            let digits: String = tail
                .chars()
                .skip_while(|c| c.is_whitespace())
                .take_while(|c| c.is_ascii_digit())
                .collect();
            if !digits.is_empty() {
                return digits.parse().ok();
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_separates_program_guard_from_runtime_dedup() {
        assert_eq!(
            classify(r#"{"InstructionError":[0,{"Custom":6005}]}"#),
            Reject::Program(err::ALREADY_REDEEMED)
        );
        assert_eq!(
            classify("Transaction simulation failed: This transaction has already been processed"),
            Reject::RuntimeDedup
        );
        assert_eq!(classify("Custom(6022)"), Reject::Program(err::MINT_HAS_FREEZE_AUTHORITY));
        // Token-2022 AccountFrozen is 17 — NOT a Phew error, and must not be
        // reported as one.
        assert_eq!(classify(r#"{"InstructionError":[0,{"Custom":17}]}"#), Reject::ForeignCustom(17));
        // Anchor's own constraint range.
        assert_eq!(classify(r#"{"InstructionError":[0,{"Custom":2006}]}"#), Reject::Anchor(2006));
        assert_eq!(classify("BlockhashNotFound"), Reject::BlockhashExpired);
        assert!(matches!(classify("something else entirely"), Reject::Other(_)));
    }

    #[test]
    fn discriminators_are_stable() {
        // Golden vectors: if an Anchor handler is renamed, the on-chain
        // discriminator changes and every encoded instruction silently targets
        // nothing. Pinned here so that is a test failure, not a mystery.
        assert_eq!(hex(&disc("initialize")), "afaf6d1f0d989bed");
        assert_eq!(hex(&disc("create_token_lock")), "f14d6a48fa5e2c33");
        assert_eq!(hex(&disc("redeem")), "b80c569546c461e1");
        assert_eq!(hex(&disc("allow_mint")), "f01cf0467cf0f5e1");
        assert_eq!(hex(&disc("finalize_nft")), "43199c0e48159006");
    }

    fn hex(b: &[u8]) -> String {
        b.iter().map(|x| format!("{x:02x}")).collect()
    }
}

// ══════════════════════════════════ mpl-core plugins (R1-a, level F) ════
//
// Same encodings as `tests/integration/src/lib.rs`, read from the pinned
// crate source rather than guessed:
//   mpl-core-0.12.1/src/generated/instructions/add_plugin_v1.rs     disc 2
//   mpl-core-0.12.1/src/generated/instructions/update_plugin_v1.rs  disc 6
//   mpl-core-0.12.1/src/generated/types/plugin.rs                   variant order
//   mpl-core-0.12.1/src/generated/types/plugin_authority.rs         None/Owner/UpdateAuthority/Address
//
// Variant indices used here:
//   1 FreezeDelegate{frozen:bool}   3 TransferDelegate{}   5 PermanentFreezeDelegate{frozen}
//   6 Attributes (what create_token_lock attaches)
//   7 PermanentTransferDelegate{}   8 PermanentBurnDelegate{}

/// `Plugin::FreezeDelegate { frozen }` — owner-managed; blocks `TransferV1`.
pub fn plugin_freeze_delegate(frozen: bool) -> Vec<u8> {
    vec![1u8, u8::from(frozen)]
}

/// `Plugin::TransferDelegate {}` — owner-managed, empty struct.
pub fn plugin_transfer_delegate() -> Vec<u8> {
    vec![3u8]
}

/// `Plugin::PermanentTransferDelegate {}` — authority-managed. The dangerous
/// one: this delegation could move the asset, and the asset is the redemption
/// credential.
pub fn plugin_permanent_transfer_delegate() -> Vec<u8> {
    vec![7u8]
}

/// `Plugin::PermanentBurnDelegate {}` — authority-managed. Burning the asset
/// destroys the only credential able to redeem.
pub fn plugin_permanent_burn_delegate() -> Vec<u8> {
    vec![8u8]
}

/// `Plugin::PermanentFreezeDelegate { frozen }` — authority-managed.
pub fn plugin_permanent_freeze_delegate(frozen: bool) -> Vec<u8> {
    vec![5u8, u8::from(frozen)]
}

/// `AddPluginV1` (discriminator 2).
///
/// Account order from the generated client: asset(w), collection (writable
/// when present, else the Core program id as a readonly placeholder),
/// payer(w,signer), authority(readonly,signer) or placeholder, system_program,
/// log_wrapper or placeholder.
pub fn add_plugin_ix(
    asset: &Address,
    collection: Option<&Address>,
    payer: &Address,
    authority: &Address,
    plugin: Vec<u8>,
) -> Instruction {
    let core = addr(CORE_ID);
    let mut data = vec![2u8];
    data.extend_from_slice(&plugin);
    data.push(0); // init_authority: Option<PluginAuthority>::None
    Instruction {
        program_id: core,
        accounts: vec![
            AccountMeta::new(*asset, false),
            match collection {
                Some(c) => AccountMeta::new(*c, false),
                None => AccountMeta::new_readonly(core, false),
            },
            AccountMeta::new(*payer, true),
            AccountMeta::new_readonly(*authority, true),
            AccountMeta::new_readonly(addr(SYSTEM_ID), false),
            AccountMeta::new_readonly(core, false),
        ],
        data,
    }
}

/// `UpdatePluginV1` (discriminator 6). Same account shape as `AddPluginV1`.
pub fn update_plugin_ix(
    asset: &Address,
    collection: Option<&Address>,
    payer: &Address,
    authority: &Address,
    plugin: Vec<u8>,
) -> Instruction {
    let core = addr(CORE_ID);
    let mut data = vec![6u8];
    data.extend_from_slice(&plugin);
    Instruction {
        program_id: core,
        accounts: vec![
            AccountMeta::new(*asset, false),
            match collection {
                Some(c) => AccountMeta::new(*c, false),
                None => AccountMeta::new_readonly(core, false),
            },
            AccountMeta::new(*payer, true),
            AccountMeta::new_readonly(*authority, true),
            AccountMeta::new_readonly(addr(SYSTEM_ID), false),
            AccountMeta::new_readonly(core, false),
        ],
        data,
    }
}

/// `BaseCollectionV1.update_authority`: 1 byte key discriminator, then 32.
pub fn decode_collection_update_authority(d: &[u8]) -> Result<Address, String> {
    if d.len() < 33 {
        return Err(format!("not a Core collection: {} bytes", d.len()));
    }
    Ok(key_at(d, 1))
}

/// mpl-core error discriminants observed by these tests, from
/// `generated/errors/mpl_core.rs` in declaration order.
pub mod core_err {
    /// "Invalid Authority" — what an authority-managed plugin add returns for
    /// a caller that is not the update authority, and what a frozen transfer
    /// returns in practice.
    pub const INVALID_AUTHORITY: u32 = 9;
    /// "Cannot transfer a frozen asset" — the dedicated code, which mpl-core
    /// does not actually use for the frozen-transfer case.
    pub const FROZEN_TRANSFER: u32 = 10;
    /// "Neither the asset or any plugins have approved this operation"
    pub const NO_APPROVAL: u32 = 26;
}

#[cfg(test)]
mod plugin_encoding_tests {
    use super::*;

    /// Golden vectors for the R1-a encodings. These are Borsh enum
    /// discriminants read from `mpl-core-0.12.1`, and they are the kind of
    /// constant that is silently wrong: an off-by-one variant index produces a
    /// well-formed instruction that adds the WRONG plugin, and a test
    /// asserting "the add was refused" would still pass. Pinned so a drift is
    /// a failure here rather than a false negative there.
    #[test]
    fn plugin_variant_indices_match_the_pinned_crate() {
        assert_eq!(plugin_freeze_delegate(false), vec![1, 0]);
        assert_eq!(plugin_freeze_delegate(true), vec![1, 1]);
        assert_eq!(plugin_transfer_delegate(), vec![3]);
        assert_eq!(plugin_permanent_freeze_delegate(true), vec![5, 1]);
        assert_eq!(plugin_permanent_transfer_delegate(), vec![7]);
        assert_eq!(plugin_permanent_burn_delegate(), vec![8]);
    }

    #[test]
    fn plugin_instructions_carry_the_right_discriminator_and_accounts() {
        let a = addr(CORE_ID); // any valid address; identity is irrelevant here
        let add = add_plugin_ix(&a, Some(&a), &a, &a, plugin_freeze_delegate(true));
        // disc 2, plugin, then Option<PluginAuthority>::None.
        assert_eq!(add.data, vec![2, 1, 1, 0]);
        assert_eq!(add.accounts.len(), 6);
        assert!(add.accounts[0].is_writable, "the asset must be writable");
        assert!(add.accounts[2].is_signer, "the payer must sign");
        assert!(add.accounts[3].is_signer, "the authority must sign");

        // UpdatePluginV1 has NO trailing authority option.
        let upd = update_plugin_ix(&a, Some(&a), &a, &a, plugin_freeze_delegate(false));
        assert_eq!(upd.data, vec![6, 1, 0]);
        assert_eq!(upd.accounts.len(), 6);
    }

    #[test]
    fn collection_update_authority_decodes_at_offset_one() {
        // BaseCollectionV1 = key(1) || update_authority(32) || ...
        let mut d = vec![5u8]; // Key::CollectionV1
        let want = addr(CORE_ID);
        d.extend_from_slice(want.as_ref());
        d.extend_from_slice(&[0u8; 16]); // trailing fields
        assert_eq!(decode_collection_update_authority(&d).unwrap(), want);

        // Too short must be an error, not a panic or a garbage address.
        assert!(decode_collection_update_authority(&[5u8; 32]).is_err());
    }
}

/// SPL / Token-2022 `TransferChecked` (instruction tag **12**), built by hand
/// so a test can attempt a withdrawal the program would never make.
///
/// Used only adversarially: it is how invariant **I7** is measured. The vault's
/// authority is the position PDA, so a transfer signed by any wallet — even the
/// NFT's legitimate owner — must be refused by the token program itself. That
/// refusal is the proof that vault protection does not depend on restricting
/// who may hold the NFT.
///
/// Layout: `tag(1) || amount(8, LE) || decimals(1)`;
/// accounts `source(w), mint, destination(w), authority(signer)`.
pub fn spl_transfer_checked_ix(
    token_program: &Address,
    source: &Address,
    mint: &Address,
    destination: &Address,
    authority: &Address,
    amount: u64,
    decimals: u8,
) -> Instruction {
    let mut data = vec![12u8];
    data.extend_from_slice(&amount.to_le_bytes());
    data.push(decimals);
    Instruction {
        program_id: *token_program,
        accounts: vec![
            AccountMeta::new(*source, false),
            AccountMeta::new_readonly(*mint, false),
            AccountMeta::new(*destination, false),
            AccountMeta::new_readonly(*authority, true),
        ],
        data,
    }
}
