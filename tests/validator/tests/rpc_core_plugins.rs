//! R1-a — `BaseAssetV1` with plugin-bearing Metaplex Core assets, on a REAL
//! validator.
//!
//! The LiteSVM counterpart (`tests/integration/tests/coreplugins.rs`, 21
//! tests) is evidence level **C**: a real mpl-core binary in an in-process
//! SVM. This file is the same questions at level **F**: a real cluster, the
//! real banking stage, real account reads over RPC, and the program loaded by
//! the validator rather than installed into a VM.
//!
//! ## What this is NOT
//!
//! Level **D**, not **E**. The program is a **genesis preload**
//! (`--bpf-program`): no `ProgramData`, no upgrade authority, no BPF loader
//! deployment. Genuine loader deployment is blocked by F-10 and is a separate
//! evidence category.
//!
//! ## Plugin variants exercised here
//!
//! Exactly five of the nineteen in `mpl_core::types::Plugin`:
//!
//! | index | variant | why |
//! |---|---|---|
//! | 6 | `Attributes` | **the production configuration** — attached by `create_token_lock` itself |
//! | 1 | `FreezeDelegate` | owner-managed; blocks `TransferV1`; the freeze-vs-redeem question |
//! | 3 | `TransferDelegate` | owner-managed; a second plugin, to shift the layout again |
//! | 7 | `PermanentTransferDelegate` | authority-managed; could move the claim |
//! | 8 | `PermanentBurnDelegate` | authority-managed; could destroy the claim |
//!
//! **Thirteen of the nineteen remain untested** — `Royalties` (0),
//! `BurnDelegate` (2), `UpdateDelegate` (4), `Edition` (9), `MasterEdition`
//! (10), `AddBlocker` (11), `ImmutableMetadata` (12), `VerifiedCreators` (13),
//! `Autograph` (14), `BubblegumV2` (15), `FreezeExecute` (16),
//! `PermanentFreezeExecute` (17), `Groups` (18) — and so are the four external
//! plugin adapters (Oracle, AppData, LinkedAppData, DataSection). Enumerated
//! in `docs/security/r1-core-plugins-report.md` §4. No claim is made about
//! them: 6 of 19 is 6 of 19.

use phew_validator_tests::*;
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
    env.mint_to(&token, &mint.pubkey(), &depositor_ata, supply)
        .expect("supply");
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

fn lock(c: &Ctx, amount: u64, seconds: i64) -> Lock {
    c.env
        .create_lock(
            &c.collection, &c.treasury, &c.mint, &c.token, &c.depositor, amount, seconds, None,
        )
        .expect("create_token_lock")
}

/// Raw account length — the only observable proof that plugin data exists.
fn asset_len(c: &Ctx, asset: &solana_address::Address) -> usize {
    c.env
        .account(asset)
        .expect("rpc")
        .expect("asset must exist")
        .len()
}

// ════════════════════════════ A. the production configuration ════

#[test]
fn f1_the_production_asset_is_plugin_bearing_on_a_real_cluster() {
    // `create_token_lock` attaches Plugin::Attributes (index 6) itself, so
    // every asset this protocol creates is already plugin-bearing. Measured
    // here against the cluster, not inferred.
    let c = setup("r1a-f1", 1_000_000);
    let l = lock(&c, 250_000, 3600);

    let len = asset_len(&c, &l.asset.pubkey());
    println!("F1 production asset = {len} bytes (bare BaseAssetV1 with this name/uri is ~100)");
    assert!(
        len > 120,
        "the production asset must carry an Attributes plugin; got {len} bytes"
    );

    // And BaseAssetV1 reads the owner correctly at the base offset despite the
    // trailing plugin data.
    assert_eq!(c.env.asset_owner(&l.asset.pubkey()), c.depositor.pubkey());

    // Custody and position state are consistent with it.
    assert_eq!(c.env.token_amount(&l.vault), 250_000);
    let p = c.env.position(&l.position);
    assert_eq!(p.amount_received, 250_000);
    assert_eq!(p.stored_status, Position::ACTIVE);
    assert_eq!(p.asset, l.asset.pubkey());
}

