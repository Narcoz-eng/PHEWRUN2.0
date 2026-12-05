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
use std::sync::OnceLock;

pub const CORE_ID: &str = "CoREENxT6tW1HoK8ypY1SxRMZTcVPm7R94rH4PZNhX7d";
pub const LOCK_ID: &str = "C1Hcck3u7xMnLQKCWBEbdURZPA6ivJXfYPw8a176Esuk";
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

/// The five program binaries, read from disk ONCE per test process.
///
/// Every test previously called `add_program_from_file` five times, so a
/// 61-test run opened these files 305 times. Caching removes 300 of those and
/// is measurably faster.
///
/// It does NOT fix the intermittent full-suite failure, and should not be
/// described as doing so — the failures continued at the same rate immediately
/// after introducing it. See docs/security/final-security-validation.md for the
/// diagnosis: the signature is a test BINARY failing to launch (no test named,
/// no panic, the run stops partway because cargo aborts), the failures cluster
/// in the first runs after a rebuild, and 12 consecutive runs with no rebuild
/// all pass. That points at the Windows host locking freshly-written .exe
/// files, not at anything in this code. No retry is wrapped around it.
static PROGRAMS: OnceLock<Vec<(Address, Vec<u8>)>> = OnceLock::new();

fn programs() -> &'static Vec<(Address, Vec<u8>)> {
    PROGRAMS.get_or_init(|| {
        [
            (CORE_ID, "../../.tmp/mpl_core.so"),
            (TOKEN_ID, "../../.tmp/spl_token.so"),
            (TOKEN22_ID, "../../.tmp/spl_token_2022.so"),
            (ATA_ID, "../../.tmp/spl_ata.so"),
            (LOCK_ID, "../../target/deploy/phew_lock.so"),
        ]
        .iter()
        .map(|(id, path)| {
            let bytes = std::fs::read(path).unwrap_or_else(|e| {
                panic!("read {path}: {e}. For phew_lock.so run `cargo build-sbf` first.")
            });
            assert!(!bytes.is_empty(), "{path} is empty");
            (addr(id), bytes)
        })
        .collect()
    })
}

/// LiteSVM preloaded with every real program the protocol touches.
pub fn svm_with_programs() -> LiteSVM {
    let mut svm = LiteSVM::new();
    for (id, bytes) in programs() {
        // The Result must not be discarded: a failed load would leave a
        // half-configured VM and every later assertion would fail for a
        // confusing reason instead of this one.
        svm.add_program(*id, bytes)
            .unwrap_or_else(|e| panic!("add_program {id}: {e:?}"));
    }
    svm
}

pub fn funded(svm: &mut LiteSVM, lamports: u64) -> Keypair {
    let k = Keypair::new();
    svm.airdrop(&k.pubkey(), lamports).unwrap();
    k
}

/// Send one or more instructions as a single atomic transaction.
/// `send`, but it returns the transaction's **program logs** on success.
///
/// Added because a reviewer asked a fair question that the old helper could not
/// answer: *which program emitted this error, and was a Phew Run instruction
/// invoked at all?* `send` discarded the metadata, so a test could assert an
/// error code without being able to attribute it. These logs make the
/// attribution checkable rather than asserted.
pub fn send_logged(
    svm: &mut LiteSVM,
    ixs: &[Instruction],
    payer: &Keypair,
    extra: &[&Keypair],
) -> Result<Vec<String>, String> {
    let mut signers: Vec<&Keypair> = vec![payer];
    signers.extend_from_slice(extra);
    svm.expire_blockhash();
    let tx = Transaction::new_signed_with_payer(
        ixs,
        Some(&payer.pubkey()),
        &signers,
        svm.latest_blockhash(),
    );
    match svm.send_transaction(tx) {
        Ok(meta) => Ok(meta.logs),
        Err(e) => Err(format!("{:?} | logs: {:?}", e.err, e.meta.logs)),
    }
}

/// A real `TransferV1`, returning the logs so a test can prove the transaction
/// contained **only** mpl-core and no Phew Run instruction.
pub fn transfer_asset_logged(
    svm: &mut LiteSVM,
    payer: &Keypair,
    asset: &Address,
    collection: &Address,
    current_owner: &Keypair,
    new_owner: &Address,
) -> Result<Vec<String>, String> {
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
            AccountMeta::new_readonly(core, false),
        ],
        data: vec![14u8, 0],
    };
    // Load-bearing for the evidence: the transaction has exactly ONE
    // instruction and its program is mpl-core. No Phew Run instruction, no
    // hook, nothing of ours in the account list.
    assert_eq!(ix.program_id, core, "a sale must be a plain mpl-core TransferV1");
    assert!(
        !ix.accounts.iter().any(|m| m.pubkey == lock_id()),
        "the Phew Run program must not appear in a sale's account list"
    );
    let extra: Vec<&Keypair> = if current_owner.pubkey() == payer.pubkey() {
        vec![]
    } else {
        vec![current_owner]
    };
    send_logged(svm, &[ix], payer, &extra)
}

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
/// `CreateV2` (discriminator **20**) directly against mpl-core, with an
/// `Attributes` plugin, so a probe can build an asset shaped like the
/// production one in a collection whose update authority is an ordinary
/// keypair.
///
/// Only the burn probes use this. The production path goes through
/// `create_token_lock`, which signs as the `config` PDA; this exists so a test
/// can hold the update authority itself and measure mpl-core behaviour that
/// would otherwise need a program change to reach.
///
/// Accounts, from `mpl-core-0.12.1/src/generated/instructions/create_v2.rs`:
/// asset(w,signer), collection(w) or Core, authority(signer) or Core,
/// payer(w,signer), owner or Core, update_authority or Core, system_program,
/// log_wrapper.
pub fn create_asset_in_collection(
    svm: &mut LiteSVM,
    payer: &Keypair,
    collection: &Address,
    collection_authority: &Keypair,
    owner: &Address,
) -> Result<Address, String> {
    create_asset_in_collection_opts(svm, payer, collection, collection_authority, owner, false)
}

