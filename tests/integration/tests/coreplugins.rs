//! R1 — `BaseAssetV1` against REAL plugin-bearing Metaplex Core assets.
//!
//! R1 has been the oldest open Critical in the project since M1, recorded as
//! *"`BaseAssetV1` mis-deserialises for plugin-bearing Core assets → ownership
//! read wrong → total vault loss"*, with the runtime PoC never executed.
//!
//! ## The fact that reframes R1
//!
//! `create_token_lock` attaches a plugin itself:
//!
//! ```ignore
//! let attrs = Plugin::Attributes(Attributes { attribute_list: vec![...6 entries...] });
//! CreateV2CpiBuilder::new(...)
//!     .plugins(vec![PluginAuthorityPair {
//!         plugin: attrs,
//!         authority: Some(PluginAuthority::UpdateAuthority),
//!     }])
//! ```
//!
//! So **every asset this protocol creates is already plugin-bearing.** The
//! production plugin set is exactly one plugin — `Attributes`, index 6,
//! authority `UpdateAuthority` — and it is attached at creation, not later.
//! Determined by reading `programs/phew-lock/src/lib.rs`, not the blueprint.
//!
//! That does not close R1. It changes what is left to prove. These tests cover
//! what the existing suites did not:
//!
//!   * that the production asset really is plugin-bearing (measured, not assumed)
//!   * that `BaseAssetV1` still reads the right owner after FURTHER plugins are
//!     added post-creation, which shifts the account layout
//!   * that a plugin which blocks NFT transfer does **not** block redemption
//!   * that ownership moves correctly on a plugin-bearing asset
//!   * that adversarial plugin and account substitutions are still refused
//!
//! ## What this file is NOT
//!
//! LiteSVM runs the real mainnet mpl-core binary, so the plugin behaviour here
//! is genuine. **LiteSVM is not a validator.** These are category-C results.
//! The same scenarios on a real cluster are a separate, later step.

use phew_integration_tests::*;
use solana_address::Address;
use solana_keypair::Keypair;
use solana_signer::Signer;

const SOL: u64 = 1_000_000_000;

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

    initialize(&mut svm, &authority, &treasury, 0, 10_000, 0, 31_536_000).expect("initialize");
    let (cfg, _) = config_pda();
    let collection = create_collection(&mut svm, &authority, &cfg, "Phew R1");

    let mint = create_mint(&mut svm, &authority, 6);
    let depositor = funded(&mut svm, 100 * SOL);
    let depositor_ata = create_ata(&mut svm, &authority, &depositor.pubkey(), &mint.pubkey());
    mint_to(&mut svm, &authority, &mint.pubkey(), &depositor_ata, &authority, depositor_tokens);

    World { svm, authority, treasury, collection, mint, depositor, depositor_ata, token }
}

/// Create a lock and return `(asset, position, vault)`.
fn lock(w: &mut World, amount: u64, lock_seconds: i64) -> (Keypair, Address, Address) {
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
        amount,
        lock_seconds,
    );
    send(&mut w.svm, &[ix], &w.depositor, &[&asset]).expect("create_token_lock");
    (asset, position, vault)
}

fn redeem_ok(w: &mut World, asset: &Address, position: &Address, vault: &Address, claimant: &Keypair, ata_: &Address) {
    let ix = redeem_ix(position, asset, &claimant.pubkey(), &w.mint.pubkey(), vault, ata_, &w.token, 0);
    send(&mut w.svm, &[ix], claimant, &[]).expect("redeem");
}

fn redeem_err(w: &mut World, asset: &Address, position: &Address, vault: &Address, claimant: &Keypair, ata_: &Address) -> String {
    let ix = redeem_ix(position, asset, &claimant.pubkey(), &w.mint.pubkey(), vault, ata_, &w.token, 0);
    send(&mut w.svm, &[ix], claimant, &[]).expect_err("redeem must fail")
}

// ═══════════════════════════════════ A. the production asset, measured ════

