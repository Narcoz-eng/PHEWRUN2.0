//! **Phase 1 probe for the mandatory-atomic-burn requirement** (owner
//! mandate, 2026-12-03). **Measurement only — no production code is changed
//! by this file.**
//!
//! The mandate requires that a successful redemption burn the position NFT in
//! the *same atomic transaction*. Before implementing that, four facts have to
//! be established against the **real pinned mpl-core binary** and the **real
//! production asset configuration**, because the `mpl-core` crate is a
//! client-side crate: the burn rules live in the on-chain program, so they
//! cannot be read from its source and must be measured.
//!
//! | Probe | Question |
//! |---|---|
//! | `p1` | Can the owner burn a production `Attributes`-bearing asset in our collection at all? |
//! | `p2` | **Does a `FreezeDelegate{frozen:true}` block the burn?** |
//! | `p3` | Must the authority be the owner, or will a stranger do? |
//! | `p4` | Does the burn need the collection's update authority (the `config` PDA) to sign? |
//!
//! **`p2` is the one that decides whether the mandate is safe to implement.**
//! Today a frozen asset still redeems in full — measured on a real validator
//! (`f4`: a frozen NFT redeemed 200,000/200,000), because `redeem` performs no
//! Core CPI. If a frozen asset **cannot** be burned, then under a mandatory
//! atomic burn the whole redemption fails, and since **the owner can freeze
//! their own asset**, that is a self-inflicted permanent lockout of principal
//! — the same family as T-1b.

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
    let collection = create_collection(&mut svm, &authority, &cfg, "Phew Run Burn Probe");
    let mint = create_mint(&mut svm, &authority, 6);
    let depositor = funded(&mut svm, 100 * SOL);
    let depositor_ata = create_ata(&mut svm, &authority, &depositor.pubkey(), &mint.pubkey());
    mint_to(&mut svm, &authority, &mint.pubkey(), &depositor_ata, &authority, tokens);
    W { svm, authority, treasury, collection, mint, depositor, depositor_ata, token }
}

/// A production lock: the asset is created by our real `create_token_lock`
/// CPI, so it carries the real `Plugin::Attributes` configuration. Nothing
/// here is a simplified fixture.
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

fn exists(w: &W, a: &Address) -> bool {
    w.svm.get_account(a).map(|acc| !acc.data.is_empty()).unwrap_or(false)
}

// ════════════════════════════════════════════════════════════════════════════

/// **P1 — can a production asset be burned by its owner at all?**
///
/// If this fails, the mandate cannot be implemented as specified and the
/// architecture has to change rather than the code.
#[test]
fn p1_the_owner_can_burn_a_production_attributes_bearing_asset() {
    let mut w = world(1_000_000);
    let (asset, _position, _vault) = lock(&mut w, 100_000, 0);
    let dep = w.depositor.insecure_clone();
    let coll = w.collection.pubkey();

    let len_before = w.svm.get_account(&asset.pubkey()).expect("asset").data.len();
    assert!(len_before > 120, "this must be the plugin-bearing production shape, got {len_before}");

    let ix = burn_asset_ix(&asset.pubkey(), Some(&coll), &dep.pubkey(), Some(&dep.pubkey()));
    let r = send(&mut w.svm, &[ix], &dep, &[]);

    match &r {
        Ok(()) => {
            // A2 of the owner's matrix: establish what "burned" ACTUALLY means
            // in the pinned version, rather than assuming the account vanishes.
            let acc = w.svm.get_account(&asset.pubkey());
            match &acc {
                None => println!("P1 RESULT: owner CAN burn. The account is GONE entirely."),
                Some(a) => {
                    let nonzero = a.data.iter().filter(|b| **b != 0).count();
                    println!(
                        "P1 RESULT: owner CAN burn a production asset.
                         P1 post-burn account: len={} lamports={} owner={}                          non-zero bytes={} first8={:?}",
                        a.data.len(), a.lamports, a.owner, nonzero,
                        &a.data[..a.data.len().min(8)]
                    );
                    // The asset must no longer be a usable Core asset. Whatever
                    // Core's representation is, these must hold.
                    assert!(
                        a.lamports == 0 || nonzero == 0 || a.data.len() < 60,
                        "a burned asset must not remain a fully-formed Core asset:                          len={} lamports={} nonzero={}",
                        a.data.len(), a.lamports, nonzero
                    );
                }
            }
            // And the decisive behavioural proof: it can no longer be transferred.
            let buyer = funded(&mut w.svm, 10 * SOL);
            let t = transfer_asset(&mut w.svm, &dep, &asset.pubkey(), &coll, &dep, &buyer.pubkey());
            assert!(
                t.is_err(),
                "a burned asset must not be transferable - that is what 'no longer                  exists' means for a holder"
            );
            println!("P1 post-burn transfer refused: {}", t.unwrap_err());
        }
        Err(e) => panic!(
            "P1 RESULT: the owner CANNOT burn a production asset: {e}\n\
             The mandatory-atomic-burn mandate cannot be implemented as \
             specified without changing the asset configuration or the \
             authority model."
        ),
    }
}

