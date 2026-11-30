//! Adversarial matrix against the real compiled program.
//!
//! Every case records vault and claimant balances plus position status before
//! and after the attempt, so "it was rejected" is always backed by "and
//! nothing moved". A rejection that silently moved funds would pass a
//! naive expect_err; these do not.

use phew_integration_tests::*;
use solana_address::Address;
use solana_instruction::{account_meta::AccountMeta, Instruction};
use solana_keypair::Keypair;
use solana_signer::Signer;

const SOL: u64 = 1_000_000_000;

struct Env {
    svm: litesvm::LiteSVM,
    authority: Keypair,
    treasury: Address,
    collection: Keypair,
    mint: Keypair,
    depositor: Keypair,
    depositor_ata: Address,
    token: Address,
}

fn env(tokens: u64) -> Env {
    let mut svm = svm_with_programs();
    let authority = funded(&mut svm, 100 * SOL);
    let treasury = Address::new_unique();
    let token = addr(TOKEN_ID);
    initialize(&mut svm, &authority, &treasury, 0, 10_000, 0, 31_536_000).expect("init");
    let (cfg, _) = config_pda();
    let collection = create_collection(&mut svm, &authority, &cfg, "Adv");
    let mint = create_mint(&mut svm, &authority, 6);
    let depositor = funded(&mut svm, 100 * SOL);
    let depositor_ata = create_ata(&mut svm, &authority, &depositor.pubkey(), &mint.pubkey());
    mint_to(&mut svm, &authority, &mint.pubkey(), &depositor_ata, &authority, tokens);
    Env { svm, authority, treasury, collection, mint, depositor, depositor_ata, token }
}

/// Create a lock and return (asset, position, vault).
fn lock(e: &mut Env, amount: u64, seconds: i64) -> (Keypair, Address, Address) {
    let asset = Keypair::new();
    let (position, _) = position_pda(&asset.pubkey());
    let vault = ata(&position, &e.mint.pubkey(), &e.token);
    let ix = create_token_lock_ix(
        &asset.pubkey(), &e.collection.pubkey(), &e.depositor.pubkey(),
        &e.mint.pubkey(), &e.depositor_ata, &e.treasury, &e.token, None,
        amount, seconds,
    );
    let dep = e.depositor.insecure_clone();
    send(&mut e.svm, &[ix], &dep, &[&asset]).expect("create lock");
    (asset, position, vault)
}

/// Snapshot of everything a redemption could illegitimately change.
#[derive(Debug, PartialEq, Eq)]
struct Snap {
    vault: Option<u64>,
    claimant: Option<u64>,
    status: Option<u8>,
    unlock_ts: Option<i64>,
}

fn snap(e: &Env, vault: &Address, claimant_ata: &Address, position: &Address) -> Snap {
    let p = e.svm.get_account(position).filter(|a| a.data.len() > 230);
    Snap {
        vault: token_amount_opt(&e.svm, vault),
        claimant: token_amount_opt(&e.svm, claimant_ata),
        status: p.as_ref().map(|_| read_position(&e.svm, position).stored_status),
        unlock_ts: p.as_ref().map(|_| read_position(&e.svm, position).unlock_ts),
    }
}

/// Assert an attempt was rejected AND that it changed nothing.
fn rejected_and_inert(
    label: &str,
    e: &mut Env,
    ix: Instruction,
    signer: &Keypair,
    vault: &Address,
    claimant_ata: &Address,
    position: &Address,
) -> String {
    let before = snap(e, vault, claimant_ata, position);
    let err = send(&mut e.svm, &[ix], signer, &[])
        .expect_err(&format!("{label}: must be rejected"));
    let after = snap(e, vault, claimant_ata, position);
    assert_eq!(before, after, "{label}: state changed despite rejection");
    println!("  {label:<46} REJECTED {err}  | state unchanged {before:?}");
    err
}

// ═════════════════════════════════════════════════════ asset / PDA binding ══

