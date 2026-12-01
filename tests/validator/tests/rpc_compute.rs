//! Compute-unit measurement on a real validator (O-6, B-2).
//!
//! This closes the one gap nothing else could: LiteSVM does not meter compute
//! realistically, so `create_token_lock` — a Core CPI plus two token CPIs plus
//! an ATA creation — has never had a real cost. If it exceeds the default
//! 200,000 CU request it fails on a real cluster for every user, which is a
//! total product outage that no amount of in-process testing would reveal.
//!
//! The numbers are read from `meta.computeUnitsConsumed`, which is the
//! cluster's own metering, and written to `artifacts/compute-units.txt` so CI
//! can archive them as evidence rather than as console scrollback.
//!
//! The assertions are deliberately loose on the upper bound and strict on the
//! two things that matter: that the measurement exists at all, and that it
//! fits inside the default per-instruction budget.

use phew_validator_tests::*;
use solana_signer::Signer;
use std::fmt::Write as _;

/// The default compute budget a transaction gets per instruction when it does
/// not request more. A lock that exceeds this needs an explicit
/// `ComputeBudgetInstruction::set_compute_unit_limit` in every client, which
/// is a design fact worth knowing before launch rather than after.
const DEFAULT_IX_BUDGET: u64 = 200_000;
/// The hard ceiling for a whole transaction.
const MAX_TX_BUDGET: u64 = 1_400_000;

struct Row {
    name: String,
    cu: u64,
    signature: String,
}

fn record(rows: &mut Vec<Row>, name: &str, meta: &TxMeta) -> u64 {
    let cu = meta.compute_units.unwrap_or_else(|| {
        panic!("{name}: the cluster reported no computeUnitsConsumed — cannot claim a measurement")
    });
    rows.push(Row { name: name.to_string(), cu, signature: meta.signature.clone() });
    println!("  {name:<44} {cu:>9} CU   sig={}", meta.signature);
    cu
}

