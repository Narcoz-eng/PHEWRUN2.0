//! Test environment against a real `solana-test-validator`.
//!
//! Every helper here goes over JSON-RPC to a running cluster. There is no
//! in-process fallback: if the validator is not up, `Env::connect` fails with
//! that message and the test fails. A suite that cannot reach a cluster must
//! never report a pass, and the only way to guarantee that is for there to be
//! nothing for it to fall back to.
//!
//! ## Preflight is off for every submission
//!
//! With preflight on, the RPC node simulates first and refuses to forward a
//! transaction it expects to fail. Half the scenarios here are negative — an
//! unauthorized redemption, a duplicate claim, a rejected mint — and with
//! preflight on those would never reach the program, never produce a log, and
//! never be metered. `skip_preflight: true` makes the rejection the
//! *program's*, recorded on chain with its own error code and compute cost.
//!
//! ## The clock is real
//!
//! LiteSVM sets `Clock::unix_timestamp` directly. A validator does not, so
//! lock expiry is expressed as a real duration: `lock_seconds = 0` is
//! immediately redeemable (the program's boundary is inclusive, `now >=
//! unlock_ts`), a few seconds is waited out, and an hour is the "still locked"
//! case. This is a better test of the boundary than warping to it.

use crate::enc::*;
use crate::rpc::{Rpc, TxMeta};
use solana_address::Address;
use solana_hash::Hash;
use solana_instruction::Instruction;
use solana_keypair::Keypair;
use solana_signer::Signer;
use solana_transaction::Transaction;
use std::str::FromStr;
use std::time::Duration;

pub const LAMPORTS_PER_SOL: u64 = 1_000_000_000;

pub struct Env {
    pub rpc: Rpc,
    pub payer: Keypair,
    pub cluster_version: String,
}

/// Outcome of a submission that reached the cluster.
///
/// A landed failure is a RESULT, not an error: the program ran and rejected
/// the transaction, which is exactly what a negative test wants to observe.
/// `Err` is reserved for never reaching the program at all.
pub type Landed = Result<TxMeta, String>;

impl Env {
    /// Connect, verify the programs are actually deployed, and fund a payer.
    ///
    /// The program checks are not ceremony: `add_program_from_file` in the
    /// LiteSVM harness installs a program directly and bypasses the loader
    /// entirely, so "is `phew_lock` deployed and executable through the real
    /// BPF loader" is a question only this harness can ask.
    pub fn connect() -> Result<Self, String> {
        let rpc = Rpc::from_env()?;
        let cluster_version = rpc.wait_until_up(Duration::from_secs(60)).map_err(|e| {
            format!(
                "{e}\n\nThis suite requires a running solana-test-validator with mpl-core, \
                 Token-2022 and phew_lock loaded. Start one with:\n  \
                 solana-test-validator --reset \\\n    \
                 --bpf-program {LOCK_ID} target/deploy/phew_lock.so \\\n    \
                 --bpf-program {CORE_ID} .tmp/mpl_core.so \\\n    \
                 --bpf-program {TOKEN22_ID} .tmp/spl_token_2022.so\n\n\
                 On Windows this fails with OS error 1314 unless Developer Mode is on; \
                 see docs/security/validator-results.md."
            )
        })?;

        for (id, name) in [
            (LOCK_ID, "phew_lock"),
            (CORE_ID, "mpl-core"),
            (TOKEN22_ID, "Token-2022"),
        ] {
            if !rpc.program_is_executable(id)? {
                return Err(format!(
                    "{name} ({id}) is not deployed and executable on this cluster"
                ));
            }
        }

        let payer = Keypair::new();
        let env = Self { rpc, payer, cluster_version };
        env.airdrop(&env.payer.pubkey(), 50 * LAMPORTS_PER_SOL)?;
        Ok(env)
    }

    pub fn airdrop(&self, who: &Address, lamports: u64) -> Result<(), String> {
        // The faucet caps a single request, so large amounts arrive in chunks.
        let mut left = lamports;
        while left > 0 {
            let chunk = left.min(10 * LAMPORTS_PER_SOL);
            let sig = self.rpc.airdrop(&who.to_string(), chunk)?;
            self.rpc.confirm(&sig, Duration::from_secs(30))?;
            left -= chunk;
        }
        Ok(())
    }