/// **P2 — THE DECIDING PROBE. Does a freeze block the burn?**
///
/// An owner may attach `FreezeDelegate{frozen:true}` to their own asset; `f3`
/// and `f4` measure that they can. Under the mandate, if that blocks the burn,
/// it blocks the whole redemption, and the principal is stranded for as long
/// as the asset stays frozen.
#[test]
fn p2_can_a_frozen_production_asset_be_burned() {
    let mut w = world(1_000_000);
    let (asset, position, vault) = lock(&mut w, 200_000, 0);
    let dep = w.depositor.insecure_clone();
    let coll = w.collection.pubkey();

    add_plugin(&mut w.svm, &dep, &asset.pubkey(), Some(&coll), &dep,
               plugin_freeze_delegate(true))
        .expect("the owner can freeze their own asset");

    // Confirm the freeze is real: a transfer must be refused.
    let buyer = funded(&mut w.svm, 10 * SOL);
    let t = transfer_asset(&mut w.svm, &dep, &asset.pubkey(), &coll, &dep, &buyer.pubkey());
    assert!(t.is_err(), "the freeze must actually block a transfer, or P2 proves nothing");

    let ix = burn_asset_ix(&asset.pubkey(), Some(&coll), &dep.pubkey(), Some(&dep.pubkey()));
    let r = send(&mut w.svm, &[ix], &dep, &[]);

    match &r {
        Ok(()) => println!(
            "P2 RESULT: a FROZEN asset CAN be burned. The mandate is safe from \
             the freeze-lockout path: freezing does not strand principal."
        ),
        Err(e) => println!(
            "P2 RESULT: *** a FROZEN asset CANNOT be burned: {e} ***\n\
             CONSEQUENCE: under a mandatory atomic burn, an owner who freezes \
             their own asset makes their own redemption impossible and strands \
             the principal until they thaw it. Today that same asset redeems in \
             full (f4). This is a FUND-AVAILABILITY REGRESSION introduced by the \
             mandate and it needs an owner decision, not a silent workaround."
        ),
    }

    // Either way, record whether the position is still redeemable TODAY, since
    // that is the behaviour the mandate would change.
    println!(
        "P2 context: burn_ok={} asset_still_exists={} vault={} (position {})",
        r.is_ok(), exists(&w, &asset.pubkey()), token_amount(&w.svm, &vault), position
    );
}

/// **P3 — must the burn authority be the asset's owner?**
///
/// This decides the authority model. If the owner's signature suffices, then
/// `redeem` can pass `authority = claimant`, which **already signs**, and no
/// PDA burn authority and no permanent burn delegate are needed at all.
#[test]
fn p3_a_stranger_cannot_burn_someone_elses_asset() {
    let mut w = world(1_000_000);
    let (asset, _position, _vault) = lock(&mut w, 100_000, 0);
    let coll = w.collection.pubkey();
    let stranger = funded(&mut w.svm, 10 * SOL);

    let ix = burn_asset_ix(&asset.pubkey(), Some(&coll), &stranger.pubkey(),
                           Some(&stranger.pubkey()));
    let r = send(&mut w.svm, &[ix], &stranger, &[]);
    assert!(
        r.is_err(),
        "P3 RESULT: *** A STRANGER BURNED SOMEONE ELSE'S ASSET. *** That is a \
         critical mpl-core finding, not a Phew Run one."
    );
    println!("P3 RESULT: a stranger is refused: {}", r.unwrap_err());
    assert!(exists(&w, &asset.pubkey()), "the asset must survive a refused burn");
}

