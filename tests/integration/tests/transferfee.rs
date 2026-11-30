//! R-06: Token-2022 transfer-fee integrity.
//!
//! The invariant: Phew Run must never promise a redeemable amount its actual
//! redemption path cannot deliver.
//!
//! Two defects were demonstrated against the pre-fix program and are recorded
//! here as the exploit scenarios these tests now close:
//!
//!  1. Outbound-fee shortfall on ANY fee-bearing mint. A static, honest 5 %
//!     mint: vault held 95_000, position promised 95_000, claimant received
//!     90_250. The outbound transfer is taxed too, and par did not account
//!     for it.
//!
//!  2. Total confiscation with a mutable fee authority. `SetTransferFee` to
//!     10_000 bps (100 %) with an unbounded `maximum_fee`, effective at
//!     `current_epoch + 2`. A position promising 99_000 redeemed
//!     *successfully*, the vault drained to 0, and the claimant received 0 —
//!     NFT consumed, principal gone.
//!
//! Both are now rejected before the lock is ever accepted.

use phew_integration_tests::*;
use solana_address::Address;
use solana_keypair::Keypair;
use solana_signer::Signer;

const SOL: u64 = 1_000_000_000;
const MUTABLE_FEE: &str = "6020"; // MutableTransferFee
const NONZERO_FEE: &str = "6021"; // NonZeroTransferFee

struct FeeEnv {
    svm: litesvm::LiteSVM,
    authority: Keypair,
    treasury: Address,
    collection: Keypair,
    depositor: Keypair,
    t22: Address,
}

fn fee_env() -> FeeEnv {
    let mut svm = svm_with_programs();
    let authority = funded(&mut svm, 500 * SOL);
    let treasury = Address::new_unique();
    initialize(&mut svm, &authority, &treasury, 0, 10_000, 0, 31_536_000).expect("init");
    let (cfg, _) = config_pda();
    let collection = create_collection(&mut svm, &authority, &cfg, "Fee");
    let depositor = funded(&mut svm, 500 * SOL);
    FeeEnv { svm, authority, treasury, collection, depositor, t22: addr(TOKEN22_ID) }
}

struct Attempt {
    tlv_verified: bool,
    authority_is_none: bool,
    older_bps: u16,
    newer_bps: u16,
    lock: Result<(), String>,
    vault_delta: i128,
    promised: Option<u64>,
    position_exists: bool,
}

fn try_lock(e: &mut FeeEnv, exts: &[T22Ext], amount: u64, use_override: bool) -> (Attempt, Keypair, Address, Address) {
    let auth = e.authority.insecure_clone();
    let mint = try_create_t22_mint(&mut e.svm, &auth, 6, exts).expect("mint creation");
    let tlv = mint_extensions(&e.svm, &mint.pubkey());
    let fc = read_fee_config(&e.svm, &mint.pubkey());

    let dep_ata = create_ata_t22(&mut e.svm, &auth, &e.depositor.pubkey(), &mint.pubkey());
    mint_to_t22(&mut e.svm, &auth, &mint.pubkey(), &dep_ata, &auth, amount * 4);

    if use_override {
        allow_mint(&mut e.svm, &auth, &mint.pubkey()).expect("allow_mint");
    }
    let allow = mint_allow_pda(&mint.pubkey()).0;

    let asset = Keypair::new();
    let (position, _) = position_pda(&asset.pubkey());
    let vault = ata(&position, &mint.pubkey(), &e.t22);
    let before = token_amount_opt(&e.svm, &vault).unwrap_or(0) as i128;

    let ix = create_token_lock_ix(
        &asset.pubkey(), &e.collection.pubkey(), &e.depositor.pubkey(),
        &mint.pubkey(), &dep_ata, &e.treasury, &e.t22,
        if use_override { Some(&allow) } else { None }, amount, 0,
    );
    let dep = e.depositor.insecure_clone();
    let lock = send(&mut e.svm, &[ix], &dep, &[&asset]);

    let after = token_amount_opt(&e.svm, &vault).unwrap_or(0) as i128;
    let exists = e.svm.get_account(&position).map(|a| a.data.len() > 230).unwrap_or(false);

    let a = Attempt {
        tlv_verified: tlv.contains(&ext::TRANSFER_FEE_CONFIG),
        authority_is_none: fc.as_ref().map(|f| f.config_authority_is_none).unwrap_or(false),
        older_bps: fc.as_ref().map(|f| f.older_bps).unwrap_or(0),
        newer_bps: fc.as_ref().map(|f| f.newer_bps).unwrap_or(0),
        lock,
        vault_delta: after - before,
        promised: if exists { Some(read_position(&e.svm, &position).amount_received) } else { None },
        position_exists: exists,
    };
    (a, mint, dep_ata, vault)
}