#[test]
fn a1_fake_core_asset_fails_closed() {
    // An account that is not a Core asset at all. Its derived position PDA was
    // never initialised, so there is nothing to redeem against.
    let mut e = env(1_000_000);
    let fake = Address::new_unique();
    let (position, _) = position_pda(&fake);
    let vault = ata(&position, &e.mint.pubkey(), &e.token);
    let claimant = funded(&mut e.svm, 10 * SOL);
    let c_ata = create_ata(&mut e.svm, &e.authority.insecure_clone(), &claimant.pubkey(), &e.mint.pubkey());

    let ix = redeem_ix(&position, &fake, &claimant.pubkey(), &e.mint.pubkey(), &vault, &c_ata, &e.token, 0);
    let err = rejected_and_inert("A1 fake Core asset", &mut e, ix, &claimant, &vault, &c_ata, &position);
    assert!(err.contains("3012"), "expected AccountNotInitialized, got {err}");
}

#[test]
fn a2_wrong_collection_is_unreachable_by_construction() {
    // Two real collections, two real locked positions. Redeeming position A
    // while presenting asset B cannot reach the WrongCollection check (6001):
    // the position PDA is seeded by the asset, so the account simply does not
    // match the seeds and Anchor rejects first.
    //
    // This is recorded as "unreachable", not "passing". 6001 is defence in
    // depth behind a structural binding, exactly as the source comment claims.
    let mut e = env(1_000_000);
    let (asset_a, _pos_a_unused, vault_a) = lock(&mut e, 200_000, 0);
    let (_, pos_a, _) = (0, _pos_a_unused, 0);

    let (cfg, _) = config_pda();
    let coll_b = create_collection(&mut e.svm, &e.authority.insecure_clone(), &cfg, "Other");
    let asset_b = Keypair::new();
    let (pos_b, _) = position_pda(&asset_b.pubkey());
    let ix = create_token_lock_ix(
        &asset_b.pubkey(), &coll_b.pubkey(), &e.depositor.pubkey(),
        &e.mint.pubkey(), &e.depositor_ata, &e.treasury, &e.token, None, 100_000, 0,
    );
    let dep = e.depositor.insecure_clone();
    send(&mut e.svm, &[ix], &dep, &[&asset_b]).expect("second lock in a different collection");

    let pa = read_position(&e.svm, &pos_a);
    let pb = read_position(&e.svm, &pos_b);
    assert_ne!(pa.collection, pb.collection, "two distinct collections");

    // Present position A with asset B.
    let ix = redeem_ix(&pos_a, &asset_b.pubkey(), &e.depositor.pubkey(),
                       &e.mint.pubkey(), &vault_a, &e.depositor_ata, &e.token, 0);
    let dep = e.depositor.insecure_clone();
    let d_ata = e.depositor_ata;
    let err = rejected_and_inert("A2 wrong collection (asset/position mismatch)",
                                 &mut e, ix, &dep, &vault_a, &d_ata, &pos_a);
    assert!(err.contains("2006"), "expected ConstraintSeeds, got {err}");
    let _ = asset_a;
}

#[test]
fn a4_wrong_position_pda_rejected() {
    let mut e = env(1_000_000);
    let (asset_a, _pos_a, vault_a) = lock(&mut e, 200_000, 0);
    let (_asset_b, pos_b, _vault_b) = lock(&mut e, 100_000, 0);

    // Present asset A with position B's account.
    let ix = redeem_ix(&pos_b, &asset_a.pubkey(), &e.depositor.pubkey(),
                       &e.mint.pubkey(), &vault_a, &e.depositor_ata, &e.token, 0);
    let dep = e.depositor.insecure_clone();
    let d_ata = e.depositor_ata;
    let err = rejected_and_inert("A4 wrong position PDA", &mut e, ix, &dep,
                                 &vault_a, &d_ata, &pos_b);
    assert!(err.contains("2006"), "expected ConstraintSeeds, got {err}");
}

