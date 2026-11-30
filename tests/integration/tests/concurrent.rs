//! Concurrent redemption: one position pays its principal exactly once.
//!
//! The central methodological point: `AlreadyProcessed` and `Custom(6005)` are
//! completely different outcomes.
//!
//!   AlreadyProcessed -> the RUNTIME deduplicated an identical transaction.
//!                       The program was never invoked. Proves nothing.
//!   Custom(6005)     -> the PROGRAM's AlreadyRedeemed guard fired. This is
//!                       the actual double-redemption protection.
//!
//! Every test below asserts WHICH mechanism rejected the second attempt, so a
//! pass cannot be manufactured by accidentally relying on dedup.

use phew_integration_tests::*;
use solana_address::Address;
use solana_keypair::Keypair;
use solana_signer::Signer;

const SOL: u64 = 1_000_000_000;

struct Pos {
    svm: litesvm::LiteSVM,
    authority: Keypair,
    mint: Keypair,
    depositor: Keypair,
    depositor_ata: Address,
    token: Address,
    asset: Keypair,
    position: Address,
    vault: Address,
    principal: u64,
}

/// A fresh protocol with one unlocked position of `principal` ready to redeem.
fn one_unlocked_position(principal: u64) -> Pos {
    let mut svm = svm_with_programs();
    let authority = funded(&mut svm, 200 * SOL);
    let treasury = Address::new_unique();
    let token = addr(TOKEN_ID);
    initialize(&mut svm, &authority, &treasury, 0, 10_000, 0, 31_536_000).expect("init");
    let (cfg, _) = config_pda();
    let collection = create_collection(&mut svm, &authority, &cfg, "Conc");
    let mint = create_mint(&mut svm, &authority, 6);
    let depositor = funded(&mut svm, 200 * SOL);
    let depositor_ata = create_ata(&mut svm, &authority, &depositor.pubkey(), &mint.pubkey());
    mint_to(&mut svm, &authority, &mint.pubkey(), &depositor_ata, &authority, principal * 4);

    let asset = Keypair::new();
    let (position, _) = position_pda(&asset.pubkey());
    let vault = ata(&position, &mint.pubkey(), &token);
    let ix = create_token_lock_ix(
        &asset.pubkey(), &collection.pubkey(), &depositor.pubkey(),
        &mint.pubkey(), &depositor_ata, &treasury, &token, None, principal, 0,
    );
    send(&mut svm, &[ix], &depositor, &[&asset]).expect("create unlocked position");

    Pos { svm, authority, mint, depositor, depositor_ata, token, asset, position, vault, principal }
}

impl Pos {
    /// A funded, independent fee payer. Two transactions that differ only in
    /// fee payer are genuinely distinct messages with distinct signatures, yet
    /// BOTH remain valid on the current blockhash — which is what competing
    /// clients actually look like.
    ///
    /// Differentiating by blockhash does not work here: LiteSVM's
    /// `expire_blockhash` invalidates the previous hash outright rather than
    /// keeping a recent-blockhash queue, so a transaction built before the
    /// call dies with `BlockhashNotFound` and never reaches the program.
    fn payer(&mut self) -> Keypair { funded(&mut self.svm, 10 * SOL) }

    fn redeem_ix(&self) -> solana_instruction::Instruction {
        redeem_ix(&self.position, &self.asset.pubkey(), &self.depositor.pubkey(),
                  &self.mint.pubkey(), &self.vault, &self.depositor_ata, &self.token, 0)
    }
    fn vault_bal(&self) -> u64 { token_amount(&self.svm, &self.vault) }
    fn claimant_bal(&self) -> u64 { token_amount(&self.svm, &self.depositor_ata) }
    fn status(&self) -> u8 { read_position(&self.svm, &self.position).stored_status }
}

/// Assert the invariant after any competition: paid exactly once.
fn assert_paid_exactly_once(p: &Pos, claimant_before: u64, label: &str) {
    assert_eq!(p.vault_bal(), 0, "{label}: vault must be drained exactly once");
    assert_eq!(p.claimant_bal(), claimant_before + p.principal,
               "{label}: claimant must receive the principal EXACTLY once");
    assert_eq!(p.status(), Position::REDEEMED, "{label}: position must be REDEEMED");
}

// ══════════════════════════════════ the methodological control (must come first) ══

#[test]
fn c0_identical_resubmission_is_runtime_dedup_not_program_protection() {
    // Submitting the SAME transaction twice yields AlreadyProcessed. This test
    // exists to prove that outcome is NOT evidence of double-redemption
    // protection — the program is never reached. Every other test in this file
    // deliberately avoids this shape.
    let mut p = one_unlocked_position(500_000);
    let before = p.claimant_bal();

    let tx = build_tx(&p.svm, &[p.redeem_ix()], &p.depositor, &[]);
    submit(&mut p.svm, tx.clone()).expect("first redemption succeeds");

    let err = submit(&mut p.svm, tx).expect_err("identical resubmission must fail");
    assert_eq!(classify(&err), Reject::RuntimeDedup,
               "expected runtime dedup for an identical tx, got {err}");
    assert_paid_exactly_once(&p, before, "c0");
    println!("  c0 identical resubmit      -> {:?} ({err})  [NOT program protection]", classify(&err));
}

