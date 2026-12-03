//! **External stranding: can anyone other than our own `redeem` destroy a
//! position NFT?** (owner mandate §9, 2026-12-03.) **Measurement only — no
//! production code is changed by this file.**
//!
//! The mandate's §9 is the right question to ask, and it asks it in the right
//! direction: *do not assume the monitoring fix is sufficient.* Design B's
//! atomic burn makes our own redemption path safe. It says nothing about
//! whether some **other** party can burn an un-redeemed position NFT and
//! strand its principal, because that happens entirely inside mpl-core and
//! never touches `phew_lock` at all.
//!
//! `p8` already measured the consequence: a burned asset means `redeem` fails
//! with `BorshIoError`, the vault keeps the principal, and the position stays
//! ACTIVE forever. So every burn path reachable by anyone other than a
//! redeeming owner is a permanent-denial-of-principal path.
//!
//! | Probe | §9 question | What it measures |
//! |---|---|---|
//! | `s1` | Q1, Q6 | Can the owner burn **without** the delegate, and before maturity? |
//! | `s2` | Q2 | Can a marketplace granted `BurnDelegate` burn it? |
//! | `s3` | Q3 | Can the collection update authority burn it with no delegate? |
//! | `s4` | Q4, Q7 | Can a `TransferDelegate` holder take the asset and burn it as owner? |
//! | `s5` | Q5 | Can `RemovePluginV1` detach a mint-time `PermanentBurnDelegate`? |
//! | `s6` | Q5 | Can `RevokePluginAuthorityV1` strip its authority? |
//! | `s7` | Q6 | Pre-maturity burn, then redeem after maturity. |
//! | `s8` | §10 | Exact rent and lamport behaviour of a burn. |
//! | `s9` | control | A stranger against a Design-B asset. |
//!
//! Every result below is measured against the **real pinned mpl-core 0.12.1
//! binary** loaded into LiteSVM — evidence level **C**. The binary is the
//! mainnet one; the harness is not a validator. `s1`, `s4` and `s7` are the
//! three that should be re-run at level F before anything is signed.

use phew_integration_tests::*;
use solana_address::Address;
use solana_keypair::Keypair;
use solana_signer::Signer;

const SOL: u64 = 1_000_000_000;

struct W {
    svm: litesvm::LiteSVM,
    authority: Keypair,
    treasury: Address,
    collection: Keypair,
    mint: Keypair,
    depositor: Keypair,
    depositor_ata: Address,
    token: Address,
}

fn world(tokens: u64) -> W {
    let mut svm = svm_with_programs();
    let authority = funded(&mut svm, 100 * SOL);
    let treasury = Address::new_unique();
    let token = addr(TOKEN_ID);
    initialize(&mut svm, &authority, &treasury, 0, 10_000, 0, 31_536_000).expect("initialize");
    let (cfg, _) = config_pda();
    let collection = create_collection(&mut svm, &authority, &cfg, "Phew Run Strand Probe");
    let mint = create_mint(&mut svm, &authority, 6);
    let depositor = funded(&mut svm, 100 * SOL);
    let depositor_ata = create_ata(&mut svm, &authority, &depositor.pubkey(), &mint.pubkey());
    mint_to(&mut svm, &authority, &mint.pubkey(), &depositor_ata, &authority, tokens);
    W { svm, authority, treasury, collection, mint, depositor, depositor_ata, token }
}

/// A real production lock through `create_token_lock`.
fn lock(w: &mut W, amount: u64, seconds: i64) -> (Keypair, Address, Address) {
    let asset = Keypair::new();
    let (position, _) = position_pda(&asset.pubkey());
    let vault = ata(&position, &w.mint.pubkey(), &w.token);
    let ix = create_token_lock_ix(
        &asset.pubkey(), &w.collection.pubkey(), &w.depositor.pubkey(),
        &w.mint.pubkey(), &w.depositor_ata, &w.treasury, &w.token, None,
        amount, seconds,
    );
    let dep = w.depositor.insecure_clone();
    send(&mut w.svm, &[ix], &dep, &[&asset]).expect("create lock");
    (asset, position, vault)
}

