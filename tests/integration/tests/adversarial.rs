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

// ════════════════════════════ gaps found by the invariant register ══
//
// Phase 3 of the security-assurance brief required an adversarial test per
// financial invariant. Mapping the existing 82 LiteSVM tests onto the
// invariants left exactly two with NO test, and both are reachable by an
// ordinary user rather than by a crafted transaction. They are added here
// rather than in `coreplugins.rs`, because neither is about plugins.

/// **I11 — a redeemed position cannot be restored or duplicated.**
///
/// The gap: every existing double-redemption test replays against the SAME
/// claimant. Nothing covered *selling the NFT after emptying it* — which is
/// not a hypothetical, it is the exact mechanic of risk R13
/// (`owner-decisions.md` §4.1), where a seller redeems and a buyer then
/// purchases an emptied position.
///
/// What must hold, and what this asserts:
///
///   * the transfer itself **succeeds** — the program must not try to freeze a
///     redeemed NFT, because `redeem` performs no Core CPI at all (I8);
///   * the new owner IS the current asset owner, so the `asset.owner ==
///     claimant` check **passes**, and the refusal must come from the status
///     check instead: `AlreadyRedeemed` (6005), NOT `NotAssetOwner` (6000);
///   * the vault is empty and **stays** empty;
///   * the new owner is paid **nothing**.
///
/// The error code matters. 6000 would mean the program refused for the wrong
/// reason and would still refuse a legitimate first redemption by a buyer;
/// 6005 means it refused because the position is spent, which is the true
/// reason and the one a buyer-facing UI must surface.
#[test]
fn a19_a_redeemed_position_cannot_be_redeemed_again_by_a_new_owner() {
    let mut e = env(1_000_000);
    let (asset, position, vault) = lock(&mut e, 300_000, 0);
    let dep = e.depositor.insecure_clone();
    let coll = e.collection.pubkey();

    // 1. the original owner empties it.
    let before = token_amount(&e.svm, &e.depositor_ata);
    let ix = redeem_ix(&position, &asset.pubkey(), &dep.pubkey(),
                       &e.mint.pubkey(), &vault, &e.depositor_ata, &e.token, 0);
    send(&mut e.svm, &[ix], &dep, &[]).expect("first redemption by the owner");
    assert_eq!(token_amount(&e.svm, &e.depositor_ata), before + 300_000);
    assert_eq!(token_amount(&e.svm, &vault), 0, "vault emptied");
    assert_eq!(read_position(&e.svm, &position).stored_status, Position::REDEEMED);

    // 2. and then sells the emptied NFT. This MUST be possible: redeem does no
    //    Core CPI, so nothing marks the asset as spent on-chain.
    let buyer = funded(&mut e.svm, 10 * SOL);
    let buyer_ata = create_ata(&mut e.svm, &e.authority, &buyer.pubkey(), &e.mint.pubkey());
    transfer_asset(&mut e.svm, &dep, &asset.pubkey(), &coll, &dep, &buyer.pubkey())
        .expect("a redeemed position NFT is still transferable");
    assert_eq!(asset_owner(&e.svm, &asset.pubkey()), buyer.pubkey(),
               "the buyer really is the current owner");

    // 3. the buyer is the legitimate current owner and is STILL refused.
    let ix = redeem_ix(&position, &asset.pubkey(), &buyer.pubkey(),
                       &e.mint.pubkey(), &vault, &buyer_ata, &e.token, 0);
    let err = rejected_and_inert("A19 new owner of a redeemed position", &mut e, ix,
                                 &buyer, &vault, &buyer_ata, &position);
    assert!(
        err.contains("6005"),
        "expected AlreadyRedeemed 6005 - refused because the position is spent. \
         6000 NotAssetOwner would be the WRONG reason, since the buyer IS the \
         owner. Got: {err}"
    );
    assert_eq!(token_amount(&e.svm, &buyer_ata), 0, "the buyer is paid nothing");
    assert_eq!(token_amount(&e.svm, &vault), 0, "and the vault stays empty");

    // 4. the payout total across both owners is exactly par, once.
    assert_eq!(
        token_amount(&e.svm, &e.depositor_ata) - before + token_amount(&e.svm, &buyer_ata),
        300_000,
        "par is paid exactly once in total, not once per owner"
    );
    println!("A19 R13's mechanic confirmed: the sale succeeds, the redemption does not");
}