#[test]
fn a5_wrong_vault_authority_rejected() {
    // A token account holding the right mint but owned by the attacker, passed
    // where the position-owned vault belongs.
    let mut e = env(1_000_000);
    let (asset, position, vault) = lock(&mut e, 200_000, 0);
    let attacker = funded(&mut e.svm, 10 * SOL);
    let auth = e.authority.insecure_clone();
    let rogue = create_ata(&mut e.svm, &auth, &attacker.pubkey(), &e.mint.pubkey());

    let ix = redeem_ix(&position, &asset.pubkey(), &e.depositor.pubkey(),
                       &e.mint.pubkey(), &rogue, &e.depositor_ata, &e.token, 0);
    let dep = e.depositor.insecure_clone();
    let d_ata = e.depositor_ata;
    let err = rejected_and_inert("A5 wrong vault authority", &mut e, ix, &dep,
                                 &vault, &d_ata, &position);
    assert!(err.contains("2015") || err.contains("6015") || err.contains("2006"),
            "expected an associated-token/vault constraint, got {err}");
}

// ══════════════════════════════════════════════════════════ mint / program ══

#[test]
fn a6_insufficient_token_balance_rejected() {
    let mut e = env(1_000); // only 1_000 available
    let asset = Keypair::new();
    let (position, _) = position_pda(&asset.pubkey());
    let vault = ata(&position, &e.mint.pubkey(), &e.token);
    let before_dep = token_amount(&e.svm, &e.depositor_ata);

    let ix = create_token_lock_ix(
        &asset.pubkey(), &e.collection.pubkey(), &e.depositor.pubkey(),
        &e.mint.pubkey(), &e.depositor_ata, &e.treasury, &e.token, None,
        5_000, 0, // more than the depositor holds
    );
    let dep = e.depositor.insecure_clone();
    let err = send(&mut e.svm, &[ix], &dep, &[&asset])
        .expect_err("locking more than you hold must fail");

    assert_eq!(token_amount(&e.svm, &e.depositor_ata), before_dep, "depositor not debited");
    assert!(token_amount_opt(&e.svm, &vault).unwrap_or(0) == 0, "no vault funding");
    assert!(e.svm.get_account(&position).map(|a| a.data.is_empty()).unwrap_or(true),
            "position must not exist after a failed create — atomic rollback");
    assert!(e.svm.get_account(&asset.pubkey()).map(|a| a.data.is_empty()).unwrap_or(true),
            "NFT must not exist after a failed create — atomic rollback");
    println!("  A6 insufficient balance                        REJECTED {err}  | create rolled back atomically");
}

#[test]
fn a7_wrong_token_mint_rejected() {
    let mut e = env(1_000_000);
    let (asset, position, vault) = lock(&mut e, 200_000, 0);
    let auth = e.authority.insecure_clone();
    let other_mint = create_mint(&mut e.svm, &auth, 6);

    let ix = redeem_ix(&position, &asset.pubkey(), &e.depositor.pubkey(),
                       &other_mint.pubkey(), &vault, &e.depositor_ata, &e.token, 0);
    let dep = e.depositor.insecure_clone();
    let d_ata = e.depositor_ata;
    let err = rejected_and_inert("A7 wrong token mint", &mut e, ix, &dep,
                                 &vault, &d_ata, &position);
    assert!(err.contains("2012") || err.contains("6014"),
            "expected ConstraintAddress/WrongTokenProgram, got {err}");
}

#[test]
fn a8_wrong_token_program_rejected() {
    // The mint belongs to SPL Token; present Token-2022 as the token program.
    let mut e = env(1_000_000);
    let (asset, position, vault) = lock(&mut e, 200_000, 0);

    let ix = redeem_ix(&position, &asset.pubkey(), &e.depositor.pubkey(),
                       &e.mint.pubkey(), &vault, &e.depositor_ata, &addr(TOKEN22_ID), 0);
    let dep = e.depositor.insecure_clone();
    let d_ata = e.depositor_ata;
    let err = rejected_and_inert("A8 wrong token program (T22 for a Token mint)",
                                 &mut e, ix, &dep, &vault, &d_ata, &position);
    assert!(!err.is_empty());
}