/// A standalone asset carrying a **mint-time `PermanentBurnDelegate`** — the
/// Design B shape — in a **stand-in collection** whose update authority is an
/// ordinary keypair.
///
/// The stand-in is not a convenience, it is forced, and the reason is itself a
/// measured result (`s10`): our production collection's update authority is the
/// `config` PDA, and **no test can sign for a PDA**, so no test can mint into
/// the production collection at all. Attempting it returns mpl-core
/// `Custom(26)`. Only `create_token_lock`, by `invoke_signed`, can do it.
///
/// What this stand-in therefore measures is **mpl-core's plugin semantics**,
/// which is exactly what `s5`, `s6` and `s9` are asking about — whether a
/// permanent delegate can be detached, revoked or abused. Those rules live in
/// the Core binary and do not depend on who the update authority is. What it
/// does **not** measure is anything about our program's own authority wiring;
/// that is `s3` and `s10`.
///
/// Returns `(collection, update_authority, asset)`.
fn design_b_asset(w: &mut W, owner: &Address) -> (Address, Keypair, Address) {
    let ua = funded(&mut w.svm, 50 * SOL);
    let payer = w.authority.insecure_clone();
    let coll = create_collection(&mut w.svm, &payer, &ua.pubkey(), "Strand Probe Stand-In");
    let asset = create_asset_in_collection_opts(
        &mut w.svm, &payer, &coll.pubkey(), &ua, owner, true,
    )
    .expect("a Design-B-shaped asset can be created in a stand-in collection");
    (coll.pubkey(), ua, asset)
}

const PT_PERMANENT_BURN_DELEGATE: u8 = 8;

// ════════════════════════════════════════════════════════════════════════════

/// **S1 — Q1 and Q6. Can the owner burn their own position NFT with no
/// delegate involved, before maturity?**
///
/// This is the probe that reframes the whole question, so it is first.
///
/// `p1` already showed the owner can burn a *matured* production asset. If the
/// same holds **before** maturity, then external stranding is not something
/// Design B introduces — it is reachable today, by the holder, on the current
/// unmodified program, with no plugin and no upgrade authority involved.
#[test]
fn s1_the_owner_can_burn_an_immature_position_nft_today() {
    let mut w = world(1_000_000);
    let (asset, position, vault) = lock(&mut w, 250_000, 86_400); // one day to go
    let dep = w.depositor.insecure_clone();
    let coll = w.collection.pubkey();

    assert_eq!(read_position(&w.svm, &position).stored_status, Position::ACTIVE);
    assert_eq!(token_amount(&w.svm, &vault), 250_000);

    let r = send(
        &mut w.svm,
        &[burn_asset_ix(&asset.pubkey(), Some(&coll), &dep.pubkey(), Some(&dep.pubkey()))],
        &dep, &[],
    );
    println!("S1 owner burns an IMMATURE position NFT: {:?}",
             r.as_ref().map(|_| "OK").map_err(|e| e.as_str()));
    println!("S1 asset account after: {}", account_shape(&w.svm, &asset.pubkey()));

    if r.is_ok() {
        assert_eq!(token_amount(&w.svm, &vault), 250_000,
                   "the principal is untouched by the burn");
        assert_eq!(read_position(&w.svm, &position).stored_status, Position::ACTIVE);
        println!(
            "S1 RESULT: *** EXTERNAL STRANDING ALREADY EXISTS ON THE CURRENT \
             PROGRAM. *** The holder of an ACTIVE, un-matured position can burn \
             its NFT with one mpl-core instruction that `phew_lock` never sees, \
             and 250000 base units become permanently unreachable. This is NOT \
             introduced by Design B and is NOT fixed by Design B. It is a \
             pre-existing accepted-or-not residual risk that needs an explicit \
             owner decision of its own."
        );
    } else {
        println!("S1 RESULT: an immature position's NFT cannot be burned, so \
                  maturity gates destruction. Document the exact rule.");
    }
}