/// **I1 — every active position has exactly one authoritative `LockPosition`.**
///
/// The gap: the invariant was argued structurally — `["position", asset]` with
/// Anchor `init`, so a second create collides — and never measured. An
/// argument is not a test, and `init` vs `init_if_needed` is a one-word
/// difference that a refactor could make silently.
///
/// Two attempts, because they fail for different reasons and both matter:
///
///   a) the same asset keypair again. The Core asset account already exists,
///      so mpl-core's `CreateV2` refuses before our `init` is even reached.
///   b) a fresh asset keypair. Our `init` succeeds — correctly, it is a
///      different position — which is the control proving (a) failed because
///      of the collision and not because the second call is broken.
#[test]
fn a20_one_asset_can_back_only_one_position() {
    let mut e = env(2_000_000);
    let (asset, position, vault) = lock(&mut e, 400_000, 0);
    let dep = e.depositor.insecure_clone();

    let p_before = read_position(&e.svm, &position);
    let vault_before = token_amount(&e.svm, &vault);
    let ata_before = token_amount(&e.svm, &e.depositor_ata);

    // (a) the same asset, a second time, with DIFFERENT terms. If this
    //     succeeded it would overwrite par and maturity on a live position.
    let ix = create_token_lock_ix(
        &asset.pubkey(), &e.collection.pubkey(), &dep.pubkey(),
        &e.mint.pubkey(), &e.depositor_ata, &e.treasury, &e.token, None,
        900_000, 86_400,
    );
    let err = send(&mut e.svm, &[ix], &dep, &[&asset])
        .expect_err("a second position for one asset must be refused");
    println!("A20 second lock on the same asset REFUSED: {err}");

    // Nothing about the live position moved.
    let p_after = read_position(&e.svm, &position);
    assert_eq!(p_after.amount_received, p_before.amount_received, "par was overwritten");
    assert_eq!(p_after.unlock_ts, p_before.unlock_ts, "maturity was overwritten");
    assert_eq!(p_after.stored_status, Position::ACTIVE);
    assert_eq!(token_amount(&e.svm, &vault), vault_before, "vault changed");
    assert_eq!(token_amount(&e.svm, &e.depositor_ata), ata_before,
               "the depositor was debited for a lock that did not happen");

    // (b) the control: a different asset DOES get its own position, so (a) was
    //     the collision and not a broken second call.
    let (asset2, position2, vault2) = lock(&mut e, 500_000, 0);
    assert_ne!(position2, position, "a different asset derives a different PDA");
    assert_ne!(asset2.pubkey(), asset.pubkey());
    assert_eq!(read_position(&e.svm, &position2).amount_received, 500_000);
    assert_eq!(token_amount(&e.svm, &vault2), 500_000);
    assert_eq!(token_amount(&e.svm, &vault), vault_before,
               "and the first vault is untouched by the second lock");
    println!("A20 control: a fresh asset got its own position at {position2}");
}

/// **Owner requirement, 2026-12-02: unrestricted NFT transferability.**
/// Requirement 10 — repeated transfers never restore redemption rights.
///
/// `a19` proved one hop. This proves a chain, which is the laundering shape: a
/// redeemed position passed through several wallets in the hope that some state
/// resets. Each hop is a real `TransferV1` through the real mpl-core binary,
/// and each is followed by a real redemption attempt.
///
/// Three things are asserted at every hop, not just at the end:
///   * the transfer itself SUCCEEDS — transferability is the product invariant,
///     and a redeemed position must stay sellable;
///   * redemption is refused with `6005` `AlreadyRedeemed`, the reason that
///     says "spent", never `6000` `NotAssetOwner`, which would be false
///     because each holder genuinely is the owner;
///   * the position's own terms do not drift.
#[test]
fn a21_repeated_transfers_never_restore_redemption_rights() {
    let mut e = env(1_000_000);
    let (asset, position, vault) = lock(&mut e, 180_000, 0);
    let coll = e.collection.pubkey();
    let dep = e.depositor.insecure_clone();

    // Empty it once, legitimately.
    let ix = redeem_ix(&position, &asset.pubkey(), &dep.pubkey(),
                       &e.mint.pubkey(), &vault, &e.depositor_ata, &e.token, 0);
    send(&mut e.svm, &[ix], &dep, &[]).expect("the owner redeems once");
    assert_eq!(token_amount(&e.svm, &vault), 0, "vault emptied");

    let mut holder = dep;
    for hop in 1..=5 {
        let next = funded(&mut e.svm, 10 * SOL);
        let next_ata = create_ata(&mut e.svm, &e.authority, &next.pubkey(), &e.mint.pubkey());

        transfer_asset(&mut e.svm, &holder, &asset.pubkey(), &coll, &holder, &next.pubkey())
            .unwrap_or_else(|err| panic!(
                "hop {hop}: a redeemed position must stay transferable, got {err}"
            ));
        assert_eq!(asset_owner(&e.svm, &asset.pubkey()), next.pubkey(),
                   "hop {hop}: ownership moved");

        let ix = redeem_ix(&position, &asset.pubkey(), &next.pubkey(),
                           &e.mint.pubkey(), &vault, &next_ata, &e.token, 0);
        let err = rejected_and_inert(
            &format!("A21 hop {hop}"), &mut e, ix, &next, &vault, &next_ata, &position,
        );
        assert!(
            err.contains("6005"),
            "hop {hop}: expected AlreadyRedeemed 6005 - the position is spent. \
             6000 NotAssetOwner would be false, this holder IS the owner. Got {err}"
        );
        assert_eq!(token_amount(&e.svm, &next_ata), 0, "hop {hop}: paid nothing");
        assert_eq!(token_amount(&e.svm, &vault), 0, "hop {hop}: vault still empty");

        let p = read_position(&e.svm, &position);
        assert_eq!(p.stored_status, Position::REDEEMED, "hop {hop}: status drifted");
        assert_eq!(p.amount_received, 180_000, "hop {hop}: par drifted");
        assert_eq!(p.unlock_ts, 0, "hop {hop}: maturity drifted");

        holder = next;
    }
    println!("A21 five hops, five 6005 refusals, zero paid, terms never drifted");
}