// ══════════════════════════════════════════════════════════════ redemption ══

#[test]
fn a10_a11_before_and_after_unlock() {
    let mut e = env(1_000_000);
    let (asset, position, vault) = lock(&mut e, 400_000, 3_600);
    let p = read_position(&e.svm, &position);

    // A10: before unlock -> 6004
    set_now(&mut e.svm, p.unlock_ts - 1);
    let ix = redeem_ix(&position, &asset.pubkey(), &e.depositor.pubkey(),
                       &e.mint.pubkey(), &vault, &e.depositor_ata, &e.token, 0);
    let dep = e.depositor.insecure_clone();
    let d_ata = e.depositor_ata;
    let err = rejected_and_inert("A10 redeem 1s before unlock", &mut e, ix, &dep,
                                 &vault, &d_ata, &position);
    assert!(err.contains("6004"), "expected LockStillActive, got {err}");

    // A11: exactly at unlock -> succeeds. The boundary is inclusive
    // (`now >= unlock_ts`), so the holder is not made to wait an extra second.
    set_now(&mut e.svm, p.unlock_ts);
    let before = token_amount(&e.svm, &e.depositor_ata);
    let ix = redeem_ix(&position, &asset.pubkey(), &e.depositor.pubkey(),
                       &e.mint.pubkey(), &vault, &e.depositor_ata, &e.token, 0);
    let dep = e.depositor.insecure_clone();
    send(&mut e.svm, &[ix], &dep, &[]).expect("redemption AT unlock_ts must succeed");
    assert_eq!(token_amount(&e.svm, &e.depositor_ata), before + 400_000);
    assert_eq!(token_amount(&e.svm, &vault), 0);
    println!("  A11 redeem exactly at unlock_ts                ACCEPTED  | paid 400_000, vault 0");
}

#[test]
fn a15_duplicate_redemption_rejected() {
    let mut e = env(1_000_000);
    let (asset, position, vault) = lock(&mut e, 300_000, 0);

    let before = token_amount(&e.svm, &e.depositor_ata);
    let ix = redeem_ix(&position, &asset.pubkey(), &e.depositor.pubkey(),
                       &e.mint.pubkey(), &vault, &e.depositor_ata, &e.token, 0);
    let dep = e.depositor.insecure_clone();
    send(&mut e.svm, &[ix], &dep, &[]).expect("first redemption");
    assert_eq!(token_amount(&e.svm, &e.depositor_ata), before + 300_000);

    let ix = redeem_ix(&position, &asset.pubkey(), &e.depositor.pubkey(),
                       &e.mint.pubkey(), &vault, &e.depositor_ata, &e.token, 0);
    let dep = e.depositor.insecure_clone();
    let d_ata = e.depositor_ata;
    let err = rejected_and_inert("A15 duplicate redemption", &mut e, ix, &dep,
                                 &vault, &d_ata, &position);
    assert!(err.contains("6005"), "expected AlreadyRedeemed, got {err}");
    assert_eq!(token_amount(&e.svm, &e.depositor_ata), before + 300_000,
               "paid exactly once");
}