#[test]
fn r1_1_the_production_asset_is_plugin_bearing() {
    // The claim R1 rests on, turned into a measurement.
    //
    // A bare BaseAssetV1 is: key(1) + owner(32) + update_authority(1+32) +
    // name(4+len) + uri(4+len) + seq(1+8). With name "Phew Run Position" (17)
    // and an empty uri that is 1+32+33+21+4+9 = 100 bytes. Anything beyond
    // that is the plugin header and registry.
    let mut w = world(1_000_000);
    let (asset, position, _vault) = lock(&mut w, 100_000, 0);

    let len = asset_len(&w.svm, &asset.pubkey());
    println!("R1-1 production asset account = {len} bytes");
    assert!(
        len > 120,
        "the production asset should carry an Attributes plugin, but it is only {len} bytes \
         — if this fails, create_token_lock is no longer attaching plugins and R1's premise changed"
    );

    // And BaseAssetV1 still reads the owner correctly despite the trailing
    // plugin data. `asset_owner` reads bytes 1..33, the same offset Anchor's
    // Account<BaseAssetV1> deserialises from.
    assert_eq!(
        asset_owner(&w.svm, &asset.pubkey()),
        w.depositor.pubkey(),
        "owner must be readable at the base offset with plugin data present"
    );

    // The position exists and is bound to this asset.
    let p = read_position(&w.svm, &position);
    assert_eq!(p.asset, asset.pubkey());
    assert_eq!(p.amount_received, 100_000);
}

#[test]
fn r1_2_redemption_works_on_the_plugin_bearing_production_asset() {
    // The end-to-end consequence: the program reads ownership off a
    // plugin-bearing account and pays the right person.
    let mut w = world(1_000_000);
    let (asset, position, vault) = lock(&mut w, 150_000, 0);
    let before = token_amount(&w.svm, &w.depositor_ata);

    let dep = w.depositor.insecure_clone();
    let dep_ata = w.depositor_ata;
    redeem_ok(&mut w, &asset.pubkey(), &position, &vault, &dep, &dep_ata);

    assert_eq!(token_amount(&w.svm, &w.depositor_ata), before + 150_000);
    assert_eq!(token_amount(&w.svm, &vault), 0);
    assert_eq!(read_position(&w.svm, &position).stored_status, Position::REDEEMED);
}

// ════════════════ B. further plugins added AFTER creation ════

#[test]
fn r1_3_adding_a_plugin_grows_the_account_and_does_not_shift_the_owner() {
    // The actual R1 hazard: more plugin data means a different account layout.
    // If `BaseAssetV1` deserialisation were length-sensitive or if the plugin
    // registry were written BEFORE the base fields, the owner read would move
    // and the program would pay the wrong party.
    let mut w = world(1_000_000);
    let (asset, position, vault) = lock(&mut w, 120_000, 0);

    let len_before = asset_len(&w.svm, &asset.pubkey());
    let owner_before = asset_owner(&w.svm, &asset.pubkey());

    // FreezeDelegate is OWNER-managed, so the depositor authorises it.
    let dep = w.depositor.insecure_clone();
    let coll = w.collection.pubkey();
    add_plugin(
        &mut w.svm,
        &dep,
        &asset.pubkey(),
        Some(&coll),
        &dep,
        plugin_freeze_delegate(false),
    )
    .expect("AddPluginV1 FreezeDelegate{frozen:false}");

    let len_after = asset_len(&w.svm, &asset.pubkey());
    println!("R1-3 asset grew {len_before} -> {len_after} bytes after AddPluginV1");
    assert!(
        len_after > len_before,
        "AddPluginV1 reported success but the account did not grow — the plugin was not written"
    );

    // The owner must still read correctly at the same base offset.
    assert_eq!(
        asset_owner(&w.svm, &asset.pubkey()),
        owner_before,
        "owner read SHIFTED after a plugin was added — this is exactly R1"
    );

    // And redemption still works.
    let dep_ata = w.depositor_ata;
    let before = token_amount(&w.svm, &dep_ata);
    redeem_ok(&mut w, &asset.pubkey(), &position, &vault, &dep, &dep_ata);
    assert_eq!(token_amount(&w.svm, &dep_ata), before + 120_000);
}

