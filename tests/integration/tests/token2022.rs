//! Token-2022 extension validation against the real Token-2022 program.
//!
//! Every test creates a GENUINE Token-2022 mint carrying the extension, then
//! asserts via TLV parsing that the extension is actually present, and only
//! then exercises our program. A mis-encoded initializer therefore fails the
//! assertion rather than producing a false pass on a mint that never had the
//! extension.
//!
//! Nothing here is concluded from source inspection.

use phew_integration_tests::*;
use solana_address::Address;
use solana_keypair::Keypair;
use solana_signer::Signer;

const SOL: u64 = 1_000_000_000;

struct T22Env {
    svm: litesvm::LiteSVM,
    authority: Keypair,
    treasury: Address,
    collection: Keypair,
    depositor: Keypair,
    t22: Address,
}

fn t22_env() -> T22Env {
    let mut svm = svm_with_programs();
    let authority = funded(&mut svm, 200 * SOL);
    let treasury = Address::new_unique();
    initialize(&mut svm, &authority, &treasury, 0, 10_000, 0, 31_536_000).expect("init");
    let (cfg, _) = config_pda();
    let collection = create_collection(&mut svm, &authority, &cfg, "T22");
    let depositor = funded(&mut svm, 200 * SOL);
    T22Env { svm, authority, treasury, collection, depositor, t22: addr(TOKEN22_ID) }
}

/// Outcome record for one extension, carrying every field the brief requires.
struct Outcome {
    label: String,
    tlv: Vec<u16>,
    requested: u64,
    vault_delta: i128,
    amount_received: Option<u64>,
    position_state: Option<u8>,
    nft_owner: Option<Address>,
    lock_result: Result<(), String>,
    redeem_result: Option<Result<(), String>>,
    rolled_back: bool,
}

impl Outcome {
    fn report(&self) {
        println!("  ── {} ──", self.label);
        println!("     mint config (TLV)   : {:?} {}", self.tlv,
                 self.tlv.iter().map(|d| ext::name(*d)).collect::<Vec<_>>().join(","));
        println!("     requested amount    : {}", self.requested);
        println!("     vault balance change: {}", self.vault_delta);
        println!("     amount_received     : {:?}", self.amount_received);
        println!("     position state      : {:?}", self.position_state);
        println!("     NFT owner           : {}", self.nft_owner.map(|o| o.to_string()).unwrap_or("<none>".into()));
        println!("     lock result         : {:?}", self.lock_result);
        println!("     redeem result       : {:?}", self.redeem_result);
        println!("     rolled back atomically: {}", self.rolled_back);
    }
}

/// Create the mint, fund the depositor, attempt the lock, and (if it worked)
/// attempt a redemption. Records everything.
fn exercise(
    e: &mut T22Env,
    label: &str,
    exts: &[T22Ext],
    expect_tlv: &[u16],
    requested: u64,
    use_override: bool,
) -> Outcome {
    let auth = e.authority.insecure_clone();
    let mint = match try_create_t22_mint(&mut e.svm, &auth, 6, exts) {
        Ok(m) => m,
        Err(err) => panic!("{label}: Token-2022 refused to CREATE the mint: {err}"),
    };

    let tlv = mint_extensions(&e.svm, &mint.pubkey());
    for want in expect_tlv {
        assert!(tlv.contains(want),
                "{label}: mint does not actually carry {} ({:?}) — encoding is wrong, \
                 so any conclusion about our program would be meaningless",
                ext::name(*want), tlv);
    }

    let dep_ata = create_ata_t22(&mut e.svm, &auth, &e.depositor.pubkey(), &mint.pubkey());
    mint_to_t22(&mut e.svm, &auth, &mint.pubkey(), &dep_ata, &auth, requested * 4);

    if use_override {
        allow_mint(&mut e.svm, &auth, &mint.pubkey()).expect("allow_mint");
    }
    let allow = mint_allow_pda(&mint.pubkey()).0;

    let asset = Keypair::new();
    let (position, _) = position_pda(&asset.pubkey());
    let vault = ata(&position, &mint.pubkey(), &e.t22);
    let vault_before = token_amount_opt(&e.svm, &vault).unwrap_or(0) as i128;

    let ix = create_token_lock_ix(
        &asset.pubkey(), &e.collection.pubkey(), &e.depositor.pubkey(),
        &mint.pubkey(), &dep_ata, &e.treasury, &e.t22,
        if use_override { Some(&allow) } else { None },
        requested, 0,
    );
    let dep = e.depositor.insecure_clone();
    let lock_result = send(&mut e.svm, &[ix], &dep, &[&asset]);

    let vault_after = token_amount_opt(&e.svm, &vault).unwrap_or(0) as i128;
    let pos_exists = e.svm.get_account(&position).map(|a| a.data.len() > 230).unwrap_or(false);
    let p = if pos_exists { Some(read_position(&e.svm, &position)) } else { None };
    let nft_exists = e.svm.get_account(&asset.pubkey()).map(|a| !a.data.is_empty()).unwrap_or(false);

    let rolled_back = lock_result.is_err() && !pos_exists && !nft_exists && vault_after == vault_before;

    // If the lock succeeded, try to redeem — the position has lock_seconds = 0.
    let redeem_result = if lock_result.is_ok() {
        let ix = redeem_ix(&position, &asset.pubkey(), &e.depositor.pubkey(),
                           &mint.pubkey(), &vault, &dep_ata, &e.t22, 0);
        let dep = e.depositor.insecure_clone();
        Some(send(&mut e.svm, &[ix], &dep, &[]))
    } else { None };

    Outcome {
        label: label.to_string(),
        tlv,
        requested,
        vault_delta: vault_after - vault_before,
        amount_received: p.as_ref().map(|p| p.amount_received),
        position_state: p.as_ref().map(|p| p.stored_status),
        nft_owner: if nft_exists { Some(asset_owner(&e.svm, &asset.pubkey())) } else { None },
        lock_result,
        redeem_result,
        rolled_back,
    }
}

