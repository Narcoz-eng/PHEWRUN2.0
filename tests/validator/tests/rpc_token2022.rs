//! Token-2022 accepted and rejected cases, on a real validator.
//!
//! The LiteSVM `token2022.rs` and `transferfee.rs` suites cover the full
//! extension matrix far more cheaply. This file exists to confirm that the
//! same policy holds when the mint is created by the REAL Token-2022 program
//! on a cluster and read back over RPC — in particular that
//! `StateWithExtensions::unpack` behaves identically against account data that
//! travelled through the loader and the RPC encoder.
//!
//! Every test asserts the extension is actually present on the mint BEFORE
//! exercising our program. Without that, a mis-encoded initializer produces a
//! false pass on a mint that never had the extension in the first place.

use phew_validator_tests::*;
use solana_signer::Signer;

const T22_DECIMALS: u8 = 6;

struct Ctx {
    env: Env,
    collection: solana_address::Address,
    treasury: solana_address::Address,
    depositor: solana_keypair::Keypair,
}

fn setup(name: &str) -> Ctx {
    let env = env_or_fail();
    let (collection, treasury) = env.standard_setup(name).expect("setup");
    let depositor = env.funded(5 * LAMPORTS_PER_SOL).expect("fund depositor");
    Ctx { collection: collection.pubkey(), treasury, depositor, env }
}

/// Fund the depositor with a Token-2022 balance and return the ATA.
fn fund_t22(c: &Ctx, mint: &solana_address::Address, amount: u64) -> solana_address::Address {
    let t22 = addr(TOKEN22_ID);
    let a = c
        .env
        .create_ata(&c.depositor.pubkey(), mint, &t22)
        .expect("t22 ata");
    c.env.mint_to(&t22, mint, &a, amount).expect("mint t22");
    a
}

// ───────────────────────────────────────────────────────────────── ACCEPTED ──

#[test]
fn t1_a_plain_token_2022_mint_completes_the_whole_lifecycle() {
    let c = setup("t22-t1");
    let t22 = addr(TOKEN22_ID);
    let mint = c.env.create_t22_mint(T22_DECIMALS, &[]).expect("plain t22 mint");

    assert!(
        c.env.mint_extensions(&mint.pubkey()).is_empty(),
        "a no-extension mint must carry no TLV entries"
    );
    assert_eq!(c.env.mint_freeze_authority(&mint.pubkey()), None);

    fund_t22(&c, &mint.pubkey(), 500_000);
    let lock = c
        .env
        .create_lock(
            &c.collection, &c.treasury, &mint.pubkey(), &t22, &c.depositor, 150_000, 0, None,
        )
        .expect("lock a plain Token-2022 mint");

    assert_eq!(c.env.token_amount(&lock.vault), 150_000);
    let claimant_ata = ata(&c.depositor.pubkey(), &mint.pubkey(), &t22);
    let before = c.env.token_amount(&claimant_ata);

    let meta = c.env.send_ok(
        "redeem t22",
        &[c.env.redeem_for(&lock, &c.depositor.pubkey(), 0)],
        &[&c.depositor],
    );
    assert_eq!(
        c.env.token_amount(&claimant_ata),
        before + 150_000,
        "promised == delivered on Token-2022"
    );
    assert_eq!(c.env.token_amount(&lock.vault), 0);
    println!("t1 t22 redeem CU={:?}", meta.compute_units);
}

#[test]
fn t2_metadata_pointer_is_allow_listed() {
    let c = setup("t22-t2");
    let t22 = addr(TOKEN22_ID);
    // Points at itself, which is the usual arrangement.
    let probe = solana_keypair::Keypair::new();
    let mint = c
        .env
        .create_t22_mint(
            T22_DECIMALS,
            &[T22Ext::MetadataPointer { metadata: probe.pubkey() }],
        )
        .expect("metadata pointer mint");

    assert!(
        c.env.mint_extensions(&mint.pubkey()).contains(&18),
        "MetadataPointer (18) must be present: {:?}",
        c.env.mint_extensions(&mint.pubkey())
    );

    fund_t22(&c, &mint.pubkey(), 200_000);
    let lock = c
        .env
        .create_lock(
            &c.collection, &c.treasury, &mint.pubkey(), &t22, &c.depositor, 60_000, 0, None,
        )
        .expect("MetadataPointer is decorative and must be accepted");
    assert_eq!(c.env.token_amount(&lock.vault), 60_000);
}