    pub fn funded(&self, lamports: u64) -> Result<Keypair, String> {
        let k = Keypair::new();
        self.airdrop(&k.pubkey(), lamports)?;
        Ok(k)
    }

    fn blockhash(&self) -> Result<Hash, String> {
        let s = self.rpc.latest_blockhash()?;
        Hash::from_str(&s).map_err(|e| format!("bad blockhash {s}: {e}"))
    }

    /// Build a signed transaction without submitting it.
    ///
    /// Separate from `send` so the concurrency tests can construct two
    /// competing transactions before either is submitted.
    pub fn build(&self, ixs: &[Instruction], extra: &[&Keypair]) -> Result<Transaction, String> {
        let mut signers: Vec<&Keypair> = vec![&self.payer];
        for k in extra {
            if k.pubkey() != self.payer.pubkey() {
                signers.push(k);
            }
        }
        Ok(Transaction::new_signed_with_payer(
            ixs,
            Some(&self.payer.pubkey()),
            &signers,
            self.blockhash()?,
        ))
    }

    pub fn build_with_payer(
        &self,
        ixs: &[Instruction],
        payer: &Keypair,
        extra: &[&Keypair],
    ) -> Result<Transaction, String> {
        let mut signers: Vec<&Keypair> = vec![payer];
        for k in extra {
            if k.pubkey() != payer.pubkey() {
                signers.push(k);
            }
        }
        Ok(Transaction::new_signed_with_payer(
            ixs,
            Some(&payer.pubkey()),
            &signers,
            self.blockhash()?,
        ))
    }

    /// Serialise a transaction to the wire format the runtime expects.
    pub fn wire(tx: &Transaction) -> Result<Vec<u8>, String> {
        bincode::serialize(tx).map_err(|e| format!("serialize tx: {e}"))
    }

    /// Submit a pre-built transaction and wait for it to land.
    pub fn submit(&self, tx: &Transaction) -> Landed {
        let wire = Self::wire(tx)?;
        let sig = self.rpc.send_raw(&wire, true)?;
        self.rpc.confirm(&sig, Duration::from_secs(45))?;
        self.rpc.transaction(&sig)
    }

    /// Submit without waiting. Returns the signature.
    pub fn submit_nowait(&self, tx: &Transaction) -> Result<String, String> {
        let wire = Self::wire(tx)?;
        self.rpc.send_raw(&wire, true)
    }

    /// Build, submit and wait. The workhorse.
    pub fn send(&self, ixs: &[Instruction], extra: &[&Keypair]) -> Landed {
        let tx = self.build(ixs, extra)?;
        self.submit(&tx)
    }

    pub fn send_as(&self, ixs: &[Instruction], payer: &Keypair, extra: &[&Keypair]) -> Landed {
        let tx = self.build_with_payer(ixs, payer, extra)?;
        self.submit(&tx)
    }

    /// Send and require success, with the program's logs in the panic message.
    pub fn send_ok(&self, label: &str, ixs: &[Instruction], extra: &[&Keypair]) -> TxMeta {
        let meta = self
            .send(ixs, extra)
            .unwrap_or_else(|e| panic!("{label}: never landed: {e}"));
        assert!(
            meta.succeeded(),
            "{label}: expected success, got {:?}\nlogs:\n{}",
            meta.err,
            meta.logs.join("\n")
        );
        meta
    }

    /// Send and require the program to reject it with a specific error.
    pub fn send_err(&self, label: &str, ixs: &[Instruction], extra: &[&Keypair]) -> (Reject, TxMeta) {
        let meta = self
            .send(ixs, extra)
            .unwrap_or_else(|e| panic!("{label}: never landed: {e}"));
        let err = meta
            .err
            .clone()
            .unwrap_or_else(|| panic!("{label}: SUCCEEDED but must be rejected\nlogs:\n{}", meta.logs.join("\n")));
        (classify(&err), meta)
    }

    // ───────────────────────────────────────────────────────────── readers ──

    pub fn account(&self, key: &Address) -> Result<Option<Vec<u8>>, String> {
        Ok(self.rpc.account(&key.to_string())?.map(|(d, _, _)| d))
    }

