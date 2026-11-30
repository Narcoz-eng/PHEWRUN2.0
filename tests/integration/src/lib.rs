//! Shared fixtures for the LiteSVM integration tests.
//!
//! Everything here drives REAL program binaries dumped from mainnet. There are
//! no mocked Core accounts, no fabricated success responses, and no
//! hand-written stand-ins for mpl-core state. Instruction encodings were taken
//! from the mpl-core 0.12.1 and SPL sources, not guessed.

use litesvm::LiteSVM;
use solana_address::Address;
use solana_clock::Clock;
use solana_instruction::{account_meta::AccountMeta, Instruction};
use solana_keypair::Keypair;
use solana_signer::Signer;
use solana_transaction::Transaction;
use std::str::FromStr;

pub const CORE_ID: &str = "CoREENxT6tW1HoK8ypY1SxRMZTcVPm7R94rH4PZNhX7d";
pub const LOCK_ID: &str = "PhewLock11111111111111111111111111111111111";
pub const TOKEN_ID: &str = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA";
pub const TOKEN22_ID: &str = "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb";
pub const ATA_ID: &str = "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL";
pub const SYSTEM_ID: &str = "11111111111111111111111111111111";

pub const CONFIG_SEED: &[u8] = b"config";
pub const POSITION_SEED: &[u8] = b"position";
pub const MINT_ALLOW_SEED: &[u8] = b"mint_allow";