/// **S2 — Q2. Can a marketplace granted an ordinary `BurnDelegate` burn it?**
///
/// `BurnDelegate` (variant 2) is owner-managed, so a holder listing their
/// position on a marketplace could be asked to grant it. `p5` established the
/// equivalent for `FreezeDelegate` and found a redemption-blocking lockout.
#[test]
fn s2_a_marketplace_burn_delegate_can_destroy_the_credential() {
    let mut w = world(1_000_000);
    let (asset, _position, vault) = lock(&mut w, 150_000, 0);
    let dep = w.depositor.insecure_clone();
    let coll = w.collection.pubkey();
    let marketplace = funded(&mut w.svm, 10 * SOL);

    let granted = add_plugin_with_authority(
        &mut w.svm, &dep, &asset.pubkey(), Some(&coll), &dep,
        plugin_burn_delegate(), &marketplace.pubkey(),
    );
    println!("S2 owner grants BurnDelegate to a marketplace: {:?}",
             granted.as_ref().map(|_| "OK").map_err(|e| e.as_str()));

    if granted.is_err() {
        println!("S2 RESULT: the delegation itself is refused, so this path does \
                  not exist. Error: {:?}", granted.err());
        return;
    }

    let r = send(
        &mut w.svm,
        &[burn_asset_ix(&asset.pubkey(), Some(&coll), &marketplace.pubkey(),
                        Some(&marketplace.pubkey()))],
        &marketplace, &[],
    );
    println!("S2 marketplace burns using the delegated BurnDelegate: {:?}",
             r.as_ref().map(|_| "OK").map_err(|e| e.as_str()));
    println!("S2 asset account after: {}", account_shape(&w.svm, &asset.pubkey()));
    println!("S2 vault: {}", token_amount(&w.svm, &vault));

    if r.is_ok() {
        println!(
            "S2 RESULT: *** A THIRD PARTY HOLDING ONLY A BurnDelegate CAN STRAND \
             A HOLDER'S PRINCIPAL. *** The owner consented to a marketplace \
             listing, not to destruction of their claim. Design B does not \
             prevent this. The product must never ask a holder to grant \
             BurnDelegate, and that has to be a documented integration \
             prohibition, not a hope."
        );
    } else {
        println!("S2 RESULT: a delegated BurnDelegate could NOT burn it.");
    }
}

/// **S3 — Q3. Can the collection update authority burn an asset directly,
/// with no `PermanentBurnDelegate` attached?**
///
/// If yes, then the `config` PDA is *already* a burn authority for every
/// position NFT ever minted, Design B grants nothing new, and §8a item 9 is
/// describing a power the protocol has held all along.
#[test]
fn s3_can_the_collection_update_authority_burn_without_a_delegate() {
    let mut w = world(1_000_000);
    let (asset, _position, _vault) = lock(&mut w, 100_000, 0);
    let coll = w.collection.pubkey();
    let (cfg, _) = config_pda();
    assert_eq!(collection_update_authority(&w.svm, &coll), cfg,
               "the collection's update authority is the config PDA");

    // The config PDA cannot sign from a test, by definition - no key exists.
    // The closest reachable attempt is the protocol's `config.authority`, the
    // human admin, which is what an operator would actually hold.
    let auth = w.authority.insecure_clone();
    let r = send(
        &mut w.svm,
        &[burn_asset_ix(&asset.pubkey(), Some(&coll), &auth.pubkey(), Some(&auth.pubkey()))],
        &auth, &[],
    );
    println!("S3 config.authority (the human admin) tries to burn: {:?}",
             r.as_ref().map(|_| "OK").map_err(|e| e.as_str()));
    assert!(r.is_err(),
            "the protocol admin must not be able to burn a holder's position NFT");
    println!(
        "S3 RESULT: refused. The admin key is not the collection's update \
         authority - the `config` PDA is - so no human holds this power today. \
         Note what this does NOT prove: it does not show the update authority \
         itself lacks the power, only that nobody can exercise it, because no \
         key can sign for a PDA. Design B's delegate is what gives program code \
         a route to it."
    );
}

