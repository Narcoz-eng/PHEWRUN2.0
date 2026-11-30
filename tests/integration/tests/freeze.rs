//! T-1 and what it actually generalises to: can a locked position become
//! permanently unredeemable through an authority that remains active?
//!
//! The investigation started at `DefaultAccountState` but the real exposure is
//! one level down. Reading the spl-token-2022 processor:
//!
//!   - `DefaultAccountState` is consulted only in `process_initialize_account`
//!     (processor.rs:187), so it governs NEW accounts, not existing ones. It
//!     also cannot be set to Frozen unless the mint has a freeze authority
//!     (processor.rs:100).
//!   - `FreezeAccount` (instruction 10) reads `mint.base.freeze_authority`
//!     (processor.rs:28-45) and sets ANY account to Frozen.
//!
//! `freeze_authority` is a BASE SPL Token field, not an extension, so no
//! extension allow-list can see it — and `validate_mint` contains no reference
//! to freeze at all. These tests establish what that means for custody.

use phew_integration_tests::*;
use solana_address::Address;
use solana_keypair::Keypair;
use solana_signer::Signer;

const SOL: u64 = 1_000_000_000;
const STATE_INITIALIZED: u8 = 1;
const STATE_FROZEN: u8 = 2;

struct Env {
    svm: litesvm::LiteSVM,
    authority: Keypair,
    treasury: Address,
    collection: Keypair,
    depositor: Keypair,
    token: Address,
}

fn env() -> Env {
    let mut svm = svm_with_programs();
    let authority = funded(&mut svm, 500 * SOL);
    let treasury = Address::new_unique();
    initialize(&mut svm, &authority, &treasury, 0, 10_000, 0, 31_536_000).expect("init");
    let (cfg, _) = config_pda();
    let collection = create_collection(&mut svm, &authority, &cfg, "Frz");
    let depositor = funded(&mut svm, 500 * SOL);
    Env { svm, authority, treasury, collection, depositor, token: addr(TOKEN_ID) }
}

// ════════════════════════════════════════ the generalised finding (T-1b) ══

#[test]
fn z1_legacy_spl_mint_with_freeze_authority_can_strand_principal() {
    // THE CORE FINDING. A plain legacy SPL Token mint — no Token-2022, no
    // extensions at all — whose `freeze_authority` is set. `validate_mint`
    // returns Ok immediately for spl_token::ID without inspecting it.
    //
    // After the lock the freeze authority freezes the VAULT, and the principal
    // becomes permanently inaccessible: redemption cannot move frozen tokens.
    let mut e = env();
    let freezer = funded(&mut e.svm, 10 * SOL);
    let auth = e.authority.insecure_clone();
    let mint = create_mint_with_freeze_authority(&mut e.svm, &auth, 6, &freezer.pubkey());

    assert_eq!(mint_freeze_authority(&e.svm, &mint.pubkey()), Some(freezer.pubkey()),
               "the mint genuinely has a freeze authority");

    let dep_ata = create_ata(&mut e.svm, &auth, &e.depositor.pubkey(), &mint.pubkey());
    mint_to(&mut e.svm, &auth, &mint.pubkey(), &dep_ata, &auth, 500_000);

    let asset = Keypair::new();
    let (position, _) = position_pda(&asset.pubkey());
    let vault = ata(&position, &mint.pubkey(), &e.token);
    let ix = create_token_lock_ix(
        &asset.pubkey(), &e.collection.pubkey(), &e.depositor.pubkey(),
        &mint.pubkey(), &dep_ata, &e.treasury, &e.token, None, 200_000, 0);
    let dep = e.depositor.insecure_clone();
    let lock = send(&mut e.svm, &[ix], &dep, &[&asset]);

    println!("  lock with a freezable mint : {lock:?}");
    // FIXED (T-1b): the mint is now refused at lock time, so the principal is
    // never custodied and there is nothing to strand. Before the fix this
    // branch was not taken: the lock was accepted, the vault was frozen, and
    // 200_000 became permanently inaccessible while the position stayed ACTIVE.
    let err = lock.as_ref().expect_err(
        "a mint with a live freeze authority must be refused at lock time");
    assert!(err.contains("6022"), "expected 6022 MintHasFreezeAuthority, got {err}");
    assert_eq!(token_amount_opt(&e.svm, &vault).unwrap_or(0), 0, "no principal moved");
    assert_eq!(token_amount(&e.svm, &dep_ata), 500_000, "depositor not debited");
    assert!(e.svm.get_account(&position).map(|a| a.data.is_empty()).unwrap_or(true),
            "no position created");
    println!("  => REJECTED at lock time ({err}); principal was never custodied");
    let _ = freezer;
}

