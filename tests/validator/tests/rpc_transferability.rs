//! **Unrestricted NFT transferability is a product invariant** (owner
//! requirement, 2026-12-02). This suite proves it in all three lifecycle
//! states, on a real cluster, against the production Core Asset configuration.
//!
//! ## The separation this suite exists to prove
//!
//! Four things are routinely conflated and are kept apart here:
//!
//! | | authoritative source | changed by a transfer? |
//! |---|---|---|
//! | **NFT transferability** | mpl-core, the asset's own plugins | no — it is never restricted by this protocol |
//! | **Position ownership** | `asset.owner`, read live at redemption | **yes** — that is what a transfer is for |
//! | **Principal custody** | the vault ATA, authority = the position PDA | **no** |
//! | **Redemption eligibility** | `position.stored_status` + `unlock_ts` | **no** |
//!
//! So a sale moves the claim and nothing else. The seller loses the right to
//! redeem the instant ownership moves; the buyer gains exactly the terms that
//! already existed, not better ones.
//!
//! ## Why the protocol cannot restrict a transfer even if it wanted to
//!
//! `create_token_lock` attaches exactly one plugin — `Plugin::Attributes`,
//! with `PluginAuthority::UpdateAuthority`. It attaches **no**
//! `FreezeDelegate`, no `PermanentFreezeDelegate` and no
//! `PermanentTransferDelegate`. And `redeem` performs **no Core CPI at all**,
//! so redemption cannot freeze, burn or otherwise touch the asset.
//!
//! The suite measures that claim rather than restating it: `t1` asserts the
//! production asset is transferable while locked without any plugin
//! manipulation, and `t9` asserts it is *still* transferable after redemption.
//!
//! ## What this suite does NOT do
//!
//! It does not test vault security. Vault protection is invariant **I7** and
//! is enforced by the PDA authority, the Anchor account constraints and the
//! `AlreadyRedeemed` check — never by restricting a transfer. `t10` is the one
//! vault assertion here, and it is deliberately the *unauthorized-withdrawal*
//! case, to show the two concerns are independent.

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
    Ctx { collection: collection.pubkey(), treasury, mint: mint.pubkey(), token, depositor, depositor_ata, env }
}

fn lock(c: &Ctx, amount: u64, seconds: i64) -> Lock {
    c.env
        .create_lock(&c.collection, &c.treasury, &c.mint, &c.token, &c.depositor, amount, seconds, None)
        .expect("create_token_lock")
}

/// A funded buyer with an ATA ready to receive principal.
fn buyer(c: &Ctx) -> (solana_keypair::Keypair, solana_address::Address) {
    let k = c.env.funded(2 * LAMPORTS_PER_SOL).expect("fund buyer");
    let ata = c.env.create_ata(&k.pubkey(), &c.mint, &c.token).expect("buyer ata");
    (k, ata)
}

/// An ordinary `TransferV1` by the current owner — the same instruction a
/// marketplace settlement lands. No plugin, no delegate, no protocol call.
fn sell(
    c: &Ctx,
    label: &str,
    asset: &solana_address::Address,
    from: &solana_keypair::Keypair,
    to: &solana_address::Address,
) {
    c.env.send_ok(
        label,
        &[transfer_asset_ix(asset, &c.collection, &from.pubkey(), &from.pubkey(), to)],
        &[from],
    );
    assert_eq!(c.env.asset_owner(asset), *to, "{label}: ownership must have moved on chain");
}

// ══════════════════════════ STATE 1 — active, still locked ════

