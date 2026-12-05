//! Test outcomes that distinguish "the assertion passed" from "the subject was
//! never exercised".
//!
//! # Why this exists
//!
//! `t10_the_admin_override_cannot_admit_a_never_allowed_extension` reported
//! `ok` in CI run #19 while printing:
//!
//! ```text
//! t10: allow_mint not available on this cluster ({"InstructionError":[0,{"Custom":6003}]});
//!      override path not exercised
//! ```
//!
//! Its stated subject is *the admin override cannot admit a NEVER_ALLOWED
//! extension*. With `allow_mint` unavailable there was no override to test, so
//! what actually ran was the weaker proposition *a NEVER_ALLOWED mint is
//! refused* — which `t4` already covers. The run-level gate counted it toward
//! `>= 63 passed`, so a green number included a test that established nothing.
//!
//! Rust's test harness has exactly three outcomes: pass, fail, ignored. None of
//! them means "the preconditions were not met". A test in that state must not
//! be able to report pass, and making it `panic!` is not the answer either:
//! suites share one validator, so the condition is routine and hard-failing
//! would make CI red for a non-defect — which is how gates get disabled.
//!
//! So an outcome is **recorded** alongside the harness's own result, and the
//! run-level audit in [`audit`] decides. An INCONCLUSIVE outcome never counts
//! as coverage, and one that is not declared in [`EXPECTED_INCONCLUSIVE`]
//! fails the run.
//!
//! This is the same failure shape as CI-1: a check that reported correctly and
//! whose verdict was discarded by the thing counting it.

use std::fmt;
use std::fs;
use std::io::Write;
use std::path::PathBuf;

/// What a test actually established.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// The stated subject was exercised and the assertion held.
    Pass,
    /// The stated subject was exercised and the assertion did not hold.
    Fail,
    /// Preconditions prevented the stated subject from being exercised.
    /// **Never** coverage.
    Inconclusive,
    /// The test did not run.
    NotExecuted,
    /// An external prerequisite prevented execution (no cluster, no binary).
    Blocked,
}

impl Outcome {
    /// Does this outcome establish the test's stated subject?
    ///
    /// Only `Pass` does. Written as a method rather than a comparison so that
    /// adding a future variant forces a decision here instead of silently
    /// defaulting to "counts as coverage".
    pub fn is_coverage(self) -> bool {
        matches!(self, Outcome::Pass)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Outcome::Pass => "PASS",
            Outcome::Fail => "FAIL",
            Outcome::Inconclusive => "INCONCLUSIVE",
            Outcome::NotExecuted => "NOT_EXECUTED",
            Outcome::Blocked => "BLOCKED",
        }
    }

    pub fn parse(s: &str) -> Option<Outcome> {
        Some(match s {
            "PASS" => Outcome::Pass,
            "FAIL" => Outcome::Fail,
            "INCONCLUSIVE" => Outcome::Inconclusive,
            "NOT_EXECUTED" => Outcome::NotExecuted,
            "BLOCKED" => Outcome::Blocked,
            _ => return None,
        })
    }
}

impl fmt::Display for Outcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Tests allowed to report INCONCLUSIVE, each with the reason.
///
/// An entry here is an admission that a proposition is **not** covered, not a
/// permission to stop caring about it. Anything inconclusive and absent from
/// this list fails the run; anything listed here that starts passing is also
/// reported, so the allowance gets removed rather than outliving its cause.
pub const EXPECTED_INCONCLUSIVE: &[(&str, &str)] = &[(
    "t10_the_admin_override_cannot_admit_a_never_allowed_extension",
    "`allow_mint` requires the config's protocol authority. The validator \
     suites share one cluster, so whichever suite ran `initialize` owns the \
     config and the others are refused with 6003. When that happens there is \
     no override to test. Covering it needs a dedicated cluster per suite, or \
     an `initialize` ordering guarantee - neither exists yet. O-14 is \
     unaffected and remains open.",
)];

fn outcomes_path() -> PathBuf {
    // Beside compute-units.txt, which CI already collects.
    PathBuf::from("artifacts").join("outcomes.tsv")
}

/// Record what a test established. Appends; never truncates.
///
/// Failing to write is reported on stderr and otherwise ignored: a recorder
/// that can panic would turn an evidence-keeping convenience into a new way
/// for tests to fail.
pub fn record(test: &str, outcome: Outcome, reason: &str) {
    let line = format!(
        "{}\t{}\t{}\n",
        test,
        outcome.as_str(),
        reason.replace('\t', " ").replace('\n', " ")
    );
    println!("outcome: {} {}", outcome.as_str(), test);
    let p = outcomes_path();
    if let Some(dir) = p.parent() {
        let _ = fs::create_dir_all(dir);
    }
    match fs::OpenOptions::new().create(true).append(true).open(&p) {
        Ok(mut f) => {
            if let Err(e) = f.write_all(line.as_bytes()) {
                eprintln!("outcome: could not write {}: {e}", p.display());
            }
        }
        Err(e) => eprintln!("outcome: could not open {}: {e}", p.display()),
    }
}

/// A problem the run-level audit found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem(pub String);