/// **P4 — does the burn need the collection's update authority to sign?**
///
/// `BurnV1` takes the collection as a **writable** account, because a burn
/// decrements `current_size`. Our collection's update authority is the
/// `config` PDA. If Core requires that authority to sign, the burn CPI must be
/// `invoke_signed` with the config seeds — a materially larger change than
/// passing the claimant through, and one that gives a PDA burn power.
///
/// P1 answers this implicitly: it passes **only** the owner as authority and
/// does not sign for the config PDA. If P1 succeeds, no collection authority
/// is required. This probe states that conclusion explicitly and also measures
/// the collection's `current_size` before and after.
#[test]
fn p4_the_collection_authority_is_not_required_and_current_size_moves() {
    let mut w = world(1_000_000);
    let (asset, _position, _vault) = lock(&mut w, 100_000, 0);
    let dep = w.depositor.insecure_clone();
    let coll = w.collection.pubkey();

    let before = w.svm.get_account(&coll).expect("collection").data.clone();
    let ix = burn_asset_ix(&asset.pubkey(), Some(&coll), &dep.pubkey(), Some(&dep.pubkey()));
    let r = send(&mut w.svm, &[ix], &dep, &[]);

    println!("P4 burn without any config-PDA signature: {:?}", r.as_ref().map(|_| "OK"));
    if r.is_ok() {
        let after = w.svm.get_account(&coll).expect("collection").data.clone();
        println!(
            "P4 RESULT: no collection authority signature needed. collection \
             bytes changed: {}  (len {} -> {})",
            before != after, before.len(), after.len()
        );
    } else {
        println!("P4 RESULT: burn refused without a config-PDA signature: {}", r.unwrap_err());
    }
}

/// **P5 — THE SI-3.4 QUESTION. Can a third party block a redemption under the
/// mandate?**
///
/// `P2` showed a frozen asset cannot be burned. `FreezeDelegate` is
/// owner-managed, so at first sight the lockout is self-inflicted and
/// self-curable: thaw, then redeem.
///
/// But `AddPluginV1` takes an `init_authority`, so an owner can delegate the
/// freeze authority to a **marketplace address**. That is a normal listing
/// pattern. The question this probe settles is whether such a delegate can
/// then freeze the asset and — under a mandatory atomic burn — make the
/// position permanently unredeemable by anyone.
///
/// If it can, the mandate violates **SI-3.4**: *no third party can block a
/// redemption*. That invariant is why R13 was accepted rather than fixed.
#[test]
fn p5_a_delegated_freeze_authority_and_the_redemption_path() {
    let mut w = world(1_000_000);
    let (asset, position, vault) = lock(&mut w, 250_000, 0);
    let dep = w.depositor.insecure_clone();
    let coll = w.collection.pubkey();

    // A "marketplace" the owner lists with, holding the freeze authority.
    let marketplace = funded(&mut w.svm, 10 * SOL);

    let delegated = add_plugin_with_authority(
        &mut w.svm, &dep, &asset.pubkey(), Some(&coll), &dep,
        plugin_freeze_delegate(false), &marketplace.pubkey(),
    );
    match &delegated {
        Err(e) => {
            println!("P5 RESULT: the freeze authority CANNOT be delegated: {e}");
            println!("P5 CONSEQUENCE: no third party can freeze, so the mandate's \
                      freeze-lockout risk is limited to the owner's own asset.");
            return;
        }
        Ok(()) => println!("P5 step 1: the owner delegated FreezeDelegate authority to a marketplace"),
    }

    // The marketplace freezes it. The owner did not ask for this.
    let frozen = update_plugin(
        &mut w.svm, &marketplace, &asset.pubkey(), Some(&coll), &marketplace,
        plugin_freeze_delegate(true),
    );
    println!("P5 step 2: marketplace freezes: {:?}", frozen.as_ref().map(|_| "OK"));
    if frozen.is_err() {
        println!("P5 RESULT: a delegated authority could NOT freeze: {}", frozen.unwrap_err());
        return;
    }

    // Can the OWNER thaw it back? If not, they are locked out by the delegate.
    let thaw = update_plugin(
        &mut w.svm, &dep, &asset.pubkey(), Some(&coll), &dep,
        plugin_freeze_delegate(false),
    );
    println!("P5 step 3: owner tries to thaw: {:?}",
             thaw.as_ref().map(|_| "OK").map_err(|e| e.as_str()));

    // Re-freeze if the owner managed to thaw, so step 4 measures the frozen case.
    if thaw.is_ok() {
        let _ = update_plugin(&mut w.svm, &marketplace, &asset.pubkey(), Some(&coll),
                              &marketplace, plugin_freeze_delegate(true));
    }

    // Step 4: the two behaviours that matter.
    let burn = send(
        &mut w.svm,
        &[burn_asset_ix(&asset.pubkey(), Some(&coll), &dep.pubkey(), Some(&dep.pubkey()))],
        &dep, &[],
    );
    let redeem_today = {
        let ix = redeem_ix(&position, &asset.pubkey(), &dep.pubkey(),
                           &w.mint.pubkey(), &vault, &w.depositor_ata, &w.token, 0);
        send(&mut w.svm, &[ix], &dep, &[])
    };

    println!("P5 step 4: burn while third-party-frozen = {:?}", burn.as_ref().map(|_| "OK"));
    println!("P5 step 4: redeem TODAY (no burn CPI)   = {:?}", redeem_today.as_ref().map(|_| "OK"));

    if burn.is_err() && redeem_today.is_ok() {
        println!(
            "P5 RESULT: *** SI-3.4 CONFLICT. *** A third party holding a \
             delegated freeze authority cannot stop redemption TODAY, but WOULD \
             stop it under a mandatory atomic burn. The mandate would hand a \
             marketplace the power to block a withdrawal, which is exactly what \
             SI-3.4 forbids and why R13 was accepted rather than fixed."
        );
    } else if burn.is_ok() {
        println!("P5 RESULT: the burn succeeded even while frozen by a delegate; no conflict.");
    } else {
        println!("P5 RESULT: redemption is already blocked today, so the mandate changes nothing here.");
    }
}