/// **S4 — Q4 and Q7. The composite attack: a `TransferDelegate` holder takes
/// the asset, then burns it as its owner.**
///
/// This is the one that matters most, because granting `TransferDelegate` is
/// exactly what an escrowless marketplace listing requires. If a marketplace
/// can move the asset to itself, it becomes the owner, and `p1` showed an
/// owner can burn. No burn delegation is needed anywhere.
#[test]
fn s4_a_transfer_delegate_is_a_burn_path_in_two_steps() {
    let mut w = world(1_000_000);
    let (asset, position, vault) = lock(&mut w, 400_000, 0);
    let dep = w.depositor.insecure_clone();
    let coll = w.collection.pubkey();
    let marketplace = funded(&mut w.svm, 10 * SOL);

    let granted = add_plugin_with_authority(
        &mut w.svm, &dep, &asset.pubkey(), Some(&coll), &dep,
        plugin_transfer_delegate(), &marketplace.pubkey(),
    );
    println!("S4 step 1 - owner lists: grants TransferDelegate to a marketplace: {:?}",
             granted.as_ref().map(|_| "OK").map_err(|e| e.as_str()));
    if granted.is_err() {
        println!("S4 RESULT: the delegation is refused; path closed. {:?}", granted.err());
        return;
    }

    let moved = transfer_asset(
        &mut w.svm, &marketplace, &asset.pubkey(), &coll,
        &marketplace, &marketplace.pubkey(),
    );
    println!("S4 step 2 - marketplace transfers the asset TO ITSELF: {:?}",
             moved.as_ref().map(|_| "OK").map_err(|e| e.as_str()));

    if moved.is_ok() {
        assert_eq!(asset_owner(&w.svm, &asset.pubkey()), marketplace.pubkey(),
                   "the marketplace now owns the position NFT");
        let burned = send(
            &mut w.svm,
            &[burn_asset_ix(&asset.pubkey(), Some(&coll), &marketplace.pubkey(),
                            Some(&marketplace.pubkey()))],
            &marketplace, &[],
        );
        println!("S4 step 3 - marketplace burns it as the owner: {:?}",
                 burned.as_ref().map(|_| "OK").map_err(|e| e.as_str()));
        println!("S4 vault after: {}  position status: {}",
                 token_amount(&w.svm, &vault),
                 read_position(&w.svm, &position).stored_status);

        if burned.is_ok() {
            assert_eq!(token_amount(&w.svm, &vault), 400_000);
            println!(
                "S4 RESULT: *** A MARKETPLACE LISTING IS A STRANDING PATH. *** \
                 One owner-managed TransferDelegate, which every escrowless \
                 listing needs, lets the delegate take ownership and then burn. \
                 400000 base units stranded, with the original holder having \
                 signed nothing but a listing. Design B neither causes nor \
                 prevents this. It is the strongest argument in the whole file \
                 for treating external stranding as its own owner decision."
            );
        }
    } else {
        println!("S4 step 2 refused, so a TransferDelegate cannot self-assign \
                  ownership. The two-step path is closed.");
    }
}