#[test]
fn t3_a_zero_and_immutable_transfer_fee_is_the_one_accepted_fee_shape() {
    // The exact shape `validate_transfer_fee` admits: no config authority (so
    // SetTransferFee fails NoAuthorityExists forever) AND both fee entries 0.
    let c = setup("t22-t3");
    let t22 = addr(TOKEN22_ID);
    let mint = c
        .env
        .create_t22_mint(T22_DECIMALS, &[T22Ext::TransferFeeImmutableZero])
        .expect("zero immutable fee mint");

    assert!(
        c.env.mint_extensions(&mint.pubkey()).contains(&1),
        "TransferFeeConfig (1) must be present"
    );

    fund_t22(&c, &mint.pubkey(), 300_000);
    let lock = c
        .env
        .create_lock(
            &c.collection, &c.treasury, &mint.pubkey(), &t22, &c.depositor, 100_000, 0, None,
        )
        .expect("a provably-zero immutable fee must be accepted");

    // The point of admitting this shape at all: full par is delivered.
    let claimant_ata = ata(&c.depositor.pubkey(), &mint.pubkey(), &t22);
    let before = c.env.token_amount(&claimant_ata);
    c.env.send_ok(
        "redeem zero-fee t22",
        &[c.env.redeem_for(&lock, &c.depositor.pubkey(), 0)],
        &[&c.depositor],
    );
    assert_eq!(
        c.env.token_amount(&claimant_ata) - before,
        100_000,
        "shortfall must be exactly 0"
    );
}

// ───────────────────────────────────────────────────────────────── REJECTED ──

#[test]
fn t4_permanent_delegate_is_refused() {
    let c = setup("t22-t4");
    let t22 = addr(TOKEN22_ID);
    let mint = c
        .env
        .create_t22_mint(
            T22_DECIMALS,
            &[T22Ext::PermanentDelegate { delegate: c.depositor.pubkey() }],
        )
        .expect("permanent delegate mint");
    assert!(c.env.mint_extensions(&mint.pubkey()).contains(&12), "PermanentDelegate (12)");

    fund_t22(&c, &mint.pubkey(), 200_000);
    let (reject, meta) = c.env.lock_rejected(
        "lock a PermanentDelegate mint",
        &c.collection, &c.treasury, &mint.pubkey(), &t22, &c.depositor, 50_000, 0, None,
    );
    assert_eq!(
        reject,
        Reject::Program(err::UNSUPPORTED_MINT_EXTENSION),
        "must be 6012, got {reject:?}\n{}",
        meta.logs.join("\n")
    );
}

#[test]
fn t5_transfer_hook_is_refused() {
    // NEVER_ALLOWED because arbitrary code in the hook can make redemption
    // fail permanently, which strands the principal rather than merely
    // risking it.
    let c = setup("t22-t5");
    let t22 = addr(TOKEN22_ID);
    let hook = solana_keypair::Keypair::new();
    let mint = c
        .env
        .create_t22_mint(T22_DECIMALS, &[T22Ext::TransferHook { program: hook.pubkey() }])
        .expect("transfer hook mint");
    assert!(c.env.mint_extensions(&mint.pubkey()).contains(&14), "TransferHook (14)");

    fund_t22(&c, &mint.pubkey(), 200_000);
    let (reject, meta) = c.env.lock_rejected(
        "lock a TransferHook mint",
        &c.collection, &c.treasury, &mint.pubkey(), &t22, &c.depositor, 50_000, 0, None,
    );
    assert_eq!(
        reject,
        Reject::Program(err::UNSUPPORTED_MINT_EXTENSION),
        "must be 6012, got {reject:?}\n{}",
        meta.logs.join("\n")
    );
}

