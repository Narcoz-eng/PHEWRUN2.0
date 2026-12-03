//! The full Token Lock lifecycle, on a real validator.
//!
//! EXECUTED AGAINST A REAL VALIDATOR. Every assertion below reads state back
//! over RPC from a cluster that deployed `phew_lock` through the BPF loader.
//!
//! What this adds over the LiteSVM `lifecycle.rs`, specifically:
//!
//!   * the program was loaded by the loader, not installed into a VM;
//!   * the clock is the cluster's, so expiry is waited out rather than warped;
//!   * replay is judged by the real banking stage's deduplication, not by an
//!     in-process send path;
//!   * every rejection carries a real compute cost and a real log.

use phew_validator_tests::*;
use solana_signer::Signer;
use std::thread::sleep;
use std::time::{Duration, Instant};

/// Wait until the cluster's own clock passes `ts`.
///
/// Polls block time rather than sleeping blind: the validator's notion of now
/// advances with slots, and asserting on the host's clock would make the test
/// flaky on a loaded CI runner.
fn wait_until(env: &Env, ts: i64) {
    let deadline = Instant::now() + Duration::from_secs(90);
    loop {
        let now = env.cluster_time().expect("cluster time");
        if now >= ts {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "cluster clock did not reach {ts} within 90s (now {now})"
        );
        sleep(Duration::from_millis(400));
    }
}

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

    let mint = env.create_mint(6, None).expect("create mint");
    let depositor = env.funded(5 * LAMPORTS_PER_SOL).expect("fund depositor");
    let depositor_ata = env
        .create_ata(&depositor.pubkey(), &mint.pubkey(), &token)
        .expect("depositor ata");
    env.mint_to(&token, &mint.pubkey(), &depositor_ata, supply)
        .expect("mint supply");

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

#[test]
fn v1_create_lock_takes_real_custody() {
    let c = setup("recon-v1", 1_000_000);
    let before = c.env.token_amount(&c.depositor_ata);

    let lock = c
        .env
        .create_lock(
            &c.collection, &c.treasury, &c.mint, &c.token, &c.depositor, 250_000, 3600, None,
        )
        .expect("create lock");

    // The vault holds the principal, and the depositor is debited exactly.
    assert_eq!(c.env.token_amount(&lock.vault), 250_000, "vault must hold the principal");
    assert_eq!(c.env.token_amount(&c.depositor_ata), before - 250_000);

    let p = c.env.position(&lock.position);
    assert_eq!(p.amount_received, 250_000, "par is what ARRIVED in the vault");
    assert_eq!(p.stored_status, Position::ACTIVE);
    assert_eq!(p.asset, lock.asset.pubkey());
    assert_eq!(p.token_mint, c.mint);
    assert_eq!(p.token_program, c.token);
    assert_eq!(p.original_depositor, c.depositor.pubkey());
    assert_eq!(p.disposition, None);

    // The vault's authority is the position PDA, which only `redeem` can sign
    // for. Verified structurally: the vault address IS the ATA of the PDA.
    assert_eq!(lock.vault, ata(&lock.position, &c.mint, &c.token));

    println!(
        "v1 create_token_lock: sig={} CU={:?}",
        lock.create_signature, lock.create_cu
    );
}

#[test]
fn v2_the_nft_is_owned_by_the_depositor() {
    let c = setup("recon-v2", 500_000);
    let lock = c
        .env
        .create_lock(
            &c.collection, &c.treasury, &c.mint, &c.token, &c.depositor, 100_000, 3600, None,
        )
        .expect("create lock");

    // Read back from the real Core account, not from our own record.
    assert_eq!(
        c.env.asset_owner(&lock.asset.pubkey()),
        c.depositor.pubkey(),
        "the Core asset must be owned by the depositor"
    );
}