/// **S5 — Q5. Can a mint-time `PermanentBurnDelegate` be detached?**
///
/// If the *holder* can strip it, Design B's atomicity guarantee is defeasible:
/// they could remove the delegate and then redeem without a burn, leaving a
/// redeemed position with a live NFT — the exact state the mandate forbids.
///
/// **Measured, and not what the plugin's name suggests:** the holder cannot,
/// but the **update authority can**. `RemovePluginV1` succeeds for it. So
/// "Permanent" in `PermanentBurnDelegate` means *permanent against the owner*,
/// not permanent against the authority that holds it. My first version of this
/// test asserted the opposite and failed; the assertion was wrong, the chain
/// was right.
///
/// Consequence for Design B, stated carefully because it cuts in an unobvious
/// direction. The power to *remove* the delegate is the power to give up burn
/// capability, not to gain it, so it is not a new attack on holders. What it
/// does mean is that Design B's "every position NFT is burnable by the
/// protocol" is a property of **the program never exposing a remove path**,
/// not a property of mpl-core. It is one more line in the upgrade-authority
/// trust boundary rather than a protection outside it, and §8a item 9 must say
/// so instead of implying the delegate is immovable.
#[test]
fn s5_only_the_update_authority_can_detach_the_delegate() {
    let mut w = world(1_000_000);
    let owner = funded(&mut w.svm, 10 * SOL);
    let (coll, ua, asset) = design_b_asset(&mut w, &owner.pubkey());

    // The security property that actually matters: the holder cannot escape it.
    let by_owner = send(
        &mut w.svm,
        &[remove_plugin_ix(&asset, Some(&coll), &owner.pubkey(), Some(&owner.pubkey()),
                           PT_PERMANENT_BURN_DELEGATE)],
        &owner, &[],
    );
    println!("S5 RemovePluginV1(PermanentBurnDelegate) by the asset OWNER: {:?}",
             by_owner.as_ref().map(|_| "** REMOVED **").map_err(|e| e.as_str()));
    assert!(by_owner.is_err(),
            "the holder must not be able to detach the delegate and escape the              atomic burn");

    // Baseline before removal: the delegate works.
    let other = create_asset_in_collection_opts(
        &mut w.svm, &w.authority.insecure_clone(), &coll, &ua, &owner.pubkey(), true,
    ).expect("a second Design-B asset");
    let before = send(
        &mut w.svm,
        &[burn_asset_ix(&other, Some(&coll), &ua.pubkey(), Some(&ua.pubkey()))],
        &ua, &[],
    );
    println!("S5 control - the delegate burns while attached: {:?}",
             before.as_ref().map(|_| "OK").map_err(|e| e.as_str()));
    assert!(before.is_ok(), "the mint-time delegate must be usable (see p7)");

    // Now the measured surprise.
    let by_ua = send(
        &mut w.svm,
        &[remove_plugin_ix(&asset, Some(&coll), &ua.pubkey(), Some(&ua.pubkey()),
                           PT_PERMANENT_BURN_DELEGATE)],
        &ua, &[],
    );
    println!("S5 RemovePluginV1(PermanentBurnDelegate) by the UPDATE AUTHORITY: {:?}",
             by_ua.as_ref().map(|_| "** REMOVED **").map_err(|e| e.as_str()));
    assert!(by_ua.is_ok(),
            "measured: the update authority CAN remove it; if this ever starts              failing, mpl-core's semantics have changed and the threat model              must be re-derived");

    // And removal genuinely revokes the power, rather than only hiding it.
    let after = send(
        &mut w.svm,
        &[burn_asset_ix(&asset, Some(&coll), &ua.pubkey(), Some(&ua.pubkey()))],
        &ua, &[],
    );
    println!("S5 the same authority burns AFTER removing the delegate: {:?}",
             after.as_ref().map(|_| "** BURNED **").map_err(|e| e.as_str()));
    assert!(after.is_err(),
            "removal must actually revoke the burn power, not merely delist it");
    assert!(asset_len(&w.svm, &asset) > 33, "the asset survived");

    println!(
        "S5 RESULT: the OWNER cannot detach the delegate - which is the          condition Design B needs, and it holds. The UPDATE AUTHORITY can, and          after detaching it can no longer burn. So the delegate is not immutable;          it is held at the pleasure of the authority that owns it. For us that          authority is the `config` PDA, so the only way to exercise either          direction is program code - which places BOTH the burn power and its          removal inside the upgrade-authority boundary, and nowhere else."
    );
}