/// As above, but `permanent_burn` adds a `PermanentBurnDelegate` **at mint**,
/// authority `UpdateAuthority`.
///
/// Mint time is the only time a permanent delegate can be attached — `P6`
/// measures that adding one afterwards is refused `Custom(9)` even for the
/// collection update authority. So this is the only shape in which the
/// candidate "protocol can always burn" design could exist.
pub fn create_asset_in_collection_opts(
    svm: &mut LiteSVM,
    payer: &Keypair,
    collection: &Address,
    collection_authority: &Keypair,
    owner: &Address,
    permanent_burn: bool,
) -> Result<Address, String> {
    let core = addr(CORE_ID);
    let asset = Keypair::new();

    let mut data = vec![20u8];
    data.push(0); // data_state: DataState::AccountState - comes BEFORE name
    put_str(&mut data, "Probe Asset");
    put_str(&mut data, "");
    // plugins: Option<Vec<PluginAuthorityPair>>
    data.push(1);
    let n: u32 = if permanent_burn { 2 } else { 1 };
    data.extend_from_slice(&n.to_le_bytes());
    data.push(6); // Plugin::Attributes
    data.extend_from_slice(&1u32.to_le_bytes()); // one attribute
    put_str(&mut data, "probe");
    put_str(&mut data, "1");
    data.push(1); // authority: Option::Some
    data.push(2); // PluginAuthority::UpdateAuthority
    if permanent_burn {
        data.push(8); // Plugin::PermanentBurnDelegate (empty struct)
        data.push(1); // authority: Option::Some
        data.push(2); // PluginAuthority::UpdateAuthority
    }
    // external_plugin_adapters: Option<Vec<..>> = None
    data.push(0);

    let ix = Instruction {
        program_id: core,
        accounts: vec![
            AccountMeta::new(asset.pubkey(), true),
            AccountMeta::new(*collection, false),
            AccountMeta::new_readonly(collection_authority.pubkey(), true),
            AccountMeta::new(payer.pubkey(), true),
            AccountMeta::new_readonly(*owner, false),
            AccountMeta::new_readonly(core, false), // update_authority: None
            AccountMeta::new_readonly(addr(SYSTEM_ID), false),
            AccountMeta::new_readonly(core, false), // log_wrapper: None
        ],
        data,
    };
    send(svm, &[ix], payer, &[&asset, collection_authority])?;
    Ok(asset.pubkey())
}

/// mpl-core `BurnV1`, discriminator **12**.
///
/// Account order and writability read from the pinned crate's own generated
/// client (`mpl-core-0.12.1/src/generated/instructions/burn_v1.rs`), not from
/// documentation:
///
/// | # | account | writable | signer | when `None` |
/// |---|---|---|---|---|
/// | 0 | asset | **yes** | no | required |
/// | 1 | collection | **yes** | no | Core id, readonly |
/// | 2 | payer | **yes** | **yes** | required |
/// | 3 | authority | no | **yes** | Core id, readonly |
/// | 4 | system_program | no | no | Core id, readonly |
/// | 5 | log_wrapper | no | no | Core id, readonly |
///
/// Note account 1: the **collection is writable**, because a burn decrements
/// its `current_size`. Whether the collection's update authority must also
/// sign is a question this harness exists to measure, not to assume.
///
/// Data is `[12, 0]` — the discriminator plus `compression_proof: None`.
pub fn burn_asset_ix(
    asset: &Address,
    collection: Option<&Address>,
    payer: &Address,
    authority: Option<&Address>,
) -> Instruction {
    let core = addr(CORE_ID);
    Instruction {
        program_id: core,
        accounts: vec![
            AccountMeta::new(*asset, false),
            match collection {
                Some(c) => AccountMeta::new(*c, false),
                None => AccountMeta::new_readonly(core, false),
            },
            AccountMeta::new(*payer, true),
            match authority {
                Some(a) => AccountMeta::new_readonly(*a, true),
                None => AccountMeta::new_readonly(core, false),
            },
            AccountMeta::new_readonly(addr(SYSTEM_ID), false),
            AccountMeta::new_readonly(core, false),
        ],
        data: vec![12u8, 0],
    }
}

/// `finalize_nft` — **two accounts only**: `position` (readonly) and `cranker`
/// (signer).
///
/// The account list IS the security property (owner decision, 2026-12-03).
/// There is no asset account and no Core program account, so this instruction
/// cannot CPI to mpl-core and therefore cannot burn, transfer or modify the
/// NFT. Destruction is not forbidden by a check; it has no route.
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

// ══════════════════════════════════════════════════ Token-2022 extensions ══
//
// Encodings taken from spl-token-2022 7.0.0 source, not guessed:
//   TokenInstruction discriminants are the enum's declaration order, so
//   InitializeMint2 = 20 and InitializePermanentDelegate = 35 — both already
//   proven working, which validates the indexing.
//   COption<Pubkey> packs as [1, key(32)] or [0].
//   OptionalNonZeroPubkey is a bare 32 bytes where all-zero means None.