#[test]
fn t6_a_mutable_transfer_fee_authority_is_refused() {
    // R-06: the authority could call SetTransferFee with 10_000 bps after the
    // lock and confiscate the entire principal, with redemption still
    // "succeeding".
    let c = setup("t22-t6");
    let t22 = addr(TOKEN22_ID);
    let mint = c
        .env
        .create_t22_mint(T22_DECIMALS, &[T22Ext::TransferFee { bps: 0, max_fee: 0 }])
        .expect("mutable-authority fee mint");
    assert!(c.env.mint_extensions(&mint.pubkey()).contains(&1));

    fund_t22(&c, &mint.pubkey(), 200_000);
    let (reject, meta) = c.env.lock_rejected(
        "lock a mint whose fee authority is mutable",
        &c.collection, &c.treasury, &mint.pubkey(), &t22, &c.depositor, 50_000, 0, None,
    );
    // Note the fee is ZERO right now. It is refused for what it COULD become.
    assert_eq!(
        reject,
        Reject::Program(err::MUTABLE_TRANSFER_FEE),
        "must be 6020 even though the current fee is 0, got {reject:?}\n{}",
        meta.logs.join("\n")
    );
}

#[test]
fn t7_a_nonzero_immutable_fee_is_refused() {
    // Honest, static, unchangeable 5%. Still refused, because par is recorded
    // gross and the outbound transfer is taxed too: the protocol would promise
    // more than its redemption path can deliver.
    let c = setup("t22-t7");
    let t22 = addr(TOKEN22_ID);
    let mint = c
        .env
        .create_t22_mint(
            T22_DECIMALS,
            &[T22Ext::TransferFeeImmutable { bps: 500, max_fee: 1_000_000 }],
        )
        .expect("immutable 5% fee mint");

    fund_t22(&c, &mint.pubkey(), 200_000);
    let (reject, meta) = c.env.lock_rejected(
        "lock an honest 5% fee mint",
        &c.collection, &c.treasury, &mint.pubkey(), &t22, &c.depositor, 50_000, 0, None,
    );
    assert_eq!(
        reject,
        Reject::Program(err::NON_ZERO_TRANSFER_FEE),
        "must be 6021, got {reject:?}\n{}",
        meta.logs.join("\n")
    );
}

#[test]
fn t8_a_legacy_mint_with_a_freeze_authority_is_refused() {
    // T-1b. `freeze_authority` is a BASE mint field, not an extension, so no
    // extension allow-list can see it — and a plain legacy SPL mint with no
    // extensions whatsoever was the demonstrated permanent-fund-loss path.
    let c = setup("t22-t8");
    let token = addr(TOKEN_ID);
    let freezer = solana_keypair::Keypair::new();
    let mint = c
        .env
        .create_mint(6, Some(&freezer.pubkey()))
        .expect("mint with freeze authority");

    assert_eq!(
        c.env.mint_freeze_authority(&mint.pubkey()),
        Some(freezer.pubkey()),
        "the freeze authority must really be set"
    );

    let a = c
        .env
        .create_ata(&c.depositor.pubkey(), &mint.pubkey(), &token)
        .expect("ata");
    c.env.mint_to(&token, &mint.pubkey(), &a, 200_000).expect("mint");

    let (reject, meta) = c.env.lock_rejected(
        "lock a mint with a live freeze authority",
        &c.collection, &c.treasury, &mint.pubkey(), &token, &c.depositor, 50_000, 0, None,
    );
    assert_eq!(
        reject,
        Reject::Program(err::MINT_HAS_FREEZE_AUTHORITY),
        "must be 6022, got {reject:?}\n{}",
        meta.logs.join("\n")
    );
}