pub fn addr(s: &str) -> Address {
    Address::from_str(s).unwrap()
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

/// Associated token address: [owner, token_program, mint].
pub fn ata(owner: &Address, mint: &Address, token_program: &Address) -> Address {
    Address::find_program_address(
        &[owner.as_ref(), token_program.as_ref(), mint.as_ref()],
        &addr(ATA_ID),
    )
    .0
}

/// LiteSVM preloaded with every real program the protocol touches.
pub fn svm_with_programs() -> LiteSVM {
    let mut svm = LiteSVM::new();
    for (id, path) in [
        (CORE_ID, "../../.tmp/mpl_core.so"),
        (TOKEN_ID, "../../.tmp/spl_token.so"),
        (TOKEN22_ID, "../../.tmp/spl_token_2022.so"),
        (ATA_ID, "../../.tmp/spl_ata.so"),
    ] {
        svm.add_program_from_file(addr(id), path)
            .unwrap_or_else(|e| panic!("load {id} from {path}: {e:?}"));
    }
    svm.add_program_from_file(lock_id(), "../../target/deploy/phew_lock.so")
        .expect("load phew_lock.so — run `cargo build-sbf` first");
    svm
}

pub fn funded(svm: &mut LiteSVM, lamports: u64) -> Keypair {
    let k = Keypair::new();
    svm.airdrop(&k.pubkey(), lamports).unwrap();
    k
}

/// Send one or more instructions as a single atomic transaction.
pub fn send(
    svm: &mut LiteSVM,
    ixs: &[Instruction],
    payer: &Keypair,
    extra: &[&Keypair],
) -> Result<(), String> {
    let mut signers: Vec<&Keypair> = vec![payer];
    signers.extend_from_slice(extra);

    // A retried redemption produces a byte-identical message to the attempt
    // before it. With the same blockhash the runtime dedupes it and returns
    // `AlreadyProcessed` — which would masquerade as "the program rejected
    // the second redemption" while proving nothing about the program at all.
    // Expiring the blockhash forces every attempt to be a genuinely new
    // transaction that actually reaches the program.
    svm.expire_blockhash();

    let tx = Transaction::new_signed_with_payer(
        ixs,
        Some(&payer.pubkey()),
        &signers,
        svm.latest_blockhash(),
    );
    svm.send_transaction(tx).map(|_| ()).map_err(|e| format!("{:?}", e.err))
}

// ───────────────────────────────────────────────────── borsh-ish encoding ──

fn put_str(buf: &mut Vec<u8>, s: &str) {
    buf.extend_from_slice(&(s.len() as u32).to_le_bytes());
    buf.extend_from_slice(s.as_bytes());
}

// ─────────────────────────────────────────────────────────── SPL fixtures ──

/// Create and initialise a real SPL mint (82 bytes, InitializeMint2).
pub fn create_mint(svm: &mut LiteSVM, payer: &Keypair, decimals: u8) -> Keypair {
    let mint = Keypair::new();
    let token = addr(TOKEN_ID);

    // SystemInstruction::CreateAccount = variant 0 (u32 LE), lamports, space, owner
    let mut create = vec![0u8, 0, 0, 0];
    create.extend_from_slice(&10_000_000u64.to_le_bytes());
    create.extend_from_slice(&82u64.to_le_bytes());
    create.extend_from_slice(token.as_ref());
    let ix_create = Instruction {
        program_id: addr(SYSTEM_ID),
        accounts: vec![
            AccountMeta::new(payer.pubkey(), true),
            AccountMeta::new(mint.pubkey(), true),
        ],
        data: create,
    };

    // InitializeMint2 = 20: decimals, mint_authority, Option<freeze_authority>
    let mut init = vec![20u8, decimals];
    init.extend_from_slice(payer.pubkey().as_ref());
    init.push(0); // no freeze authority
    let ix_init = Instruction {
        program_id: token,
        accounts: vec![AccountMeta::new(mint.pubkey(), false)],
        data: init,
    };

    send(svm, &[ix_create, ix_init], payer, &[&mint]).expect("create mint");
    mint
}

/// ATA program CreateIdempotent = 1.
pub fn create_ata(svm: &mut LiteSVM, payer: &Keypair, owner: &Address, mint: &Address) -> Address {
    let token = addr(TOKEN_ID);
    let a = ata(owner, mint, &token);
    let ix = Instruction {
        program_id: addr(ATA_ID),
        accounts: vec![
            AccountMeta::new(payer.pubkey(), true),
            AccountMeta::new(a, false),
            AccountMeta::new_readonly(*owner, false),
            AccountMeta::new_readonly(*mint, false),
            AccountMeta::new_readonly(addr(SYSTEM_ID), false),
            AccountMeta::new_readonly(token, false),
        ],
        data: vec![1u8],
    };
    send(svm, &[ix], payer, &[]).expect("create ata");
    a
}

/// SPL Token MintTo = 7.
pub fn mint_to(
    svm: &mut LiteSVM,
    payer: &Keypair,
    mint: &Address,
    dest: &Address,
    authority: &Keypair,
    amount: u64,
) {
    let mut data = vec![7u8];
    data.extend_from_slice(&amount.to_le_bytes());
    let ix = Instruction {
        program_id: addr(TOKEN_ID),
        accounts: vec![
            AccountMeta::new(*mint, false),
            AccountMeta::new(*dest, false),
            AccountMeta::new_readonly(authority.pubkey(), true),
        ],
        data,
    };
    let extra: Vec<&Keypair> = if authority.pubkey() == payer.pubkey() {
        vec![]
    } else {
        vec![authority]
    };
    send(svm, &[ix], payer, &extra).expect("mint_to");
}

/// SPL token account balance: `amount` is a u64 LE at offset 64.
pub fn token_amount(svm: &LiteSVM, account: &Address) -> u64 {
    let a = svm.get_account(account).expect("token account must exist");
    assert!(a.data.len() >= 72, "not an SPL token account");
    u64::from_le_bytes(a.data[64..72].try_into().unwrap())
}

pub fn token_amount_opt(svm: &LiteSVM, account: &Address) -> Option<u64> {
    let a = svm.get_account(account)?;
    if a.data.len() < 72 {
        return None;
    }
    Some(u64::from_le_bytes(a.data[64..72].try_into().unwrap()))
}

// ────────────────────────────────────────────────────────── Core fixtures ──

/// Real mpl-core `CreateCollectionV2` (discriminator 21).
///
/// `update_authority` is set to the config PDA, which is what `create_token_lock`
/// signs as when it CPIs `CreateV2`. Core lets the update authority be an
/// address that does not sign at creation time, which is what makes this
/// fixture possible at all.
pub fn create_collection(
    svm: &mut LiteSVM,
    payer: &Keypair,
    update_authority: &Address,
    name: &str,
) -> Keypair {
    let collection = Keypair::new();
    let mut data = vec![21u8];
    put_str(&mut data, name);
    put_str(&mut data, "https://phew.run/c.json");
    data.push(0); // plugins: None
    data.push(0); // external_plugin_adapters: None

    let ix = Instruction {
        program_id: addr(CORE_ID),
        accounts: vec![
            AccountMeta::new(collection.pubkey(), true),
            AccountMeta::new_readonly(*update_authority, false),
            AccountMeta::new(payer.pubkey(), true),
            AccountMeta::new_readonly(addr(SYSTEM_ID), false),
        ],
        data,
    };
    send(svm, &[ix], payer, &[&collection]).expect("create core collection");
    collection
}

/// Real mpl-core `TransferV1` (discriminator 14). Optional accounts that are
/// absent are passed as the Core program id, which is the convention the
/// generated client uses.
pub fn transfer_asset(
    svm: &mut LiteSVM,
    payer: &Keypair,
    asset: &Address,
    collection: &Address,
    current_owner: &Keypair,
    new_owner: &Address,
) -> Result<(), String> {
    let core = addr(CORE_ID);
    let ix = Instruction {
        program_id: core,
        accounts: vec![
            AccountMeta::new(*asset, false),
            AccountMeta::new_readonly(*collection, false),
            AccountMeta::new(payer.pubkey(), true),
            AccountMeta::new_readonly(current_owner.pubkey(), true),
            AccountMeta::new_readonly(*new_owner, false),
            AccountMeta::new_readonly(addr(SYSTEM_ID), false),
            AccountMeta::new_readonly(core, false), // log_wrapper: absent
        ],
        data: vec![14u8, 0], // compression_proof: None
    };
    let extra: Vec<&Keypair> = if current_owner.pubkey() == payer.pubkey() {
        vec![]
    } else {
        vec![current_owner]
    };
    send(svm, &[ix], payer, &extra)
}

/// `BaseAssetV1.owner`. Layout: 1 byte key discriminator, then owner[32].
pub fn asset_owner(svm: &LiteSVM, asset: &Address) -> Address {
    let a = svm.get_account(asset).expect("asset must exist");
    assert!(a.data.len() >= 33, "not a Core asset ({} bytes)", a.data.len());
    assert_eq!(a.owner, addr(CORE_ID), "asset must be owned by mpl-core");
    let mut b = [0u8; 32];
    b.copy_from_slice(&a.data[1..33]);
    Address::from(b)
}

// ─────────────────────────────────────────────────────── phew_lock actions ──

pub fn initialize(
    svm: &mut LiteSVM,
    authority: &Keypair,
    treasury: &Address,
    fee: u64,
    max_fee: u64,
    max_positions: u64,
    max_lock_seconds: i64,
) -> Result<(), String> {
    let mut data = disc("initialize").to_vec();
    data.extend_from_slice(&fee.to_le_bytes());
    data.extend_from_slice(&max_fee.to_le_bytes());
    data.extend_from_slice(&max_positions.to_le_bytes());
    data.extend_from_slice(&max_lock_seconds.to_le_bytes());
    let ix = Instruction {
        program_id: lock_id(),
        accounts: vec![
            AccountMeta::new(config_pda().0, false),
            AccountMeta::new(authority.pubkey(), true),
            AccountMeta::new_readonly(*treasury, false),
            AccountMeta::new_readonly(addr(SYSTEM_ID), false),
        ],
        data,
    };
    send(svm, &[ix], authority, &[])
}

/// Build the `create_token_lock` instruction. Account order mirrors
/// `CreateTokenLock<'info>` exactly; an optional Anchor account that is absent
/// is passed as the program's own id.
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

/// Build the `redeem` instruction. Seven accounts: no config, no authority,
/// no pause flag — the absences are the security property (SI-3.4 / I8).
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

// ────────────────────────────────────────────────────── position decoding ──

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
    pub original_depositor: Address,
}