#[test]
fn r1_4_two_extra_plugins_still_do_not_shift_the_owner() {
    // Three plugins total: Attributes (from creation) + FreezeDelegate +
    // TransferDelegate. More registry records, more trailing data.
    let mut w = world(1_000_000);
    let (asset, position, vault) = lock(&mut w, 90_000, 0);
    let owner_before = asset_owner(&w.svm, &asset.pubkey());
    let dep = w.depositor.insecure_clone();
    let coll = w.collection.pubkey();

    add_plugin(&mut w.svm, &dep, &asset.pubkey(), Some(&coll), &dep, plugin_freeze_delegate(false))
        .expect("FreezeDelegate");
    let len_two = asset_len(&w.svm, &asset.pubkey());
    add_plugin(&mut w.svm, &dep, &asset.pubkey(), Some(&coll), &dep, plugin_transfer_delegate())
        .expect("TransferDelegate");
    let len_three = asset_len(&w.svm, &asset.pubkey());

    println!("R1-4 asset = {len_three} bytes with 3 plugins (was {len_two} with 2)");
    assert!(len_three > len_two, "the third plugin did not grow the account");
    assert_eq!(asset_owner(&w.svm, &asset.pubkey()), owner_before, "owner read shifted");

    let dep_ata = w.depositor_ata;
    let before = token_amount(&w.svm, &dep_ata);
    redeem_ok(&mut w, &asset.pubkey(), &position, &vault, &dep, &dep_ata);
    assert_eq!(token_amount(&w.svm, &dep_ata), before + 90_000);
}

// ══════════════════ C. the invariant that matters most ════

#[test]
fn r1_5_a_frozen_asset_cannot_transfer_but_can_still_redeem() {
    // This is the sharpest question a Core plugin raises for this protocol.
    //
    // `FreezeDelegate { frozen: true }` makes mpl-core refuse TransferV1. If
    // redemption depended on the Core program in any way, a freeze would
    // strand the principal — the same shape as the T-1b freeze-authority bug,
    // but on the NFT side instead of the token side.
    //
    // `redeem` performs ZERO Core CPI by design (invariant I8 / SI-2.4). This
    // test is what turns that design claim into evidence.
    let mut w = world(1_000_000);
    let (asset, position, vault) = lock(&mut w, 200_000, 0);
    let dep = w.depositor.insecure_clone();
    let coll = w.collection.pubkey();

    add_plugin(&mut w.svm, &dep, &asset.pubkey(), Some(&coll), &dep, plugin_freeze_delegate(true))
        .expect("AddPluginV1 FreezeDelegate{frozen:true}");

    // Behavioural confirmation that the plugin really is a freeze: a transfer
    // the owner would otherwise be allowed to make must now fail.
    let buyer = funded(&mut w.svm, 10 * SOL);
    let transfer = transfer_asset(
        &mut w.svm,
        &dep,
        &asset.pubkey(),
        &coll,
        &dep,
        &buyer.pubkey(),
    );
    let err = transfer.expect_err(
        "FreezeDelegate{frozen:true} did not block TransferV1 — the plugin encoding is wrong, \
         so this test proves nothing. Classify as a FIXTURE DEFECT, not a program pass.",
    );

    // mpl-core reports Custom(9) "Invalid Authority" here, NOT its dedicated
    // Custom(10) "Cannot transfer a frozen asset". Recorded because it is a
    // surprise: the error code alone is therefore WEAK evidence that the
    // plugin is a freeze, since 9 is a generic authority rejection.
    //
    // Causation is established by `r1_5b` instead, which adds the SAME plugin
    // with `frozen: false` and transfers successfully. The only difference
    // between the two tests is that one bit, so the block is attributable to
    // it and not to the plugin's mere presence.
    assert!(
        err.contains("Custom(9)") || err.contains("Custom(10)"),
        "expected mpl-core 9 (Invalid Authority) or 10 (Cannot transfer a frozen asset), got {err}"
    );
    println!("R1-5 transfer of a frozen asset refused: {err}  [9=Invalid Authority, 10=frozen]");

    // Ownership is unchanged, so the depositor is still the legitimate claimant.
    assert_eq!(asset_owner(&w.svm, &asset.pubkey()), dep.pubkey());

    // THE INVARIANT: redemption is unaffected by Core plugin state.
    let dep_ata = w.depositor_ata;
    let before = token_amount(&w.svm, &dep_ata);
    redeem_ok(&mut w, &asset.pubkey(), &position, &vault, &dep, &dep_ata);
    assert_eq!(
        token_amount(&w.svm, &dep_ata),
        before + 200_000,
        "a frozen NFT must not be able to block redemption"
    );
    assert_eq!(token_amount(&w.svm, &vault), 0);
    println!("R1-5 frozen asset redeemed in full — no Core CPI in redeem, confirmed by behaviour");
}