/// **P6 — is there ANY authority that can burn a frozen asset?**
///
/// `P5` establishes that the mandate as specified lets a third party block a
/// withdrawal permanently. The only way to satisfy the mandate *and* SI-3.4
/// would be a burn authority that outranks `FreezeDelegate`. The candidate is
/// `PermanentBurnDelegate` (variant 8), which is authority-managed — so the
/// protocol could attach it at mint time, signing as the collection update
/// authority (the `config` PDA), and use it at redemption.
///
/// This probe measures the mpl-core behaviour that decides whether that design
/// is viable, using a collection whose update authority is an ordinary keypair
/// so the test can sign for it without a program change.
///
/// **Measurement only. No production code attaches a permanent burn delegate,
/// and `r1_18` shows neither an owner nor a stranger can add one.**
#[test]
fn p6_can_a_permanent_burn_delegate_burn_a_frozen_asset() {
    let mut w = world(1_000_000);

    // A collection whose update authority is a keypair we can sign for.
    let ua = funded(&mut w.svm, 50 * SOL);
    let coll = create_collection(&mut w.svm, &w.authority, &ua.pubkey(), "Probe Collection");

    // An asset in it, owned by a holder. Created directly by mpl-core, with the
    // same Attributes-bearing shape the production path produces.
    let asset = create_asset_in_collection(
        &mut w.svm, &w.authority, &coll.pubkey(), &ua, &w.depositor.pubkey(),
    )
    .expect("create a Core asset in the probe collection");
    let holder = w.depositor.insecure_clone();

    // The update authority attaches a PermanentBurnDelegate, retaining it.
    let perm = add_plugin(&mut w.svm, &ua, &asset, Some(&coll.pubkey()), &ua,
                          plugin_permanent_burn_delegate());
    println!("P6 step 1: update authority attaches PermanentBurnDelegate: {:?}",
             perm.as_ref().map(|_| "OK").map_err(|e| e.as_str()));
    if perm.is_err() {
        println!("P6 RESULT: even the collection update authority cannot attach a \
                  PermanentBurnDelegate, so that design is not available.");
        return;
    }

    // The HOLDER freezes their own asset (owner-managed, always available).
    let froze = add_plugin(&mut w.svm, &holder, &asset, Some(&coll.pubkey()), &holder,
                           plugin_freeze_delegate(true));
    println!("P6 step 2: holder freezes their own asset: {:?}",
             froze.as_ref().map(|_| "OK").map_err(|e| e.as_str()));

    // Does the permanent burn delegate outrank the freeze?
    let burn = send(
        &mut w.svm,
        &[burn_asset_ix(&asset, Some(&coll.pubkey()), &ua.pubkey(), Some(&ua.pubkey()))],
        &ua, &[],
    );
    println!("P6 step 3: PermanentBurnDelegate burns a FROZEN asset: {:?}",
             burn.as_ref().map(|_| "OK").map_err(|e| e.as_str()));

    if burn.is_ok() {
        println!(
            "P6 RESULT: a PermanentBurnDelegate CAN burn a frozen asset. A design \
             exists that satisfies the mandate without the SI-3.4 violation - at \
             the cost of the PROTOCOL holding permanent burn power over every \
             position NFT, which is precisely what r1_16-r1_19 currently prove \
             nobody has. That is an owner trade-off, not an engineering one."
        );
    } else {
        println!(
            "P6 RESULT: even a PermanentBurnDelegate cannot burn a frozen asset. \
             NO authority model satisfies both the mandate and SI-3.4 under \
             mpl-core 0.12.1, so the mandate cannot be implemented without \
             accepting that a freeze blocks redemption."
        );
    }
}