impl Position {
    pub const ACTIVE: u8 = 0;
    pub const REDEEMED: u8 = 1;
}

fn key_at(d: &[u8], off: usize) -> Address {
    let mut b = [0u8; 32];
    b.copy_from_slice(&d[off..off + 32]);
    Address::from(b)
}

/// Decode `LockPosition` from raw account data (8-byte Anchor discriminator
/// first). Field offsets follow the struct declaration order in state.rs.
pub fn read_position(svm: &LiteSVM, position: &Address) -> Position {
    let a = svm.get_account(position).expect("position must exist");
    assert_eq!(a.owner, lock_id(), "position must be owned by phew_lock");
    let d = &a.data;
    assert!(d.len() > 230, "position too small: {}", d.len());

    let disposition_tag = d[165];
    let after_disposition = if disposition_tag == 0 { 166 } else { 167 };

    Position {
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
        original_depositor: key_at(d, after_disposition + 16),
    }
}

// ──────────────────────────────────────────────────────────────────  clock ──

pub fn now(svm: &LiteSVM) -> i64 {
    svm.get_sysvar::<Clock>().unix_timestamp
}

/// Move the validator clock. This is how "before unlock" and "after unlock"
/// are distinguished without waiting.
pub fn set_now(svm: &mut LiteSVM, ts: i64) {
    let mut c = svm.get_sysvar::<Clock>();
    c.unix_timestamp = ts;
    svm.set_sysvar::<Clock>(&c);
}

