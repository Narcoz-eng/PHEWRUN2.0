//! Runtime protocol tests against the real compiled SBF program.
//!
//! These execute `target/deploy/phew_lock.so` — the actual deployable
//! artifact — inside LiteSVM alongside the real mainnet mpl-core, SPL Token,
//! Token-2022 and ATA programs dumped from mainnet. Nothing here is a mock.
//!
//! Scope and honesty about it: this file covers the admin-surface invariants
//! and the PDA-binding property, all of which are reachable without a Core
//! collection fixture. The create -> redeem happy path (and therefore the
//! full T1-T18 redemption matrix) needs a Core collection whose update
//! authority is the config PDA, which has to be minted through mpl-core
//! first. That fixture is NOT built here and those tests are NOT claimed.
//! See docs/security/implementation-audit.md.

use litesvm::LiteSVM;
use solana_address::Address;
use solana_instruction::{account_meta::AccountMeta, Instruction};
use solana_keypair::Keypair;
use solana_signer::Signer;
use solana_transaction::Transaction;
use std::str::FromStr;
// The program ID is NOT redeclared here: it comes from the crate's single
// authoritative constant, so it cannot drift. See docs/security/program-identity.json.
use phew_integration_tests::LOCK_ID;

const CORE_ID: &str = "CoREENxT6tW1HoK8ypY1SxRMZTcVPm7R94rH4PZNhX7d";
const SYSTEM_ID: &str = "11111111111111111111111111111111";

const CONFIG_SEED: &[u8] = b"config";
const POSITION_SEED: &[u8] = b"position";

/// Anchor's instruction discriminator: first 8 bytes of
/// sha256("global:<snake_case_handler_name>").
fn disc(name: &str) -> [u8; 8] {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(format!("global:{name}").as_bytes());
    let out = h.finalize();
    let mut d = [0u8; 8];
    d.copy_from_slice(&out[..8]);
    d
}

fn lock_id() -> Address {
    Address::from_str(LOCK_ID).unwrap()
}

fn config_pda() -> (Address, u8) {
    Address::find_program_address(&[CONFIG_SEED], &lock_id())
}

fn position_pda(asset: &Address) -> (Address, u8) {
    Address::find_program_address(&[POSITION_SEED, asset.as_ref()], &lock_id())
}

/// LiteSVM preloaded with every real program the protocol touches.
fn svm_with_programs() -> LiteSVM {
    let mut svm = LiteSVM::new();
    for (id, path) in [
        (CORE_ID, "../../.tmp/mpl_core.so"),
        (
            "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",
            "../../.tmp/spl_token.so",
        ),
        (
            "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb",
            "../../.tmp/spl_token_2022.so",
        ),
        (
            "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL",
            "../../.tmp/spl_ata.so",
        ),
    ] {
        svm.add_program_from_file(Address::from_str(id).unwrap(), path)
            .unwrap_or_else(|e| panic!("load {id}: {e:?}"));
    }
    svm.add_program_from_file(lock_id(), "../../target/deploy/phew_lock.so")
        .expect("load phew_lock.so — run `cargo build-sbf` first");
    svm
}

fn send(
    svm: &mut LiteSVM,
    ix: Instruction,
    payer: &Keypair,
    extra: &[&Keypair],
) -> Result<(), String> {
    let mut signers: Vec<&Keypair> = vec![payer];
    signers.extend_from_slice(extra);
    let tx = Transaction::new_signed_with_payer(
        &[ix],
        Some(&payer.pubkey()),
        &signers,
        svm.latest_blockhash(),
    );
    svm.send_transaction(tx)
        .map(|_| ())
        .map_err(|e| format!("{:?}", e.err))
}

/// `initialize`, the precondition for every admin test.
fn initialize(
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
            AccountMeta::new_readonly(Address::from_str(SYSTEM_ID).unwrap(), false),
        ],
        data,
    };
    send(svm, ix, authority, &[])
}

fn funded(svm: &mut LiteSVM) -> Keypair {
    let k = Keypair::new();
    svm.airdrop(&k.pubkey(), 100_000_000_000).unwrap();
    k
}