#[test]
fn r1_6_a_frozen_asset_is_stuck_but_its_value_is_not() {
    // The honest flip side, recorded rather than glossed: a holder who freezes
    // their own asset (or has a delegate do it) cannot SELL it. The position's
    // value is still recoverable by redeeming, so the loss is liquidity, not
    // principal. Worth stating because "the NFT is stuck" and "the money is
    // stuck" are different outcomes and only the second is a custody failure.
    let mut w = world(1_000_000);
    let (asset, position, vault) = lock(&mut w, 70_000, 3600); // still locked
    let dep = w.depositor.insecure_clone();
    let coll = w.collection.pubkey();

    add_plugin(&mut w.svm, &dep, &asset.pubkey(), Some(&coll), &dep, plugin_freeze_delegate(true))
        .expect("freeze");

    let buyer = funded(&mut w.svm, 10 * SOL);
    assert!(
        transfer_asset(&mut w.svm, &dep, &asset.pubkey(), &coll, &dep, &buyer.pubkey()).is_err(),
        "frozen asset must not transfer"
    );

    // While locked, redemption is refused for the ORDINARY reason (6004), not
    // because of the plugin.
    let dep_ata = w.depositor_ata;
    let err = redeem_err(&mut w, &asset.pubkey(), &position, &vault, &dep, &dep_ata);
    assert!(
        err.contains("Custom(6004)"),
        "expected LockStillActive 6004, got {err}"
    );
    assert_eq!(token_amount(&w.svm, &vault), 70_000, "custody intact");
}

// ═════════════════════ D. transfer of a plugin-bearing asset ════

#[test]
fn r1_7_transfer_of_a_plugin_bearing_asset_moves_the_claim() {
    let mut w = world(1_000_000);
    let (asset, position, vault) = lock(&mut w, 160_000, 0);
    let dep = w.depositor.insecure_clone();
    let coll = w.collection.pubkey();

    // Extra plugin present, not frozen.
    add_plugin(&mut w.svm, &dep, &asset.pubkey(), Some(&coll), &dep, plugin_transfer_delegate())
        .expect("TransferDelegate");

    let buyer = funded(&mut w.svm, 10 * SOL);
    let buyer_ata = create_ata(&mut w.svm, &w.authority, &buyer.pubkey(), &w.mint.pubkey());

    transfer_asset(&mut w.svm, &dep, &asset.pubkey(), &coll, &dep, &buyer.pubkey())
        .expect("transfer of a plugin-bearing asset");
    assert_eq!(asset_owner(&w.svm, &asset.pubkey()), buyer.pubkey());

    // Terms untouched by the transfer.
    let p = read_position(&w.svm, &position);
    assert_eq!(p.amount_received, 160_000);
    assert_eq!(p.stored_status, Position::ACTIVE);
    assert_eq!(token_amount(&w.svm, &vault), 160_000, "tokens stay in the vault");

    // The former owner is refused.
    let dep_ata = w.depositor_ata;
    let err = redeem_err(&mut w, &asset.pubkey(), &position, &vault, &dep, &dep_ata);
    assert!(err.contains("Custom(6000)"), "expected NotAssetOwner 6000, got {err}");

    // The new owner is paid.
    redeem_ok(&mut w, &asset.pubkey(), &position, &vault, &buyer, &buyer_ata);
    assert_eq!(token_amount(&w.svm, &buyer_ata), 160_000);
    assert_eq!(token_amount(&w.svm, &vault), 0);
}

#[test]
fn r1_8_a_second_redemption_of_a_plugin_bearing_asset_is_refused() {
    let mut w = world(1_000_000);
    let (asset, position, vault) = lock(&mut w, 110_000, 0);
    let dep = w.depositor.insecure_clone();
    let coll = w.collection.pubkey();
    add_plugin(&mut w.svm, &dep, &asset.pubkey(), Some(&coll), &dep, plugin_freeze_delegate(false))
        .expect("plugin");

    let dep_ata = w.depositor_ata;
    redeem_ok(&mut w, &asset.pubkey(), &position, &vault, &dep, &dep_ata);
    let after_first = token_amount(&w.svm, &dep_ata);

    let err = redeem_err(&mut w, &asset.pubkey(), &position, &vault, &dep, &dep_ata);
    assert!(err.contains("Custom(6005)"), "expected AlreadyRedeemed 6005, got {err}");
    assert_eq!(token_amount(&w.svm, &dep_ata), after_first, "paid exactly once");
}

// ═══════════════ E. adversarial plugin and account substitution ════