#[test]
fn v3_v4_v5_transfer_then_only_the_new_owner_can_redeem() {
    // Zero-duration lock: unlock_ts == created_ts, and the program's boundary
    // is inclusive (`now >= unlock_ts`), so it is redeemable immediately. This
    // is the Vault NFT product, not an edge case.
    let c = setup("recon-v3", 900_000);
    let lock = c
        .env
        .create_lock(
            &c.collection, &c.treasury, &c.mint, &c.token, &c.depositor, 300_000, 0, None,
        )
        .expect("create lock");

    let buyer = c.env.funded(2 * LAMPORTS_PER_SOL).expect("fund buyer");
    let buyer_ata = c
        .env
        .create_ata(&buyer.pubkey(), &c.mint, &c.token)
        .expect("buyer ata");

    // ── v3: transfer the NFT while the position is live ────────────────────
    c.env.send_ok(
        "transfer asset",
        &[transfer_asset_ix(
            &lock.asset.pubkey(),
            &c.collection,
            &c.depositor.pubkey(),
            &c.depositor.pubkey(),
            &buyer.pubkey(),
        )],
        &[&c.depositor],
    );
    assert_eq!(
        c.env.asset_owner(&lock.asset.pubkey()),
        buyer.pubkey(),
        "ownership must have moved on chain"
    );

    // The position's terms are untouched by a transfer.
    let p = c.env.position(&lock.position);
    assert_eq!(p.amount_received, 300_000);
    assert_eq!(p.stored_status, Position::ACTIVE);
    assert_eq!(p.original_depositor, c.depositor.pubkey(), "the depositor record is history, not authority");

    // ── v4: the former owner can no longer redeem ─────────────────────────
    let (reject, meta) = c.env.send_err(
        "redeem by the former owner",
        &[c.env.redeem_for(&lock, &c.depositor.pubkey(), 0)],
        &[&c.depositor],
    );
    assert_eq!(
        reject,
        Reject::Program(err::NOT_ASSET_OWNER),
        "must be 6000 NotAssetOwner, got {reject:?}\n{}",
        meta.logs.join("\n")
    );
    // Nothing moved.
    assert_eq!(c.env.token_amount(&lock.vault), 300_000);
    assert_eq!(c.env.position(&lock.position).stored_status, Position::ACTIVE);

    // ── v5: the new owner can ─────────────────────────────────────────────
    let redeem = c.env.send_ok(
        "redeem by the new owner",
        &[c.env.redeem_for(&lock, &buyer.pubkey(), 0)],
        &[&buyer],
    );
    println!("v5 redeem: sig={} CU={:?}", redeem.signature, redeem.compute_units);

    assert_eq!(c.env.token_amount(&buyer_ata), 300_000, "promised == delivered");
    assert_eq!(c.env.token_amount(&lock.vault), 0, "the vault must be drained");

    let p = c.env.position(&lock.position);
    assert_eq!(p.stored_status, Position::REDEEMED);
    assert_eq!(p.redeemed_amount, 300_000);
    // OWNER DECISION 2026-12-03: the redeemer's choice is accepted for wire
    // compatibility and NEVER stored. `redeem` always records `Keep`, so no
    // previous owner's preference can become a stored instruction a stranger
    // could execute against a later owner. This call passed disposition = 0
    // (Burn) and the position records 1 (Keep).
    assert_eq!(
        p.disposition,
        Some(1),
        "the redeemer asked for BURN(0); the position must record KEEP(1)"
    );
    assert!(p.redeemed_ts > 0, "redeemed_ts must be the cluster's clock");
}

#[test]
fn v6_redemption_before_expiry_is_refused() {
    let c = setup("recon-v6", 400_000);
    let lock = c
        .env
        .create_lock(
            &c.collection, &c.treasury, &c.mint, &c.token, &c.depositor, 120_000, 3600, None,
        )
        .expect("create lock");
    c.env
        .create_ata(&c.depositor.pubkey(), &c.mint, &c.token)
        .expect("ata");

    let (reject, meta) = c.env.send_err(
        "redeem while locked",
        &[c.env.redeem_for(&lock, &c.depositor.pubkey(), 0)],
        &[&c.depositor],
    );
    assert_eq!(
        reject,
        Reject::Program(err::LOCK_STILL_ACTIVE),
        "must be 6004 LockStillActive, got {reject:?}\n{}",
        meta.logs.join("\n")
    );
    assert_eq!(c.env.token_amount(&lock.vault), 120_000, "custody is intact");
}

#[test]
fn v7_a_short_lock_becomes_redeemable_when_the_real_clock_passes_it() {
    // The one thing LiteSVM cannot test: the boundary crossed by the cluster's
    // own clock rather than by setting a sysvar.
    let c = setup("recon-v7", 400_000);
    let lock = c
        .env
        .create_lock(
            &c.collection, &c.treasury, &c.mint, &c.token, &c.depositor, 80_000, 8, None,
        )
        .expect("create lock");
    let ata_ = c
        .env
        .create_ata(&c.depositor.pubkey(), &c.mint, &c.token)
        .expect("ata");

    let unlock_ts = c.env.position(&lock.position).unlock_ts;

    // Before: refused.
    let (reject, _) = c.env.send_err(
        "redeem before the real clock reaches unlock_ts",
        &[c.env.redeem_for(&lock, &c.depositor.pubkey(), 1)],
        &[&c.depositor],
    );
    assert_eq!(reject, Reject::Program(err::LOCK_STILL_ACTIVE));

    // After: allowed.
    wait_until(&c.env, unlock_ts);
    let before = c.env.token_amount(&ata_);
    c.env.send_ok(
        "redeem after the real clock passes unlock_ts",
        &[c.env.redeem_for(&lock, &c.depositor.pubkey(), 1)],
        &[&c.depositor],
    );
    assert_eq!(c.env.token_amount(&ata_), before + 80_000);
    assert_eq!(c.env.position(&lock.position).disposition, Some(1), "KEEP");
}