#[test]
fn f2_the_update_authority_chain_ends_at_a_pda() {
    // The structural reason no permanent delegate can ever be attached: the
    // asset's update authority is the collection, and the collection's update
    // authority is the `config` PDA, for which no external key can sign.
    let c = setup("r1a-f2", 500_000);
    let l = lock(&c, 100_000, 0);

    let data = c
        .env
        .account(&c.collection)
        .expect("rpc")
        .expect("collection");
    let ua = decode_collection_update_authority(&data).expect("decode");
    let (cfg, _) = config_pda();
    assert_eq!(ua, cfg, "the collection's update authority must be the config PDA");

    assert_eq!(c.env.position(&l.position).collection, c.collection);
    println!("F2 asset -> collection {} -> config PDA {cfg}", c.collection);
}

// ════════════════ B. further plugins shift the layout ════

#[test]
fn f3_adding_plugins_does_not_shift_the_owner_read() {
    // The actual R1 hazard: more plugin data means a different account layout.
    // If `BaseAssetV1` deserialisation were length-sensitive, the owner read
    // would move and the program would pay the wrong party.
    let c = setup("r1a-f3", 1_000_000);
    let l = lock(&c, 120_000, 0);

    let len1 = asset_len(&c, &l.asset.pubkey());
    let owner1 = c.env.asset_owner(&l.asset.pubkey());

    // FreezeDelegate is OWNER-managed, so the depositor may add it.
    c.env.send_ok(
        "AddPluginV1 FreezeDelegate{false}",
        &[add_plugin_ix(
            &l.asset.pubkey(),
            Some(&c.collection),
            &c.depositor.pubkey(),
            &c.depositor.pubkey(),
            plugin_freeze_delegate(false),
        )],
        &[&c.depositor],
    );
    let len2 = asset_len(&c, &l.asset.pubkey());

    c.env.send_ok(
        "AddPluginV1 TransferDelegate",
        &[add_plugin_ix(
            &l.asset.pubkey(),
            Some(&c.collection),
            &c.depositor.pubkey(),
            &c.depositor.pubkey(),
            plugin_transfer_delegate(),
        )],
        &[&c.depositor],
    );
    let len3 = asset_len(&c, &l.asset.pubkey());

    println!("F3 asset grew {len1} -> {len2} -> {len3} bytes");
    assert!(len2 > len1, "the second plugin did not grow the account");
    assert!(len3 > len2, "the third plugin did not grow the account");
    assert_eq!(
        c.env.asset_owner(&l.asset.pubkey()),
        owner1,
        "the owner read SHIFTED after plugins were added — this is exactly R1"
    );

    // And redemption still pays the right party, the right amount.
    let before = c.env.token_amount(&c.depositor_ata);
    c.env.send_ok(
        "redeem a three-plugin asset",
        &[c.env.redeem_for(&l, &c.depositor.pubkey(), 0)],
        &[&c.depositor],
    );
    assert_eq!(c.env.token_amount(&c.depositor_ata), before + 120_000);
    assert_eq!(c.env.token_amount(&l.vault), 0);
    assert_eq!(c.env.position(&l.position).stored_status, Position::REDEEMED);
}

// ══════════════════ C. frozen vs redeemable — the key invariant ════