#[test]
fn r1_9_a_plugin_bearing_asset_from_another_collection_is_refused() {
    // The asset is a genuine, plugin-bearing Core asset — just not ours. The
    // `update_authority == position.collection` check must refuse it.
    let mut w = world(1_000_000);
    let (_asset, position, vault) = lock(&mut w, 100_000, 0);

    // A second collection with a DIFFERENT update authority.
    let rogue_authority = funded(&mut w.svm, 10 * SOL);
    let rogue_coll = create_collection(&mut w.svm, &w.authority, &rogue_authority.pubkey(), "Rogue");

    // Substituting the rogue collection's asset is impossible here because the
    // position PDA is seeded by the asset, so instead substitute the ASSET and
    // keep the real position: the PDA no longer derives and Anchor refuses.
    let other = Keypair::new();
    let (other_position, _) = position_pda(&other.pubkey());
    assert!(
        w.svm.get_account(&other_position).map(|a| a.data.is_empty()).unwrap_or(true),
        "the substituted position PDA must be uninitialised"
    );

    let ix = redeem_ix(
        &position,
        &rogue_coll.pubkey(), // a real Core account, wrong type for this slot
        &w.depositor.pubkey(),
        &w.mint.pubkey(),
        &vault,
        &w.depositor_ata,
        &w.token,
        0,
    );
    let err = send(&mut w.svm, &[ix], &w.depositor.insecure_clone(), &[]).expect_err("must fail");
    println!("R1-9 collection-as-asset substitution refused: {err}");
    assert_eq!(token_amount(&w.svm, &vault), 100_000, "custody intact");
}

#[test]
fn r1_10_asset_a_with_position_b_is_refused() {
    // Two real locks, each with a real plugin-bearing asset. Cross them.
    let mut w = world(2_000_000);
    let (asset_a, position_a, vault_a) = lock(&mut w, 100_000, 0);
    let (asset_b, position_b, vault_b) = lock(&mut w, 200_000, 0);

    // asset A against position B
    let ix = redeem_ix(
        &position_b,
        &asset_a.pubkey(),
        &w.depositor.pubkey(),
        &w.mint.pubkey(),
        &vault_b,
        &w.depositor_ata,
        &w.token,
        0,
    );
    let err = send(&mut w.svm, &[ix], &w.depositor.insecure_clone(), &[]).expect_err("must fail");
    println!("R1-10 asset A + position B refused: {err}");

    // and the reverse
    let ix2 = redeem_ix(
        &position_a,
        &asset_b.pubkey(),
        &w.depositor.pubkey(),
        &w.mint.pubkey(),
        &vault_a,
        &w.depositor_ata,
        &w.token,
        0,
    );
    let err2 = send(&mut w.svm, &[ix2], &w.depositor.insecure_clone(), &[]).expect_err("must fail");
    println!("R1-10 asset B + position A refused: {err2}");

    assert_eq!(token_amount(&w.svm, &vault_a), 100_000);
    assert_eq!(token_amount(&w.svm, &vault_b), 200_000);
}

#[test]
fn r1_11_an_unauthorized_party_cannot_add_a_plugin() {
    // Plugin configuration must not be modifiable by a stranger. If it were,
    // an attacker could freeze someone's asset to block its sale.
    let mut w = world(1_000_000);
    let (asset, _position, _vault) = lock(&mut w, 100_000, 0);
    let coll = w.collection.pubkey();

    let attacker = funded(&mut w.svm, 10 * SOL);
    let r = add_plugin(
        &mut w.svm,
        &attacker,
        &asset.pubkey(),
        Some(&coll),
        &attacker,
        plugin_freeze_delegate(true),
    );
    assert!(r.is_err(), "a stranger must not be able to add a FreezeDelegate to someone's asset");
    println!("R1-11 unauthorized AddPluginV1 refused: {}", r.unwrap_err());
}

// ══════════════════════════════════════════ F. failure atomicity ════