// ══════════════════════════════════════════════════════ ALLOWED extensions ══

#[test]
fn t22_fee_bearing_mint_is_now_refused_see_transferfee_rs() {
    // CHANGED BY R-06. This test previously asserted that a 500 bps mint was
    // accepted and that `amount_received` recorded 95_000 of 100_000. That was
    // true but insufficient: the OUTBOUND transfer is taxed too, so the
    // claimant received 90_250 against a promised 95_000 — the protocol
    // promised more than it could deliver. With a mutable fee authority it was
    // worse: 99_000 promised, 0 delivered, total confiscation.
    //
    // A fee-bearing mint is now refused before the lock is accepted. The full
    // matrix, including the one shape that IS supported (zero and immutable),
    // lives in tests/transferfee.rs.
    let mut e = t22_env();
    let o = exercise(&mut e, "TransferFeeConfig 500bps (now refused)",
                     &[T22Ext::TransferFee { bps: 500, max_fee: 1_000_000 }],
                     &[ext::TRANSFER_FEE_CONFIG], 100_000, false);
    o.report();
    let err = o.lock_result.as_ref()
        .expect_err("a mutable fee authority must be refused at lock time");
    assert!(err.contains("6020"), "expected 6020 MutableTransferFee, got {err}");
    assert_eq!(o.vault_delta, 0, "no principal moved");
    assert_eq!(o.position_state, None, "no position created");
    assert!(o.rolled_back, "creation rolled back atomically");
    println!("     => see tests/transferfee.rs for the full R-06 matrix");
}

#[test]
fn t22_interest_bearing_is_supported() {
    let mut e = t22_env();
    let o = exercise(&mut e, "InterestBearingConfig (allowed)",
                     &[T22Ext::InterestBearing { rate_bps: 500 }],
                     &[ext::INTEREST_BEARING_CONFIG], 50_000, false);
    o.report();
    o.lock_result.as_ref().expect("InterestBearingConfig is allow-listed");
    assert_eq!(o.amount_received, Some(50_000), "display multiplier only; par unaffected");
    o.redeem_result.as_ref().unwrap().as_ref().expect("must be redeemable");
}

#[test]
fn t22_metadata_pointer_is_supported() {
    let mut e = t22_env();
    let md = Address::new_unique();
    let o = exercise(&mut e, "MetadataPointer (allowed)",
                     &[T22Ext::MetadataPointer { metadata: md }],
                     &[ext::METADATA_POINTER], 40_000, false);
    o.report();
    o.lock_result.as_ref().expect("MetadataPointer is allow-listed (decorative)");
    assert_eq!(o.amount_received, Some(40_000));
    o.redeem_result.as_ref().unwrap().as_ref().expect("must be redeemable");
}

// ═════════════════════════════════════════════════ NEVER_ALLOWED extensions ══
//
// Each is tested twice: plain, and with the admin `MintAllow` override, since
// the stated invariant is that an admin must not be able to approve a mint
// that could trap user funds.