#[test]
fn a16_two_redemptions_in_one_transaction_rolls_back_entirely() {
    // The sharpest double-spend shape: both attempts in a single atomic
    // transaction, so there is no window between them at all. The second
    // instruction must fail and take the first down with it.
    let mut e = env(1_000_000);
    let (asset, position, vault) = lock(&mut e, 300_000, 0);

    let before_dep = token_amount(&e.svm, &e.depositor_ata);
    let before_vault = token_amount(&e.svm, &vault);

    let one = redeem_ix(&position, &asset.pubkey(), &e.depositor.pubkey(),
                        &e.mint.pubkey(), &vault, &e.depositor_ata, &e.token, 0);
    let two = one.clone();
    let dep = e.depositor.insecure_clone();
    let err = send(&mut e.svm, &[one, two], &dep, &[])
        .expect_err("two redemptions in one transaction must fail");

    assert_eq!(token_amount(&e.svm, &vault), before_vault,
               "vault must be untouched — the whole transaction rolled back");
    assert_eq!(token_amount(&e.svm, &e.depositor_ata), before_dep,
               "no payout at all, not even one");
    assert_eq!(read_position(&e.svm, &position).stored_status, Position::ACTIVE,
               "position still ACTIVE after full rollback");
    println!("  A16 two redemptions in ONE tx                  REJECTED {err}  | fully atomic rollback, still redeemable");

    // And the position is still legitimately redeemable afterwards.
    let ix = redeem_ix(&position, &asset.pubkey(), &e.depositor.pubkey(),
                       &e.mint.pubkey(), &vault, &e.depositor_ata, &e.token, 0);
    let dep = e.depositor.insecure_clone();
    send(&mut e.svm, &[ix], &dep, &[]).expect("still redeemable after the rolled-back attempt");
    assert_eq!(token_amount(&e.svm, &e.depositor_ata), before_dep + 300_000);
}

#[test]
fn a18_metadata_state_cannot_block_a_valid_redemption() {
    // Invariant I8. `redeem` performs NO Core CPI, so no metadata or attribute
    // operation can revert a withdrawal. Demonstrated three ways:
    //   1. mpl-core is not even in redeem's account list, so it cannot be
    //      called — a missing account is not a check that can be bypassed.
    //   2. redemption succeeds with the Attributes plugin present and owned by
    //      the collection update authority (the state create_token_lock leaves).
    //   3. after redemption the NFT still exists and still belongs to the
    //      claimant: the financial path did not touch the collectible at all.
    let mut e = env(1_000_000);
    let (asset, position, vault) = lock(&mut e, 350_000, 0);

    let ix = redeem_ix(&position, &asset.pubkey(), &e.depositor.pubkey(),
                       &e.mint.pubkey(), &vault, &e.depositor_ata, &e.token, 0);
    assert!(!ix.accounts.iter().any(|m| m.pubkey == addr(CORE_ID)),
            "mpl-core must not appear in redeem's accounts (I8)");
    assert_eq!(ix.accounts.len(), 7);

    let asset_before = e.svm.get_account(&asset.pubkey()).unwrap().data.len();
    let before = token_amount(&e.svm, &e.depositor_ata);
    let dep = e.depositor.insecure_clone();
    send(&mut e.svm, &[ix], &dep, &[]).expect("redemption must not depend on metadata");

    assert_eq!(token_amount(&e.svm, &e.depositor_ata), before + 350_000);
    let a = e.svm.get_account(&asset.pubkey()).expect("NFT must still exist");
    assert_eq!(a.owner, addr(CORE_ID));
    assert_eq!(a.data.len(), asset_before, "metadata untouched by redemption");
    assert_eq!(asset_owner(&e.svm, &asset.pubkey()), e.depositor.pubkey(),
               "holder keeps the collectible after redeeming");
    println!("  A18 metadata independence                      ACCEPTED  | paid 350_000, NFT intact & still owned");
}