/// **P7 — the only candidate design: `PermanentBurnDelegate` attached AT MINT.**
///
/// `P6` shows a permanent delegate cannot be added after creation, even by the
/// collection update authority. Mint time is therefore the only opportunity,
/// and `create_token_lock` already attaches `Attributes` there, so the change
/// would be mechanically small.
///
/// Two things must both hold for the design to be viable:
///   1. the asset can be created with `PermanentBurnDelegate` at all;
///   2. that delegate can burn an asset the **holder has frozen** — otherwise
///      it solves nothing that `P5` raised.
#[test]
fn p7_a_mint_time_permanent_burn_delegate_versus_a_holder_freeze() {
    let mut w = world(1_000_000);
    let ua = funded(&mut w.svm, 50 * SOL);
    let coll = create_collection(&mut w.svm, &w.authority, &ua.pubkey(), "P7 Collection");

    let asset = match create_asset_in_collection_opts(
        &mut w.svm, &w.authority, &coll.pubkey(), &ua, &w.depositor.pubkey(), true,
    ) {
        Ok(a) => a,
        Err(e) => {
            println!("P7 RESULT: an asset CANNOT be created with a \
                      PermanentBurnDelegate: {e}");
            println!("P7 CONSEQUENCE: no authority model satisfies the mandate \
                      and SI-3.4 together under mpl-core 0.12.1.");
            return;
        }
    };
    println!("P7 step 1: asset created WITH a mint-time PermanentBurnDelegate");
    let holder = w.depositor.insecure_clone();

    // Baseline: the delegate can burn an UNfrozen asset.
    let asset2 = create_asset_in_collection_opts(
        &mut w.svm, &w.authority, &coll.pubkey(), &ua, &w.depositor.pubkey(), true,
    ).expect("second probe asset");
    let base = send(
        &mut w.svm,
        &[burn_asset_ix(&asset2, Some(&coll.pubkey()), &ua.pubkey(), Some(&ua.pubkey()))],
        &ua, &[],
    );
    println!("P7 step 2: delegate burns an UNFROZEN asset: {:?}",
             base.as_ref().map(|_| "OK").map_err(|e| e.as_str()));

    // The holder freezes their own asset.
    let froze = add_plugin(&mut w.svm, &holder, &asset, Some(&coll.pubkey()), &holder,
                           plugin_freeze_delegate(true));
    println!("P7 step 3: holder freezes their own asset: {:?}",
             froze.as_ref().map(|_| "OK").map_err(|e| e.as_str()));

    // The decisive measurement.
    let burn = send(
        &mut w.svm,
        &[burn_asset_ix(&asset, Some(&coll.pubkey()), &ua.pubkey(), Some(&ua.pubkey()))],
        &ua, &[],
    );
    println!("P7 step 4: delegate burns a FROZEN asset: {:?}",
             burn.as_ref().map(|_| "OK").map_err(|e| e.as_str()));

    if burn.is_ok() {
        println!(
            "P7 RESULT: *** A VIABLE DESIGN EXISTS. *** A mint-time \
             PermanentBurnDelegate held by the collection update authority (our \
             `config` PDA) can burn even a frozen asset, so the mandate can be \
             implemented without a third party being able to block redemption.\n\
             THE COST, which is an owner decision and not an engineering one: \
             the protocol would hold PERMANENT BURN POWER over every position \
             NFT. r1_16-r1_19 currently prove that nobody - including us - has \
             that power, and R1-b cites it as a structural protection. Whoever \
             controls the upgrade authority would inherit it, which couples this \
             directly to the undecided D2."
        );
    } else {
        println!(
            "P7 RESULT: even a mint-time PermanentBurnDelegate cannot burn a \
             frozen asset. NO authority model under mpl-core 0.12.1 satisfies \
             both the mandate and SI-3.4. The mandate cannot be implemented \
             without accepting that a freeze - including one a third party \
             controls - blocks redemption permanently."
        );
    }
}

