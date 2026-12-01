//! Adversarial account substitution and transaction atomicity, on a real
//! validator.
//!
//! Account substitution is where a custody program is most likely to be
//! exploitable, and it is the class of bug a real cluster checks differently
//! from an in-process SVM: the runtime enforces account ownership, writability
//! and rent on the way in, before the program sees anything.
//!
//! Atomicity is tested by putting two instructions in ONE transaction and
//! asserting the whole thing unwound. On a validator that is the real banking
//! stage's rollback, not a simulated one.

use phew_validator_tests::*;
use solana_instruction::{account_meta::AccountMeta, Instruction};
use solana_signer::Signer;

struct Ctx {
    env: Env,
    collection: solana_address::Address,
    treasury: solana_address::Address,
    mint: solana_address::Address,
    token: solana_address::Address,
    depositor: solana_keypair::Keypair,
    depositor_ata: solana_address::Address,
}

fn setup(name: &str, supply: u64) -> Ctx {
    let env = env_or_fail();
    let (collection, treasury) = env.standard_setup(name).expect("setup");
    let token = addr(TOKEN_ID);
    let mint = env.create_mint(6, None).expect("mint");
    let depositor = env.funded(5 * LAMPORTS_PER_SOL).expect("fund");
    let depositor_ata = env
        .create_ata(&depositor.pubkey(), &mint.pubkey(), &token)
        .expect("ata");
    env.mint_to(&token, &mint.pubkey(), &depositor_ata, supply).expect("supply");
    Ctx {
        collection: collection.pubkey(),
        treasury,
        mint: mint.pubkey(),
        token,
        depositor,
        depositor_ata,
        env,
    }
}

fn locked(c: &Ctx, amount: u64, seconds: i64) -> Lock {
    c.env
        .create_lock(
            &c.collection, &c.treasury, &c.mint, &c.token, &c.depositor, amount, seconds, None,
        )
        .expect("create lock")
}

// ─────────────────────────────────────────────── account substitution ──

#[test]
fn a1_a_forged_asset_derives_an_uninitialised_position() {
    // The structural property: the position PDA is seeded by the asset, so the
    // address IS the binding proof. A substituted asset derives a PDA that
    // contains nothing, and Anchor refuses to deserialise it.
    let c = setup("adv-a1", 400_000);
    let lock = locked(&c, 100_000, 0);

    let forged = solana_keypair::Keypair::new();
    let (forged_position, _) = position_pda(&forged.pubkey());
    assert!(
        c.env.position_opt(&forged_position).is_none(),
        "the forged position PDA must not exist"
    );

    // Point the instruction at the real position but the forged asset. The
    // seeds constraint recomputes the PDA from the asset passed in, so the
    // two disagree and it is refused.
    let ix = redeem_ix(
        &lock.position,
        &forged.pubkey(),
        &c.depositor.pubkey(),
        &c.mint,
        &lock.vault,
        &c.depositor_ata,
        &c.token,
        0,
    );
    let (reject, meta) = c.env.send_err("redeem with a forged asset", &[ix], &[&c.depositor]);
    assert!(
        matches!(reject, Reject::Anchor(_)),
        "must be refused by an Anchor constraint, got {reject:?}\n{}",
        meta.logs.join("\n")
    );
    assert_eq!(c.env.token_amount(&lock.vault), 100_000, "custody intact");
}

#[test]
fn a2_another_positions_vault_cannot_be_drained() {
    let c = setup("adv-a2", 900_000);
    let victim = locked(&c, 300_000, 0);
    let attacker_lock = locked(&c, 10_000, 0);

    // Redeem the attacker's own (tiny) position, but substitute the victim's
    // vault as the source of funds.
    let ix = redeem_ix(
        &attacker_lock.position,
        &attacker_lock.asset.pubkey(),
        &c.depositor.pubkey(),
        &c.mint,
        &victim.vault,
        &c.depositor_ata,
        &c.token,
        0,
    );
    let (reject, meta) = c.env.send_err("redeem against another vault", &[ix], &[&c.depositor]);
    assert!(
        matches!(reject, Reject::Anchor(_)),
        "the associated_token::authority = position constraint must refuse this, got {reject:?}\n{}",
        meta.logs.join("\n")
    );
    assert_eq!(c.env.token_amount(&victim.vault), 300_000, "the victim's vault is untouched");
}

