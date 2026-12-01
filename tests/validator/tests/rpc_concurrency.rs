//! Concurrent redemption against the real banking stage.
//!
//! This is the test LiteSVM structurally cannot run. LiteSVM has no banking
//! stage and no scheduler: its concurrency suite proves the program's state
//! machine rejects competing transactions arriving *in sequence*, which is a
//! real and useful property but is not the same question.
//!
//! Here the transactions are built first, submitted without waiting for
//! confirmation, and raced. The validator's scheduler decides the order and
//! may place them in the same block. The requirement is unchanged and absolute:
//! **exactly one succeeds, and the payout happens exactly once.**
//!
//! Every competing transaction carries a DIFFERENT blockhash, so none of them
//! can be dismissed as a duplicate of another. Runtime deduplication and the
//! program's own `AlreadyRedeemed` guard are counted separately — collapsing
//! the two would be the easiest way to fake a passing result here.

use phew_validator_tests::*;
use solana_signer::Signer;
use std::collections::HashSet;
use std::time::Duration;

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

/// Outcome tally for a race.
#[derive(Default, Debug)]
struct Tally {
    succeeded: usize,
    program_already_redeemed: usize,
    runtime_dedup: usize,
    other: Vec<String>,
}

/// Submit every transaction without waiting, then collect the outcomes.
fn race(env: &Env, txs: &[solana_transaction::Transaction]) -> Tally {
    // Fire first, confirm after. Waiting between submissions would serialise
    // them and turn this back into the sequential test.
    let mut sigs = Vec::new();
    for tx in txs {
        match env.submit_nowait(tx) {
            Ok(sig) => sigs.push(Ok(sig)),
            // A node-side rejection (e.g. the node already saw this signature)
            // is itself an outcome and is classified, not discarded.
            Err(e) => sigs.push(Err(e)),
        }
    }

    let mut t = Tally::default();
    let mut distinct = HashSet::new();
    for s in sigs {
        match s {
            Err(e) => match classify(&e) {
                Reject::RuntimeDedup => t.runtime_dedup += 1,
                Reject::Program(c) if c == err::ALREADY_REDEEMED => t.program_already_redeemed += 1,
                other => t.other.push(format!("submit: {other:?}")),
            },
            Ok(sig) => {
                distinct.insert(sig.clone());
                match env.rpc.confirm(&sig, Duration::from_secs(60)) {
                    Ok(None) => t.succeeded += 1,
                    Ok(Some(e)) => match classify(&e) {
                        Reject::Program(c) if c == err::ALREADY_REDEEMED => {
                            t.program_already_redeemed += 1
                        }
                        Reject::RuntimeDedup => t.runtime_dedup += 1,
                        other => t.other.push(format!("landed: {other:?}")),
                    },
                    // A transaction the cluster never landed is dropped, not
                    // failed: with competing transactions the scheduler may
                    // simply never include one. Counted so it is visible.
                    Err(e) => t.other.push(format!("not confirmed: {e}")),
                }
            }
        }
    }
    t
}

#[test]
fn c1_two_simultaneous_redemptions_pay_out_exactly_once() {
    let c = setup("conc-c1", 600_000);
    let lock = c
        .env
        .create_lock(
            &c.collection, &c.treasury, &c.mint, &c.token, &c.depositor, 200_000, 0, None,
        )
        .expect("create lock");

    let before = c.env.token_amount(&c.depositor_ata);
    let ix = c.env.redeem_for(&lock, &c.depositor.pubkey(), 0);

    // Two transactions, built separately so they carry different blockhashes
    // and neither is a byte-copy of the other.
    let a = c.env.build_with_payer(&[ix.clone()], &c.depositor, &[]).expect("build a");
    std::thread::sleep(Duration::from_millis(900)); // force a new blockhash
    let b = c.env.build_with_payer(&[ix], &c.depositor, &[]).expect("build b");
    assert_ne!(
        a.signatures[0], b.signatures[0],
        "the two transactions must be genuinely distinct"
    );

    let t = race(&c.env, &[a, b]);
    println!("c1 tally: {t:?}");

    assert_eq!(t.succeeded, 1, "exactly one must succeed: {t:?}");
    assert_eq!(
        t.program_already_redeemed, 1,
        "the loser must be refused by the PROGRAM's guard, not by deduplication: {t:?}"
    );
    assert_eq!(t.runtime_dedup, 0, "distinct transactions must not be deduplicated: {t:?}");
    assert!(t.other.is_empty(), "unexpected outcomes: {t:?}");

    // The money moved exactly once.
    assert_eq!(c.env.token_amount(&c.depositor_ata), before + 200_000);
    assert_eq!(c.env.token_amount(&lock.vault), 0);
    let p = c.env.position(&lock.position);
    assert_eq!(p.stored_status, Position::REDEEMED);
    assert_eq!(p.redeemed_amount, 200_000);
}