    pub fn position(&self, pda: &Address) -> Position {
        let (data, owner, _) = self
            .rpc
            .account(&pda.to_string())
            .expect("rpc")
            .unwrap_or_else(|| panic!("position {pda} does not exist"));
        assert_eq!(owner, LOCK_ID, "position must be owned by phew_lock");
        decode_position(&data).expect("decode position")
    }

    pub fn position_opt(&self, pda: &Address) -> Option<Position> {
        self.rpc
            .account(&pda.to_string())
            .expect("rpc")
            .map(|(d, _, _)| decode_position(&d).expect("decode position"))
    }

    pub fn token_amount(&self, ata: &Address) -> u64 {
        let (data, _, _) = self
            .rpc
            .account(&ata.to_string())
            .expect("rpc")
            .unwrap_or_else(|| panic!("token account {ata} does not exist"));
        decode_token_amount(&data).expect("decode token amount")
    }

    pub fn token_amount_opt(&self, ata: &Address) -> Option<u64> {
        self.rpc
            .account(&ata.to_string())
            .expect("rpc")
            .and_then(|(d, _, _)| decode_token_amount(&d).ok())
    }

    pub fn asset_owner(&self, asset: &Address) -> Address {
        let (data, owner, _) = self
            .rpc
            .account(&asset.to_string())
            .expect("rpc")
            .unwrap_or_else(|| panic!("asset {asset} does not exist"));
        assert_eq!(owner, CORE_ID, "asset must be owned by mpl-core");
        decode_asset_owner(&data).expect("decode asset owner")
    }

    pub fn mint_extensions(&self, mint: &Address) -> Vec<u16> {
        let (data, _, _) = self
            .rpc
            .account(&mint.to_string())
            .expect("rpc")
            .unwrap_or_else(|| panic!("mint {mint} does not exist"));
        decode_mint_extensions(&data)
    }

    pub fn mint_freeze_authority(&self, mint: &Address) -> Option<Address> {
        let (data, _, _) = self.rpc.account(&mint.to_string()).expect("rpc")?;
        decode_mint_freeze_authority(&data)
    }

    /// Cluster wall-clock, from the latest block. Used to choose lock
    /// durations relative to the validator's own notion of now rather than
    /// the test host's.
    pub fn cluster_time(&self) -> Result<i64, String> {
        let slot = self.rpc.slot()?;
        for s in (slot.saturating_sub(20)..=slot).rev() {
            if let Ok(Some(t)) = self.rpc.block_time(s) {
                return Ok(t);
            }
        }
        Err("no block time available in the last 20 slots".to_string())
    }

    // ──────────────────────────────────────────────────────────── fixtures ──

    /// A real legacy SPL mint, optionally with a freeze authority.
    pub fn create_mint(
        &self,
        decimals: u8,
        freeze_authority: Option<&Address>,
    ) -> Result<Keypair, String> {
        let mint = Keypair::new();
        let token = addr(TOKEN_ID);
        let rent = self.rpc.rent_exempt_minimum(82)?;
        let ixs = vec![
            create_account_ix(&self.payer.pubkey(), &mint.pubkey(), rent, 82, &token),
            initialize_mint2_ix(
                &token,
                &mint.pubkey(),
                decimals,
                &self.payer.pubkey(),
                freeze_authority,
            ),
        ];
        self.send(&ixs, &[&mint])?;
        Ok(mint)
    }

    /// A real Token-2022 mint carrying `exts`.
    ///
    /// Returns `Err` with Token-2022's own message when it refuses the
    /// configuration, so a test can tell "the extension could not be created"
    /// apart from "our program rejected it" — a distinction that is the whole
    /// point of the Token-2022 suite.
    pub fn create_t22_mint(&self, decimals: u8, exts: &[T22Ext]) -> Result<Keypair, String> {
        let mint = Keypair::new();
        let t22 = addr(TOKEN22_ID);
        let space = t22_mint_space(exts);
        let rent = self.rpc.rent_exempt_minimum(space as usize)?;

        let mut ixs = vec![create_account_ix(
            &self.payer.pubkey(),
            &mint.pubkey(),
            rent,
            space,
            &t22,
        )];
        for e in exts {
            ixs.push(e.ix(&mint.pubkey(), &self.payer.pubkey()));
        }
        ixs.push(initialize_mint2_ix(
            &t22,
            &mint.pubkey(),
            decimals,
            &self.payer.pubkey(),
            None,
        ));

        let meta = self.send(&ixs, &[&mint])?;
        if let Some(e) = meta.err {
            return Err(format!("Token-2022 refused the mint: {e}\n{}", meta.logs.join("\n")));
        }
        Ok(mint)
    }