/// ExtensionType discriminants (declaration order in extension/mod.rs).
pub mod ext {
    pub const TRANSFER_FEE_CONFIG: u16 = 1;
    pub const MINT_CLOSE_AUTHORITY: u16 = 3;
    pub const CONFIDENTIAL_TRANSFER_MINT: u16 = 4;
    pub const DEFAULT_ACCOUNT_STATE: u16 = 6;
    pub const NON_TRANSFERABLE: u16 = 9;
    pub const INTEREST_BEARING_CONFIG: u16 = 10;
    pub const PERMANENT_DELEGATE: u16 = 12;
    pub const TRANSFER_HOOK: u16 = 14;
    pub const METADATA_POINTER: u16 = 18;
    pub const TOKEN_METADATA: u16 = 19;
    pub const SCALED_UI_AMOUNT: u16 = 25;
    pub const PAUSABLE: u16 = 26;

    pub fn name(d: u16) -> &'static str {
        match d {
            1 => "TransferFeeConfig", 3 => "MintCloseAuthority",
            4 => "ConfidentialTransferMint", 6 => "DefaultAccountState",
            9 => "NonTransferable", 10 => "InterestBearingConfig",
            12 => "PermanentDelegate", 14 => "TransferHook",
            18 => "MetadataPointer", 19 => "TokenMetadata",
            25 => "ScaledUiAmount", 26 => "Pausable",
            _ => "<other>",
        }
    }
}

fn copt(k: Option<&Address>) -> Vec<u8> {
    match k {
        Some(a) => { let mut v = vec![1u8]; v.extend_from_slice(a.as_ref()); v }
        None => vec![0u8],
    }
}

/// Extension initializer instruction data, ready to send before InitializeMint2.
pub enum T22Ext {
    /// basis points + maximum fee, WITH a mutable config authority (the payer)
    TransferFee { bps: u16, max_fee: u64 },
    /// basis points + maximum fee with NO config authority, which makes
    /// SetTransferFee fail with NoAuthorityExists — the fee is immutable.
    TransferFeeImmutable { bps: u16, max_fee: u64 },
    TransferHook { program: Address },
    PermanentDelegate { delegate: Address },
    /// 1 = Initialized, 2 = Frozen
    DefaultAccountState { state: u8 },
    NonTransferable,
    MintCloseAuthority { authority: Address },
    InterestBearing { rate_bps: i16 },
    MetadataPointer { metadata: Address },
    Pausable { authority: Address },
    /// NEVER_ALLOWED: the vault balance becomes unverifiable.
    /// Payload: authority(32) + auto_approve(1) + auditor_elgamal(32) = 65.
    ConfidentialTransferMint,
    /// ALLOWED: a display multiplier only.
    /// Payload: authority(32) + multiplier(8) + effective_ts(8) + new_mult(8) = 56.
    ScaledUiAmount { multiplier: f64 },
}

impl T22Ext {
    /// On-chain TLV payload length for this extension.
    ///
    /// Token-2022's InitializeMint2 requires the account length to match the
    /// declared extensions EXACTLY — an over-allocated account fails with
    /// InvalidAccountData. These come from the extension structs in
    /// spl-token-2022 7.0.0; the PermanentDelegate value is corroborated by a
    /// working 202-byte mint (166 + 4 + 32).
    pub fn tlv_len(&self) -> u64 {
        match self {
            // 32 + 32 + 8 + TransferFee(8+8+2) * 2
            T22Ext::TransferFee { .. } => 108,
            T22Ext::TransferFeeImmutable { .. } => 108,
            // authority 32 + program_id 32. Determined empirically: Token-2022
            // accepts exactly 234 bytes (166 + 4 + 64). The `transferring`
            // PodBool belongs to the TransferHookAccount extension, not the
            // mint one, so 65 was wrong and failed InitializeMint2.
            T22Ext::TransferHook { .. } => 64,
            T22Ext::PermanentDelegate { .. } => 32,
            T22Ext::DefaultAccountState { .. } => 1,
            T22Ext::NonTransferable => 0,
            T22Ext::MintCloseAuthority { .. } => 32,
            // 32 + 8 + 2 + 8 + 2
            T22Ext::InterestBearing { .. } => 52,
            T22Ext::MetadataPointer { .. } => 64,
            // authority 32 + paused PodBool 1
            T22Ext::Pausable { .. } => 33,
            T22Ext::ConfidentialTransferMint => 65,
            T22Ext::ScaledUiAmount { .. } => 56,
        }
    }

    pub fn data(&self, authority: &Address) -> Vec<u8> {
        match self {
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
                d.extend_from_slice(&copt(None));  // no config authority -> immutable
                d.extend_from_slice(&copt(Some(authority)));
                d.extend_from_slice(&bps.to_le_bytes());
                d.extend_from_slice(&max_fee.to_le_bytes());
                d
            }
            T22Ext::TransferHook { program } => {
                let mut d = vec![36u8, 0];
                d.extend_from_slice(authority.as_ref()); // OptionalNonZeroPubkey
                d.extend_from_slice(program.as_ref());
                d
            }
            T22Ext::PermanentDelegate { delegate } => {
                let mut d = vec![35u8];
                d.extend_from_slice(delegate.as_ref());
                d
            }
            T22Ext::DefaultAccountState { state } => vec![28u8, 0, *state],
            T22Ext::NonTransferable => vec![32u8],
            T22Ext::MintCloseAuthority { authority: a } => {
                let mut d = vec![25u8];
                d.extend_from_slice(&copt(Some(a)));
                d
            }
            T22Ext::InterestBearing { rate_bps } => {
                let mut d = vec![33u8, 0];
                d.extend_from_slice(authority.as_ref()); // OptionalNonZeroPubkey
                d.extend_from_slice(&rate_bps.to_le_bytes());
                d
            }
            T22Ext::MetadataPointer { metadata } => {
                let mut d = vec![39u8, 0];
                d.extend_from_slice(authority.as_ref());
                d.extend_from_slice(metadata.as_ref());
                d
            }
            T22Ext::Pausable { authority: a } => {
                let mut d = vec![44u8, 0];
                d.extend_from_slice(a.as_ref());
                d
            }
            T22Ext::ConfidentialTransferMint => {
                let mut d = vec![27u8, 0];
                d.extend_from_slice(authority.as_ref()); // OptionalNonZeroPubkey
                d.push(1u8);                             // auto_approve_new_accounts
                d.extend_from_slice(&[0u8; 32]);         // auditor elgamal: none
                d
            }
            T22Ext::ScaledUiAmount { multiplier } => {
                let mut d = vec![43u8, 0];
                d.extend_from_slice(authority.as_ref());
                d.extend_from_slice(&multiplier.to_le_bytes()); // PodF64
                d
            }
        }
    }
}