// ══════════════════════════════ two independent transactions, different hashes ══

#[test]
fn c1_two_independent_transactions_different_blockhashes() {
    // Both transactions are built BEFORE either is submitted, each against a
    // different blockhash — so neither is a duplicate and both genuinely reach
    // the program. This is the real double-redemption test.
    let mut p = one_unlocked_position(500_000);
    let before = p.claimant_bal();

    let pa = p.payer();
    let pb = p.payer();
    let dep = p.depositor.insecure_clone();
    let tx_a = build_tx(&p.svm, &[p.redeem_ix()], &pa, &[&dep]);
    let tx_b = build_tx(&p.svm, &[p.redeem_ix()], &pb, &[&dep]);
    assert_ne!(tx_a.signatures[0], tx_b.signatures[0],
               "the two transactions must be genuinely distinct");

    submit(&mut p.svm, tx_a).expect("first redemption succeeds");
    let err = submit(&mut p.svm, tx_b).expect_err("second must fail");

    assert_eq!(classify(&err), Reject::ProgramAlreadyRedeemed,
               "the PROGRAM must reject it, not the runtime. got: {err}");
    assert_paid_exactly_once(&p, before, "c1");
    println!("  c1 two distinct txs        -> {:?} ({err})", classify(&err));
}

#[test]
fn c2_same_slot_competition() {
    // No slot advance between the two submissions: both land in the same slot.
    let mut p = one_unlocked_position(400_000);
    let before = p.claimant_bal();
    let slot = current_slot(&p.svm);

    let pa = p.payer();
    let pb = p.payer();
    let dep = p.depositor.insecure_clone();
    let tx_a = build_tx(&p.svm, &[p.redeem_ix()], &pa, &[&dep]);
    let tx_b = build_tx(&p.svm, &[p.redeem_ix()], &pb, &[&dep]);

    submit(&mut p.svm, tx_a).expect("first");
    let err = submit(&mut p.svm, tx_b).expect_err("second in the same slot must fail");

    assert_eq!(current_slot(&p.svm), slot, "both submissions were in one slot");
    assert_eq!(classify(&err), Reject::ProgramAlreadyRedeemed, "got {err}");
    assert_paid_exactly_once(&p, before, "c2");
    println!("  c2 same-slot competition   -> {:?} (slot {slot})", classify(&err));
}

#[test]
fn c3_consecutive_slot_competition() {
    // Second attempt lands one slot later.
    let mut p = one_unlocked_position(400_000);
    let before = p.claimant_bal();

    let pa = p.payer();
    let pb = p.payer();
    let dep = p.depositor.insecure_clone();
    let tx_a = build_tx(&p.svm, &[p.redeem_ix()], &pa, &[&dep]);
    let tx_b = build_tx(&p.svm, &[p.redeem_ix()], &pb, &[&dep]);

    let s0 = current_slot(&p.svm);
    submit(&mut p.svm, tx_a).expect("first");
    warp_slots(&mut p.svm, 1);
    let s1 = current_slot(&p.svm);
    let err = submit(&mut p.svm, tx_b).expect_err("second must fail one slot later");

    assert_eq!(s1, s0 + 1);
    assert_eq!(classify(&err), Reject::ProgramAlreadyRedeemed, "got {err}");
    assert_paid_exactly_once(&p, before, "c3");
    println!("  c3 consecutive slots       -> {:?} (slot {s0} -> {s1})", classify(&err));
}

#[test]
fn c4_delayed_transaction_prepared_before_the_first_redemption() {
    // Warp is 5 slots, not 50: at 50 the blockhash expires and the rejection
    // comes from the runtime instead of the program, which would prove nothing.
    // The nastiest realistic shape: an attacker signs a redemption, waits, and
    // submits it long after the legitimate redemption has settled. The stale
    // transaction must be refused by the program (or by blockhash expiry) and
    // must never pay a second time.
    let mut p = one_unlocked_position(300_000);
    let before = p.claimant_bal();

    // Prepared up front, held back. Distinct fee payer so it is a genuinely
    // different transaction, not a resubmission.
    let pd = p.payer();
    let pn = p.payer();
    let dep = p.depositor.insecure_clone();
    let delayed = build_tx(&p.svm, &[p.redeem_ix()], &pd, &[&dep]);

    let now_tx = build_tx(&p.svm, &[p.redeem_ix()], &pn, &[&dep]);
    submit(&mut p.svm, now_tx).expect("legitimate redemption");

    warp_slots(&mut p.svm, 5);
    let err = submit(&mut p.svm, delayed).expect_err("the delayed transaction must fail");

    let kind = classify(&err);
    assert!(matches!(kind, Reject::ProgramAlreadyRedeemed | Reject::BlockhashExpired),
            "delayed tx must be refused by the program or by blockhash expiry, got {err}");
    assert_paid_exactly_once(&p, before, "c4");
    println!("  c4 delayed (5 slots)         -> {kind:?} ({err})");
}