#[test]
fn f4_a_frozen_asset_cannot_transfer_but_can_still_be_redeemed() {
    // `redeem` performs ZERO Core CPI by design (I8 / SI-2.4). If it did not,
    // a freeze would strand the principal — the same shape as T-1b but on the
    // NFT side. This measures the design claim on a real cluster.
    let c = setup("r1a-f4", 1_000_000);
    let l = lock(&c, 200_000, 0);

    c.env.send_ok(
        "AddPluginV1 FreezeDelegate{true}",
        &[add_plugin_ix(
            &l.asset.pubkey(),
            Some(&c.collection),
            &c.depositor.pubkey(),
            &c.depositor.pubkey(),
            plugin_freeze_delegate(true),
        )],
        &[&c.depositor],
    );

    let buyer = c.env.funded(2 * LAMPORTS_PER_SOL).expect("fund buyer");
    let (reject, meta) = c.env.send_err(
        "transfer a frozen asset",
        &[transfer_asset_ix(
            &l.asset.pubkey(),
            &c.collection,
            &c.depositor.pubkey(),
            &c.depositor.pubkey(),
            &buyer.pubkey(),
        )],
        &[&c.depositor],
    );
    // mpl-core reports the GENERIC "Invalid Authority" (9) here, not its
    // dedicated "Cannot transfer a frozen asset" (10). Recorded because the
    // code alone is therefore weak evidence; f5 is the control that
    // establishes causation.
    assert!(
        reject == Reject::ForeignCustom(core_err::INVALID_AUTHORITY)
            || reject == Reject::ForeignCustom(core_err::FROZEN_TRANSFER),
        "expected mpl-core 9 or 10, got {reject:?}\n{}",
        meta.logs.join("\n")
    );
    println!("F4 frozen transfer refused: {reject:?}");

    assert_eq!(c.env.asset_owner(&l.asset.pubkey()), c.depositor.pubkey());

    // THE INVARIANT.
    let before = c.env.token_amount(&c.depositor_ata);
    c.env.send_ok(
        "redeem a frozen asset",
        &[c.env.redeem_for(&l, &c.depositor.pubkey(), 0)],
        &[&c.depositor],
    );
    assert_eq!(
        c.env.token_amount(&c.depositor_ata),
        before + 200_000,
        "a frozen NFT must not be able to block redemption"
    );
    assert_eq!(c.env.token_amount(&l.vault), 0);
    println!("F4 frozen asset redeemed in full on a real validator");
}

#[test]
fn f5_control_the_same_plugin_unfrozen_allows_transfer() {
    // The control for f4. Identical plugin, one bit different: frozen=false.
    // The transfer must SUCCEED, which attributes f4's refusal to the flag
    // rather than to the plugin's presence or the account order.
    let c = setup("r1a-f5", 500_000);
    let l = lock(&c, 60_000, 0);

    c.env.send_ok(
        "AddPluginV1 FreezeDelegate{false}",
        &[add_plugin_ix(
            &l.asset.pubkey(),
            Some(&c.collection),
            &c.depositor.pubkey(),
            &c.depositor.pubkey(),
            plugin_freeze_delegate(false),
        )],
        &[&c.depositor],
    );

    let buyer = c.env.funded(2 * LAMPORTS_PER_SOL).expect("fund buyer");
    c.env.send_ok(
        "transfer an UNFROZEN asset",
        &[transfer_asset_ix(
            &l.asset.pubkey(),
            &c.collection,
            &c.depositor.pubkey(),
            &c.depositor.pubkey(),
            &buyer.pubkey(),
        )],
        &[&c.depositor],
    );
    assert_eq!(c.env.asset_owner(&l.asset.pubkey()), buyer.pubkey());
    println!("F5 control: same plugin, frozen=false, transfer SUCCEEDED");
}