/// Create a real Token-2022 mint carrying the given extensions.
///
/// Returns Err with the program's message if Token-2022 refuses the
/// configuration, so a test can distinguish "the extension could not be
/// created" from "our program rejected it".
pub fn try_create_t22_mint(
    svm: &mut LiteSVM,
    payer: &Keypair,
    decimals: u8,
    exts: &[T22Ext],
) -> Result<Keypair, String> {
    let mint = Keypair::new();
    let t22 = addr(TOKEN22_ID);

    // Exact length, not generous. A mint with NO extensions is plain
    // Mint::LEN = 82; with extensions it is Account::LEN(165) + account_type(1)
    // + sum(4 + tlv_len). Over-allocating fails InitializeMint2 with
    // InvalidAccountData, which is how the first version of this helper broke
    // all ten tests at once.
    let space: u64 = if exts.is_empty() {
        82
    } else {
        166 + exts.iter().map(|e| 4 + e.tlv_len()).sum::<u64>()
    };

    let mut create = vec![0u8, 0, 0, 0];
    create.extend_from_slice(&50_000_000u64.to_le_bytes());
    create.extend_from_slice(&space.to_le_bytes());
    create.extend_from_slice(t22.as_ref());

    let mut ixs = vec![Instruction {
        program_id: addr(SYSTEM_ID),
        accounts: vec![
            AccountMeta::new(payer.pubkey(), true),
            AccountMeta::new(mint.pubkey(), true),
        ],
        data: create,
    }];

    for e in exts {
        ixs.push(Instruction {
            program_id: t22,
            accounts: vec![AccountMeta::new(mint.pubkey(), false)],
            data: e.data(&payer.pubkey()),
        });
    }

    let mut init = vec![20u8, decimals];
    init.extend_from_slice(payer.pubkey().as_ref());
    init.push(0);
    ixs.push(Instruction {
        program_id: t22,
        accounts: vec![AccountMeta::new(mint.pubkey(), false)],
        data: init,
    });

    send(svm, &ixs, payer, &[&mint])?;
    Ok(mint)
}

/// Parse the extension discriminants actually present on a Token-2022 mint.
///
/// Layout: base mint 0..82, padding to 165, account_type at 165, then TLV
/// entries of (type u16 LE, len u16 LE, data).
///
/// Every extension test asserts against this BEFORE exercising our program, so
/// a mis-encoded initializer fails loudly instead of producing a false pass on
/// a mint that never had the extension.
pub fn mint_extensions(svm: &LiteSVM, mint: &Address) -> Vec<u16> {
    let a = svm.get_account(mint).expect("mint must exist");
    let d = &a.data;
    let mut out = Vec::new();
    if d.len() <= 166 {
        return out;
    }
    let mut i = 166usize;
    while i + 4 <= d.len() {
        let t = u16::from_le_bytes([d[i], d[i + 1]]);
        let l = u16::from_le_bytes([d[i + 2], d[i + 3]]) as usize;
        if t == 0 {
            break; // Uninitialized => end of TLV
        }
        out.push(t);
        i += 4 + l;
    }
    out
}

// ═══════════════════════════════════════ precise transaction/slot control ══
//
// The concurrency tests must distinguish two completely different outcomes:
//
//   AlreadyProcessed  -> the RUNTIME deduplicated an identical transaction.
//                        Proves nothing about the program.
//   Custom(6005)      -> the PROGRAM's own AlreadyRedeemed guard fired.
//                        This is the actual double-redemption protection.
//
// Collapsing the two would be the single easiest way to fake a passing
// concurrency result, so these helpers keep blockhash and slot explicit
// instead of hiding them inside `send`.

pub fn expire_blockhash(svm: &mut LiteSVM) {
    svm.expire_blockhash();
}

pub fn current_slot(svm: &LiteSVM) -> u64 {
    svm.get_sysvar::<Clock>().slot
}

pub fn warp_slots(svm: &mut LiteSVM, n: u64) {
    let s = current_slot(svm);
    svm.warp_to_slot(s + n);
}

/// Build a signed transaction against the CURRENT blockhash, without sending.
///
/// Lets two competing transactions be constructed before either is submitted:
/// build A, call `expire_blockhash`, build B — now A and B carry different
/// blockhashes and neither can be dismissed as a duplicate of the other.
///
/// The blockhash type is deliberately not named in this signature: pinning
/// `solana-hash` as a direct dependency drags in an incompatible
/// `solana-account 4.7.0` and breaks the whole test crate's resolution.
pub fn build_tx(
    svm: &LiteSVM,
    ixs: &[Instruction],
    payer: &Keypair,
    extra: &[&Keypair],
) -> Transaction {
    let mut signers: Vec<&Keypair> = vec![payer];
    signers.extend_from_slice(extra);
    Transaction::new_signed_with_payer(
        ixs, Some(&payer.pubkey()), &signers, svm.latest_blockhash(),
    )
}