fn report(label: &str, a: &Attempt) {
    println!("  ── {label} ──");
    println!("     TransferFeeConfig on mint : {}", a.tlv_verified);
    println!("     config authority is None  : {}", a.authority_is_none);
    println!("     older/newer bps           : {} / {}", a.older_bps, a.newer_bps);
    println!("     lock result               : {:?}", a.lock);
    println!("     vault delta               : {}", a.vault_delta);
    println!("     position promised         : {:?}", a.promised);
    println!("     position created          : {}", a.position_exists);
}

// ════════════════════════════════════════════════════════════════ rejected ══

#[test]
fn f1_mutable_fee_authority_is_rejected() {
    // Exploit scenario 2. The authority need not have done anything yet — its
    // mere existence means the fee can be raised to 100 % two epochs later,
    // and any lock longer than two epochs is confiscatable.
    let mut e = fee_env();
    let (a, ..) = try_lock(&mut e, &[T22Ext::TransferFee { bps: 100, max_fee: u64::MAX }], 100_000, false);
    report("mutable fee authority, 100 bps", &a);
    assert!(a.tlv_verified, "mint must genuinely carry TransferFeeConfig");
    assert!(!a.authority_is_none, "and a real config authority");
    let err = a.lock.as_ref().expect_err("must be refused at lock time");
    assert!(err.contains(MUTABLE_FEE), "expected 6020 MutableTransferFee, got {err}");
    assert_eq!(a.vault_delta, 0, "no principal moved");
    assert!(!a.position_exists, "no position created");
}

#[test]
fn f2_mutable_fee_authority_rejected_even_with_zero_fee() {
    // A 0 bps fee today is worth nothing if it can become 100 % tomorrow.
    let mut e = fee_env();
    let (a, ..) = try_lock(&mut e, &[T22Ext::TransferFee { bps: 0, max_fee: 0 }], 100_000, false);
    report("mutable authority, 0 bps today", &a);
    let err = a.lock.as_ref().expect_err("a mutable authority is the risk, not the current rate");
    assert!(err.contains(MUTABLE_FEE), "expected 6020, got {err}");
    assert_eq!(a.vault_delta, 0);
}

#[test]
fn f3_mutable_fee_authority_rejected_even_with_admin_override() {
    // The admin override must not admit a mint that can confiscate principal,
    // exactly as with NEVER_ALLOWED. `validate_transfer_fee` is called outside
    // the `override_present` branch for this reason.
    let mut e = fee_env();
    let (a, ..) = try_lock(&mut e, &[T22Ext::TransferFee { bps: 100, max_fee: u64::MAX }], 100_000, true);
    report("mutable authority + admin override", &a);
    let err = a.lock.as_ref().expect_err("an admin must not be able to admit this");
    assert!(err.contains(MUTABLE_FEE), "expected 6020, got {err}");
    assert_eq!(a.vault_delta, 0);
    assert!(!a.position_exists);
}

#[test]
fn f4_immutable_but_nonzero_fee_is_rejected() {
    // Exploit scenario 1. The fee can never change, so there is no
    // confiscation risk — but par is recorded as the amount that ARRIVED and
    // redemption is taxed on the way out, so the protocol would promise 95_000
    // and deliver 90_250. Rejected until par is recorded net of the fee.
    let mut e = fee_env();
    let (a, ..) = try_lock(&mut e, &[T22Ext::TransferFeeImmutable { bps: 500, max_fee: u64::MAX }], 100_000, false);
    report("immutable authority, 500 bps", &a);
    assert!(a.tlv_verified);
    assert!(a.authority_is_none, "authority must genuinely be None");
    assert_eq!(a.newer_bps, 500, "and the fee genuinely non-zero");
    let err = a.lock.as_ref().expect_err("must be refused");
    assert!(err.contains(NONZERO_FEE), "expected 6021 NonZeroTransferFee, got {err}");
    assert_eq!(a.vault_delta, 0);
    assert!(!a.position_exists);
}

#[test]
fn f5_immutable_nonzero_fee_rejected_even_with_admin_override() {
    let mut e = fee_env();
    let (a, ..) = try_lock(&mut e, &[T22Ext::TransferFeeImmutable { bps: 500, max_fee: u64::MAX }], 100_000, true);
    report("immutable, 500 bps + admin override", &a);
    let err = a.lock.as_ref().expect_err("must be refused");
    assert!(err.contains(NONZERO_FEE), "expected 6021, got {err}");
    assert_eq!(a.vault_delta, 0);
}

// ════════════════════════════════════════════════════════════════ accepted ══

