//! Harness smoke test — prove LiteSVM loads both real programs before
//! building the T1-T18 matrix on top of it.
use litesvm::LiteSVM;
use solana_address::Address;
use solana_clock::Clock;
use std::str::FromStr;
// The program ID is NOT redeclared here: it comes from the crate's single
// authoritative constant, so it cannot drift. See docs/security/program-identity.json.
use phew_integration_tests::LOCK_ID;

const CORE_ID: &str = "CoREENxT6tW1HoK8ypY1SxRMZTcVPm7R94rH4PZNhX7d";

#[test]
fn harness_loads_both_programs() {
    let mut svm = LiteSVM::new();
    let core = Address::from_str(CORE_ID).unwrap();
    let lock = Address::from_str(LOCK_ID).unwrap();
    svm.add_program_from_file(core, "../../.tmp/mpl_core.so")
        .expect("load verified mainnet mpl_core.so");
    svm.add_program_from_file(lock, "../../target/deploy/phew_lock.so")
        .expect("load phew_lock.so");
    assert!(svm.get_account(&core).unwrap().executable);
    assert!(svm.get_account(&lock).unwrap().executable);
    let payer = Address::new_unique();
    svm.airdrop(&payer, 10_000_000_000).unwrap();
    assert_eq!(svm.get_balance(&payer), Some(10_000_000_000));
    println!("HARNESS OK — slot {}", svm.get_sysvar::<Clock>().slot);
}