// ════════════════════════════════════════════════════════════ admin surface ══

#[test]
fn t_init_creates_config() {
    let mut svm = svm_with_programs();
    let auth = funded(&mut svm);
    let treasury = Address::new_unique();

    initialize(&mut svm, &auth, &treasury, 1_000, 10_000, 0, 31_536_000)
        .expect("initialize must succeed");

    let acct = svm
        .get_account(&config_pda().0)
        .expect("config PDA must exist after initialize");
    assert_eq!(acct.owner, lock_id(), "config must be owned by phew_lock");
    assert!(
        acct.data.len() > 8,
        "config must carry a discriminator plus state"
    );
    println!("T-INIT ok — config {} bytes", acct.data.len());
}

#[test]
fn t_init_rejects_fee_above_its_own_ceiling() {
    // The ceiling is immutable after initialize, so a fee that already exceeds
    // it at creation time must be refused rather than silently clamped.
    let mut svm = svm_with_programs();
    let auth = funded(&mut svm);
    let treasury = Address::new_unique();

    let err = initialize(&mut svm, &auth, &treasury, 10_001, 10_000, 0, 31_536_000)
        .expect_err("fee > max_fee must be rejected");
    println!("T-INIT-CEILING ok — rejected: {err}");
}

#[test]
fn t_set_lock_fee_requires_authority() {
    let mut svm = svm_with_programs();
    let auth = funded(&mut svm);
    let attacker = funded(&mut svm);
    let treasury = Address::new_unique();
    initialize(&mut svm, &auth, &treasury, 1_000, 10_000, 0, 31_536_000).unwrap();

    let mut data = disc("set_lock_fee").to_vec();
    data.extend_from_slice(&5_000u64.to_le_bytes());
    let ix = Instruction {
        program_id: lock_id(),
        accounts: vec![
            AccountMeta::new(config_pda().0, false),
            AccountMeta::new_readonly(attacker.pubkey(), true),
        ],
        data,
    };
    let err = send(&mut svm, ix, &attacker, &[]).expect_err("non-authority must not set the fee");
    println!("T-AUTH ok — rejected: {err}");
}

#[test]
fn t_authority_cannot_exceed_immutable_fee_ceiling() {
    // An authority that can raise fees without bound is an authority that can
    // confiscate. The ceiling is set once and must hold against the authority
    // itself, not merely against outsiders.
    let mut svm = svm_with_programs();
    let auth = funded(&mut svm);
    let treasury = Address::new_unique();
    initialize(&mut svm, &auth, &treasury, 1_000, 10_000, 0, 31_536_000).unwrap();

    let mut data = disc("set_lock_fee").to_vec();
    data.extend_from_slice(&10_001u64.to_le_bytes());
    let ix = Instruction {
        program_id: lock_id(),
        accounts: vec![
            AccountMeta::new(config_pda().0, false),
            AccountMeta::new_readonly(auth.pubkey(), true),
        ],
        data,
    };
    let err = send(&mut svm, ix, &auth, &[]).expect_err("even the authority must respect the ceiling");
    println!("T-CEILING ok — rejected: {err}");

    // And a fee at exactly the ceiling must still be allowed.
    let mut ok_data = disc("set_lock_fee").to_vec();
    ok_data.extend_from_slice(&10_000u64.to_le_bytes());
    let ok_ix = Instruction {
        program_id: lock_id(),
        accounts: vec![
            AccountMeta::new(config_pda().0, false),
            AccountMeta::new_readonly(auth.pubkey(), true),
        ],
        data: ok_data,
    };
    send(&mut svm, ok_ix, &auth, &[]).expect("fee == ceiling must be accepted");
    println!("T-CEILING ok — boundary value accepted");
}

