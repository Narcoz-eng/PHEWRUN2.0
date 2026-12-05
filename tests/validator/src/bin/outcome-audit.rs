//! Run-level audit of recorded test outcomes.
//!
//!     cargo run --release --bin outcome-audit
//!
//! Reads `artifacts/outcomes.tsv`, written by `outcome::record` during the
//! validator suites, and fails if any test reported an outcome that is not
//! coverage and is not a declared gap.
//!
//! This is a SEPARATE invocation rather than a `#[test]`, deliberately: cargo
//! runs test binaries in an arbitrary order, so an audit written as a test
//! could run before the suites it audits and pass on an empty file. Ordering
//! that matters must not be left to the harness.
//!
//! Exit 0 = clean. Exit 1 = a problem. Exit 2 = could not audit.
//!
//! Absence of the file is NOT success: it means nothing recorded an outcome,
//! which is the same evidential state as a suite that did not run.

use std::fs;
use std::process::ExitCode;

use phew_validator_tests::outcome::{
    audit, coverage_count, expired, now_unix, parse, Outcome,
    EXPECTED_INCONCLUSIVE,
};

fn main() -> ExitCode {
    let path = "artifacts/outcomes.tsv";
    println!("== outcome audit ==");

    let text = match fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("FAIL: cannot read {path}: {e}");
            eprintln!(
                "      Nothing recorded an outcome. That is not a pass: it is \
                 the same evidential state as a suite that did not run."
            );
            return ExitCode::from(2);
        }
    };

    let recorded = parse(&text);
    if recorded.is_empty() {
        eprintln!("FAIL: {path} contains no parseable outcomes");
        return ExitCode::from(2);
    }

    for (test, outcome) in &recorded {
        println!("  {:<13} {}", outcome.as_str(), test);
    }

    let inconclusive = recorded
        .iter()
        .filter(|(_, o)| *o == Outcome::Inconclusive)
        .count();
    println!();
    println!(
        "  {} recorded, {} are coverage, {} INCONCLUSIVE",
        recorded.len(),
        coverage_count(&recorded),
        inconclusive
    );

    if inconclusive > 0 {
        println!();
        println!("  declared gaps - NOT coverage:");
        for e in EXPECTED_INCONCLUSIVE {
            if recorded
                .iter()
                .any(|(t, o)| t == e.test && *o == Outcome::Inconclusive)
            {
                println!("    {}", e.test);
                println!("      finding          : {}", e.finding);
                println!("      security critical: {}", e.security_critical);
                println!("      missing          : {}", e.missing_precondition);
                println!("      owner            : {}", e.owner);
                println!("      introduced       : {}", e.introduced);
                println!("      expires          : {}", e.expires);
                println!("      reason           : {}", e.reason);
                println!("      remediation      : {}", e.remediation);
            }
        }
    }

    let mut problems = audit(&recorded);

    // An allowance past its expiry is a problem whether or not it fired this
    // run. Checked separately because it depends on the clock.
    problems.extend(expired(now_unix()));
    if problems.is_empty() {
        println!();
        println!("OUTCOME AUDIT PASSED");
        return ExitCode::SUCCESS;
    }

    eprintln!();
    for p in &problems {
        eprintln!("FAIL  {}", p.0);
    }
    eprintln!();
    eprintln!("OUTCOME AUDIT FAILED ({} problem(s))", problems.len());
    ExitCode::from(1)
}