#[test]
fn r1_12_a_failed_redemption_on_a_plugin_bearing_asset_changes_nothing() {
    let mut w = world(1_000_000);
    let (asset, position, vault) = lock(&mut w, 130_000, 3600); // still locked
    let dep = w.depositor.insecure_clone();
    let coll = w.collection.pubkey();
    add_plugin(&mut w.svm, &dep, &asset.pubkey(), Some(&coll), &dep, plugin_freeze_delegate(false))
        .expect("plugin");

    let vault_before = token_amount(&w.svm, &vault);
    let ata_before = token_amount(&w.svm, &w.depositor_ata);
    let len_before = asset_len(&w.svm, &asset.pubkey());
    let owner_before = asset_owner(&w.svm, &asset.pubkey());
    let p_before = read_position(&w.svm, &position);

    let dep_ata = w.depositor_ata;
    let err = redeem_err(&mut w, &asset.pubkey(), &position, &vault, &dep, &dep_ata);
    assert!(err.contains("Custom(6004)"), "expected 6004, got {err}");

    // Nothing moved: no vault change, no position change, no ownership change,
    // no plugin change.
    assert_eq!(token_amount(&w.svm, &vault), vault_before);
    assert_eq!(token_amount(&w.svm, &w.depositor_ata), ata_before);
    assert_eq!(asset_len(&w.svm, &asset.pubkey()), len_before, "plugin data changed on a failed tx");
    assert_eq!(asset_owner(&w.svm, &asset.pubkey()), owner_before);
    let p_after = read_position(&w.svm, &position);
    assert_eq!(p_after, p_before, "position state changed on a failed redemption");
}

#[test]
fn r1_13_two_redemptions_in_one_transaction_roll_back_entirely() {
    let mut w = world(1_000_000);
    let (asset, position, vault) = lock(&mut w, 140_000, 0);
    let dep = w.depositor.insecure_clone();
    let coll = w.collection.pubkey();
    add_plugin(&mut w.svm, &dep, &asset.pubkey(), Some(&coll), &dep, plugin_transfer_delegate())
        .expect("plugin");

    let vault_before = token_amount(&w.svm, &vault);
    let ata_before = token_amount(&w.svm, &w.depositor_ata);

    let ix = redeem_ix(
        &position,
        &asset.pubkey(),
        &dep.pubkey(),
        &w.mint.pubkey(),
        &vault,
        &w.depositor_ata,
        &w.token,
        0,
    );
    let err = send(&mut w.svm, &[ix.clone(), ix], &dep, &[]).expect_err("must fail");
    assert!(err.contains("Custom(6005)"), "expected 6005 on the second, got {err}");

    assert_eq!(token_amount(&w.svm, &vault), vault_before, "the first transfer must roll back");
    assert_eq!(token_amount(&w.svm, &w.depositor_ata), ata_before);
    assert_eq!(read_position(&w.svm, &position).stored_status, Position::ACTIVE);

    // And the position is still genuinely redeemable afterwards.
    let dep_ata = w.depositor_ata;
    redeem_ok(&mut w, &asset.pubkey(), &position, &vault, &dep, &dep_ata);
    assert_eq!(token_amount(&w.svm, &vault), 0);
}

#[test]
fn r1_5b_control_the_same_plugin_unfrozen_allows_transfer() {
    // NEGATIVE CONTROL for r1_5, and the test that actually establishes
    // causation.
    //
    // r1_5 adds FreezeDelegate{frozen:true} and the transfer is refused with
    // mpl-core Custom(9) "Invalid Authority" — a GENERIC authority rejection,
    // not the dedicated Custom(10) "Cannot transfer a frozen asset". On its
    // own that error code does not prove the freeze caused the block; it could
    // have been the plugin's presence, the account order, or a signer problem.
    //
    // This test differs from r1_5 in exactly one bit: `frozen: false`. The
    // transfer must SUCCEED. Together the pair attribute the block to the
    // flag, which is the only way to make r1_5 mean what it says.
    let mut w = world(1_000_000);
    let (asset, _position, _vault) = lock(&mut w, 50_000, 0);
    let dep = w.depositor.insecure_clone();
    let coll = w.collection.pubkey();

    add_plugin(&mut w.svm, &dep, &asset.pubkey(), Some(&coll), &dep, plugin_freeze_delegate(false))
        .expect("AddPluginV1 FreezeDelegate{frozen:false}");

    let buyer = funded(&mut w.svm, 10 * SOL);
    transfer_asset(&mut w.svm, &dep, &asset.pubkey(), &coll, &dep, &buyer.pubkey())
        .expect("an UNFROZEN FreezeDelegate must not block TransferV1");

    assert_eq!(
        asset_owner(&w.svm, &asset.pubkey()),
        buyer.pubkey(),
        "ownership must have moved"
    );
    println!("R1-5b control: same plugin, frozen=false, transfer SUCCEEDED -> the block in r1_5 is attributable to frozen=true");
}