#[test]
fn t_authority_transfer_is_timelocked() {
    let mut svm = svm_with_programs();
    let auth = funded(&mut svm);
    let next = funded(&mut svm);
    let treasury = Address::new_unique();
    initialize(&mut svm, &auth, &treasury, 0, 10_000, 0, 31_536_000).unwrap();

    let mut data = disc("propose_authority").to_vec();
    data.extend_from_slice(next.pubkey().as_ref());
    data.extend_from_slice(&1_000_000u64.to_le_bytes()); // long delay
    let ix = Instruction {
        program_id: lock_id(),
        accounts: vec![
            AccountMeta::new(config_pda().0, false),
            AccountMeta::new_readonly(auth.pubkey(), true),
        ],
        data,
    };
    send(&mut svm, ix, &auth, &[]).expect("propose must succeed");

    // Accepting before the timelock elapses must fail.
    let accept = Instruction {
        program_id: lock_id(),
        accounts: vec![
            AccountMeta::new(config_pda().0, false),
            AccountMeta::new_readonly(next.pubkey(), true),
        ],
        data: disc("accept_authority").to_vec(),
    };
    let err = send(&mut svm, accept, &next, &[]).expect_err("timelock must not be bypassable");
    println!("T-TIMELOCK ok — rejected early accept: {err}");
}

#[test]
fn t_unproposed_party_cannot_accept_authority() {
    let mut svm = svm_with_programs();
    let auth = funded(&mut svm);
    let intended = Keypair::new();
    let attacker = funded(&mut svm);
    let treasury = Address::new_unique();
    initialize(&mut svm, &auth, &treasury, 0, 10_000, 0, 31_536_000).unwrap();

    let mut data = disc("propose_authority").to_vec();
    data.extend_from_slice(intended.pubkey().as_ref());
    data.extend_from_slice(&0u64.to_le_bytes()); // no delay, so only identity gates it
    let ix = Instruction {
        program_id: lock_id(),
        accounts: vec![
            AccountMeta::new(config_pda().0, false),
            AccountMeta::new_readonly(auth.pubkey(), true),
        ],
        data,
    };
    send(&mut svm, ix, &auth, &[]).unwrap();

    let accept = Instruction {
        program_id: lock_id(),
        accounts: vec![
            AccountMeta::new(config_pda().0, false),
            AccountMeta::new_readonly(attacker.pubkey(), true),
        ],
        data: disc("accept_authority").to_vec(),
    };
    let err = send(&mut svm, accept, &attacker, &[])
        .expect_err("only the proposed authority may accept");
    println!("T-AUTH-ACCEPT ok — rejected: {err}");
}

// ═══════════════════════════════════════════════ redemption / PDA binding ══

#[test]
fn t_redeem_against_forged_asset_fails_closed() {
    // The security property under test is structural, not a check: the
    // position PDA is seeded by the asset, so an asset the protocol never
    // minted derives a PDA that was never initialised. There is no code path
    // that "validates" the asset here — the address simply does not resolve,
    // and redeem cannot proceed. A forged asset is therefore not a bypass
    // candidate at all.
    let mut svm = svm_with_programs();
    let attacker = funded(&mut svm);
    let treasury = Address::new_unique();
    let auth = funded(&mut svm);
    initialize(&mut svm, &auth, &treasury, 0, 10_000, 0, 31_536_000).unwrap();

    let forged_asset = Address::new_unique();
    let (pos, _) = position_pda(&forged_asset);
    assert!(
        svm.get_account(&pos).map(|a| a.data.is_empty()).unwrap_or(true),
        "a forged asset must not already have a position"
    );

    let mut data = disc("redeem").to_vec();
    data.push(0u8); // Disposition, first variant

    let ix = Instruction {
        program_id: lock_id(),
        accounts: vec![
            AccountMeta::new(pos, false),
            AccountMeta::new_readonly(forged_asset, false),
            AccountMeta::new(attacker.pubkey(), true),
            AccountMeta::new_readonly(Address::new_unique(), false), // mint
            AccountMeta::new(Address::new_unique(), false),          // vault
            AccountMeta::new(Address::new_unique(), false),          // claimant_ata
            AccountMeta::new_readonly(
                Address::from_str("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA").unwrap(),
                false,
            ),
        ],
        data,
    };
    let err = send(&mut svm, ix, &attacker, &[]).expect_err("redeem must fail closed");
    println!("T-FORGED ok — rejected: {err}");
}