#[test]
fn f6_freeze_then_thaw_restores_transferability() {
    let c = setup("r1a-f6", 500_000);
    let l = lock(&c, 70_000, 0);
    let add = |plugin: Vec<u8>| {
        add_plugin_ix(
            &l.asset.pubkey(),
            Some(&c.collection),
            &c.depositor.pubkey(),
            &c.depositor.pubkey(),
            plugin,
        )
    };

    c.env.send_ok("freeze", &[add(plugin_freeze_delegate(true))], &[&c.depositor]);
    let buyer = c.env.funded(2 * LAMPORTS_PER_SOL).expect("fund");
    let (r1, _) = c.env.send_err(
        "transfer while frozen",
        &[transfer_asset_ix(
            &l.asset.pubkey(), &c.collection, &c.depositor.pubkey(),
            &c.depositor.pubkey(), &buyer.pubkey(),
        )],
        &[&c.depositor],
    );
    assert!(matches!(r1, Reject::ForeignCustom(_)), "frozen must block, got {r1:?}");

    c.env.send_ok(
        "UpdatePluginV1 thaw",
        &[update_plugin_ix(
            &l.asset.pubkey(),
            Some(&c.collection),
            &c.depositor.pubkey(),
            &c.depositor.pubkey(),
            plugin_freeze_delegate(false),
        )],
        &[&c.depositor],
    );
    c.env.send_ok(
        "transfer after thaw",
        &[transfer_asset_ix(
            &l.asset.pubkey(), &c.collection, &c.depositor.pubkey(),
            &c.depositor.pubkey(), &buyer.pubkey(),
        )],
        &[&c.depositor],
    );
    assert_eq!(c.env.asset_owner(&l.asset.pubkey()), buyer.pubkey());
    println!("F6 freeze -> blocked, thaw -> transferred");
}

// ════════════════════ D. ownership, transfer and redemption ════

#[test]
fn f7_transfer_of_a_plugin_bearing_asset_moves_the_claim() {
    let c = setup("r1a-f7", 1_000_000);
    let l = lock(&c, 160_000, 0);

    c.env.send_ok(
        "AddPluginV1 TransferDelegate",
        &[add_plugin_ix(
            &l.asset.pubkey(), Some(&c.collection), &c.depositor.pubkey(),
            &c.depositor.pubkey(), plugin_transfer_delegate(),
        )],
        &[&c.depositor],
    );

    let buyer = c.env.funded(2 * LAMPORTS_PER_SOL).expect("fund");
    let buyer_ata = c
        .env
        .create_ata(&buyer.pubkey(), &c.mint, &c.token)
        .expect("buyer ata");

    c.env.send_ok(
        "transfer",
        &[transfer_asset_ix(
            &l.asset.pubkey(), &c.collection, &c.depositor.pubkey(),
            &c.depositor.pubkey(), &buyer.pubkey(),
        )],
        &[&c.depositor],
    );
    assert_eq!(c.env.asset_owner(&l.asset.pubkey()), buyer.pubkey());

    // Terms untouched; tokens still in the vault.
    let p = c.env.position(&l.position);
    assert_eq!(p.amount_received, 160_000);
    assert_eq!(p.stored_status, Position::ACTIVE);
    assert_eq!(c.env.token_amount(&l.vault), 160_000);

    // The FORMER owner is refused.
    let (reject, meta) = c.env.send_err(
        "redeem by the former owner",
        &[c.env.redeem_for(&l, &c.depositor.pubkey(), 0)],
        &[&c.depositor],
    );
    assert_eq!(
        reject,
        Reject::Program(err::NOT_ASSET_OWNER),
        "expected 6000, got {reject:?}\n{}",
        meta.logs.join("\n")
    );

    // The CURRENT owner is paid.
    c.env.send_ok(
        "redeem by the new owner",
        &[c.env.redeem_for(&l, &buyer.pubkey(), 0)],
        &[&buyer],
    );
    assert_eq!(c.env.token_amount(&buyer_ata), 160_000);
    assert_eq!(c.env.token_amount(&l.vault), 0);
}

#[test]
fn f8_a_second_redemption_of_a_plugin_bearing_asset_is_refused() {
    let c = setup("r1a-f8", 600_000);
    let l = lock(&c, 110_000, 0);
    c.env.send_ok(
        "plugin",
        &[add_plugin_ix(
            &l.asset.pubkey(), Some(&c.collection), &c.depositor.pubkey(),
            &c.depositor.pubkey(), plugin_freeze_delegate(false),
        )],
        &[&c.depositor],
    );

    let before = c.env.token_amount(&c.depositor_ata);
    c.env.send_ok(
        "first redeem",
        &[c.env.redeem_for(&l, &c.depositor.pubkey(), 0)],
        &[&c.depositor],
    );
    assert_eq!(c.env.token_amount(&c.depositor_ata), before + 110_000);

    let (reject, meta) = c.env.send_err(
        "second redeem",
        &[c.env.redeem_for(&l, &c.depositor.pubkey(), 0)],
        &[&c.depositor],
    );
    assert_eq!(
        reject,
        Reject::Program(err::ALREADY_REDEEMED),
        "expected 6005, got {reject:?}\n{}",
        meta.logs.join("\n")
    );
    assert_eq!(
        c.env.token_amount(&c.depositor_ata),
        before + 110_000,
        "paid exactly once"
    );
}