#[test]
fn a17_creation_paused_does_not_gate_redemption() {
    let mut e = env(1_000_000);
    let (asset, position, vault) = lock(&mut e, 200_000, 0);

    let mut data = disc("set_creation_paused").to_vec();
    data.push(1u8);
    let pause = Instruction {
        program_id: lock_id(),
        accounts: vec![
            AccountMeta::new(config_pda().0, false),
            AccountMeta::new_readonly(e.authority.pubkey(), true),
        ],
        data,
    };
    let auth = e.authority.insecure_clone();
    send(&mut e.svm, &[pause], &auth, &[]).expect("pause");

    // New creation is now refused...
    let asset2 = Keypair::new();
    let ix = create_token_lock_ix(
        &asset2.pubkey(), &e.collection.pubkey(), &e.depositor.pubkey(),
        &e.mint.pubkey(), &e.depositor_ata, &e.treasury, &e.token, None, 1_000, 0,
    );
    let dep = e.depositor.insecure_clone();
    let err = send(&mut e.svm, &[ix], &dep, &[&asset2]).expect_err("creation must be paused");
    assert!(err.contains("6016"), "expected CreationPaused, got {err}");

    // ...while redemption of an existing position is unaffected.
    let before = token_amount(&e.svm, &e.depositor_ata);
    let ix = redeem_ix(&position, &asset.pubkey(), &e.depositor.pubkey(),
                       &e.mint.pubkey(), &vault, &e.depositor_ata, &e.token, 0);
    let dep = e.depositor.insecure_clone();
    send(&mut e.svm, &[ix], &dep, &[]).expect("redemption must survive a creation pause");
    assert_eq!(token_amount(&e.svm, &e.depositor_ata), before + 200_000);
    println!("  A17 creation paused, redemption open           create 6016 / redeem ACCEPTED");
}

#[test]
fn a9_unsupported_token2022_extension_rejected_even_with_admin_override() {
    // PermanentDelegate is in NEVER_ALLOWED: the delegate could drain the
    // vault. The stated invariant is that an admin must not be able to approve
    // such a mint, so this tests BOTH paths — plain, and with the override
    // account present.
    let mut e = env(1_000_000);
    let auth = e.authority.insecure_clone();
    let t22 = addr(TOKEN22_ID);
    let bad = create_t22_mint_with_permanent_delegate(&mut e.svm, &auth, 6);
    let dep_ata = create_ata_t22(&mut e.svm, &auth, &e.depositor.pubkey(), &bad.pubkey());
    mint_to_t22(&mut e.svm, &auth, &bad.pubkey(), &dep_ata, &auth, 500_000);

    // 1. no override
    let asset = Keypair::new();
    let (position, _) = position_pda(&asset.pubkey());
    let ix = create_token_lock_ix(
        &asset.pubkey(), &e.collection.pubkey(), &e.depositor.pubkey(),
        &bad.pubkey(), &dep_ata, &e.treasury, &t22, None, 100_000, 0,
    );
    let dep = e.depositor.insecure_clone();
    let err = send(&mut e.svm, &[ix], &dep, &[&asset])
        .expect_err("a PermanentDelegate mint must be refused");
    assert!(err.contains("6012"), "expected UnsupportedMintExtension, got {err}");
    assert_eq!(token_amount_opt(&e.svm, &dep_ata), Some(500_000), "nothing moved");
    assert!(e.svm.get_account(&position).map(|a| a.data.is_empty()).unwrap_or(true),
            "no position created");
    println!("  A9 T22 PermanentDelegate (no override)         REJECTED {err}");

    // 2. with the admin override present
    allow_mint(&mut e.svm, &auth, &bad.pubkey()).expect("allow_mint records the override");
    let asset2 = Keypair::new();
    let allow = mint_allow_pda(&bad.pubkey()).0;
    let ix = create_token_lock_ix(
        &asset2.pubkey(), &e.collection.pubkey(), &e.depositor.pubkey(),
        &bad.pubkey(), &dep_ata, &e.treasury, &t22, Some(&allow), 100_000, 0,
    );
    let dep = e.depositor.insecure_clone();
    let err = send(&mut e.svm, &[ix], &dep, &[&asset2])
        .expect_err("an admin override must NOT admit a NEVER_ALLOWED extension");
    assert!(err.contains("6012"), "expected UnsupportedMintExtension, got {err}");
    assert_eq!(token_amount_opt(&e.svm, &dep_ata), Some(500_000), "nothing moved");
    println!("  A9 T22 PermanentDelegate (WITH override)       REJECTED {err}  | admin cannot admit it");
}