/// Submit a pre-built transaction. No implicit blockhash expiry.
pub fn submit(svm: &mut LiteSVM, tx: Transaction) -> Result<(), String> {
    svm.send_transaction(tx).map(|_| ()).map_err(|e| format!("{:?}", e.err))
}

/// Classify an error so a test can assert WHICH mechanism rejected it.
#[derive(Debug, PartialEq, Eq)]
pub enum Reject {
    /// Runtime deduplication — NOT the program's protection.
    RuntimeDedup,
    /// The program's AlreadyRedeemed guard.
    ProgramAlreadyRedeemed,
    /// Blockhash no longer in the recent-blockhash queue.
    BlockhashExpired,
    Other(String),
}

pub fn classify(err: &str) -> Reject {
    if err.contains("AlreadyProcessed") {
        Reject::RuntimeDedup
    } else if err.contains("Custom(6005)") {
        Reject::ProgramAlreadyRedeemed
    } else if err.contains("BlockhashNotFound") {
        Reject::BlockhashExpired
    } else {
        Reject::Other(err.to_string())
    }
}

/// Token-2022 `SetTransferFee` (instruction 26, sub-instruction 5).
/// Accounts: mint (writable), transfer_fee_config_authority (signer).
pub fn set_transfer_fee(
    svm: &mut LiteSVM,
    payer: &Keypair,
    mint: &Address,
    authority: &Keypair,
    bps: u16,
    maximum_fee: u64,
) -> Result<(), String> {
    let mut data = vec![26u8, 5];
    data.extend_from_slice(&bps.to_le_bytes());
    data.extend_from_slice(&maximum_fee.to_le_bytes());
    let ix = Instruction {
        program_id: addr(TOKEN22_ID),
        accounts: vec![
            AccountMeta::new(*mint, false),
            AccountMeta::new_readonly(authority.pubkey(), true),
        ],
        data,
    };
    let extra: Vec<&Keypair> = if authority.pubkey() == payer.pubkey() { vec![] } else { vec![authority] };
    send(svm, &[ix], payer, &extra)
}

/// Advance the epoch. A fee change takes effect at `current_epoch + 2`
/// ("set two epochs ahead to avoid rug pulls at the end of an epoch" —
/// spl-token-2022 processor), so a lock longer than two epochs can be
/// re-priced before it is redeemed.
pub fn warp_epochs(svm: &mut LiteSVM, n: u64) {
    let mut c = svm.get_sysvar::<Clock>();
    c.epoch += n;
    svm.set_sysvar::<Clock>(&c);
}

pub fn current_epoch(svm: &LiteSVM) -> u64 {
    svm.get_sysvar::<Clock>().epoch
}

/// Read the live fee parameters out of a mint's TransferFeeConfig TLV.
/// Layout within the entry: authority 32 | withdraw_withheld 32 |
/// withheld_amount 8 | older(epoch 8, max 8, bps 2) | newer(epoch 8, max 8, bps 2)
pub struct FeeConfig {
    pub config_authority_is_none: bool,
    pub older_epoch: u64,
    pub older_max: u64,
    pub older_bps: u16,
    pub newer_epoch: u64,
    pub newer_max: u64,
    pub newer_bps: u16,
}

pub fn read_fee_config(svm: &LiteSVM, mint: &Address) -> Option<FeeConfig> {
    let a = svm.get_account(mint)?;
    let d = &a.data;
    let mut i = 166usize;
    while i + 4 <= d.len() {
        let t = u16::from_le_bytes([d[i], d[i + 1]]);
        let l = u16::from_le_bytes([d[i + 2], d[i + 3]]) as usize;
        if t == 0 { break; }
        if t == ext::TRANSFER_FEE_CONFIG {
            let b = &d[i + 4..i + 4 + l];
            let g = |o: usize| u64::from_le_bytes(b[o..o + 8].try_into().unwrap());
            let g2 = |o: usize| u16::from_le_bytes(b[o..o + 2].try_into().unwrap());
            return Some(FeeConfig {
                config_authority_is_none: b[0..32].iter().all(|x| *x == 0),
                older_epoch: g(72), older_max: g(80), older_bps: g2(88),
                newer_epoch: g(90), newer_max: g(98), newer_bps: g2(106),
            });
        }
        i += 4 + l;
    }
    None
}