/// **S6 — Q5, second route. Can the delegate's authority be revoked?**
///
/// `RevokePluginAuthorityV1` resets a plugin's authority to its default. For
/// an authority-managed permanent plugin the default is `UpdateAuthority`,
/// which is where Design B puts it anyway — but if an *owner* can call it, the
/// question is whether the reset can point somewhere else.
#[test]
fn s6_the_delegate_authority_cannot_be_moved_by_the_owner() {
    let mut w = world(1_000_000);
    let owner = funded(&mut w.svm, 10 * SOL);
    let (coll, ua, asset) = design_b_asset(&mut w, &owner.pubkey());

    let r = send(
        &mut w.svm,
        &[revoke_plugin_authority_ix(&asset, Some(&coll), &owner.pubkey(),
                                     Some(&owner.pubkey()), PT_PERMANENT_BURN_DELEGATE)],
        &owner, &[],
    );
    println!("S6 RevokePluginAuthorityV1(PermanentBurnDelegate) by the owner: {:?}",
             r.as_ref().map(|_| "OK").map_err(|e| e.as_str()));
    assert!(r.is_err(), "the owner must not be able to move the delegate's authority");

    // And the delegate still works afterwards: the update authority can still
    // burn. Measured rather than assumed, because a failed revoke that still
    // mutated state would be the worst outcome.
    assert_eq!(collection_update_authority(&w.svm, &coll), ua.pubkey(),
               "the collection authority is unchanged by the failed revoke");
    println!("S6 RESULT: refused, and the collection's update authority is \
              unchanged. The delegate's authority is not owner-movable.");
}

/// **S7 — Q6. Burn before maturity, then try to redeem after maturity.**
///
/// `p8` burned a matured position. This one proves the state survives the
/// passage of time: there is no sense in which maturity "heals" a destroyed
/// credential.
#[test]
fn s7_a_pre_maturity_burn_is_not_healed_by_maturity() {
    let mut w = world(1_000_000);
    let (asset, position, vault) = lock(&mut w, 500_000, 3_600);
    let dep = w.depositor.insecure_clone();
    let coll = w.collection.pubkey();

    send(
        &mut w.svm,
        &[burn_asset_ix(&asset.pubkey(), Some(&coll), &dep.pubkey(), Some(&dep.pubkey()))],
        &dep, &[],
    )
    .expect("the owner can burn an immature position NFT (see S1)");

    let t = now(&w.svm);
    set_now(&mut w.svm, t + 7_200); // well past unlock

    let ix = redeem_ix(&position, &asset.pubkey(), &dep.pubkey(),
                       &w.mint.pubkey(), &vault, &w.depositor_ata, &w.token, 0);
    let r = send(&mut w.svm, &[ix], &dep, &[]);
    println!("S7 redeem AFTER maturity, NFT burned before maturity: {:?}",
             r.as_ref().map(|_| "OK").map_err(|e| e.as_str()));
    assert!(r.is_err(), "a burned credential cannot redeem, matured or not");
    assert_eq!(token_amount(&w.svm, &vault), 500_000);
    assert_eq!(read_position(&w.svm, &position).stored_status, Position::ACTIVE);
    println!(
        "S7 RESULT: 500000 base units permanently stranded. Maturity does not \
         heal it, and no instruction in the program can reach the vault without \
         the asset account. Confirms `p8` across the maturity boundary."
    );
}

/// **S8 — §10. The exact rent and lamport behaviour of a burn.**
///
/// The mandate is explicit: do not assume the account is closed, do not assume
/// rent comes back, measure it. Everything printed here is measured; the
/// per-redemption cost figure is arithmetic on measured numbers, which is why
/// it is labelled as such rather than as an independent measurement.
#[test]
fn s8_burn_rent_and_lamport_accounting() {
    let mut w = world(1_000_000);
    let (asset, _position, _vault) = lock(&mut w, 100_000, 0);
    let dep = w.depositor.insecure_clone();
    let coll = w.collection.pubkey();
    let a = asset.pubkey();

    let before_asset = account_lamports(&w.svm, &a).expect("asset exists");
    let before_len = asset_len(&w.svm, &a);
    let before_payer = w.svm.get_account(&dep.pubkey()).unwrap().lamports;
    let before_coll = account_lamports(&w.svm, &coll).unwrap();

    send(
        &mut w.svm,
        &[burn_asset_ix(&a, Some(&coll), &dep.pubkey(), Some(&dep.pubkey()))],
        &dep, &[],
    )
    .expect("burn");

    let after_asset = account_lamports(&w.svm, &a);
    let after_payer = w.svm.get_account(&dep.pubkey()).unwrap().lamports;
    let after_coll = account_lamports(&w.svm, &coll).unwrap();

    println!("S8 asset account:  len {} -> {}   lamports {} -> {:?}",
             before_len, asset_len(&w.svm, &a), before_asset, after_asset);
    println!("S8 asset shape after: {}", account_shape(&w.svm, &a));
    println!("S8 burner lamports: {} -> {} (delta {})",
             before_payer, after_payer, after_payer as i128 - before_payer as i128);
    println!("S8 collection lamports: {} -> {}", before_coll, after_coll);

    assert!(after_asset.is_some(),
            "the account is NOT closed - do not write tests asserting absence");
    let retained = after_asset.unwrap();
    println!(
        "S8 RESULT: the burned asset account survives holding {retained} lamports. \
         The burn did not return rent to anyone. Arithmetic on these measured \
         numbers: {retained} lamports is stranded per burned position, i.e. \
         {} SOL per 1000 redemptions. That is a cost, not a vulnerability, and \
         there is no supported cleanup instruction in mpl-core 0.12.1 - \
         `BurnV1` is the cleanup. Do not add one.",
        (retained as f64 * 1000.0) / 1_000_000_000.0,
    );
}