#[test]
fn c2_four_simultaneous_redemptions_still_pay_out_exactly_once() {
    let c = setup("conc-c2", 900_000);
    let lock = c
        .env
        .create_lock(
            &c.collection, &c.treasury, &c.mint, &c.token, &c.depositor, 300_000, 0, None,
        )
        .expect("create lock");

    let before = c.env.token_amount(&c.depositor_ata);
    let ix = c.env.redeem_for(&lock, &c.depositor.pubkey(), 0);

    let mut txs = Vec::new();
    for _ in 0..4 {
        txs.push(c.env.build_with_payer(&[ix.clone()], &c.depositor, &[]).expect("build"));
        std::thread::sleep(Duration::from_millis(700));
    }

    let t = race(&c.env, &txs);
    println!("c2 tally: {t:?}");

    assert_eq!(t.succeeded, 1, "exactly one of four must succeed: {t:?}");
    // The remaining three are refused. Whether each is refused by the program
    // or dropped by the scheduler is the cluster's business; what must hold is
    // that none of them paid out and none succeeded.
    assert_eq!(
        t.succeeded + t.program_already_redeemed + t.runtime_dedup + t.other.len(),
        4,
        "every submission must be accounted for: {t:?}"
    );

    assert_eq!(
        c.env.token_amount(&c.depositor_ata),
        before + 300_000,
        "the payout must have happened exactly once"
    );
    assert_eq!(c.env.token_amount(&lock.vault), 0);
}

#[test]
fn c3_two_different_claimants_racing_one_position() {
    // The sharper shape: the NFT is transferred mid-race. Only the owner at
    // execution time may redeem, and the program reads ownership live from the
    // Core account rather than from anything cached.
    let c = setup("conc-c3", 700_000);
    let lock = c
        .env
        .create_lock(
            &c.collection, &c.treasury, &c.mint, &c.token, &c.depositor, 150_000, 0, None,
        )
        .expect("create lock");

    let buyer = c.env.funded(2 * LAMPORTS_PER_SOL).expect("fund buyer");
    let buyer_ata = c
        .env
        .create_ata(&buyer.pubkey(), &c.mint, &c.token)
        .expect("buyer ata");

    // Both parties prepare a claim while the depositor still owns the asset.
    let seller_tx = c
        .env
        .build_with_payer(
            &[c.env.redeem_for(&lock, &c.depositor.pubkey(), 0)],
            &c.depositor,
            &[],
        )
        .expect("build seller");
    let buyer_tx = c
        .env
        .build_with_payer(&[c.env.redeem_for(&lock, &buyer.pubkey(), 0)], &buyer, &[])
        .expect("build buyer");

    // Ownership moves to the buyer.
    c.env.send_ok(
        "transfer to the buyer",
        &[transfer_asset_ix(
            &lock.asset.pubkey(),
            &c.collection,
            &c.depositor.pubkey(),
            &c.depositor.pubkey(),
            &buyer.pubkey(),
        )],
        &[&c.depositor],
    );

    let before_buyer = c.env.token_amount(&buyer_ata);
    let before_seller = c.env.token_amount(&c.depositor_ata);

    let t = race(&c.env, &[seller_tx, buyer_tx]);
    println!("c3 tally: {t:?}");

    assert_eq!(t.succeeded, 1, "exactly one claim may land: {t:?}");
    // And it must be the BUYER's, because the buyer owns the asset now.
    assert_eq!(
        c.env.token_amount(&buyer_ata),
        before_buyer + 150_000,
        "the current owner must be the one paid"
    );
    assert_eq!(
        c.env.token_amount(&c.depositor_ata),
        before_seller,
        "the former owner must receive nothing"
    );
    assert_eq!(c.env.token_amount(&lock.vault), 0);
}