/// Create a Token-2022 mint carrying real TokenMetadata.
///
/// TokenMetadata is variable-length and lives behind the SPL token-metadata
/// interface, so it cannot go through `try_create_t22_mint`: it must be written
/// AFTER InitializeMint2, and the mint must point at itself via MetadataPointer.
/// Token-2022 grows the account itself, which is why extra lamports are sent
/// first — a realloc the account cannot pay rent for fails.
///
/// Instruction discriminator is the first 8 bytes of
/// sha256("spl_token_metadata_interface:initialize_account_data").
pub fn try_create_t22_mint_with_metadata(
    svm: &mut LiteSVM,
    payer: &Keypair,
    decimals: u8,
    name: &str,
    symbol: &str,
    uri: &str,
) -> Result<Keypair, String> {
    let mint = Keypair::new();
    let t22 = addr(TOKEN22_ID);

    // MetadataPointer only at InitializeMint2 time: 166 + 4 + 64.
    let space: u64 = 166 + 4 + 64;
    let mut create = vec![0u8, 0, 0, 0];
    create.extend_from_slice(&80_000_000u64.to_le_bytes()); // generous: funds the later realloc
    create.extend_from_slice(&space.to_le_bytes());
    create.extend_from_slice(t22.as_ref());

    // MetadataPointer with metadata_address = the mint itself.
    let mut mp = vec![39u8, 0];
    mp.extend_from_slice(payer.pubkey().as_ref());
    mp.extend_from_slice(mint.pubkey().as_ref());

    let mut init = vec![20u8, decimals];
    init.extend_from_slice(payer.pubkey().as_ref());
    init.push(0);

    send(svm, &[
        Instruction {
            program_id: addr(SYSTEM_ID),
            accounts: vec![
                AccountMeta::new(payer.pubkey(), true),
                AccountMeta::new(mint.pubkey(), true),
            ],
            data: create,
        },
        Instruction { program_id: t22, accounts: vec![AccountMeta::new(mint.pubkey(), false)], data: mp },
        Instruction { program_id: t22, accounts: vec![AccountMeta::new(mint.pubkey(), false)], data: init },
    ], payer, &[&mint])?;

    // Now the metadata itself.
    let mut md = hex_to_bytes("d2e11ea258b84d8d");
    put_str(&mut md, name);
    put_str(&mut md, symbol);
    put_str(&mut md, uri);

    send(svm, &[Instruction {
        program_id: t22,
        accounts: vec![
            AccountMeta::new(mint.pubkey(), false),            // metadata == mint
            AccountMeta::new_readonly(payer.pubkey(), false),  // update authority
            AccountMeta::new_readonly(mint.pubkey(), false),   // mint
            AccountMeta::new_readonly(payer.pubkey(), true),   // mint authority (signer)
        ],
        data: md,
    }], payer, &[])?;

    Ok(mint)
}

fn hex_to_bytes(h: &str) -> Vec<u8> {
    (0..h.len()).step_by(2)
        .map(|i| u8::from_str_radix(&h[i..i + 2], 16).unwrap())
        .collect()
}

/// Create a legacy SPL Token mint WITH a freeze authority.
///
/// `freeze_authority` is a BASE SPL Token field, not an extension, so no
/// extension allow-list can see it. Any mint that has one lets that key freeze
/// an arbitrary token account via FreezeAccount (instruction 10).
pub fn create_mint_with_freeze_authority(
    svm: &mut LiteSVM,
    payer: &Keypair,
    decimals: u8,
    freeze_authority: &Address,
) -> Keypair {
    let mint = Keypair::new();
    let token = addr(TOKEN_ID);

    let mut create = vec![0u8, 0, 0, 0];
    create.extend_from_slice(&10_000_000u64.to_le_bytes());
    create.extend_from_slice(&82u64.to_le_bytes());
    create.extend_from_slice(token.as_ref());

    // InitializeMint2: COption::Some(freeze_authority) packs as [1, key(32)].
    let mut init = vec![20u8, decimals];
    init.extend_from_slice(payer.pubkey().as_ref());
    init.push(1);
    init.extend_from_slice(freeze_authority.as_ref());

    send(svm, &[
        Instruction {
            program_id: addr(SYSTEM_ID),
            accounts: vec![
                AccountMeta::new(payer.pubkey(), true),
                AccountMeta::new(mint.pubkey(), true),
            ],
            data: create,
        },
        Instruction { program_id: token, accounts: vec![AccountMeta::new(mint.pubkey(), false)], data: init },
    ], payer, &[&mint]).expect("create mint with freeze authority");
    mint
}

/// SPL Token / Token-2022 FreezeAccount = 10, ThawAccount = 11.
/// Accounts: account (writable), mint, freeze_authority (signer).
pub fn freeze_account(
    svm: &mut LiteSVM,
    payer: &Keypair,
    account: &Address,
    mint: &Address,
    freeze_authority: &Keypair,
    token_program: &Address,
    freeze: bool,
) -> Result<(), String> {
    let ix = Instruction {
        program_id: *token_program,
        accounts: vec![
            AccountMeta::new(*account, false),
            AccountMeta::new_readonly(*mint, false),
            AccountMeta::new_readonly(freeze_authority.pubkey(), true),
        ],
        data: vec![if freeze { 10u8 } else { 11u8 }],
    };
    let extra: Vec<&Keypair> = if freeze_authority.pubkey() == payer.pubkey() { vec![] } else { vec![freeze_authority] };
    send(svm, &[ix], payer, &extra)
}

/// SPL token account state byte: offset 108. 0=Uninitialized, 1=Initialized, 2=Frozen.
pub fn token_account_state(svm: &LiteSVM, account: &Address) -> u8 {
    let a = svm.get_account(account).expect("token account");
    assert!(a.data.len() > 108, "not an SPL token account");
    a.data[108]
}

/// Mint's freeze_authority, read from the base mint layout.
/// Layout: mint_authority COption(4+32) | supply 8 | decimals 1 | is_initialized 1
///         | freeze_authority COption(4+32) at offset 46
pub fn mint_freeze_authority(svm: &LiteSVM, mint: &Address) -> Option<Address> {
    let a = svm.get_account(mint)?;
    if a.data.len() < 82 { return None; }
    let tag = u32::from_le_bytes(a.data[46..50].try_into().unwrap());
    if tag == 0 { return None; }
    let mut b = [0u8; 32];
    b.copy_from_slice(&a.data[50..82]);
    Some(Address::from(b))
}