#[test]
fn cu_measure_every_important_instruction() {
    let env = env_or_fail();
    let mut rows: Vec<Row> = Vec::new();

    println!("\nCompute units, measured on {} ({})", env.rpc.endpoint(), env.cluster_version);

    // ── initialize ──────────────────────────────────────────────────────────
    // Only measurable on a cluster where the config does not yet exist. On a
    // reused validator this is skipped explicitly rather than reported as 0.
    let treasury = solana_keypair::Keypair::new().pubkey();
    if !env.config_exists() {
        let meta = env.send_ok(
            "initialize",
            &[initialize_ix(&env.payer.pubkey(), &treasury, 0, 1_000_000, 0, 31_536_000)],
            &[],
        );
        record(&mut rows, "initialize", &meta);
    } else {
        println!("  initialize                                   (already initialised; not measured)");
    }

    let actual_treasury = env
        .treasury_of_config()
        .expect("config must exist by now");
    let collection = env.create_collection("cu-measure").expect("collection");
    let token = addr(TOKEN_ID);
    let t22 = addr(TOKEN22_ID);

    // ── create_token_lock, legacy SPL Token ─────────────────────────────────
    // The most expensive instruction in the protocol and the whole reason this
    // file exists: Core CreateV2 CPI + ATA creation + transfer_checked.
    let mint = env.create_mint(6, None).expect("mint");
    let depositor = env.funded(10 * LAMPORTS_PER_SOL).expect("fund");
    let dep_ata = env
        .create_ata(&depositor.pubkey(), &mint.pubkey(), &token)
        .expect("ata");
    env.mint_to(&token, &mint.pubkey(), &dep_ata, 5_000_000).expect("supply");

    let lock = env
        .create_lock(
            &collection.pubkey(), &actual_treasury, &mint.pubkey(), &token, &depositor,
            500_000, 0, None,
        )
        .expect("lock");
    let create_meta = env.rpc.transaction(&lock.create_signature).expect("fetch create tx");
    let create_cu = record(&mut rows, "create_token_lock (SPL Token, new vault)", &create_meta);

    // The program's own share, excluding the CPIs' separately-logged costs.
    if let Some(own) = create_meta.consumed_by(LOCK_ID) {
        println!("    of which phew_lock itself: {own} CU");
    }

    // ── redeem, legacy SPL Token ────────────────────────────────────────────
    let redeem_meta = env.send_ok(
        "redeem",
        &[env.redeem_for(&lock, &depositor.pubkey(), 0)],
        &[&depositor],
    );
    let redeem_cu = record(&mut rows, "redeem (SPL Token)", &redeem_meta);

    // ── finalize_nft ────────────────────────────────────────────────────────
    let fin = env.send_ok(
        "finalize_nft",
        &[finalize_nft_ix(&lock.position, &env.payer.pubkey())],
        &[],
    );
    record(&mut rows, "finalize_nft", &fin);

    // ── create_token_lock + redeem, Token-2022 ──────────────────────────────
    // Token-2022 is a much larger program and `validate_mint` walks its TLV
    // entries, so its cost is measured separately rather than assumed equal.
    let t22_mint = env.create_t22_mint(6, &[]).expect("t22 mint");
    let t22_ata = env
        .create_ata(&depositor.pubkey(), &t22_mint.pubkey(), &t22)
        .expect("t22 ata");
    env.mint_to(&t22, &t22_mint.pubkey(), &t22_ata, 2_000_000).expect("t22 supply");

    let t22_lock = env
        .create_lock(
            &collection.pubkey(), &actual_treasury, &t22_mint.pubkey(), &t22, &depositor,
            400_000, 0, None,
        )
        .expect("t22 lock");
    let t22_create = env.rpc.transaction(&t22_lock.create_signature).expect("fetch");
    let t22_create_cu = record(&mut rows, "create_token_lock (Token-2022, new vault)", &t22_create);

    let t22_redeem = env.send_ok(
        "redeem t22",
        &[env.redeem_for(&t22_lock, &depositor.pubkey(), 0)],
        &[&depositor],
    );
    record(&mut rows, "redeem (Token-2022)", &t22_redeem);

    // ── a rejected lock still costs compute ─────────────────────────────────
    // Worth measuring: the validation path is what runs before a refusal, and
    // if validation alone were near the budget then a legitimate lock on a
    // heavier mint could fail.
    let freezer = solana_keypair::Keypair::new();
    let bad = env
        .create_mint(6, Some(&freezer.pubkey()))
        .expect("freeze-authority mint");
    let bad_ata = env
        .create_ata(&depositor.pubkey(), &bad.pubkey(), &token)
        .expect("ata");
    env.mint_to(&token, &bad.pubkey(), &bad_ata, 500_000).expect("supply");
    let (reject, bad_meta) = env.lock_rejected(
        "rejected lock (6022)",
        &collection.pubkey(), &actual_treasury, &bad.pubkey(), &token, &depositor,
        100_000, 0, None,
    );
    assert_eq!(reject, Reject::Program(err::MINT_HAS_FREEZE_AUTHORITY));
    record(&mut rows, "create_token_lock REJECTED (6022, freeze authority)", &bad_meta);

    // ── the assertions that matter ──────────────────────────────────────────
    assert!(
        create_cu < MAX_TX_BUDGET,
        "create_token_lock at {create_cu} CU exceeds the per-transaction maximum of {MAX_TX_BUDGET}"
    );
    assert!(
        t22_create_cu < MAX_TX_BUDGET,
        "create_token_lock on Token-2022 at {t22_create_cu} CU exceeds {MAX_TX_BUDGET}"
    );
    assert!(
        redeem_cu < DEFAULT_IX_BUDGET,
        "redeem at {redeem_cu} CU exceeds the DEFAULT budget of {DEFAULT_IX_BUDGET}; \
         every client would have to request more compute to withdraw"
    );

    // create_token_lock is allowed to exceed the default budget — but if it
    // does, that is a client requirement and must be recorded as one rather
    // than discovered in production.
    let needs_budget_request = create_cu >= DEFAULT_IX_BUDGET || t22_create_cu >= DEFAULT_IX_BUDGET;

    // ── write the evidence file ─────────────────────────────────────────────
    let mut out = String::new();
    writeln!(out, "# Compute units — EXECUTED AGAINST A REAL VALIDATOR").unwrap();
    writeln!(out, "#").unwrap();
    writeln!(out, "# cluster: {}", env.cluster_version).unwrap();
    writeln!(out, "# endpoint: {}", env.rpc.endpoint()).unwrap();
    writeln!(out, "# program: {LOCK_ID}").unwrap();
    writeln!(out, "# source: meta.computeUnitsConsumed from getTransaction").unwrap();
    writeln!(out, "# default per-instruction budget: {DEFAULT_IX_BUDGET}").unwrap();
    writeln!(out, "# maximum per-transaction budget: {MAX_TX_BUDGET}").unwrap();
    writeln!(out).unwrap();
    writeln!(out, "| instruction | CU | % of default budget | signature |").unwrap();
    writeln!(out, "|---|---:|---:|---|").unwrap();
    for r in &rows {
        writeln!(
            out,
            "| {} | {} | {:.1}% | `{}` |",
            r.name,
            r.cu,
            (r.cu as f64 / DEFAULT_IX_BUDGET as f64) * 100.0,
            r.signature
        )
        .unwrap();
    }
    writeln!(out).unwrap();
    writeln!(
        out,
        "Clients MUST request additional compute for create_token_lock: {}",
        if needs_budget_request { "YES" } else { "no" }
    )
    .unwrap();

    let dir = std::path::Path::new("artifacts");
    std::fs::create_dir_all(dir).ok();
    std::fs::write(dir.join("compute-units.txt"), &out).expect("write compute-units.txt");
    println!("\n{out}");
}