#[test]
fn a3_a_mint_that_is_not_the_positions_mint_is_refused() {
    let c = setup("adv-a3", 400_000);
    let lock = locked(&c, 120_000, 0);
    let other = c.env.create_mint(6, None).expect("other mint");

    let ix = redeem_ix(
        &lock.position,
        &lock.asset.pubkey(),
        &c.depositor.pubkey(),
        &other.pubkey(),
        &lock.vault,
        &c.depositor_ata,
        &c.token,
        0,
    );
    let (reject, meta) = c.env.send_err("redeem with a substituted mint", &[ix], &[&c.depositor]);
    assert!(
        matches!(reject, Reject::Anchor(_)),
        "the address = position.token_mint constraint must refuse this, got {reject:?}\n{}",
        meta.logs.join("\n")
    );
    assert_eq!(c.env.token_amount(&lock.vault), 120_000);
}

#[test]
fn a4_the_wrong_token_program_is_refused() {
    let c = setup("adv-a4", 400_000);
    let lock = locked(&c, 110_000, 0);

    let ix = redeem_ix(
        &lock.position,
        &lock.asset.pubkey(),
        &c.depositor.pubkey(),
        &c.mint,
        &lock.vault,
        &c.depositor_ata,
        &addr(TOKEN22_ID), // the position was created under legacy SPL Token
        0,
    );
    let (reject, meta) = c.env.send_err("redeem via Token-2022", &[ix], &[&c.depositor]);
    assert!(
        reject == Reject::Program(err::WRONG_TOKEN_PROGRAM) || matches!(reject, Reject::Anchor(_)),
        "must be refused, got {reject:?}\n{}",
        meta.logs.join("\n")
    );
    assert_eq!(c.env.token_amount(&lock.vault), 110_000);
}

#[test]
fn a5_a_destination_owned_by_someone_else_is_refused() {
    // The claimant signs, but tries to send the proceeds to a third party's
    // token account. Harmless here, but the constraint is what stops a
    // delegate-style attack where the signer is not the beneficiary.
    let c = setup("adv-a5", 400_000);
    let lock = locked(&c, 130_000, 0);

    let stranger = solana_keypair::Keypair::new();
    let stranger_ata = c
        .env
        .create_ata(&stranger.pubkey(), &c.mint, &c.token)
        .expect("stranger ata");

    let ix = redeem_ix(
        &lock.position,
        &lock.asset.pubkey(),
        &c.depositor.pubkey(),
        &c.mint,
        &lock.vault,
        &stranger_ata,
        &c.token,
        0,
    );
    let (reject, meta) = c.env.send_err("redeem into a stranger's ata", &[ix], &[&c.depositor]);
    assert_eq!(
        reject,
        Reject::Program(err::NOT_ASSET_OWNER),
        "the claimant_ata.owner == claimant constraint must refuse this, got {reject:?}\n{}",
        meta.logs.join("\n")
    );
    assert_eq!(c.env.token_amount(&stranger_ata), 0);
    assert_eq!(c.env.token_amount(&lock.vault), 130_000);
}

#[test]
fn a6_an_account_that_is_not_a_core_asset_is_refused() {
    // `Account<'info, BaseAssetV1>` makes Anchor enforce owner == mpl_core::ID
    // and the Asset discriminator, which defeats a hand-rolled fake. Here the
    // substitute is a real account owned by a different program entirely.
    let c = setup("adv-a6", 400_000);
    let lock = locked(&c, 140_000, 0);

    let ix = redeem_ix(
        &lock.position,
        &c.mint, // a real SPL mint, not a Core asset
        &c.depositor.pubkey(),
        &c.mint,
        &lock.vault,
        &c.depositor_ata,
        &c.token,
        0,
    );
    let (reject, meta) = c.env.send_err("redeem with a mint as the asset", &[ix], &[&c.depositor]);
    assert!(
        matches!(reject, Reject::Anchor(_)),
        "must be refused on account ownership or discriminator, got {reject:?}\n{}",
        meta.logs.join("\n")
    );
    assert_eq!(c.env.token_amount(&lock.vault), 140_000);
}