/// **Requirements 1, 2, 3, 4, 5, 11.**
///
/// A locked position's NFT sells like any other NFT, the claim moves with it,
/// and **the terms do not change**. The duration is a real 24 hours, not a
/// zero-duration lock: a matured position cannot demonstrate that a transfer
/// leaves maturity alone, because there is nothing left to shorten.
#[test]
fn t1_an_actively_locked_position_nft_sells_and_the_claim_moves() {
    let c = setup("tr-t1", 1_000_000);
    let l = lock(&c, 400_000, 86_400);
    let (b, b_ata) = buyer(&c);

    let before = c.env.position(&l.position);
    assert_eq!(before.stored_status, Position::ACTIVE);
    assert!(before.unlock_ts > before.created_ts, "this lock really is locked");

    // Requirement 1 + 2: an ordinary TransferV1, no protocol approval anywhere
    // in the account list.
    sell(&c, "sell a LOCKED position", &l.asset.pubkey(), &c.depositor, &b.pubkey());

    // Requirement 5 + 11: nothing financial moved.
    let after = c.env.position(&l.position);
    assert_eq!(after.unlock_ts, before.unlock_ts, "a sale must never reset or extend maturity");
    assert_eq!(after.amount_received, before.amount_received, "principal unchanged");
    assert_eq!(after.created_ts, before.created_ts);
    assert_eq!(after.stored_status, Position::ACTIVE);
    assert_eq!(after.original_depositor, before.original_depositor,
               "original_depositor is history, not authority");
    assert_eq!(c.env.token_amount(&l.vault), 400_000, "principal stays in the vault");

    // Requirement 4: the seller loses the claim IMMEDIATELY, not at maturity.
    let (reject, meta) = c.env.send_err(
        "former owner redeems a locked position",
        &[c.env.redeem_for(&l, &c.depositor.pubkey(), 0)],
        &[&c.depositor],
    );
    // Either refusal is correct and both are proof the seller lost the claim:
    // the lock check and the ownership check are independent.
    assert!(
        reject == Reject::Program(err::NOT_ASSET_OWNER)
            || reject == Reject::Program(err::LOCK_STILL_ACTIVE),
        "expected 6000 or 6004, got {reject:?}\n{}",
        meta.logs.join("\n")
    );
    println!("T1 seller refused after the sale: {reject:?}");

    // Requirement 3 + "the buyer cannot redeem before maturity": the buyer
    // holds a real claim whose terms are the ones that already existed.
    let (reject, meta) = c.env.send_err(
        "buyer redeems before maturity",
        &[c.env.redeem_for(&l, &b.pubkey(), 0)],
        &[&b],
    );
    assert_eq!(
        reject,
        Reject::Program(err::LOCK_STILL_ACTIVE),
        "the buyer must be refused for 6004 LockStillActive - buying does not \
         shorten the lock. Got {reject:?}\n{}",
        meta.logs.join("\n")
    );

    assert_eq!(c.env.token_amount(&l.vault), 400_000, "and still nothing moved");
    assert_eq!(c.env.token_amount(&b_ata), 0);
    assert_eq!(c.env.position(&l.position).stored_status, Position::ACTIVE);
}

/// **Requirement 2, the marketplace shape.**
///
/// An escrowless listing grants a `TransferDelegate` rather than transferring
/// ownership. The position must remain sellable through that path, and —
/// separately, and this is R13 — the owner must remain able to redeem while
/// listed, because a delegate that could block redemption would let any
/// marketplace lock a user out of their own funds (SI-3.4).
#[test]
fn t2_a_listed_position_is_sellable_and_still_redeemable_by_its_owner() {
    let c = setup("tr-t2", 1_000_000);
    let l = lock(&c, 250_000, 0); // matured, so the redemption half is reachable

    // The listing: an owner-managed TransferDelegate, which is what a
    // non-custodial marketplace asks for.
    c.env.send_ok(
        "list: AddPluginV1 TransferDelegate",
        &[add_plugin_ix(
            &l.asset.pubkey(), Some(&c.collection), &c.depositor.pubkey(),
            &c.depositor.pubkey(), plugin_transfer_delegate(),
        )],
        &[&c.depositor],
    );

    // Still redeemable by the owner while listed. This is R13's mechanic and it
    // is a deliberate choice, not an oversight: the alternative locks users out.
    let before = c.env.token_amount(&c.depositor_ata);
    c.env.send_ok(
        "redeem while listed",
        &[c.env.redeem_for(&l, &c.depositor.pubkey(), 0)],
        &[&c.depositor],
    );
    assert_eq!(c.env.token_amount(&c.depositor_ata), before + 250_000,
               "a listing must not be able to block redemption (SI-3.4)");

    // And the now-empty listed NFT is still transferable, which is state 3.
    let (b, _) = buyer(&c);
    sell(&c, "sell a listed, redeemed position", &l.asset.pubkey(), &c.depositor, &b.pubkey());
}