    pub fn create_ata(
        &self,
        owner: &Address,
        mint: &Address,
        token_program: &Address,
    ) -> Result<Address, String> {
        let a = ata(owner, mint, token_program);
        self.send_ok(
            "create ata",
            &[create_ata_ix(&self.payer.pubkey(), owner, mint, token_program)],
            &[],
        );
        Ok(a)
    }

    pub fn mint_to(
        &self,
        token_program: &Address,
        mint: &Address,
        dest: &Address,
        amount: u64,
    ) -> Result<(), String> {
        self.send_ok(
            "mint_to",
            &[mint_to_ix(token_program, mint, dest, &self.payer.pubkey(), amount)],
            &[],
        );
        Ok(())
    }

    /// A real Core collection whose update authority is the `config` PDA,
    /// which is what `create_token_lock` signs as when it CPIs `CreateV2`.
    pub fn create_collection(&self, name: &str) -> Result<Keypair, String> {
        let collection = Keypair::new();
        let (config, _) = config_pda();
        self.send_ok(
            "create core collection",
            &[create_collection_ix(
                &collection.pubkey(),
                &config,
                &self.payer.pubkey(),
                name,
            )],
            &[&collection],
        );
        Ok(collection)
    }

    /// Initialise the protocol, tolerating an already-initialised cluster.
    ///
    /// `config` is a singleton PDA and the validator may be reused across
    /// suites, so "already exists" is a normal outcome and not a failure.
    pub fn initialize(&self, treasury: &Address) -> Result<(), String> {
        let ix = initialize_ix(&self.payer.pubkey(), treasury, 0, 1_000_000, 0, 31_536_000);
        match self.send(&[ix], &[]) {
            Ok(meta) if meta.succeeded() => Ok(()),
            Ok(meta) => {
                let e = meta.err.unwrap_or_default();
                // Anchor's `init` on an existing account fails with 0x0 from
                // the system program.
                if e.contains("already in use") || e.contains("Custom\":0") {
                    Ok(())
                } else {
                    Err(format!("initialize failed: {e}\n{}", meta.logs.join("\n")))
                }
            }
            Err(e) => Err(e),
        }
    }

    /// Is the protocol config account present on this cluster?
    pub fn config_exists(&self) -> bool {
        self.rpc
            .account(&config_pda().0.to_string())
            .ok()
            .flatten()
            .is_some()
    }

    pub fn treasury_of_config(&self) -> Option<Address> {
        let (data, _, _) = self.rpc.account(&config_pda().0.to_string()).ok()??;
        if data.len() < 73 {
            return None;
        }
        let mut b = [0u8; 32];
        b.copy_from_slice(&data[41..73]);
        Some(Address::from(b))
    }
}

/// A fully built lock, with every address a test needs to reason about it.
pub struct Lock {
    pub asset: Keypair,
    pub position: Address,
    pub vault: Address,
    pub mint: Address,
    pub token_program: Address,
    pub depositor_ata: Address,
    pub amount: u64,
    /// Compute units the cluster metered for `create_token_lock`.
    pub create_cu: Option<u64>,
    pub create_signature: String,
}