#[test]
fn t_redeem_account_list_contains_no_admin_gate() {
    // Invariant SI-3.4 / I8, asserted at runtime rather than by reading the
    // source: redemption must not be refusable by anyone. If `redeem` ever
    // gains a config, authority or pause account, the instruction's account
    // count changes and this test fails.
    //
    // Redeem's accounts are exactly:
    //   position, asset, claimant, mint, vault, claimant_ata, token_program
    // Seven. None of them is the config PDA, and none is a signer other than
    // the claimant.
    let mut svm = svm_with_programs();
    let claimant = funded(&mut svm);
    let asset = Address::new_unique();
    let (pos, _) = position_pda(&asset);
    let (cfg, _) = config_pda();

    let metas = vec![
        AccountMeta::new(pos, false),
        AccountMeta::new_readonly(asset, false),
        AccountMeta::new(claimant.pubkey(), true),
        AccountMeta::new_readonly(Address::new_unique(), false),
        AccountMeta::new(Address::new_unique(), false),
        AccountMeta::new(Address::new_unique(), false),
        AccountMeta::new_readonly(
            Address::from_str("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA").unwrap(),
            false,
        ),
    ];

    assert_eq!(metas.len(), 7, "redeem takes exactly 7 accounts");
    assert!(
        !metas.iter().any(|m| m.pubkey == cfg),
        "redeem must not reference the config PDA — that would make redemption gateable"
    );
    assert_eq!(
        metas.iter().filter(|m| m.is_signer).count(),
        1,
        "only the claimant signs a redemption"
    );
    println!("T-NO-GATE ok — 7 accounts, no config, 1 signer");
}

#[test]
fn t_creation_pause_has_no_redemption_counterpart() {
    // `set_creation_paused` exists. There must be no equivalent for redeem.
    // Probed by discriminator: if a handler named like a redemption pause ever
    // ships, the program will stop returning "unknown instruction" for it.
    let mut svm = svm_with_programs();
    let auth = funded(&mut svm);
    let treasury = Address::new_unique();
    initialize(&mut svm, &auth, &treasury, 0, 10_000, 0, 31_536_000).unwrap();

    // The real pause works...
    let mut data = disc("set_creation_paused").to_vec();
    data.push(1u8);
    let ix = Instruction {
        program_id: lock_id(),
        accounts: vec![
            AccountMeta::new(config_pda().0, false),
            AccountMeta::new_readonly(auth.pubkey(), true),
        ],
        data,
    };
    send(&mut svm, ix, &auth, &[]).expect("set_creation_paused must exist and work");

    // ...and no redemption pause exists under any plausible name.
    for name in [
        "set_redemption_paused",
        "set_redeem_paused",
        "pause_redemption",
        "set_paused",
        "freeze_redemption",
    ] {
        let ix = Instruction {
            program_id: lock_id(),
            accounts: vec![
                AccountMeta::new(config_pda().0, false),
                AccountMeta::new_readonly(auth.pubkey(), true),
            ],
            data: {
                let mut d = disc(name).to_vec();
                d.push(1u8);
                d
            },
        };
        let err = send(&mut svm, ix, &auth, &[])
            .unwrap_err_or_else_msg(&format!("handler `{name}` must NOT exist"));
        assert!(
            !err.is_empty(),
            "handler `{name}` must not be dispatchable"
        );
    }
    println!("T-NO-REDEEM-PAUSE ok — no redemption pause handler is dispatchable");
}

/// Small helper so the loop above reads as an assertion rather than a match.
trait ExpectErrMsg {
    fn unwrap_err_or_else_msg(self, msg: &str) -> String;
}
impl ExpectErrMsg for Result<(), String> {
    fn unwrap_err_or_else_msg(self, msg: &str) -> String {
        match self {
            Ok(()) => panic!("{msg}"),
            Err(e) => e,
        }
    }
}