// ════════════════════════════════════════════ mpl-core plugins (R1) ════
//
// Encodings read from the PINNED crate source, not guessed:
//   ~/.cargo/registry/.../mpl-core-0.12.1/src/generated/
//     instructions/add_plugin_v1.rs      discriminator 2, account order below
//     instructions/update_plugin_v1.rs   discriminator 6
//     types/plugin.rs                    Plugin variant order
//     types/plugin_authority.rs          None=0 Owner=1 UpdateAuthority=2 Address=3
//
// `Plugin` variant indices, from types/plugin.rs in declaration order:
//   0 Royalties            1 FreezeDelegate      2 BurnDelegate
//   3 TransferDelegate     4 UpdateDelegate      5 PermanentFreezeDelegate
//   6 Attributes           7 PermanentTransferDelegate
//   8 PermanentBurnDelegate 9 Edition           10 MasterEdition
//  11 AddBlocker          12 ImmutableMetadata  13 VerifiedCreators
//  14 Autograph           15 BubblegumV2        16 FreezeExecute
//  17 PermanentFreezeExecute                    18 Groups
//
// **Index 6, Attributes, is the one `create_token_lock` attaches.** So every
// asset this protocol creates is already plugin-bearing — which is the fact
// R1 turns on.

/// `Plugin::FreezeDelegate { frozen }` — owner-managed. Blocks TransferV1.
pub fn plugin_freeze_delegate(frozen: bool) -> Vec<u8> {
    vec![1u8, u8::from(frozen)]
}

/// `Plugin::TransferDelegate {}` — an empty, owner-managed struct.
pub fn plugin_transfer_delegate() -> Vec<u8> {
    vec![3u8]
}

/// `Plugin::Attributes` with an empty list. Index 6, same variant the program
/// attaches, used to prove a SECOND Attributes plugin is refused.
pub fn plugin_attributes_empty() -> Vec<u8> {
    let mut d = vec![6u8];
    d.extend_from_slice(&0u32.to_le_bytes()); // Vec<Attribute> length 0
    d
}

/// `AddPluginV1` (discriminator 2).
///
/// Account order, from the generated client: asset(w), collection (writable
/// when present, else the Core program id as a readonly placeholder),
/// payer(w,signer), authority(readonly,signer) or placeholder, system_program,
/// log_wrapper or placeholder.
/// `AddPluginV1` with an explicit `init_authority`, so a test can delegate a
/// plugin's authority to a **third party** instead of leaving it with the
/// owner.
///
/// `PluginAuthority` encoding, from
/// `mpl-core-0.12.1/src/generated/types/plugin_authority.rs`:
/// `None` = 0, `Owner` = 1, `UpdateAuthority` = 2, `Address { address }` = 3.
///
/// This exists to answer one security question: can a marketplace that is
/// granted a plugin authority use it to block a redemption? See the burn
/// probes.
pub fn add_plugin_with_authority(
    svm: &mut LiteSVM,
    payer: &Keypair,
    asset: &Address,
    collection: Option<&Address>,
    authority: &Keypair,
    plugin: Vec<u8>,
    delegate_to: &Address,
) -> Result<(), String> {
    let core = addr(CORE_ID);
    let mut data = vec![2u8];
    data.extend_from_slice(&plugin);
    data.push(1); // Option::Some
    data.push(3); // PluginAuthority::Address
    data.extend_from_slice(delegate_to.as_ref());
    let ix = Instruction {
        program_id: core,
        accounts: vec![
            AccountMeta::new(*asset, false),
            match collection {
                Some(c) => AccountMeta::new(*c, false),
                None => AccountMeta::new_readonly(core, false),
            },
            AccountMeta::new(payer.pubkey(), true),
            AccountMeta::new_readonly(authority.pubkey(), true),
            AccountMeta::new_readonly(addr(SYSTEM_ID), false),
            AccountMeta::new_readonly(core, false),
        ],
        data,
    };
    let extra: Vec<&Keypair> = if authority.pubkey() == payer.pubkey() { vec![] } else { vec![authority] };
    send(svm, &[ix], payer, &extra)
}

pub fn add_plugin(
    svm: &mut LiteSVM,
    payer: &Keypair,
    asset: &Address,
    collection: Option<&Address>,
    authority: &Keypair,
    plugin: Vec<u8>,
) -> Result<(), String> {
    let core = addr(CORE_ID);
    let mut data = vec![2u8];
    data.extend_from_slice(&plugin);
    data.push(0); // init_authority: Option<PluginAuthority>::None

    let ix = Instruction {
        program_id: core,
        accounts: vec![
            AccountMeta::new(*asset, false),
            match collection {
                Some(c) => AccountMeta::new(*c, false),
                None => AccountMeta::new_readonly(core, false),
            },
            AccountMeta::new(payer.pubkey(), true),
            AccountMeta::new_readonly(authority.pubkey(), true),
            AccountMeta::new_readonly(addr(SYSTEM_ID), false),
            AccountMeta::new_readonly(core, false),
        ],
        data,
    };
    let extra: Vec<&Keypair> = if authority.pubkey() == payer.pubkey() {
        vec![]
    } else {
        vec![authority]
    };
    send(svm, &[ix], payer, &extra)
}

/// `UpdatePluginV1` (discriminator 6). Same account shape as AddPluginV1.
pub fn update_plugin(
    svm: &mut LiteSVM,
    payer: &Keypair,
    asset: &Address,
    collection: Option<&Address>,
    authority: &Keypair,
    plugin: Vec<u8>,
) -> Result<(), String> {
    let core = addr(CORE_ID);
    let mut data = vec![6u8];
    data.extend_from_slice(&plugin);

    let ix = Instruction {
        program_id: core,
        accounts: vec![
            AccountMeta::new(*asset, false),
            match collection {
                Some(c) => AccountMeta::new(*c, false),
                None => AccountMeta::new_readonly(core, false),
            },
            AccountMeta::new(payer.pubkey(), true),
            AccountMeta::new_readonly(authority.pubkey(), true),
            AccountMeta::new_readonly(addr(SYSTEM_ID), false),
            AccountMeta::new_readonly(core, false),
        ],
        data,
    };
    let extra: Vec<&Keypair> = if authority.pubkey() == payer.pubkey() {
        vec![]
    } else {
        vec![authority]
    };
    send(svm, &[ix], payer, &extra)
}