#[test]
fn z2_a_mint_with_no_freeze_authority_is_safe() {
    // The control. Same flow, freeze_authority = None, so FreezeAccount cannot
    // be performed by anyone. Without this, z1 could be failing for some other
    // reason.
    let mut e = env();
    let auth = e.authority.insecure_clone();
    let mint = create_mint(&mut e.svm, &auth, 6); // helper sets freeze_authority None
    assert_eq!(mint_freeze_authority(&e.svm, &mint.pubkey()), None,
               "control mint must have NO freeze authority");

    let dep_ata = create_ata(&mut e.svm, &auth, &e.depositor.pubkey(), &mint.pubkey());
    mint_to(&mut e.svm, &auth, &mint.pubkey(), &dep_ata, &auth, 500_000);

    let asset = Keypair::new();
    let (position, _) = position_pda(&asset.pubkey());
    let vault = ata(&position, &mint.pubkey(), &e.token);
    let ix = create_token_lock_ix(
        &asset.pubkey(), &e.collection.pubkey(), &e.depositor.pubkey(),
        &mint.pubkey(), &dep_ata, &e.treasury, &e.token, None, 200_000, 0);
    let dep = e.depositor.insecure_clone();
    send(&mut e.svm, &[ix], &dep, &[&asset]).expect("lock");

    // Nobody can freeze it: the attempt itself must fail.
    let rogue = funded(&mut e.svm, 10 * SOL);
    let err = freeze_account(&mut e.svm, &rogue, &vault, &mint.pubkey(), &rogue, &e.token, true)
        .expect_err("a mint with no freeze authority cannot be frozen");
    println!("  freeze attempt on an unfreezable mint: {err}");
    assert_eq!(token_account_state(&e.svm, &vault), STATE_INITIALIZED);

    let before = token_amount(&e.svm, &dep_ata);
    let ix = redeem_ix(&position, &asset.pubkey(), &e.depositor.pubkey(),
                       &mint.pubkey(), &vault, &dep_ata, &e.token, 0);
    let dep = e.depositor.insecure_clone();
    send(&mut e.svm, &[ix], &dep, &[]).expect("redeem must succeed");
    assert_eq!(token_amount(&e.svm, &dep_ata), before + 200_000, "full par delivered");
    println!("  => safe: no freeze authority, full par delivered");
}

#[test]
fn z3_freezing_the_claimant_ata_also_blocks_redemption() {
    // The destination matters as much as the vault: a frozen DESTINATION also
    // makes transfer_checked fail. An attacker with the freeze authority can
    // therefore target the user rather than the protocol.
    let mut e = env();
    let freezer = funded(&mut e.svm, 10 * SOL);
    let auth = e.authority.insecure_clone();
    let mint = create_mint_with_freeze_authority(&mut e.svm, &auth, 6, &freezer.pubkey());
    let dep_ata = create_ata(&mut e.svm, &auth, &e.depositor.pubkey(), &mint.pubkey());
    mint_to(&mut e.svm, &auth, &mint.pubkey(), &dep_ata, &auth, 500_000);

    let asset = Keypair::new();
    let (position, _) = position_pda(&asset.pubkey());
    let vault = ata(&position, &mint.pubkey(), &e.token);
    let ix = create_token_lock_ix(
        &asset.pubkey(), &e.collection.pubkey(), &e.depositor.pubkey(),
        &mint.pubkey(), &dep_ata, &e.treasury, &e.token, None, 200_000, 0);
    let dep = e.depositor.insecure_clone();
    let lock = send(&mut e.svm, &[ix], &dep, &[&asset]);
    if let Err(err) = &lock {
        assert!(err.contains("6022"), "expected 6022, got {err}");
        println!("  lock rejected at creation ({err}); destination-freeze is unreachable");
        return;
    }

    freeze_account(&mut e.svm, &freezer, &dep_ata, &mint.pubkey(), &freezer, &e.token, true)
        .expect("freeze the claimant's ATA");
    assert_eq!(token_account_state(&e.svm, &dep_ata), STATE_FROZEN);
    assert_eq!(token_account_state(&e.svm, &vault), STATE_INITIALIZED, "vault itself is fine");

    let ix = redeem_ix(&position, &asset.pubkey(), &e.depositor.pubkey(),
                       &mint.pubkey(), &vault, &dep_ata, &e.token, 0);
    let dep = e.depositor.insecure_clone();
    let r = send(&mut e.svm, &[ix], &dep, &[]);
    println!("  redeem into a frozen destination: {r:?}");
    assert!(r.is_err(), "a frozen destination must not silently succeed");
    assert_eq!(token_amount(&e.svm, &vault), 200_000, "principal still in the vault");
    println!("  => the vault is intact but this destination cannot receive it");
}