/// **P8 — the marginal harm Design B creates: does burning an UNREDEEMED
/// position's NFT strand its principal?**
///
/// This is the question the D2 threat model turns on. Design B gives the
/// `config` PDA a `PermanentBurnDelegate` on every position NFT from mint. A
/// malicious or compromised **upgrade authority** can replace the program, and
/// the replacement can `invoke_signed` as that PDA — so it inherits the burn
/// power. The question is what the worst use of it is.
///
/// `redeem` loads the asset as `Account<'info, BaseAssetV1>`, which requires a
/// well-formed Core asset. `P1` measured that a burned account is truncated to
/// a single zero byte. If that cannot deserialise, then **burning an active
/// position's NFT permanently strands its principal** — the vault stays full,
/// the position stays ACTIVE, and no credential exists that can ever redeem
/// it.
///
/// That would be a permanent-fund-loss path which Design A does **not**
/// create, and it has to be priced into D2 rather than discovered later.
#[test]
fn p8_burning_an_active_positions_nft_strands_its_principal() {
    let mut w = world(1_000_000);
    let (asset, position, vault) = lock(&mut w, 300_000, 0); // matured, redeemable
    let dep = w.depositor.insecure_clone();
    let coll = w.collection.pubkey();

    // Baseline: this position IS redeemable right now.
    assert_eq!(token_amount(&w.svm, &vault), 300_000);
    assert_eq!(read_position(&w.svm, &position).stored_status, Position::ACTIVE);

    // The owner burns their own NFT *without* redeeming. Under Design A this is
    // the only way to reach this state and it needs the owner's own signature;
    // under Design B a compromised upgrade authority could do it to anybody.
    send(
        &mut w.svm,
        &[burn_asset_ix(&asset.pubkey(), Some(&coll), &dep.pubkey(), Some(&dep.pubkey()))],
        &dep, &[],
    )
    .expect("the owner can burn their own un-redeemed NFT today");

    // Now try to redeem. The principal is still in the vault and the position
    // is still ACTIVE, so the money is there - the question is whether any
    // transaction can still reach it.
    let ix = redeem_ix(&position, &asset.pubkey(), &dep.pubkey(),
                       &w.mint.pubkey(), &vault, &w.depositor_ata, &w.token, 0);
    let r = send(&mut w.svm, &[ix], &dep, &[]);

    println!("P8 redeem after the NFT was burned: {:?}",
             r.as_ref().map(|_| "OK").map_err(|e| e.as_str()));
    println!("P8 vault still holds: {}  position status: {}",
             token_amount(&w.svm, &vault),
             read_position(&w.svm, &position).stored_status);

    if r.is_err() {
        assert_eq!(token_amount(&w.svm, &vault), 300_000,
                   "the principal is still in the vault");
        assert_eq!(read_position(&w.svm, &position).stored_status, Position::ACTIVE,
                   "and the position still claims to be active");
        println!(
            "P8 RESULT: *** BURNING AN ACTIVE POSITION'S NFT PERMANENTLY STRANDS \
             ITS PRINCIPAL. *** 300000 base units sit in the vault, the position \
             reads ACTIVE, and no credential exists that can redeem it. Under \
             Design B the upgrade authority inherits the power to do this to ANY \
             position NFT without its owner's consent. This must be priced into \
             D2."
        );
    } else {
        println!(
            "P8 RESULT: redemption still succeeded after the burn, so burning an \
             NFT does not strand principal. Design B's marginal harm is smaller \
             than feared."
        );
    }
}