// ══════════════ E. the permanent delegates (R1-b, at level F) ════

#[test]
fn f9_no_permanent_delegate_can_be_attached() {
    // The two variants that could take a position away from its holder, plus
    // the permanent freeze. Tested for the OWNER and for a STRANGER.
    let c = setup("r1a-f9", 500_000);
    let l = lock(&c, 100_000, 0);
    let attacker = c.env.funded(2 * LAMPORTS_PER_SOL).expect("fund");

    let cases: [(&str, Vec<u8>); 3] = [
        ("PermanentTransferDelegate", plugin_permanent_transfer_delegate()),
        ("PermanentBurnDelegate", plugin_permanent_burn_delegate()),
        ("PermanentFreezeDelegate", plugin_permanent_freeze_delegate(true)),
    ];

    for (name, plugin) in cases {
        for (who, label) in [(&c.depositor, "owner"), (&attacker, "stranger")] {
            let (reject, meta) = c.env.send_err(
                &format!("{label} adds {name}"),
                &[add_plugin_ix(
                    &l.asset.pubkey(),
                    Some(&c.collection),
                    &who.pubkey(),
                    &who.pubkey(),
                    plugin.clone(),
                )],
                &[who],
            );
            assert!(
                matches!(reject, Reject::ForeignCustom(_)),
                "{label}/{name} must be refused by mpl-core, got {reject:?}\n{}",
                meta.logs.join("\n")
            );
            println!("F9 {label} adding {name} refused: {reject:?}");
        }
    }

    // The asset is unchanged and still redeemable by its owner.
    assert_eq!(c.env.asset_owner(&l.asset.pubkey()), c.depositor.pubkey());
    c.env.send_ok(
        "redeem after the failed permanent-delegate attempts",
        &[c.env.redeem_for(&l, &c.depositor.pubkey(), 0)],
        &[&c.depositor],
    );
    assert_eq!(c.env.token_amount(&l.vault), 0);
}

#[test]
fn f10_control_owner_managed_succeeds_where_authority_managed_fails() {
    // Identical caller, identical accounts, identical instruction. Only the
    // plugin's authority class differs. Without this, f9's refusals could be
    // the account order or the signer set rather than the authority model.
    let c = setup("r1a-f10", 500_000);
    let l = lock(&c, 80_000, 0);
    let add = |plugin: Vec<u8>| {
        add_plugin_ix(
            &l.asset.pubkey(),
            Some(&c.collection),
            &c.depositor.pubkey(),
            &c.depositor.pubkey(),
            plugin,
        )
    };

    // Owner-managed: accepted.
    c.env.send_ok(
        "owner-managed FreezeDelegate",
        &[add(plugin_freeze_delegate(false))],
        &[&c.depositor],
    );

    // Authority-managed: refused, same caller.
    let (reject, _) = c.env.send_err(
        "authority-managed PermanentTransferDelegate",
        &[add(plugin_permanent_transfer_delegate())],
        &[&c.depositor],
    );
    assert_eq!(
        reject,
        Reject::ForeignCustom(core_err::INVALID_AUTHORITY),
        "expected mpl-core 9 Invalid Authority, got {reject:?}"
    );
    println!("F10 same caller: owner-managed ACCEPTED, authority-managed REFUSED ({reject:?})");
}

// ══════════════════ F. adversarial substitution and atomicity ════