/// Audit recorded outcomes.
///
/// Pure over `(test, outcome)` pairs so it can be tested without a cluster,
/// a filesystem or a validator. Returns every problem rather than the first,
/// because "which of these is wrong" is the useful answer.
pub fn audit(recorded: &[(String, Outcome)]) -> Vec<Problem> {
    let mut problems = Vec::new();

    for (test, outcome) in recorded {
        match outcome {
            Outcome::Fail => problems.push(Problem(format!(
                "{test} reported FAIL"
            ))),
            Outcome::Inconclusive => {
                if !EXPECTED_INCONCLUSIVE.iter().any(|(n, _)| n == test) {
                    problems.push(Problem(format!(
                        "{test} reported INCONCLUSIVE and is not declared in \
                         EXPECTED_INCONCLUSIVE. Its stated subject was not \
                         exercised, so it is NOT coverage. Either fix the \
                         precondition or declare the gap with a reason."
                    )));
                }
            }
            Outcome::NotExecuted => problems.push(Problem(format!(
                "{test} reported NOT_EXECUTED"
            ))),
            Outcome::Blocked => problems.push(Problem(format!(
                "{test} reported BLOCKED - an external prerequisite was missing, \
                 so this run proves nothing about it"
            ))),
            Outcome::Pass => {}
        }
    }

    // A stale allowance is its own defect: it hides the fact that a gap closed.
    for (name, _) in EXPECTED_INCONCLUSIVE {
        if recorded
            .iter()
            .any(|(t, o)| t == name && *o == Outcome::Pass)
        {
            problems.push(Problem(format!(
                "{name} is declared in EXPECTED_INCONCLUSIVE but reported PASS. \
                 The allowance is stale and must be removed, otherwise a real \
                 future regression to INCONCLUSIVE would be silently tolerated."
            )));
        }
    }

    problems
}

/// Parse a recorded TSV file into `(test, outcome)` pairs.
pub fn parse(text: &str) -> Vec<(String, Outcome)> {
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .filter_map(|l| {
            let mut it = l.split('\t');
            let test = it.next()?.trim().to_string();
            let outcome = Outcome::parse(it.next()?.trim())?;
            Some((test, outcome))
        })
        .collect()
}

/// How many recorded outcomes actually establish their subject.
pub fn coverage_count(recorded: &[(String, Outcome)]) -> usize {
    recorded.iter().filter(|(_, o)| o.is_coverage()).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairs(v: &[(&str, Outcome)]) -> Vec<(String, Outcome)> {
        v.iter().map(|(t, o)| (t.to_string(), *o)).collect()
    }

    #[test]
    fn only_pass_is_coverage() {
        assert!(Outcome::Pass.is_coverage());
        for o in [
            Outcome::Fail,
            Outcome::Inconclusive,
            Outcome::NotExecuted,
            Outcome::Blocked,
        ] {
            assert!(!o.is_coverage(), "{o} must not count as coverage");
        }
    }

    /// The regression test the owner direction requires: remove the
    /// prerequisite and prove the harness cannot report PASS.
    #[test]
    fn a_missing_prerequisite_is_inconclusive_and_never_pass() {
        // Exactly t10's situation: allow_mint refused, override not exercised.
        let recorded = pairs(&[(
            "t10_the_admin_override_cannot_admit_a_never_allowed_extension",
            Outcome::Inconclusive,
        )]);

        // It is not coverage...
        assert_eq!(coverage_count(&recorded), 0, "INCONCLUSIVE is not coverage");

        // ...and because the gap is DECLARED, the run is not failed by it.
        assert!(
            audit(&recorded).is_empty(),
            "a declared inconclusive must not fail the run"
        );

        // The same outcome from an UNDECLARED test does fail the run. This is
        // what stops a new test quietly joining t10 in reporting nothing.
        let sneaky = pairs(&[("t99_some_new_test", Outcome::Inconclusive)]);
        let p = audit(&sneaky);
        assert_eq!(p.len(), 1, "an undeclared INCONCLUSIVE must be reported");
        assert!(p[0].0.contains("not declared"), "got {:?}", p[0]);
    }

    #[test]
    fn fail_blocked_and_not_executed_are_all_reported() {
        for o in [Outcome::Fail, Outcome::NotExecuted, Outcome::Blocked] {
            let p = audit(&pairs(&[("some_test", o)]));
            assert_eq!(p.len(), 1, "{o} must be reported");
        }
    }

    #[test]
    fn a_declared_gap_that_closes_is_reported_so_the_allowance_is_removed() {
        let recorded = pairs(&[(
            "t10_the_admin_override_cannot_admit_a_never_allowed_extension",
            Outcome::Pass,
        )]);
        let p = audit(&recorded);
        assert_eq!(p.len(), 1, "a stale allowance must be reported");
        assert!(p[0].0.contains("stale"), "got {:?}", p[0]);
    }

    #[test]
    fn every_declared_allowance_carries_a_reason() {
        for (name, reason) in EXPECTED_INCONCLUSIVE {
            assert!(!name.is_empty());
            assert!(
                reason.len() > 60,
                "{name}: an allowance needs a real reason, not a note"
            );
        }
    }

    #[test]
    fn parsing_round_trips_and_ignores_junk() {
        let text = "a\tPASS\tfine\nb\tINCONCLUSIVE\tno cluster\n\nnot a row\nc\tNOPE\tx\n";
        let got = parse(text);
        assert_eq!(
            got,
            vec![
                ("a".to_string(), Outcome::Pass),
                ("b".to_string(), Outcome::Inconclusive),
            ],
            "unparseable rows are dropped, not guessed at"
        );
    }

    #[test]
    fn all_pass_is_clean() {
        assert!(audit(&pairs(&[("x", Outcome::Pass), ("y", Outcome::Pass)])).is_empty());
        assert_eq!(
            coverage_count(&pairs(&[("x", Outcome::Pass), ("y", Outcome::Pass)])),
            2
        );
    }
}