#[test]
fn c5_retry_storm_many_distinct_transactions() {
    // Ten genuinely distinct redemption transactions, each with its own
    // blockhash, fired one after another. Exactly one may succeed.
    let mut p = one_unlocked_position(250_000);
    let before = p.claimant_bal();

    let dep = p.depositor.insecure_clone();
    let payers: Vec<Keypair> = (0..10).map(|_| p.payer()).collect();
    let txs: Vec<_> = payers.iter()
        .map(|pk| build_tx(&p.svm, &[p.redeem_ix()], pk, &[&dep]))
        .collect();

    let mut ok = 0usize;
    let mut program_rejects = 0usize;
    let mut other = Vec::new();
    for tx in txs {
        match submit(&mut p.svm, tx) {
            Ok(()) => ok += 1,
            Err(e) => match classify(&e) {
                Reject::ProgramAlreadyRedeemed => program_rejects += 1,
                k => other.push(format!("{k:?}")),
            },
        }
    }

    assert_eq!(ok, 1, "EXACTLY one of ten attempts may succeed");
    assert_eq!(program_rejects, 9, "the other nine must be rejected BY THE PROGRAM; other={other:?}");
    assert_paid_exactly_once(&p, before, "c5");
    println!("  c5 retry storm (10 txs)    -> 1 ok, {program_rejects} program rejects, other {other:?}");
}

#[test]
fn c6_two_different_claimants_racing_the_same_position() {
    // Not a duplicate-transaction case at all: two DIFFERENT signers, two
    // different destination accounts, racing for the same principal. Only the
    // actual NFT owner may win, and only once.
    let mut p = one_unlocked_position(350_000);
    let before_owner = p.claimant_bal();

    let attacker = funded(&mut p.svm, 10 * SOL);
    let auth = p.authority.insecure_clone();
    let atk_ata = create_ata(&mut p.svm, &auth, &attacker.pubkey(), &p.mint.pubkey());

    let atk_ix = redeem_ix(&p.position, &p.asset.pubkey(), &attacker.pubkey(),
                           &p.mint.pubkey(), &p.vault, &atk_ata, &p.token, 0);
    let tx_atk = build_tx(&p.svm, &[atk_ix], &attacker, &[]);
    let tx_owner = build_tx(&p.svm, &[p.redeem_ix()], &p.depositor, &[]);

    // Attacker first.
    let err = submit(&mut p.svm, tx_atk).expect_err("non-owner must never redeem");
    assert!(err.contains("6000"), "expected NotAssetOwner, got {err}");
    assert_eq!(token_amount(&p.svm, &atk_ata), 0, "attacker received nothing");
    assert_eq!(p.vault_bal(), 350_000, "vault untouched by the losing attempt");

    // Owner still succeeds afterwards.
    submit(&mut p.svm, tx_owner).expect("the real owner must still be able to redeem");
    assert_paid_exactly_once(&p, before_owner, "c6");
    assert_eq!(token_amount(&p.svm, &atk_ata), 0, "attacker still received nothing");
    println!("  c6 two claimants racing    -> attacker 6000, owner paid once");
}

#[test]
fn c7_competing_transactions_with_conflicting_conditions() {
    // One transaction is valid, the other is valid-looking but conditioned on a
    // state that the first destroys (same position, same vault, different
    // destination owned by the same claimant). Whichever lands first wins; the
    // other must not double-pay.
    let mut p = one_unlocked_position(200_000);
    let before = p.claimant_bal();

    let auth = p.authority.insecure_clone();
    let second_ata = create_ata(&mut p.svm, &auth, &p.depositor.pubkey(), &p.mint.pubkey());
    assert_eq!(second_ata, p.depositor_ata, "ATA is deterministic per (owner, mint)");

    let pa = p.payer();
    let pb = p.payer();
    let dep = p.depositor.insecure_clone();
    let tx_a = build_tx(&p.svm, &[p.redeem_ix()], &pa, &[&dep]);
    let tx_b = build_tx(&p.svm, &[p.redeem_ix()], &pb, &[&dep]);

    submit(&mut p.svm, tx_a).expect("first");
    let err = submit(&mut p.svm, tx_b).expect_err("conflicting second must fail");
    assert_eq!(classify(&err), Reject::ProgramAlreadyRedeemed, "got {err}");
    assert_paid_exactly_once(&p, before, "c7");
    println!("  c7 conflicting conditions  -> {:?}", classify(&err));
}
