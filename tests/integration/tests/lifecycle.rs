//! The complete Token Lock redemption lifecycle, executed against real
//! program binaries.
//!
//! Nothing here is mocked. The Core collection is created by the real mpl-core
//! program, the asset is minted by our program's real CPI into real mpl-core,
//! the NFT transfer is a real `TransferV1`, and the payout is a real
//! `transfer_checked` by the real SPL Token program.

use phew_integration_tests::*;
use solana_address::Address;
use solana_keypair::Keypair;
use solana_signer::Signer;

const SOL: u64 = 1_000_000_000;

/// Everything a lifecycle test needs: protocol initialised, a Core collection
/// whose update authority is the config PDA, a real SPL mint, and a funded
/// depositor.
struct World {
    svm: litesvm::LiteSVM,
    authority: Keypair,
    treasury: Address,
    collection: Keypair,
    mint: Keypair,
    depositor: Keypair,
    depositor_ata: Address,
    token: Address,
}

fn world(depositor_tokens: u64) -> World {
    let mut svm = svm_with_programs();
    let authority = funded(&mut svm, 100 * SOL);
    let treasury = Address::new_unique();
    let token = addr(TOKEN_ID);

    initialize(&mut svm, &authority, &treasury, 0, 10_000, 0, 31_536_000)
        .expect("initialize");

    // The collection's update authority MUST be the config PDA: that is the
    // signer `create_token_lock` uses for its CreateV2 CPI.
    let (cfg, _) = config_pda();
    let collection = create_collection(&mut svm, &authority, &cfg, "Phew Run Test");

    let mint = create_mint(&mut svm, &authority, 6);
    let depositor = funded(&mut svm, 100 * SOL);
    let depositor_ata = create_ata(&mut svm, &authority, &depositor.pubkey(), &mint.pubkey());
    mint_to(
        &mut svm,
        &authority,
        &mint.pubkey(),
        &depositor_ata,
        &authority,
        depositor_tokens,
    );

    World {
        svm,
        authority,
        treasury,
        collection,
        mint,
        depositor,
        depositor_ata,
        token,
    }
}

#[test]
fn l0_fixtures_are_real() {
    let w = world(1_000_000);

    // Collection is a real Core account.
    let c = w.svm.get_account(&w.collection.pubkey()).expect("collection");
    assert_eq!(c.owner, addr(CORE_ID), "collection owned by mpl-core");
    assert!(c.data.len() > 33, "collection has state");

    // Mint is a real SPL mint.
    let m = w.svm.get_account(&w.mint.pubkey()).expect("mint");
    assert_eq!(m.owner, addr(TOKEN_ID));
    assert_eq!(m.data.len(), 82);

    assert_eq!(token_amount(&w.svm, &w.depositor_ata), 1_000_000);
    println!(
        "L0 ok — collection {} bytes, mint 82 bytes, depositor holds 1_000_000",
        c.data.len()
    );
}

/// Steps 1-7: create the lock and verify every piece of resulting state.
#[test]
fn l1_create_lock_holds_principal_and_mints_nft() {
    let mut w = world(1_000_000);
    let asset = Keypair::new();
    let (position, _) = position_pda(&asset.pubkey());
    let vault = ata(&position, &w.mint.pubkey(), &w.token);
    let lock_seconds = 86_400i64;

    let before = token_amount(&w.svm, &w.depositor_ata);
    let t0 = now(&w.svm);

    let ix = create_token_lock_ix(
        &asset.pubkey(),
        &w.collection.pubkey(),
        &w.depositor.pubkey(),
        &w.mint.pubkey(),
        &w.depositor_ata,
        &w.treasury,
        &w.token,
        None,
        500_000,
        lock_seconds,
    );
    send(&mut w.svm, &[ix], &w.depositor, &[&asset]).expect("create_token_lock must succeed");

    // 5. principal held by the PDA-controlled vault
    assert_eq!(token_amount(&w.svm, &vault), 500_000, "vault holds principal");
    assert_eq!(
        token_amount(&w.svm, &w.depositor_ata),
        before - 500_000,
        "depositor debited exactly"
    );
    let v = w.svm.get_account(&vault).unwrap();
    let mut owner = [0u8; 32];
    owner.copy_from_slice(&v.data[32..64]); // SPL token account `owner`
    assert_eq!(
        Address::from(owner),
        position,
        "vault authority must be the position PDA, not a wallet"
    );

    // 6. the Core NFT exists, is owned by the depositor, and is in our collection
    let a = w.svm.get_account(&asset.pubkey()).expect("asset must exist");
    assert_eq!(a.owner, addr(CORE_ID), "asset owned by mpl-core");
    assert_eq!(
        asset_owner(&w.svm, &asset.pubkey()),
        w.depositor.pubkey(),
        "NFT belongs to the depositor"
    );

    // 7. position stores the correct terms
    let p = read_position(&w.svm, &position);
    assert_eq!(p.asset, asset.pubkey());
    assert_eq!(p.collection, w.collection.pubkey(), "asset bound to collection");
    assert_eq!(p.token_mint, w.mint.pubkey());
    assert_eq!(p.token_program, w.token);
    assert_eq!(p.amount_received, 500_000, "par is what arrived");
    assert_eq!(p.product, 0, "ProductKind::TokenLock");
    assert_eq!(p.stored_status, Position::ACTIVE);
    assert_eq!(p.original_depositor, w.depositor.pubkey());
    assert!(
        p.unlock_ts >= t0 + lock_seconds && p.unlock_ts <= now(&w.svm) + lock_seconds,
        "unlock_ts = created_ts + lock_seconds (got {}, t0 {})",
        p.unlock_ts,
        t0
    );
    println!(
        "L1 ok — vault 500_000 under PDA {}, NFT minted to depositor, unlock_ts {}",
        position, p.unlock_ts
    );
}