#[test]
fn f6_immutable_zero_fee_is_accepted_and_delivers_par_exactly() {
    // The only shape that satisfies the invariant: the fee is zero and can
    // never change, so what arrives is what can be paid out. This is also the
    // control that proves the rejections above are the fee logic working and
    // not a blanket refusal of TransferFeeConfig.
    let mut e = fee_env();
    let (a, mint, dep_ata, vault) =
        try_lock(&mut e, &[T22Ext::TransferFeeImmutable { bps: 0, max_fee: 0 }], 100_000, false);
    report("immutable authority, 0 bps (the supported shape)", &a);
    assert!(a.tlv_verified, "the extension IS present — this is not a bare mint");
    assert!(a.authority_is_none);
    assert_eq!((a.older_bps, a.newer_bps), (0, 0));
    a.lock.as_ref().expect("a zero, immutable fee must be lockable");
    assert_eq!(a.vault_delta, 100_000, "nothing withheld on the way in");
    assert_eq!(a.promised, Some(100_000));

    // And redemption must deliver exactly what was promised.
    let (position, _) = position_pda(&{
        // recover the asset from the vault's authority: simpler to re-derive
        // via the position stored in the vault's owner field
        let v = e.svm.get_account(&vault).unwrap();
        let mut o = [0u8; 32];
        o.copy_from_slice(&v.data[32..64]);
        Address::from(o)
    });
    let _ = position; // the vault's owner IS the position PDA; see below

    // Re-derive properly: the vault owner is the position PDA.
    let v = e.svm.get_account(&vault).unwrap();
    let mut o = [0u8; 32];
    o.copy_from_slice(&v.data[32..64]);
    let pos = Address::from(o);
    let p = read_position(&e.svm, &pos);

    let before = token_amount(&e.svm, &dep_ata);
    let ix = redeem_ix(&pos, &p.asset, &e.depositor.pubkey(),
                       &mint.pubkey(), &vault, &dep_ata, &e.t22, 0);
    let dep = e.depositor.insecure_clone();
    send(&mut e.svm, &[ix], &dep, &[]).expect("redeem");
    let delivered = token_amount(&e.svm, &dep_ata) - before;

    println!("     promised                  : {}", p.amount_received);
    println!("     DELIVERED                 : {delivered}");
    println!("     shortfall                 : {}", p.amount_received as i128 - delivered as i128);
    assert_eq!(delivered, p.amount_received,
               "NO SHORTFALL: delivered must equal the promise exactly");
    assert_eq!(token_amount(&e.svm, &vault), 0, "vault drained");
}

// ════════════════════════════════════════════ post-lock hostile fee change ══

#[test]
fn f7_fee_cannot_be_raised_on_an_accepted_position() {
    // The accepted shape has no config authority at all, so SetTransferFee is
    // not merely unauthorised — there is no key that can perform it. This test
    // proves the post-lock attack surface is closed by construction rather
    // than by a check that could be bypassed.
    let mut e = fee_env();
    let (a, mint, dep_ata, vault) =
        try_lock(&mut e, &[T22Ext::TransferFeeImmutable { bps: 0, max_fee: 0 }], 100_000, false);
    a.lock.as_ref().expect("lock accepted");

    let auth = e.authority.insecure_clone();
    let err = set_transfer_fee(&mut e.svm, &auth, &mint.pubkey(), &auth, 10_000, u64::MAX)
        .expect_err("SetTransferFee must be impossible on an authority-less mint");
    println!("  SetTransferFee after lock -> {err}");

    // Nothing changed, and redemption still delivers par in full.
    let fc = read_fee_config(&e.svm, &mint.pubkey()).unwrap();
    assert_eq!((fc.older_bps, fc.newer_bps), (0, 0), "fee unchanged after the attempt");

    warp_epochs(&mut e.svm, 3); // well past any epoch+2 activation window
    let v = e.svm.get_account(&vault).unwrap();
    let mut o = [0u8; 32];
    o.copy_from_slice(&v.data[32..64]);
    let pos = Address::from(o);
    let p = read_position(&e.svm, &pos);

    let before = token_amount(&e.svm, &dep_ata);
    let ix = redeem_ix(&pos, &p.asset, &e.depositor.pubkey(),
                       &mint.pubkey(), &vault, &dep_ata, &e.t22, 0);
    let dep = e.depositor.insecure_clone();
    send(&mut e.svm, &[ix], &dep, &[]).expect("redeem after 3 epochs");
    let delivered = token_amount(&e.svm, &dep_ata) - before;
    assert_eq!(delivered, p.amount_received, "full par delivered 3 epochs later");
    println!("  3 epochs later: delivered {delivered} of {} promised", p.amount_received);
}