#[test]
fn f11_crossed_asset_and_position_are_refused() {
    let c = setup("r1a-f11", 1_000_000);
    let a = lock(&c, 100_000, 0);
    let b = lock(&c, 200_000, 0);
    for (asset, l, label) in [
        (a.asset.pubkey(), &b, "asset A + position B"),
        (b.asset.pubkey(), &a, "asset B + position A"),
    ] {
        let ix = redeem_ix(
            &l.position,
            &asset,
            &c.depositor.pubkey(),
            &c.mint,
            &l.vault,
            &c.depositor_ata,
            &c.token,
            0,
        );
        let (reject, meta) = c.env.send_err(label, &[ix], &[&c.depositor]);
        assert!(
            matches!(reject, Reject::Anchor(_)),
            "{label} must be refused by an Anchor constraint, got {reject:?}\n{}",
            meta.logs.join("\n")
        );
        println!("F11 {label} refused: {reject:?}");
    }
    assert_eq!(c.env.token_amount(&a.vault), 100_000);
    assert_eq!(c.env.token_amount(&b.vault), 200_000);
}

#[test]
fn f12_a_failed_redemption_changes_no_state_at_all() {
    let c = setup("r1a-f12", 600_000);
    let l = lock(&c, 130_000, 3600); // still locked
    c.env.send_ok(
        "plugin",
        &[add_plugin_ix(
            &l.asset.pubkey(), Some(&c.collection), &c.depositor.pubkey(),
            &c.depositor.pubkey(), plugin_freeze_delegate(false),
        )],
        &[&c.depositor],
    );

    let vault_before = c.env.token_amount(&l.vault);
    let ata_before = c.env.token_amount(&c.depositor_ata);
    let len_before = asset_len(&c, &l.asset.pubkey());
    let owner_before = c.env.asset_owner(&l.asset.pubkey());
    let p_before = c.env.position(&l.position);

    let (reject, _) = c.env.send_err(
        "redeem while locked",
        &[c.env.redeem_for(&l, &c.depositor.pubkey(), 0)],
        &[&c.depositor],
    );
    assert_eq!(reject, Reject::Program(err::LOCK_STILL_ACTIVE));

    assert_eq!(c.env.token_amount(&l.vault), vault_before);
    assert_eq!(c.env.token_amount(&c.depositor_ata), ata_before);
    assert_eq!(asset_len(&c, &l.asset.pubkey()), len_before, "plugin data changed");
    assert_eq!(c.env.asset_owner(&l.asset.pubkey()), owner_before);
    assert_eq!(c.env.position(&l.position), p_before, "position state changed");
}

#[test]
fn f13_two_redemptions_in_one_transaction_roll_back_entirely() {
    let c = setup("r1a-f13", 600_000);
    let l = lock(&c, 140_000, 0);
    c.env.send_ok(
        "plugin",
        &[add_plugin_ix(
            &l.asset.pubkey(), Some(&c.collection), &c.depositor.pubkey(),
            &c.depositor.pubkey(), plugin_transfer_delegate(),
        )],
        &[&c.depositor],
    );

    let vault_before = c.env.token_amount(&l.vault);
    let ata_before = c.env.token_amount(&c.depositor_ata);

    let ix = c.env.redeem_for(&l, &c.depositor.pubkey(), 0);
    let (reject, meta) = c.env.send_err(
        "two redemptions in one transaction",
        &[ix.clone(), ix.clone()],
        &[&c.depositor],
    );
    assert_eq!(
        reject,
        Reject::Program(err::ALREADY_REDEEMED),
        "expected 6005 on the second, got {reject:?}\n{}",
        meta.logs.join("\n")
    );

    assert_eq!(c.env.token_amount(&l.vault), vault_before, "the first transfer must roll back");
    assert_eq!(c.env.token_amount(&c.depositor_ata), ata_before);
    assert_eq!(c.env.position(&l.position).stored_status, Position::ACTIVE);

    // Still genuinely redeemable afterwards.
    c.env.send_ok("redeem after rollback", &[ix], &[&c.depositor]);
    assert_eq!(c.env.token_amount(&l.vault), 0);
}