fn must_be_refused_both_ways(label: &str, exts_fn: impl Fn() -> Vec<T22Ext>, tlv: u16, amount: u64) {
    for (suffix, ovr) in [("no override", false), ("WITH admin override", true)] {
        let mut e = t22_env();
        let o = exercise(&mut e, &format!("{label} ({suffix})"), &exts_fn(), &[tlv], amount, ovr);
        o.report();
        let err = o.lock_result.as_ref().expect_err(
            &format!("{label}: must be refused ({suffix})"));
        assert!(err.contains("6012"),
                "{label}: expected 6012 UnsupportedMintExtension, got {err}");
        assert_eq!(o.vault_delta, 0, "{label}: no principal moved");
        assert_eq!(o.position_state, None, "{label}: no position created");
        assert_eq!(o.nft_owner, None, "{label}: no NFT minted");
        assert!(o.rolled_back, "{label}: creation must roll back atomically");
    }
}

#[test]
fn t22_transfer_hook_is_refused() {
    // The most dangerous extension for a custody protocol: arbitrary code runs
    // on every transfer, so a hostile hook could block REDEMPTION forever and
    // strand user funds. Must be refused even by an admin.
    must_be_refused_both_ways(
        "TransferHook",
        || vec![T22Ext::TransferHook { program: addr(LOCK_ID) }],
        ext::TRANSFER_HOOK, 60_000);
}

#[test]
fn t22_permanent_delegate_is_refused() {
    // The delegate could drain the vault at will.
    must_be_refused_both_ways(
        "PermanentDelegate",
        || vec![T22Ext::PermanentDelegate { delegate: Address::new_unique() }],
        ext::PERMANENT_DELEGATE, 60_000);
}

#[test]
fn t22_non_transferable_is_refused() {
    // Tokens could never leave the vault: the position would be permanently
    // unredeemable.
    must_be_refused_both_ways(
        "NonTransferable",
        || vec![T22Ext::NonTransferable],
        ext::NON_TRANSFERABLE, 60_000);
}

#[test]
fn t22_mint_close_authority_is_refused() {
    // The mint can be closed and re-created at the same address with different
    // extensions, invalidating every check made at lock time.
    must_be_refused_both_ways(
        "MintCloseAuthority",
        || vec![T22Ext::MintCloseAuthority { authority: Address::new_unique() }],
        ext::MINT_CLOSE_AUTHORITY, 60_000);
}

#[test]
fn t22_pausable_is_refused() {
    // Transfers can be frozen at will, which freezes redemption.
    must_be_refused_both_ways(
        "Pausable",
        || vec![T22Ext::Pausable { authority: Address::new_unique() }],
        ext::PAUSABLE, 60_000);
}

// ════════════════════════════════════════════ non-listed: override semantics ══

#[test]
fn t22_default_account_state_needs_the_admin_override() {
    // DefaultAccountState is in NEITHER list. The documented rule is that a
    // non-allow-listed extension is refused UNLESS an admin has reviewed it,
    // which is a different rule from NEVER_ALLOWED. Both branches tested.
    let mut e = t22_env();
    let o = exercise(&mut e, "DefaultAccountState=Initialized (not listed, no override)",
                     &[T22Ext::DefaultAccountState { state: 1 }],
                     &[ext::DEFAULT_ACCOUNT_STATE], 30_000, false);
    o.report();
    let err = o.lock_result.as_ref().expect_err("non-allow-listed must be refused by default");
    assert!(err.contains("6012"), "expected 6012, got {err}");
    assert_eq!(o.vault_delta, 0);
    assert!(o.rolled_back);

    let mut e2 = t22_env();
    let o2 = exercise(&mut e2, "DefaultAccountState=Initialized (WITH admin override)",
                      &[T22Ext::DefaultAccountState { state: 1 }],
                      &[ext::DEFAULT_ACCOUNT_STATE], 30_000, true);
    o2.report();
    o2.lock_result.as_ref()
        .expect("an admin override MAY admit a non-NEVER_ALLOWED extension after review");
    assert_eq!(o2.amount_received, Some(30_000));
    o2.redeem_result.as_ref().unwrap().as_ref().expect("must be redeemable");
    println!("     => override admits a reviewed extension but never a NEVER_ALLOWED one");
}

// ══════════════════════════════════════════ post-lock hostile state (I-redeem) ══