/// Raw byte length of a Core asset account.
///
/// The only *observable* proof that plugin data was actually written. A bare
/// `BaseAssetV1` is 1 + 32 + 33 + name + uri + 8; anything beyond that is the
/// plugin header and registry.
pub fn asset_len(svm: &LiteSVM, asset: &Address) -> usize {
    svm.get_account(asset).expect("asset must exist").data.len()
}

/// `Plugin::PermanentTransferDelegate {}` — index 7, empty struct.
/// The dangerous one: a holder of this delegation can move the asset, and the
/// asset is the redemption credential.
pub fn plugin_permanent_transfer_delegate() -> Vec<u8> {
    vec![7u8]
}

/// `Plugin::PermanentBurnDelegate {}` — index 8, empty struct.
/// Burning the asset would destroy the only credential able to redeem.
pub fn plugin_permanent_burn_delegate() -> Vec<u8> {
    vec![8u8]
}

/// `Plugin::PermanentFreezeDelegate { frozen }` — index 5.
pub fn plugin_permanent_freeze_delegate(frozen: bool) -> Vec<u8> {
    vec![5u8, u8::from(frozen)]
}

/// `BaseCollectionV1.update_authority`. Layout: key(1) + update_authority(32).
///
/// Used to prove WHY a permanent delegate can never reach a Phew Run asset:
/// the asset's update authority is the collection, and the collection's
/// update authority is the `config` PDA, for which no external key can sign.
pub fn collection_update_authority(svm: &LiteSVM, collection: &Address) -> Address {
    let a = svm.get_account(collection).expect("collection must exist");
    assert_eq!(a.owner, addr(CORE_ID), "collection must be owned by mpl-core");
    assert!(a.data.len() >= 33, "not a Core collection ({} bytes)", a.data.len());
    let mut b = [0u8; 32];
    b.copy_from_slice(&a.data[1..33]);
    Address::from(b)
}

/// `Plugin::BurnDelegate {}` — variant **2**, an empty, *owner*-managed
/// struct. This is the delegate a marketplace would normally be granted, as
/// distinct from `PermanentBurnDelegate` (variant 8), which is
/// authority-managed.
pub fn plugin_burn_delegate() -> Vec<u8> {
    vec![2u8]
}

/// `RemovePluginV1`, discriminator **4**.
///
/// Read from the pinned crate's own generated client, not from documentation:
/// `mpl-core-0.12.1/src/generated/instructions/remove_plugin_v1.rs:106`
/// gives `discriminator: 4` — **not** 3, which the instruction's position in
/// the enum would suggest. The account list is byte-for-byte the shape
/// `BurnV1` uses: asset(w), collection(w or Core placeholder), payer(w,signer),
/// authority(readonly,signer or placeholder), system_program, log_wrapper.
///
/// `plugin_type` is a `PluginType` discriminant, whose ordering is the same as
/// `Plugin`'s: `BurnDelegate` = 2, `PermanentBurnDelegate` = 8
/// (`generated/types/plugin_type.rs`).
///
/// This exists to answer one question that decides whether Design B's
/// guarantee is real: **can anyone detach the delegate after mint?**
pub fn remove_plugin_ix(
    asset: &Address,
    collection: Option<&Address>,
    payer: &Address,
    authority: Option<&Address>,
    plugin_type: u8,
) -> Instruction {
    plugin_admin_ix(4, asset, collection, payer, authority, plugin_type)
}

/// `RevokePluginAuthorityV1`, discriminator **10**
/// (`revoke_plugin_authority_v1.rs:106`). Same account shape.
pub fn revoke_plugin_authority_ix(
    asset: &Address,
    collection: Option<&Address>,
    payer: &Address,
    authority: Option<&Address>,
    plugin_type: u8,
) -> Instruction {
    plugin_admin_ix(10, asset, collection, payer, authority, plugin_type)
}

fn plugin_admin_ix(
    discriminator: u8,
    asset: &Address,
    collection: Option<&Address>,
    payer: &Address,
    authority: Option<&Address>,
    plugin_type: u8,
) -> Instruction {
    let core = addr(CORE_ID);
    Instruction {
        program_id: core,
        accounts: vec![
            AccountMeta::new(*asset, false),
            match collection {
                Some(c) => AccountMeta::new(*c, false),
                None => AccountMeta::new_readonly(core, false),
            },
            AccountMeta::new(*payer, true),
            match authority {
                Some(a) => AccountMeta::new_readonly(*a, true),
                None => AccountMeta::new_readonly(core, false),
            },
            AccountMeta::new_readonly(addr(SYSTEM_ID), false),
            AccountMeta::new_readonly(core, false),
        ],
        data: vec![discriminator, plugin_type],
    }
}

/// Lamports held by an account, or `None` if it does not exist.
///
/// Needed because a burned Core asset account is **not** closed, so "did the
/// rent come back?" is a measurement, not an assumption.
pub fn account_lamports(svm: &LiteSVM, a: &Address) -> Option<u64> {
    svm.get_account(a).map(|acc| acc.lamports)
}

/// The full account picture after a destructive operation: existence, length,
/// lamports, owner, and how many bytes are non-zero.
pub fn account_shape(svm: &LiteSVM, a: &Address) -> String {
    match svm.get_account(a) {
        None => "ABSENT".to_string(),
        Some(acc) => format!(
            "len={} lamports={} owner={} nonzero={}",
            acc.data.len(),
            acc.lamports,
            acc.owner,
            acc.data.iter().filter(|b| **b != 0).count()
        ),
    }
}