#[test]
fn v8_v9_duplicate_redemption_and_replay_are_different_rejections() {
    let c = setup("recon-v8", 700_000);
    let lock = c
        .env
        .create_lock(
            &c.collection, &c.treasury, &c.mint, &c.token, &c.depositor, 200_000, 0, None,
        )
        .expect("create lock");
    let ata_ = c
        .env
        .create_ata(&c.depositor.pubkey(), &c.mint, &c.token)
        .expect("ata");

    let ix = c.env.redeem_for(&lock, &c.depositor.pubkey(), 0);

    // The claimant here IS the depositor, so this account still holds the
    // 500_000 that was never locked. Assert the DELTA, not the balance — the
    // first version of this test asserted `== 200_000` and failed against a
    // real validator with left: 700000, right: 200000. The program was correct
    // (500_000 remaining + 200_000 redeemed); the assertion was wrong.
    let before = c.env.token_amount(&ata_);

    // Build the first attempt and keep its exact bytes for the replay.
    let tx = c
        .env
        .build_with_payer(&[ix.clone()], &c.depositor, &[])
        .expect("build");
    let first = c.env.submit(&tx).expect("first redeem lands");
    assert!(first.succeeded(), "{:?}", first.err);
    assert_eq!(c.env.token_amount(&ata_), before + 200_000);

    // ── v8: REPLAY — byte-identical transaction, same blockhash ───────────
    // The real banking stage must dedupe this. It proves nothing about the
    // program's own guard, and conflating the two would be the easiest way to
    // fake a passing double-redemption result.
    let replay = c.env.submit(&tx);
    match replay {
        Err(e) => assert_eq!(
            classify(&e),
            Reject::RuntimeDedup,
            "an identical resubmission must be deduplicated by the runtime, got {e}"
        ),
        Ok(meta) => assert_eq!(
            meta.signature, first.signature,
            "the same signature came back, which is deduplication by definition"
        ),
    }

    // ── v9: DUPLICATE — a genuinely new transaction reaching the program ──
    // A fresh blockhash makes this a different transaction, so the runtime has
    // no reason to dedupe it and the program's own AlreadyRedeemed guard is
    // what must refuse it.
    let (reject, meta) = c.env.send_err(
        "second redemption as a new transaction",
        &[ix],
        &[&c.depositor],
    );
    assert_eq!(
        reject,
        Reject::Program(err::ALREADY_REDEEMED),
        "must be the program's 6005, not runtime deduplication, got {reject:?}\n{}",
        meta.logs.join("\n")
    );

    // The payout happened exactly once.
    assert_eq!(c.env.token_amount(&ata_), before + 200_000, "paid exactly once");
    assert_eq!(c.env.token_amount(&lock.vault), 0);
    assert_eq!(c.env.position(&lock.position).redeemed_amount, 200_000);
}

#[test]
fn v10_finalize_nft_is_permissionless_and_idempotent() {
    let c = setup("recon-v10", 300_000);
    let lock = c
        .env
        .create_lock(
            &c.collection, &c.treasury, &c.mint, &c.token, &c.depositor, 90_000, 0, None,
        )
        .expect("create lock");
    c.env
        .create_ata(&c.depositor.pubkey(), &c.mint, &c.token)
        .expect("ata");

    // Before redemption it must refuse: there is no disposition to apply.
    let stranger = c.env.funded(LAMPORTS_PER_SOL).expect("fund stranger");
    let (reject, _) = c.env.send_err(
        "finalize before redemption",
        &[finalize_nft_ix(&lock.position, &stranger.pubkey())],
        &[&stranger],
    );
    assert_eq!(reject, Reject::Program(err::BAD_STATE));

    c.env.send_ok(
        "redeem",
        &[c.env.redeem_for(&lock, &c.depositor.pubkey(), 0)],
        &[&c.depositor],
    );

    // Permissionless: a third party with no relationship to the position can
    // land it, which is what keeps a stalled crank from mattering.
    let m1 = c.env.send_ok(
        "finalize by a stranger",
        &[finalize_nft_ix(&lock.position, &stranger.pubkey())],
        &[&stranger],
    );
    // Idempotent: it can be landed again, forever, with no financial effect.
    let m2 = c.env.send_ok(
        "finalize again",
        &[finalize_nft_ix(&lock.position, &stranger.pubkey())],
        &[&stranger],
    );
    assert_ne!(m1.signature, m2.signature);
    assert_eq!(c.env.token_amount(&lock.vault), 0);
    println!("v10 finalize_nft CU={:?}", m1.compute_units);
}