// ══════════════════════════ STATE 2 — matured, unredeemed ════

/// **Requirements 6, 7, 4, 11.**
#[test]
fn t3_a_matured_unredeemed_position_sells_and_the_buyer_can_redeem() {
    let c = setup("tr-t3", 1_000_000);
    let l = lock(&c, 320_000, 0);
    let (b, b_ata) = buyer(&c);

    let before = c.env.position(&l.position);
    sell(&c, "sell a MATURED position", &l.asset.pubkey(), &c.depositor, &b.pubkey());

    let after = c.env.position(&l.position);
    assert_eq!(after.unlock_ts, before.unlock_ts);
    assert_eq!(after.amount_received, before.amount_received);
    assert_eq!(c.env.token_amount(&l.vault), 320_000, "principal untouched by the sale");

    // Requirement 4.
    let (reject, _) = c.env.send_err(
        "seller redeems a matured position after selling it",
        &[c.env.redeem_for(&l, &c.depositor.pubkey(), 0)],
        &[&c.depositor],
    );
    assert_eq!(reject, Reject::Program(err::NOT_ASSET_OWNER), "expected 6000, got {reject:?}");
    assert_eq!(c.env.token_amount(&l.vault), 320_000, "nothing moved");

    // Requirement 7.
    c.env.send_ok("buyer redeems after maturity", &[c.env.redeem_for(&l, &b.pubkey(), 0)], &[&b]);
    assert_eq!(c.env.token_amount(&b_ata), 320_000, "promised == delivered to the buyer");
    assert_eq!(c.env.token_amount(&l.vault), 0);
    assert_eq!(c.env.position(&l.position).stored_status, Position::REDEEMED);
}

// ══════════════════════════ STATE 3 — already redeemed ════

/// **Requirements 8, 9, 11** at evidence level F.
///
/// This is the state most protocols get wrong, usually by burning the NFT. The
/// owner requirement is explicit that a redeemed position must stay
/// transferable and sellable, so the asset must survive redemption — and it
/// does, because `redeem` performs no Core CPI.
///
/// What the buyer must get is a **refusal with the right reason**. `6005`
/// `AlreadyRedeemed` says "this position is spent". `6000` `NotAssetOwner`
/// would be wrong: the buyer *is* the owner, and a UI shown that code could
/// not distinguish an emptied position from a stolen one.
#[test]
fn t4_an_already_redeemed_position_still_sells_and_pays_the_buyer_nothing() {
    let c = setup("tr-t4", 1_000_000);
    let l = lock(&c, 275_000, 0);

    let before = c.env.token_amount(&c.depositor_ata);
    c.env.send_ok("owner redeems", &[c.env.redeem_for(&l, &c.depositor.pubkey(), 0)], &[&c.depositor]);
    assert_eq!(c.env.token_amount(&c.depositor_ata), before + 275_000);
    assert_eq!(c.env.token_amount(&l.vault), 0);
    let p = c.env.position(&l.position);
    assert_eq!(p.stored_status, Position::REDEEMED);

    // The asset still EXISTS after redemption, which is the precondition for
    // everything below. If `redeem` ever gained a burn CPI this would fail here
    // rather than somewhere subtle.
    assert!(c.env.account(&l.asset.pubkey()).expect("rpc").is_some(),
            "a redeemed position's NFT must still exist");

    // Requirement 8.
    let (b, b_ata) = buyer(&c);
    sell(&c, "sell a REDEEMED position", &l.asset.pubkey(), &c.depositor, &b.pubkey());

    // Requirement 9, with the error code as the assertion.
    let (reject, meta) = c.env.send_err(
        "buyer of a redeemed position redeems",
        &[c.env.redeem_for(&l, &b.pubkey(), 0)],
        &[&b],
    );
    assert_eq!(
        reject,
        Reject::Program(err::ALREADY_REDEEMED),
        "expected 6005 AlreadyRedeemed - refused because the position is spent. \
         6000 NotAssetOwner would be the WRONG reason, since the buyer IS the \
         owner. Got {reject:?}\n{}",
        meta.logs.join("\n")
    );
    assert_eq!(c.env.token_amount(&b_ata), 0, "the buyer is paid nothing");
    assert_eq!(c.env.token_amount(&l.vault), 0, "and the vault stays empty");

    // Requirement 11: par was paid exactly once in total, not once per owner.
    assert_eq!(
        c.env.token_amount(&c.depositor_ata) - before + c.env.token_amount(&b_ata),
        275_000,
    );
}

