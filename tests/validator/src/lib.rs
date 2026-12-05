//! RPC scenario harness for `phew_lock` against a real Solana validator.
//!
//! This crate exists to answer the questions LiteSVM structurally cannot
//! (docs/security/validator-results.md §2): program deployment through the BPF
//! loader, real compute metering, the real banking stage and transaction
//! scheduler, a real clock, and real RPC account reads.
//!
//! It is NOT a replacement for the LiteSVM suites and must not be reported as
//! one. LiteSVM can construct twenty Token-2022 mint shapes in a second and
//! warp the clock three epochs; a validator cannot. The two have different
//! jobs and their results are reported separately, as the brief requires.
//!
//! ## Running it
//!
//! ```text
//! cargo build-sbf                               # from the repo root
//! solana-test-validator --reset \
//!   --bpf-program C1Hcck3u7xMnLQKCWBEbdURZPA6ivJXfYPw8a176Esuk target/deploy/phew_lock.so \
//!   --bpf-program CoREENxT6tW1HoK8ypY1SxRMZTcVPm7R94rH4PZNhX7d .tmp/mpl_core.so \
//!   --bpf-program TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb .tmp/spl_token_2022.so
//! cd tests/validator && cargo test -- --test-threads=1
//! ```
//!
//! `--test-threads=1` is not optional. The protocol `config` is a singleton
//! PDA and `position_count` is shared mutable state on it, so suites that run
//! concurrently against one cluster interfere through the chain itself.
//!
//! SPL Token and the Associated Token Account program are **built in** to a
//! validator and must not be passed as `--bpf-program`; only mpl-core,
//! Token-2022 and our own program need loading. The earlier CI job downloaded
//! all four, which is why that correction is recorded in
//! `docs/security/final-security-validation.md` §4.

pub mod enc;
pub mod env;
pub mod outcome;
pub mod rpc;

pub use enc::*;
pub use env::{env_or_fail, Env, Lock, LAMPORTS_PER_SOL};
pub use rpc::{Rpc, TxMeta};
pub use outcome::{record, Outcome};