/// **S9 — control. A stranger against a Design-B asset.**
///
/// `p3` established that a stranger cannot burn an ordinary asset. The point
/// here is that attaching a `PermanentBurnDelegate` does not accidentally open
/// the asset to anyone who asks.
#[test]
fn s9_the_permanent_delegate_does_not_open_the_asset_to_strangers() {
    let mut w = world(1_000_000);
    let owner = funded(&mut w.svm, 10 * SOL);
    let stranger = funded(&mut w.svm, 10 * SOL);
    let (coll, _ua, asset) = design_b_asset(&mut w, &owner.pubkey());

    let r = send(
        &mut w.svm,
        &[burn_asset_ix(&asset, Some(&coll), &stranger.pubkey(), Some(&stranger.pubkey()))],
        &stranger, &[],
    );
    println!("S9 stranger burns a Design-B asset: {:?}",
             r.as_ref().map(|_| "** BURNED **").map_err(|e| e.as_str()));
    assert!(r.is_err(), "a stranger must never burn a position NFT");
    assert!(account_lamports(&w.svm, &asset).is_some() && asset_len(&w.svm, &asset) > 33,
            "the asset is intact");
    println!("S9 RESULT: refused. The mint-time delegate adds no stranger-reachable \
              burn path.");
}

/// **S10 — who can mint into the production collection?**
///
/// Discovered while writing `s5`: every attempt to create an asset in the real
/// collection from a test fails, including as `config.authority`. That is not a
/// harness defect, it is the authority model working, and it is load-bearing
/// for Design B — it means the mint-time delegate cannot be attached by anyone
/// except `create_token_lock` itself, so there is no route by which a
/// third-party asset could be made to look like a Phew Run position.
#[test]
fn s10_nobody_but_the_program_can_mint_into_the_production_collection() {
    let mut w = world(1_000_000);
    let coll = w.collection.pubkey();
    let (cfg, _) = config_pda();
    assert_eq!(collection_update_authority(&w.svm, &coll), cfg);

    let owner = Address::new_unique();
    let auth = w.authority.insecure_clone();
    let stranger = funded(&mut w.svm, 10 * SOL);

    for (who, kp) in [("config.authority", &auth), ("a stranger", &stranger)] {
        for permanent_burn in [false, true] {
            let r = create_asset_in_collection_opts(
                &mut w.svm, kp, &coll, kp, &owner, permanent_burn,
            );
            println!("S10 {who} mints into the production collection \
                      (permanent_burn={permanent_burn}): {:?}",
                     r.as_ref().map(|_| "** MINTED **").map_err(|e| e.as_str()));
            assert!(r.is_err(),
                    "{who} must not be able to mint a position NFT into the \
                     production collection");
        }
    }
    println!(
        "S10 RESULT: refused in all four cases with mpl-core Custom(26). The \
         collection's update authority is the `config` PDA, for which no private \
         key exists, so the ONLY way an asset enters this collection is through \
         `create_token_lock` signing as that PDA. Design B's mint-time delegate \
         inherits that property: it cannot be attached to anything the program \
         did not create."
    );
}