#[test]
fn t9_the_negative_control_a_mint_with_no_freeze_authority_is_accepted() {
    // Without this, t8 could be passing because of something unrelated to the
    // freeze authority. Same code path, one field different.
    let c = setup("t22-t9");
    let token = addr(TOKEN_ID);
    let mint = c.env.create_mint(6, None).expect("mint without freeze authority");
    assert_eq!(c.env.mint_freeze_authority(&mint.pubkey()), None);

    let a = c
        .env
        .create_ata(&c.depositor.pubkey(), &mint.pubkey(), &token)
        .expect("ata");
    c.env.mint_to(&token, &mint.pubkey(), &a, 200_000).expect("mint");

    let lock = c
        .env
        .create_lock(
            &c.collection, &c.treasury, &mint.pubkey(), &token, &c.depositor, 50_000, 0, None,
        )
        .expect("a mint with no freeze authority must be accepted");
    assert_eq!(c.env.token_amount(&lock.vault), 50_000);
}

#[test]
fn t10_the_admin_override_cannot_admit_a_never_allowed_extension() {
    // An admin must not be able to approve a mint that could trap user funds.
    // `allow_mint` can admit an UNREVIEWED extension; it can never admit one
    // from NEVER_ALLOWED, and the transfer-fee and freeze checks are not
    // gated on it either.
    let c = setup("t22-t10");
    let t22 = addr(TOKEN22_ID);
    let mint = c
        .env
        .create_t22_mint(
            T22_DECIMALS,
            &[T22Ext::PermanentDelegate { delegate: c.depositor.pubkey() }],
        )
        .expect("permanent delegate mint");

    // The protocol authority is this suite's payer, since it ran `initialize`
    // first on a fresh cluster. On a reused cluster the config may belong to
    // another suite's payer, in which case allow_mint is refused with 6003 and
    // the override path is simply not exercised — reported, not silently
    // passed.
    let allow = c.env.send(&[allow_mint_ix(&c.env.payer.pubkey(), &mint.pubkey())], &[]);
    let allowed = match allow {
        Ok(m) if m.succeeded() => true,
        Ok(m) => {
            let e = m.err.unwrap_or_default();
            assert!(
                classify(&e) == Reject::Program(err::NOT_AUTHORITY) || e.contains("already in use"),
                "allow_mint failed unexpectedly: {e}\n{}",
                m.logs.join("\n")
            );
            // The stated subject - "the override cannot admit a
            // NEVER_ALLOWED extension" - cannot be exercised without an
            // override. What follows still asserts the weaker proposition
            // that the mint is refused, which `t4` already covers, so this
            // test must NOT be counted as coverage. Recorded as
            // INCONCLUSIVE; the run-level audit in `outcome::audit` decides.
            //
            // In CI run #19 this branch was taken and the test reported `ok`,
            // and the `>= 63 passed` gate counted it. That is the defect this
            // records away.
            phew_validator_tests::record(
                "t10_the_admin_override_cannot_admit_a_never_allowed_extension",
                phew_validator_tests::Outcome::Inconclusive,
                &format!(
                    "allow_mint refused ({e}); the config's protocol authority \
                     belongs to another suite on this shared cluster, so there \
                     was no override to test"
                ),
            );
            println!("t10: allow_mint not available on this cluster ({e}); override path NOT exercised -> INCONCLUSIVE");
            false
        }
        Err(e) => panic!("allow_mint never landed: {e}"),
    };

    fund_t22(&c, &mint.pubkey(), 200_000);
    let (allow_pda, _) = mint_allow_pda(&mint.pubkey());
    let (reject, meta) = c.env.lock_rejected(
        "lock a NEVER_ALLOWED mint WITH the admin override present",
        &c.collection,
        &c.treasury,
        &mint.pubkey(),
        &t22,
        &c.depositor,
        50_000,
        0,
        if allowed { Some(&allow_pda) } else { None },
    );
    assert_eq!(
        reject,
        Reject::Program(err::UNSUPPORTED_MINT_EXTENSION),
        "the override must NOT admit a NEVER_ALLOWED extension, got {reject:?}\n{}",
        meta.logs.join("\n")
    );

    // Only now, and only if the override was actually present, has the stated
    // subject been exercised.
    if allowed {
        phew_validator_tests::record(
            "t10_the_admin_override_cannot_admit_a_never_allowed_extension",
            phew_validator_tests::Outcome::Pass,
            "allow_mint succeeded, the mint_allow PDA was passed to the lock, \
             and the NEVER_ALLOWED extension was still refused",
        );
    }
}