#[test]
fn a7_a_substituted_treasury_is_refused_at_lock_time() {
    let c = setup("adv-a7", 400_000);
    let attacker_treasury = solana_keypair::Keypair::new().pubkey();

    let asset = solana_keypair::Keypair::new();
    let ix = create_token_lock_ix(
        &asset.pubkey(),
        &c.collection,
        &c.depositor.pubkey(),
        &c.mint,
        &c.depositor_ata,
        &attacker_treasury,
        &c.token,
        None,
        50_000,
        0,
    );
    let meta = c
        .env
        .send_as(&[ix], &c.depositor, &[&asset])
        .expect("lands");
    let err = meta.err.clone().expect("must be refused");
    assert!(
        matches!(classify(&err), Reject::Anchor(_)),
        "the address = config.treasury constraint must refuse this, got {:?}\n{}",
        classify(&err),
        meta.logs.join("\n")
    );
}

#[test]
fn a8_a_fake_mpl_core_program_is_refused() {
    // `#[account(address = mpl_core::ID)]` on `mpl_core_program`. Without it a
    // caller could pass a program they control and have the "Core asset"
    // created by their own code.
    let c = setup("adv-a8", 400_000);
    let asset = solana_keypair::Keypair::new();

    let mut ix = create_token_lock_ix(
        &asset.pubkey(),
        &c.collection,
        &c.depositor.pubkey(),
        &c.mint,
        &c.depositor_ata,
        &c.treasury,
        &c.token,
        None,
        50_000,
        0,
    );
    // Index 12 is mpl_core_program in CreateTokenLock's account order.
    ix.accounts[12] = AccountMeta::new_readonly(addr(TOKEN_ID), false);

    let meta = c.env.send_as(&[ix], &c.depositor, &[&asset]).expect("lands");
    let err = meta.err.clone().expect("must be refused");
    assert!(
        matches!(classify(&err), Reject::Anchor(_)),
        "must be refused on the address constraint, got {:?}\n{}",
        classify(&err),
        meta.logs.join("\n")
    );
}

// ─────────────────────────────────────────────────────────────── atomicity ──

#[test]
fn a9_two_redemptions_in_one_transaction_roll_everything_back() {
    // The sharpest atomicity case. The first redemption would succeed; the
    // second hits the program's AlreadyRedeemed guard. Because they share a
    // transaction, the real banking stage must unwind BOTH — so the vault is
    // still full and the position is still ACTIVE afterwards.
    let c = setup("adv-a9", 600_000);
    let lock = locked(&c, 200_000, 0);

    let before_vault = c.env.token_amount(&lock.vault);
    let before_ata = c.env.token_amount(&c.depositor_ata);

    let ix = c.env.redeem_for(&lock, &c.depositor.pubkey(), 0);
    let (reject, meta) = c.env.send_err(
        "two redemptions in one transaction",
        &[ix.clone(), ix],
        &[&c.depositor],
    );
    assert_eq!(
        reject,
        Reject::Program(err::ALREADY_REDEEMED),
        "the second instruction must hit 6005, got {reject:?}\n{}",
        meta.logs.join("\n")
    );

    assert_eq!(c.env.token_amount(&lock.vault), before_vault, "the FIRST transfer must be rolled back");
    assert_eq!(c.env.token_amount(&c.depositor_ata), before_ata, "no payout survived");
    assert_eq!(
        c.env.position(&lock.position).stored_status,
        Position::ACTIVE,
        "the terminal status write must be rolled back too"
    );

    // And the position is still genuinely redeemable afterwards: the failed
    // transaction left no residue that blocks the real claim.
    c.env.send_ok(
        "redeem after the rolled-back attempt",
        &[c.env.redeem_for(&lock, &c.depositor.pubkey(), 0)],
        &[&c.depositor],
    );
    assert_eq!(c.env.token_amount(&lock.vault), 0);
}