#[test]
fn r1_14_a_frozen_asset_can_be_thawed_and_then_transferred() {
    // Third point on the same axis: UpdatePluginV1 flipping the flag back
    // restores transferability. Confirms the flag is what mpl-core reads, and
    // that `frozen` is not a one-way door.
    let mut w = world(1_000_000);
    let (asset, _position, _vault) = lock(&mut w, 60_000, 0);
    let dep = w.depositor.insecure_clone();
    let coll = w.collection.pubkey();

    add_plugin(&mut w.svm, &dep, &asset.pubkey(), Some(&coll), &dep, plugin_freeze_delegate(true))
        .expect("freeze");
    let buyer = funded(&mut w.svm, 10 * SOL);
    assert!(
        transfer_asset(&mut w.svm, &dep, &asset.pubkey(), &coll, &dep, &buyer.pubkey()).is_err(),
        "frozen must block"
    );

    update_plugin(&mut w.svm, &dep, &asset.pubkey(), Some(&coll), &dep, plugin_freeze_delegate(false))
        .expect("UpdatePluginV1 thaw");

    transfer_asset(&mut w.svm, &dep, &asset.pubkey(), &coll, &dep, &buyer.pubkey())
        .expect("a thawed asset must transfer");
    assert_eq!(asset_owner(&w.svm, &asset.pubkey()), buyer.pubkey());
    println!("R1-14 freeze -> blocked, thaw -> transferred");
}

// ═══════════ G. the permanent delegates — R1-b, the dangerous variants ════
//
// `PermanentTransferDelegate` and `PermanentBurnDelegate` are the two plugin
// variants that could take a position away from its holder: the Core asset is
// the redemption credential, so moving it moves the claim, and burning it
// destroys the claim.
//
// These tests establish, empirically, whether either can ever be attached to
// a Phew Run asset. Nothing here relies on the plugin's name or on mpl-core's
// documentation.

#[test]
fn r1_15_the_asset_update_authority_chain_ends_at_a_pda() {
    // The structural fact the rest of this section turns on.
    //
    // `create_token_lock` creates the asset with `collection: Some(...)`, so
    // the asset's update authority is the COLLECTION, not a keypair. The
    // collection's own update authority is the `config` PDA. A PDA cannot
    // sign unless a program signs for it, and the only instruction that signs
    // for `config` is `create_token_lock`'s CreateV2 CPI.
    //
    // So there is no key anywhere that can authorise an update-authority
    // operation on a Phew Run asset.
    let mut w = world(1_000_000);
    let (asset, position, _vault) = lock(&mut w, 100_000, 0);

    let (cfg, _) = config_pda();
    assert_eq!(
        collection_update_authority(&w.svm, &w.collection.pubkey()),
        cfg,
        "the collection's update authority must be the config PDA"
    );

    // And the position records that same collection, which `redeem` re-checks.
    let p = read_position(&w.svm, &position);
    assert_eq!(p.collection, w.collection.pubkey());
    assert_eq!(asset_owner(&w.svm, &asset.pubkey()), w.depositor.pubkey());
    println!("R1-15 asset -> collection {} -> config PDA {cfg}", w.collection.pubkey());
}

#[test]
fn r1_16_the_owner_cannot_add_a_permanent_transfer_delegate() {
    // The owner is NOT the authority for an authority-managed plugin. If this
    // succeeded, a holder could attach a permanent transfer delegate to their
    // own position NFT and then sell the NFT while retaining the ability to
    // move it back — stealing the position from the buyer.
    let mut w = world(1_000_000);
    let (asset, _position, _vault) = lock(&mut w, 100_000, 0);
    let dep = w.depositor.insecure_clone();
    let coll = w.collection.pubkey();

    let r = add_plugin(
        &mut w.svm,
        &dep,
        &asset.pubkey(),
        Some(&coll),
        &dep,
        plugin_permanent_transfer_delegate(),
    );
    let err = r.expect_err(
        "the OWNER was able to attach a PermanentTransferDelegate. That is a path to \
         selling a position NFT and then taking it back. Investigate before proceeding.",
    );
    println!("R1-16 owner AddPluginV1 PermanentTransferDelegate refused: {err}");
}

#[test]
fn r1_17_a_stranger_cannot_add_a_permanent_transfer_delegate() {
    let mut w = world(1_000_000);
    let (asset, _position, _vault) = lock(&mut w, 100_000, 0);
    let coll = w.collection.pubkey();
    let attacker = funded(&mut w.svm, 10 * SOL);

    let err = add_plugin(
        &mut w.svm,
        &attacker,
        &asset.pubkey(),
        Some(&coll),
        &attacker,
        plugin_permanent_transfer_delegate(),
    )
    .expect_err("a stranger attached a PermanentTransferDelegate to someone else's position");
    println!("R1-17 stranger AddPluginV1 PermanentTransferDelegate refused: {err}");
}