/// Steps 8-15 plus the transfer rules, as one continuous lifecycle.
#[test]
fn l2_full_lifecycle_transfer_then_redeem_once() {
    let mut w = world(1_000_000);
    let asset = Keypair::new();
    let (position, _) = position_pda(&asset.pubkey());
    let vault = ata(&position, &w.mint.pubkey(), &w.token);
    let lock_seconds = 86_400i64;

    let ix = create_token_lock_ix(
        &asset.pubkey(),
        &w.collection.pubkey(),
        &w.depositor.pubkey(),
        &w.mint.pubkey(),
        &w.depositor_ata,
        &w.treasury,
        &w.token,
        None,
        500_000,
        lock_seconds,
    );
    send(&mut w.svm, &[ix], &w.depositor, &[&asset]).expect("create lock");

    let terms_before = read_position(&w.svm, &position);

    // ── 8. transfer the NFT while the position is still locked ─────────────
    let buyer = funded(&mut w.svm, 10 * SOL);
    let buyer_ata = create_ata(&mut w.svm, &w.authority, &buyer.pubkey(), &w.mint.pubkey());

    transfer_asset(
        &mut w.svm,
        &w.depositor,
        &asset.pubkey(),
        &w.collection.pubkey(),
        &w.depositor,
        &buyer.pubkey(),
    )
    .expect("NFT must be transferable while locked");

    assert_eq!(
        asset_owner(&w.svm, &asset.pubkey()),
        buyer.pubkey(),
        "NFT now belongs to the buyer"
    );

    // The terms must be untouched by the transfer. This is the invariant that
    // makes the NFT safe to trade.
    let terms_after = read_position(&w.svm, &position);
    assert_eq!(
        terms_before.unlock_ts, terms_after.unlock_ts,
        "a transfer must never reset or extend unlock_ts"
    );
    assert_eq!(terms_before.amount_received, terms_after.amount_received);
    assert_eq!(terms_before.created_ts, terms_after.created_ts);
    assert_eq!(terms_before.original_depositor, terms_after.original_depositor);
    assert_eq!(terms_after.stored_status, Position::ACTIVE);
    assert_eq!(
        token_amount(&w.svm, &vault), 500_000,
        "principal untouched by the transfer"
    );

    // ── 9. the FORMER owner cannot redeem ──────────────────────────────────
    set_now(&mut w.svm, terms_after.unlock_ts + 1); // even after unlock
    let former = redeem_ix(
        &position,
        &asset.pubkey(),
        &w.depositor.pubkey(),
        &w.mint.pubkey(),
        &vault,
        &w.depositor_ata,
        &w.token,
        0,
    );
    let err = send(&mut w.svm, &[former], &w.depositor, &[])
        .expect_err("former owner must not be able to redeem");
    assert_eq!(token_amount(&w.svm, &vault), 500_000, "no funds moved");
    println!("L2.9 former owner rejected: {err}");

    // ── 10. the CURRENT owner cannot redeem before unlock ──────────────────
    set_now(&mut w.svm, terms_after.unlock_ts - 60);
    let early = redeem_ix(
        &position,
        &asset.pubkey(),
        &buyer.pubkey(),
        &w.mint.pubkey(),
        &vault,
        &buyer_ata,
        &w.token,
        0,
    );
    let err = send(&mut w.svm, &[early], &buyer, &[])
        .expect_err("redemption before unlock must fail");
    assert_eq!(token_amount(&w.svm, &vault), 500_000, "no funds moved");
    assert_eq!(
        read_position(&w.svm, &position).stored_status,
        Position::ACTIVE,
        "position still active after a failed early redeem"
    );
    println!("L2.10 early redeem rejected: {err}");

    // ── 11-13. advance to unlock and redeem as the current owner ───────────
    set_now(&mut w.svm, terms_after.unlock_ts);
    let buyer_before = token_amount(&w.svm, &buyer_ata);

    let ok = redeem_ix(
        &position,
        &asset.pubkey(),
        &buyer.pubkey(),
        &w.mint.pubkey(),
        &vault,
        &buyer_ata,
        &w.token,
        0,
    );
    send(&mut w.svm, &[ok], &buyer, &[]).expect("current owner must be able to redeem at unlock");

    assert_eq!(
        token_amount(&w.svm, &buyer_ata),
        buyer_before + 500_000,
        "principal reaches the legitimate current owner"
    );
    assert_eq!(token_amount(&w.svm, &vault), 0, "vault drained exactly");

    // ── 14. position marked redeemed, terms still immutable ────────────────
    let redeemed = read_position(&w.svm, &position);
    assert_eq!(redeemed.stored_status, Position::REDEEMED);
    assert_eq!(
        redeemed.unlock_ts, terms_before.unlock_ts,
        "unlock_ts immutable through redemption"
    );
    assert_eq!(redeemed.amount_received, 500_000);

    // ── 15. a second redemption fails and moves nothing ────────────────────
    let again = redeem_ix(
        &position,
        &asset.pubkey(),
        &buyer.pubkey(),
        &w.mint.pubkey(),
        &vault,
        &buyer_ata,
        &w.token,
        0,
    );
    let err = send(&mut w.svm, &[again], &buyer, &[])
        .expect_err("DOUBLE REDEMPTION MUST FAIL");
    assert_eq!(token_amount(&w.svm, &vault), 0, "vault still empty");
    assert_eq!(
        token_amount(&w.svm, &buyer_ata),
        buyer_before + 500_000,
        "buyer balance unchanged by the second attempt — nothing paid twice"
    );
    println!("L2.15 double redemption rejected: {err}");
    println!("L2 ok — full lifecycle: lock -> transfer -> redeem once -> cannot redeem again");
}