impl Env {
    /// Attempt a lock. Returns the addresses AND the landed transaction,
    /// whether or not the program accepted it.
    ///
    /// The negative tests need the real `TxMeta` — its error code, its logs
    /// and its compute cost — so the rejection is read from the cluster's own
    /// record rather than reconstructed from a formatted string.
    #[allow(clippy::too_many_arguments)]
    pub fn lock_attempt(
        &self,
        collection: &Address,
        treasury: &Address,
        mint: &Address,
        token_program: &Address,
        depositor: &Keypair,
        amount: u64,
        lock_seconds: i64,
        mint_allow: Option<&Address>,
    ) -> Result<(Lock, TxMeta), String> {
        let asset = Keypair::new();
        let (position, _) = position_pda(&asset.pubkey());
        let vault = ata(&position, mint, token_program);
        let depositor_ata = ata(&depositor.pubkey(), mint, token_program);

        let ix = create_token_lock_ix(
            &asset.pubkey(),
            collection,
            &depositor.pubkey(),
            mint,
            &depositor_ata,
            treasury,
            token_program,
            mint_allow,
            amount,
            lock_seconds,
        );

        let meta = self.send_as(&[ix], depositor, &[&asset])?;
        Ok((
            Lock {
                asset,
                position,
                vault,
                mint: *mint,
                token_program: *token_program,
                depositor_ata,
                amount,
                create_cu: meta.compute_units,
                create_signature: meta.signature.clone(),
            },
            meta,
        ))
    }

    /// The happy path. Panics with the program's logs if the lock is refused.
    #[allow(clippy::too_many_arguments)]
    pub fn create_lock(
        &self,
        collection: &Address,
        treasury: &Address,
        mint: &Address,
        token_program: &Address,
        depositor: &Keypair,
        amount: u64,
        lock_seconds: i64,
        mint_allow: Option<&Address>,
    ) -> Result<Lock, String> {
        let (lock, meta) = self.lock_attempt(
            collection, treasury, mint, token_program, depositor, amount, lock_seconds, mint_allow,
        )?;
        if let Some(e) = meta.err {
            return Err(format!(
                "create_token_lock failed: {e}\n{}",
                meta.logs.join("\n")
            ));
        }
        Ok(lock)
    }

    /// Attempt a lock that is expected to be refused, and report WHICH
    /// mechanism refused it.
    #[allow(clippy::too_many_arguments)]
    pub fn lock_rejected(
        &self,
        label: &str,
        collection: &Address,
        treasury: &Address,
        mint: &Address,
        token_program: &Address,
        depositor: &Keypair,
        amount: u64,
        lock_seconds: i64,
        mint_allow: Option<&Address>,
    ) -> (Reject, TxMeta) {
        let (_, meta) = self
            .lock_attempt(
                collection, treasury, mint, token_program, depositor, amount, lock_seconds,
                mint_allow,
            )
            .unwrap_or_else(|e| panic!("{label}: never landed: {e}"));
        let err = meta.err.clone().unwrap_or_else(|| {
            panic!(
                "{label}: the lock was ACCEPTED and must have been refused\nlogs:\n{}",
                meta.logs.join("\n")
            )
        });
        (classify(&err), meta)
    }

    /// Initialise the protocol if needed and return `(collection, treasury)`.
    ///
    /// `config` is a singleton PDA, so on a reused cluster the treasury is
    /// whatever the first suite set — it is read back rather than assumed,
    /// because `create_token_lock` has an `address = config.treasury`
    /// constraint and a guessed value fails with 2006 for reasons that have
    /// nothing to do with the test.
    pub fn standard_setup(&self, collection_name: &str) -> Result<(Keypair, Address), String> {
        let treasury = Keypair::new().pubkey();
        self.initialize(&treasury)?;
        let actual = self
            .treasury_of_config()
            .ok_or_else(|| "config exists but the treasury could not be read".to_string())?;
        let collection = self.create_collection(collection_name)?;
        Ok((collection, actual))
    }

    /// Build the redeem instruction for a lock, claimed by `claimant`.
    pub fn redeem_for(&self, lock: &Lock, claimant: &Address, disposition: u8) -> Instruction {
        redeem_ix(
            &lock.position,
            &lock.asset.pubkey(),
            claimant,
            &lock.mint,
            &lock.vault,
            &ata(claimant, &lock.mint, &lock.token_program),
            &lock.token_program,
            disposition,
        )
    }
}

/// Fail a test with the reason the cluster is unreachable, never skip it.
///
/// `cargo test` in this workspace is red without a validator, deliberately: a
/// suite that silently passes when it ran nothing is the single most dangerous
/// shape a security test can take. CI runs it only inside the validator job,
/// where the cluster is up.
pub fn env_or_fail() -> Env {
    Env::connect().unwrap_or_else(|e| panic!("cannot reach a validator: {e}"))
}