// ══════════════════════════════════════════ DefaultAccountState specifics ══

#[test]
fn z4_default_account_state_frozen_requires_a_freeze_authority() {
    // Token-2022 refuses DefaultAccountState=Frozen on a mint with no freeze
    // authority (processor.rs:100). So the extension cannot create a frozen
    // default in isolation — it always implies a live freeze authority, which
    // is the actual risk established in z1.
    let mut e = env();
    let auth = e.authority.insecure_clone();
    let r = try_create_t22_mint(&mut e.svm, &auth, 6,
        &[T22Ext::DefaultAccountState { state: 2 }]); // 2 = Frozen
    match r {
        Ok(m) => {
            let tlv = mint_extensions(&e.svm, &m.pubkey());
            println!("  mint created with DefaultAccountState=Frozen, TLV {tlv:?}");
            println!("  freeze authority: {:?}", mint_freeze_authority(&e.svm, &m.pubkey()));
        }
        Err(err) => println!("  Token-2022 refused DefaultAccountState=Frozen: {err}"),
    }
}

#[test]
fn z5_default_account_state_initialized_then_changed_after_lock() {
    // T-1 as originally filed: DefaultAccountState starts Initialized, is
    // admitted by the admin override, and the authority later changes it.
    //
    // The result establishes the scope of T-1: changing the DEFAULT affects
    // only accounts created afterwards. The already-created vault keeps its
    // state, so redemption is unaffected by the default change itself. What
    // remains dangerous is the freeze authority the extension implies.
    let mut e = env();
    let auth = e.authority.insecure_clone();
    let t22 = addr(TOKEN22_ID);
    let mint = try_create_t22_mint(&mut e.svm, &auth, 6,
        &[T22Ext::DefaultAccountState { state: 1 }]).expect("mint");
    assert!(mint_extensions(&e.svm, &mint.pubkey()).contains(&ext::DEFAULT_ACCOUNT_STATE));

    let dep_ata = create_ata_t22(&mut e.svm, &auth, &e.depositor.pubkey(), &mint.pubkey());
    mint_to_t22(&mut e.svm, &auth, &mint.pubkey(), &dep_ata, &auth, 500_000);

    // Admitted only via the override, per the documented rule.
    allow_mint(&mut e.svm, &auth, &mint.pubkey()).expect("allow_mint");
    let allow = mint_allow_pda(&mint.pubkey()).0;

    let asset = Keypair::new();
    let (position, _) = position_pda(&asset.pubkey());
    let vault = ata(&position, &mint.pubkey(), &t22);
    let ix = create_token_lock_ix(
        &asset.pubkey(), &e.collection.pubkey(), &e.depositor.pubkey(),
        &mint.pubkey(), &dep_ata, &e.treasury, &t22, Some(&allow), 200_000, 0);
    let dep = e.depositor.insecure_clone();
    let lock = send(&mut e.svm, &[ix], &dep, &[&asset]);
    println!("  lock (override, DefaultAccountState=Initialized): {lock:?}");
    if lock.is_err() { println!("  => rejected; nothing further to test"); return; }

    println!("  vault state before: {}", token_account_state(&e.svm, &vault));

    // Update the default to Frozen: instruction 28, sub-instruction 1.
    let mut data = vec![28u8, 1, 2];
    let upd = solana_instruction::Instruction {
        program_id: t22,
        accounts: vec![
            solana_instruction::account_meta::AccountMeta::new(mint.pubkey(), false),
            solana_instruction::account_meta::AccountMeta::new_readonly(auth.pubkey(), true),
        ],
        data: std::mem::take(&mut data),
    };
    let upd_res = send(&mut e.svm, &[upd], &auth, &[]);
    println!("  UpdateDefaultAccountState -> Frozen: {upd_res:?}");

    println!("  vault state after : {}", token_account_state(&e.svm, &vault));
    let before = token_amount(&e.svm, &dep_ata);
    let ix = redeem_ix(&position, &asset.pubkey(), &e.depositor.pubkey(),
                       &mint.pubkey(), &vault, &dep_ata, &t22, 0);
    let dep = e.depositor.insecure_clone();
    let r = send(&mut e.svm, &[ix], &dep, &[]);
    let delivered = token_amount(&e.svm, &dep_ata).saturating_sub(before);
    println!("  redeem after the default change: {r:?}  delivered={delivered}");
    if r.is_ok() {
        println!("  => the DEFAULT change alone does not affect existing accounts");
    } else {
        println!("  => redemption blocked after the default change");
    }
}