/// Create a real Token-2022 mint carrying the PermanentDelegate extension.
///
/// Layout: base mint 82 bytes, padding to 165, account_type at 165, then a
/// TLV entry of (type u16, len u16, delegate 32) = 36 bytes. Total 202.
/// PermanentDelegate is in NEVER_ALLOWED because the delegate could drain the
/// vault, so this mint must be refused even with an admin override.
pub fn create_t22_mint_with_permanent_delegate(
    svm: &mut LiteSVM,
    payer: &Keypair,
    decimals: u8,
) -> Keypair {
    let mint = Keypair::new();
    let t22 = addr(TOKEN22_ID);

    let mut create = vec![0u8, 0, 0, 0];
    create.extend_from_slice(&20_000_000u64.to_le_bytes());
    create.extend_from_slice(&202u64.to_le_bytes());
    create.extend_from_slice(t22.as_ref());
    let ix_create = Instruction {
        program_id: addr(SYSTEM_ID),
        accounts: vec![
            AccountMeta::new(payer.pubkey(), true),
            AccountMeta::new(mint.pubkey(), true),
        ],
        data: create,
    };

    // InitializePermanentDelegate = 35, then the delegate pubkey.
    let mut pd = vec![35u8];
    pd.extend_from_slice(payer.pubkey().as_ref());
    let ix_pd = Instruction {
        program_id: t22,
        accounts: vec![AccountMeta::new(mint.pubkey(), false)],
        data: pd,
    };

    let mut init = vec![20u8, decimals];
    init.extend_from_slice(payer.pubkey().as_ref());
    init.push(0);
    let ix_init = Instruction {
        program_id: t22,
        accounts: vec![AccountMeta::new(mint.pubkey(), false)],
        data: init,
    };

    send(svm, &[ix_create, ix_pd, ix_init], payer, &[&mint]).expect("create T22 mint w/ PermanentDelegate");
    mint
}

/// ATA for a Token-2022 mint.
pub fn create_ata_t22(svm: &mut LiteSVM, payer: &Keypair, owner: &Address, mint: &Address) -> Address {
    let t22 = addr(TOKEN22_ID);
    let a = ata(owner, mint, &t22);
    let ix = Instruction {
        program_id: addr(ATA_ID),
        accounts: vec![
            AccountMeta::new(payer.pubkey(), true),
            AccountMeta::new(a, false),
            AccountMeta::new_readonly(*owner, false),
            AccountMeta::new_readonly(*mint, false),
            AccountMeta::new_readonly(addr(SYSTEM_ID), false),
            AccountMeta::new_readonly(t22, false),
        ],
        data: vec![1u8],
    };
    send(svm, &[ix], payer, &[]).expect("create t22 ata");
    a
}

/// Token-2022 MintTo = 7 (same encoding as SPL Token).
pub fn mint_to_t22(
    svm: &mut LiteSVM,
    payer: &Keypair,
    mint: &Address,
    dest: &Address,
    authority: &Keypair,
    amount: u64,
) {
    let mut data = vec![7u8];
    data.extend_from_slice(&amount.to_le_bytes());
    let ix = Instruction {
        program_id: addr(TOKEN22_ID),
        accounts: vec![
            AccountMeta::new(*mint, false),
            AccountMeta::new(*dest, false),
            AccountMeta::new_readonly(authority.pubkey(), true),
        ],
        data,
    };
    let extra: Vec<&Keypair> = if authority.pubkey() == payer.pubkey() { vec![] } else { vec![authority] };
    send(svm, &[ix], payer, &extra).expect("mint_to t22");
}

/// `allow_mint`: the admin override that must NOT be able to admit a
/// NEVER_ALLOWED extension.
pub fn allow_mint(
    svm: &mut LiteSVM,
    authority: &Keypair,
    mint: &Address,
) -> Result<(), String> {
    let mut data = disc("allow_mint").to_vec();
    data.extend_from_slice(&[0u8; 32]); // note
    let ix = Instruction {
        program_id: lock_id(),
        accounts: vec![
            AccountMeta::new_readonly(config_pda().0, false),
            AccountMeta::new(authority.pubkey(), true),
            AccountMeta::new_readonly(*mint, false),
            AccountMeta::new(mint_allow_pda(mint).0, false),
            AccountMeta::new_readonly(addr(SYSTEM_ID), false),
        ],
        data,
    };
    send(svm, &[ix], authority, &[])
}