#[test]
fn t22_plain_mint_with_no_extensions_is_supported() {
    // Control: a Token-2022 mint with zero extensions must behave exactly like
    // an SPL Token mint. Without this control, a blanket "T22 is refused" bug
    // would be indistinguishable from correct extension gating.
    let mut e = t22_env();
    let o = exercise(&mut e, "Token-2022, no extensions (control)", &[], &[], 70_000, false);
    o.report();
    assert!(o.tlv.is_empty(), "control mint must carry no extensions, got {:?}", o.tlv);
    o.lock_result.as_ref().expect("a bare Token-2022 mint must be lockable");
    assert_eq!(o.amount_received, Some(70_000));
    assert_eq!(o.vault_delta, 70_000);
    o.redeem_result.as_ref().unwrap().as_ref().expect("must be redeemable");
}

#[test]
fn t22_confidential_transfer_mint_is_refused() {
    // NEVER_ALLOWED: with confidential balances the vault's holdings are not
    // publicly verifiable, so the protocol cannot prove what it custodies —
    // and `amount_received` becomes unauditable.
    must_be_refused_both_ways(
        "ConfidentialTransferMint",
        || vec![T22Ext::ConfidentialTransferMint],
        ext::CONFIDENTIAL_TRANSFER_MINT, 60_000);
}

#[test]
fn t22_scaled_ui_amount_is_supported() {
    // ALLOWED: a display multiplier only. The raw token amount the vault holds
    // and pays out is unaffected, so par accounting is untouched.
    let mut e = t22_env();
    let o = exercise(&mut e, "ScaledUiAmount multiplier=1.0 (allowed)",
                     &[T22Ext::ScaledUiAmount { multiplier: 1.0 }],
                     &[ext::SCALED_UI_AMOUNT], 45_000, false);
    o.report();
    o.lock_result.as_ref().expect("ScaledUiAmount is allow-listed");
    assert_eq!(o.amount_received, Some(45_000), "raw amount unaffected by a UI multiplier");
    assert_eq!(o.vault_delta, 45_000);
    o.redeem_result.as_ref().unwrap().as_ref().expect("must be redeemable");
}

#[test]
fn t22_token_metadata_is_supported() {
    // ALLOWED and purely decorative: name/symbol/uri cannot affect the raw
    // token amount the vault holds or pays out. Built through the real SPL
    // token-metadata interface, after InitializeMint2, with the mint pointing
    // at itself via MetadataPointer — so both extensions are genuinely present.
    let mut e = t22_env();
    let auth = e.authority.insecure_clone();
    let mint = match try_create_t22_mint_with_metadata(
        &mut e.svm, &auth, 6, "PhewTest", "PT", "https://phew.run/m.json") {
        Ok(m) => m,
        Err(err) => panic!("Token-2022 refused to create the metadata mint: {err}"),
    };

    let tlv = mint_extensions(&e.svm, &mint.pubkey());
    println!("  mint TLV: {:?} {}", tlv,
             tlv.iter().map(|d| ext::name(*d)).collect::<Vec<_>>().join(","));
    assert!(tlv.contains(&ext::METADATA_POINTER), "MetadataPointer must be present");
    assert!(tlv.contains(&ext::TOKEN_METADATA),
            "TokenMetadata must genuinely be present, got {tlv:?}");

    let dep_ata = create_ata_t22(&mut e.svm, &auth, &e.depositor.pubkey(), &mint.pubkey());
    mint_to_t22(&mut e.svm, &auth, &mint.pubkey(), &dep_ata, &auth, 200_000);

    let asset = Keypair::new();
    let (position, _) = position_pda(&asset.pubkey());
    let vault = ata(&position, &mint.pubkey(), &e.t22);
    let ix = create_token_lock_ix(
        &asset.pubkey(), &e.collection.pubkey(), &e.depositor.pubkey(),
        &mint.pubkey(), &dep_ata, &e.treasury, &e.t22, None, 50_000, 0);
    let dep = e.depositor.insecure_clone();
    send(&mut e.svm, &[ix], &dep, &[&asset])
        .expect("TokenMetadata + MetadataPointer are both allow-listed");

    let p = read_position(&e.svm, &position);
    assert_eq!(p.amount_received, 50_000, "metadata cannot affect par");
    assert_eq!(token_amount(&e.svm, &vault), 50_000);

    let before = token_amount(&e.svm, &dep_ata);
    let ix = redeem_ix(&position, &asset.pubkey(), &e.depositor.pubkey(),
                       &mint.pubkey(), &vault, &dep_ata, &e.t22, 0);
    let dep = e.depositor.insecure_clone();
    send(&mut e.svm, &[ix], &dep, &[]).expect("must be redeemable");
    assert_eq!(token_amount(&e.svm, &dep_ata), before + 50_000, "full par delivered");
    println!("  TokenMetadata: locked and redeemed 50_000 with no shortfall");
}