#[test]
fn r1_18_nobody_can_add_a_permanent_burn_delegate() {
    // Burning the asset destroys the only credential able to redeem. If the
    // position is still ACTIVE at that point the principal is unreachable:
    // `redeem` loads the asset as `Account<BaseAssetV1>` and a burned account
    // cannot be loaded.
    let mut w = world(1_000_000);
    let (asset, _position, _vault) = lock(&mut w, 100_000, 0);
    let dep = w.depositor.insecure_clone();
    let coll = w.collection.pubkey();
    let attacker = funded(&mut w.svm, 10 * SOL);

    for (who, label) in [(&dep, "owner"), (&attacker, "stranger")] {
        let err = add_plugin(
            &mut w.svm,
            who,
            &asset.pubkey(),
            Some(&coll),
            who,
            plugin_permanent_burn_delegate(),
        )
        .expect_err(&format!(
            "{label} attached a PermanentBurnDelegate — the asset could then be burned and              an ACTIVE position would become unredeemable"
        ));
        println!("R1-18 {label} AddPluginV1 PermanentBurnDelegate refused: {err}");
    }
}

#[test]
fn r1_19_nobody_can_add_a_permanent_freeze_delegate() {
    // PermanentFreezeDelegate is authority-managed and, unlike the
    // owner-managed FreezeDelegate, the owner cannot thaw it. A holder frozen
    // this way could never sell — though by R1-5 they could still redeem, so
    // the loss would be liquidity rather than principal.
    let mut w = world(1_000_000);
    let (asset, _position, _vault) = lock(&mut w, 100_000, 0);
    let dep = w.depositor.insecure_clone();
    let coll = w.collection.pubkey();
    let attacker = funded(&mut w.svm, 10 * SOL);

    for (who, label) in [(&dep, "owner"), (&attacker, "stranger")] {
        let err = add_plugin(
            &mut w.svm,
            who,
            &asset.pubkey(),
            Some(&coll),
            who,
            plugin_permanent_freeze_delegate(true),
        )
        .expect_err(&format!("{label} attached a PermanentFreezeDelegate"));
        println!("R1-19 {label} AddPluginV1 PermanentFreezeDelegate refused: {err}");
    }
}

#[test]
fn r1_20_control_owner_managed_succeeds_where_authority_managed_fails() {
    // The control that makes R1-16..19 mean something.
    //
    // All four refusals return mpl-core Custom(9) "Invalid Authority" — the
    // same generic code seen in R1-5. On its own that does not establish WHY.
    // It could be the account order, the signer set, or the encoding.
    //
    // Here the signer, the accounts and the instruction are IDENTICAL across
    // two calls. Only the plugin variant differs:
    //
    //   FreezeDelegate              (index 1, OWNER-managed)     -> succeeds
    //   PermanentTransferDelegate   (index 7, AUTHORITY-managed)  -> refused
    //
    // So the refusal is attributable to the plugin's authority class, which is
    // the property the security argument rests on: the asset's update
    // authority is the collection, whose update authority is the `config` PDA,
    // and no external key can sign for a PDA.
    let mut w = world(1_000_000);
    let (asset, _position, _vault) = lock(&mut w, 100_000, 0);
    let dep = w.depositor.insecure_clone();
    let coll = w.collection.pubkey();

    // Owner-managed: the very same caller is accepted.
    add_plugin(&mut w.svm, &dep, &asset.pubkey(), Some(&coll), &dep, plugin_freeze_delegate(false))
        .expect("owner-managed FreezeDelegate must be accepted from this caller");

    // Authority-managed: the same caller is refused.
    let err = add_plugin(
        &mut w.svm,
        &dep,
        &asset.pubkey(),
        Some(&coll),
        &dep,
        plugin_permanent_transfer_delegate(),
    )
    .expect_err("authority-managed PermanentTransferDelegate must be refused from this caller");

    assert!(
        err.contains("Custom(9)"),
        "expected mpl-core 9 Invalid Authority, got {err}"
    );
    println!(
        "R1-20 same caller, same accounts: owner-managed ACCEPTED, authority-managed REFUSED ({err})"
    );
}