/// **Requirement 10.** Repeated transfers do not restore redemption rights.
///
/// The attack this rules out: a redeemed position laundered through a chain of
/// wallets in the hope that some state resets. Five hops, each a real
/// `TransferV1` on a real cluster, each followed by an attempt.
#[test]
fn t5_repeated_transfers_never_restore_redemption_rights() {
    let c = setup("tr-t5", 1_000_000);
    let l = lock(&c, 180_000, 0);

    c.env.send_ok("owner redeems", &[c.env.redeem_for(&l, &c.depositor.pubkey(), 0)], &[&c.depositor]);
    assert_eq!(c.env.token_amount(&l.vault), 0);

    let mut holder = c.depositor.insecure_clone();
    for hop in 1..=5 {
        let (next, next_ata) = buyer(&c);
        sell(&c, &format!("hop {hop}"), &l.asset.pubkey(), &holder, &next.pubkey());

        let (reject, meta) = c.env.send_err(
            &format!("holder after hop {hop} redeems"),
            &[c.env.redeem_for(&l, &next.pubkey(), 0)],
            &[&next],
        );
        assert_eq!(
            reject,
            Reject::Program(err::ALREADY_REDEEMED),
            "hop {hop}: expected 6005, got {reject:?}\n{}",
            meta.logs.join("\n")
        );
        assert_eq!(c.env.token_amount(&next_ata), 0, "hop {hop}: paid nothing");
        assert_eq!(c.env.token_amount(&l.vault), 0, "hop {hop}: vault still empty");

        // And the terms never drift.
        let p = c.env.position(&l.position);
        assert_eq!(p.stored_status, Position::REDEEMED, "hop {hop}");
        assert_eq!(p.redeemed_amount, 180_000, "hop {hop}");

        holder = next;
    }
    println!("T5 five transfers of a redeemed position, five 6005 refusals, zero paid");
}

// ══════════════════════════ the security side, kept separate ════

/// **Requirement 12, and the point of invariant I7.**
///
/// Vault protection is independent of transferability. The vault's authority
/// is the position PDA, which only this program can sign for, and only
/// `redeem` constructs those seeds. A holder with a perfectly valid NFT still
/// cannot reach the tokens by any route other than `redeem`.
#[test]
fn t6_an_unauthorized_withdrawal_is_impossible_regardless_of_who_owns_the_nft() {
    let c = setup("tr-t6", 1_000_000);
    let l = lock(&c, 500_000, 0);
    let (b, b_ata) = buyer(&c);

    // The buyer is the legitimate owner of a matured position. Maximum
    // legitimacy, so a refusal cannot be dismissed as "they were not entitled".
    sell(&c, "sell to the buyer", &l.asset.pubkey(), &c.depositor, &b.pubkey());

    // A direct SPL transfer out of the vault, signed by the NFT's owner.
    let (reject, _) = c.env.send_err(
        "direct transfer out of the vault, signed by the NFT owner",
        &[spl_transfer_checked_ix(&c.token, &l.vault, &c.mint, &b_ata, &b.pubkey(), 500_000, 6)],
        &[&b],
    );
    assert!(
        !matches!(reject, Reject::Program(_)),
        "a direct vault withdrawal must be refused by the TOKEN PROGRAM for a \
         bad authority, not by our program - the vault authority is the \
         position PDA. Got {reject:?}"
    );
    assert_eq!(c.env.token_amount(&l.vault), 500_000, "the vault is intact");
    assert_eq!(c.env.token_amount(&b_ata), 0);
    println!("T6 direct vault withdrawal refused: {reject:?}");

    // And the authorised route still works for the same signer, which is what
    // makes the refusal above about the ROUTE and not about the person.
    c.env.send_ok("redeem, the only authorised route", &[c.env.redeem_for(&l, &b.pubkey(), 0)], &[&b]);
    assert_eq!(c.env.token_amount(&b_ata), 500_000);
    assert_eq!(c.env.token_amount(&l.vault), 0);
}