#[test]
fn a10_a_failed_lock_leaves_no_position_no_nft_and_no_debit() {
    // An atomic create: charge the fee, move the tokens, write the position,
    // mint the asset. If any step fails there must be no state in which funds
    // are custodied without a redeemable credential.
    let c = setup("adv-a10", 400_000);
    let before = c.env.token_amount(&c.depositor_ata);

    // Fails on the amount: more than the depositor holds, so the token
    // transfer CPI fails AFTER the position init and the fee transfer.
    let asset = solana_keypair::Keypair::new();
    let (position, _) = position_pda(&asset.pubkey());
    let ix = create_token_lock_ix(
        &asset.pubkey(),
        &c.collection,
        &c.depositor.pubkey(),
        &c.mint,
        &c.depositor_ata,
        &c.treasury,
        &c.token,
        None,
        before + 1_000_000, // insufficient funds
        0,
    );
    let meta = c.env.send_as(&[ix], &c.depositor, &[&asset]).expect("lands");
    assert!(meta.err.is_some(), "an over-sized lock must fail");

    assert_eq!(c.env.token_amount(&c.depositor_ata), before, "no debit");
    assert!(c.env.position_opt(&position).is_none(), "no position account");
    assert!(
        c.env.account(&asset.pubkey()).expect("rpc").is_none(),
        "no Core asset was created"
    );
    let vault = ata(&position, &c.mint, &c.token);
    assert_eq!(c.env.token_amount_opt(&vault), None, "no vault was left behind");
}

#[test]
fn a11_a_zero_amount_lock_is_refused() {
    let c = setup("adv-a11", 200_000);
    let (reject, meta) = c.env.lock_rejected(
        "lock zero",
        &c.collection, &c.treasury, &c.mint, &c.token, &c.depositor, 0, 0, None,
    );
    assert_eq!(
        reject,
        Reject::Program(err::ZERO_AMOUNT),
        "must be 6007, got {reject:?}\n{}",
        meta.logs.join("\n")
    );
}

#[test]
fn a12_a_lock_longer_than_the_configured_maximum_is_refused() {
    let c = setup("adv-a12", 200_000);
    let (reject, meta) = c.env.lock_rejected(
        "lock for a century",
        &c.collection, &c.treasury, &c.mint, &c.token, &c.depositor, 50_000,
        i64::from(u32::MAX), None,
    );
    assert_eq!(
        reject,
        Reject::Program(err::DURATION_TOO_LONG),
        "must be 6011, got {reject:?}\n{}",
        meta.logs.join("\n")
    );
}

#[test]
fn a13_redeem_takes_no_admin_account_so_there_is_nothing_to_pause() {
    // SI-3.4 / I9, asserted structurally against the real instruction: the
    // redeem account list has exactly seven entries and none of them is the
    // config PDA or an authority. There is no pause flag to read and nobody to
    // ask, which is why no admin can block a withdrawal.
    let c = setup("adv-a13", 300_000);
    let lock = locked(&c, 80_000, 0);
    let ix: Instruction = c.env.redeem_for(&lock, &c.depositor.pubkey(), 0);

    assert_eq!(ix.accounts.len(), 7, "redeem must take exactly 7 accounts");
    let (config, _) = config_pda();
    assert!(
        !ix.accounts.iter().any(|m| m.pubkey == config),
        "redeem must not reference the config account"
    );
    // Exactly one signer: the claimant.
    assert_eq!(ix.accounts.iter().filter(|m| m.is_signer).count(), 1);
    assert_eq!(
        ix.accounts.iter().find(|m| m.is_signer).unwrap().pubkey,
        c.depositor.pubkey()
    );

    // And it really does work with that account list.
    c.env.send_ok("redeem", &[ix], &[&c.depositor]);
}