/// The immediate-redemption mandate: a position whose lock has expired, or
/// which never had one, must be redeemable at once by its NFT owner with no
/// administrative step.
#[test]
fn l3_zero_lock_is_immediately_redeemable() {
    let mut w = world(1_000_000);
    let asset = Keypair::new();
    let (position, _) = position_pda(&asset.pubkey());
    let vault = ata(&position, &w.mint.pubkey(), &w.token);

    // lock_seconds = 0: unlock_ts == created_ts, so it is unlocked on arrival.
    let ix = create_token_lock_ix(
        &asset.pubkey(),
        &w.collection.pubkey(),
        &w.depositor.pubkey(),
        &w.mint.pubkey(),
        &w.depositor_ata,
        &w.treasury,
        &w.token,
        None,
        250_000,
        0,
    );
    send(&mut w.svm, &[ix], &w.depositor, &[&asset]).expect("create zero-lock position");

    let p = read_position(&w.svm, &position);
    assert_eq!(p.unlock_ts, p.created_ts, "zero lock => already unlocked");

    let before = token_amount(&w.svm, &w.depositor_ata);
    // No clock advance, no admin step, same slot.
    let ix = redeem_ix(
        &position,
        &asset.pubkey(),
        &w.depositor.pubkey(),
        &w.mint.pubkey(),
        &vault,
        &w.depositor_ata,
        &w.token,
        0,
    );
    send(&mut w.svm, &[ix], &w.depositor, &[])
        .expect("a position with no active lock must redeem immediately");

    assert_eq!(token_amount(&w.svm, &w.depositor_ata), before + 250_000);
    assert_eq!(token_amount(&w.svm, &vault), 0);
    println!("L3 ok — zero-lock position redeemed in the same slot it was created");
}

#[test]
fn l4_expired_lock_is_immediately_redeemable_with_no_admin_step() {
    let mut w = world(1_000_000);
    let asset = Keypair::new();
    let (position, _) = position_pda(&asset.pubkey());
    let vault = ata(&position, &w.mint.pubkey(), &w.token);

    let ix = create_token_lock_ix(
        &asset.pubkey(),
        &w.collection.pubkey(),
        &w.depositor.pubkey(),
        &w.mint.pubkey(),
        &w.depositor_ata,
        &w.treasury,
        &w.token,
        None,
        300_000,
        3_600,
    );
    send(&mut w.svm, &[ix], &w.depositor, &[&asset]).expect("create lock");
    let p = read_position(&w.svm, &position);

    // Pause creation protocol-wide. Redemption must be unaffected: there is
    // no pause flag in Redeem's account list to consult.
    let mut data = disc("set_creation_paused").to_vec();
    data.push(1u8);
    let pause = solana_instruction::Instruction {
        program_id: lock_id(),
        accounts: vec![
            solana_instruction::account_meta::AccountMeta::new(config_pda().0, false),
            solana_instruction::account_meta::AccountMeta::new_readonly(
                w.authority.pubkey(),
                true,
            ),
        ],
        data,
    };
    let auth = w.authority.insecure_clone();
    send(&mut w.svm, &[pause], &auth, &[]).expect("pause creation");

    set_now(&mut w.svm, p.unlock_ts + 10_000); // long expired
    let before = token_amount(&w.svm, &w.depositor_ata);

    let ix = redeem_ix(
        &position,
        &asset.pubkey(),
        &w.depositor.pubkey(),
        &w.mint.pubkey(),
        &vault,
        &w.depositor_ata,
        &w.token,
        0,
    );
    send(&mut w.svm, &[ix], &w.depositor, &[])
        .expect("an expired lock must redeem even while creation is paused");

    assert_eq!(token_amount(&w.svm, &w.depositor_ata), before + 300_000);
    println!("L4 ok — expired lock redeemed while creation was paused");
}
