# F-10 Identity Migration — Completion Report

**Date:** 2026-12-05 · Branch `security/closure-phase`
**Authorization:** owner, 2026-12-05, *"narrowly scoped F-10 identity migration"*
**Scope:** program identity only. Nothing else was changed.

---

## 1. Final identity

| | |
|---|---|
| **Program ID** | `C1Hcck3u7xMnLQKCWBEbdURZPA6ivJXfYPw8a176Esuk` |
| 32 bytes | `a383577f0c004cb49db616d7d06cfb5fc76ac5d6066a24347442be762522e193` |
| Manifest status | **`FINAL`**, `approved_at: 2026-12-05`, `approved_by: repository owner` |
| Owner local verification | **PASS**, owner-attested |
| Retired | `PhewLock1111…` (no obtainable key) and `2aczuNTKm5sT…` (disposable build key), both `retired_at: 2026-12-05` |

The owner generated and retains the keypair. **No private key was requested,
received, read, copied, committed, logged or uploaded at any point.** The
verification was run by the owner on the owner's machine; what reached this
repository is one line of output and a public address.

### 1.1 What the PASS actually added

The address alone had already passed seven structural checks on 2026-12-03:
canonical base58, 32 bytes, on the ed25519 curve, not a retired or foreign ID,
absent from configuration. **None of that was evidence that a key existed in
anyone's hands** — the retired `PhewLock1111…` literal satisfied all of it too,
and that literal is the entire reason F-10 exists.

The owner's PASS is the only evidence that distinguishes the two cases, and it
is **owner-attested rather than developer-verified by deliberate design**. That
is a real and permanent limitation of this evidence, and it is the correct
trade: the alternative is a developer who has seen the key.

---

## 2. Changed files — 14

### Identity-bearing source and configuration (7)

| File | Change |
|---|---|
| `programs/phew-lock/src/lib.rs` | `declare_id!` — **one line, the entire program diff** |
| `Anchor.toml` | `[programs.localnet] phew_lock` |
| `tests/integration/src/lib.rs` | `LOCK_ID` (the integration crate's single source) |
| `tests/validator/src/enc.rs` | `LOCK_ID` (the validator crate's single source) |
| `tests/validator/src/lib.rs` | doc comment showing the validator command |
| `tests/integration/tests/smoke.rs` | local `LOCK_ID` **removed**, imported instead |
| `tests/integration/tests/protocol.rs` | local `LOCK_ID` **removed**, imported instead |

### Tooling and CI (4)

| File | Change |
|---|---|
| `.github/workflows/verify.yml` | 3 literals → **1** job-level `env: LOCK_ID` |
| `tests/validator/src/rpc.rs` | 4 literals → `crate::enc::LOCK_ID` |
| `scripts/measure-program-id.py` | `DECLARED` now read from the manifest |
| `scripts/test-program-identity-gate.py` | `CURRENT`/`OWNER` read from the manifest; 2 cases corrected |

### New and documentary (3)

| File | Change |
|---|---|
| `scripts/derive-pdas.py` | **new** — reproducible PDA derivation, 6 self-checks |
| `docs/security/program-identity.json` | `FINAL`, PASS, authorization, build record, historical artifact |
| `docs/security/f10-migration-report.md` | this file |

Plus the register, decision record, gate doc and test inventory.

### 2.1 The program diff, in full

```diff
-declare_id!("PhewLock11111111111111111111111111111111111");
+declare_id!("C1Hcck3u7xMnLQKCWBEbdURZPA6ivJXfYPw8a176Esuk");
```

`git diff -- programs/` is exactly this. No instruction semantics, account
constraint, seed, signer seed, maturity rule, financial calculation or
redemption path was touched. That is the strongest available evidence that the
migration changed identity and nothing else, and it is checkable in one command.

---

## 3. Old-to-new PDA mapping

Derived by [`scripts/derive-pdas.py`](../../scripts/derive-pdas.py) — a
self-contained reimplementation of `find_program_address` with **no
dependencies**. Fixture inputs, fixed so old and new compare like for like:

```
asset = So11111111111111111111111111111111111111112
mint  = EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v
token = TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA
```

### 3.1 Self-check first

The script re-derives the six addresses published in
`program-identity-decision.md` §2.5 — produced independently, months earlier,
with `@solana/kit` — and reproduces **all six exactly**. Only then does it
derive anything new.

That check earned its place immediately: the first implementation put the bump
seed *after* the program ID instead of before it, and produced six
plausible-looking, entirely wrong addresses. Without the self-check the mapping
below would have been confidently published and silently false.

### 3.2 The mapping

| PDA | Seeds | Old (`PhewLock1111…`) | New (`C1Hcck…`) | Bump | Status |
|---|---|---|---|---|---|
| `config` | `["config"]` | `EcJg91o79QacTH7PJJdS43NH1qBsJPJx33fkm9buWqqp` | `2hws6GTCBkjYVk23S1VggWAd7PkL1CH8CAMoxdXqJJxz` | 255 → 255 | **MOVED** |
| `position` | `["position", asset]` | `GGVW6XpAE2oGqm6p72oGJwBxaLNbVhsureM2ZKYD8z1g` | `9EEZU3nw1aexoPRnn57tMrgax9GKWW8yF8xPFJk492EU` | 253 → 255 | **MOVED** |
| `mint_allow` | `["mint_allow", mint]` | `x1KAk7s8B71Led4qPe2orTskPZsGnxa8Wpu89C3peSk` | `7GuBeBAPk7s4ooSB8gy7vj1dZwjFgP7mBwTgNAxqV1gT` | 254 → 254 | **MOVED** |
| `vault` (ATA) | `[position, token_program, mint]` @ ATA program | `39hCpWGLsz73Rco22fcb54UXezgtLnWPtFvjyfy4jhsK` | `3NJagd215CMY558LeGJJWhSCNkgNYk3PXhDL6NNNbJjY` | 255 → 254 | **MOVED** |

**4 of 4 moved**, and every new address is **off the ed25519 curve**, so no
private key can exist for any of them. Verified by the script, not assumed.

`config` is a fixed protocol address. `position`, `mint_allow` and the vault
take a per-position seed, so those rows are worked examples of the derivation,
not fixed addresses.

### 3.3 The vault is the one worth staring at

The vault is **not** a `phew_lock` PDA. It is an associated token account
derived by the **ATA program** from `[position, token_program, mint]` — and the
ATA program's ID did not change. It moves anyway, because its first seed is the
position PDA, which did. An identity migration that inventoried only the
program's own `seeds = [...]` declarations would have missed every vault in the
protocol.

### 3.4 Signer seeds

Unchanged, and provably so: the seed constants live in
`programs/phew-lock/src/state.rs`, which is **not in the diff**.

```rust
pub const CONFIG_SEED: &[u8] = b"config";
pub const POSITION_SEED: &[u8] = b"position";
pub const MINT_ALLOW_SEED: &[u8] = b"mint_allow";
```

Every `invoke_signed` seed list and every `#[account(seeds = ..., bump)]`
constraint is byte-identical to before. What changed is the program ID those
seeds are hashed *against*, which is a runtime input, not source. Anchor
re-derives and re-checks each bump on every instruction, so a stale derivation
anywhere would fail closed with `ConstraintSeeds`, never silently.

---

## 4. `LOCK_ID` consolidation

Nine duplicated literals became two authoritative constants plus one CI value.

| Location | Before | After | Why |
|---|---|---|---|
| `tests/integration/src/lib.rs` | 1 | **1 — authoritative** | the integration crate's single source |
| `tests/integration/tests/smoke.rs` | 1 | 0 | imports `phew_integration_tests::LOCK_ID` |
| `tests/integration/tests/protocol.rs` | 1 | 0 | imports it too |
| `tests/validator/src/enc.rs` | 1 | **1 — authoritative** | **kept deliberately**, see below |
| `tests/validator/src/rpc.rs` | 4 | 0 | uses `crate::enc::LOCK_ID` |
| `.github/workflows/verify.yml` | 3 | **1** | one job-level `env: LOCK_ID` |
| `scripts/measure-program-id.py` | 1 | 0 | reads the manifest |
| `scripts/test-program-identity-gate.py` | 1 | 0 | reads the manifest |

### 4.1 The duplicate that must stay

`tests/validator/src/enc.rs` keeps its own constant. It cannot import from the
integration crate, because that crate is a **separate Cargo workspace on
purpose** (R26): a shared workspace unified semver-compatible dependency
versions and a *test-only* `litesvm` dev-dependency silently changed the
deployable artifact's SHA-256. Importing `LOCK_ID` would pull `litesvm` into the
validator crate's dependency graph and recreate precisely the hazard the
isolation exists to prevent.

So the right answer is two sources, not one — and the gate pins **both** to the
manifest, which means drift is detected rather than merely discouraged. This is
the boundary of "consolidate where technically safe".

---

## 5. Build and artifact

| | |
|---|---|
| **Build 1 SHA-256** | `ec991eb9e4256ed2f282ffe7729df7f9d7faedf8b0fe9c89dfb75814ca5736c7` |
| **Build 2 SHA-256** | `ec991eb9e4256ed2f282ffe7729df7f9d7faedf8b0fe9c89dfb75814ca5736c7` |
| **Deterministic on this host** | **yes — byte-identical** (`cmp` clean, not only equal hashes), 4 builds |
| **Reproducible across hosts** | ❌ **NO — disproved by CI run #19.** Linux built `5db73c4abf9081de5f499b577b10a3a37689e12e7146695bb6b5cbb2ed111630` from this same commit. See the correction below and [`run-19-evidence.md`](run-19-evidence.md) §B. |
| Clean builds compared | **4** (two by hand, two more by `check-artifact.sh`) |
| Size | 448,160 bytes (was 447,872) |
| Build command | `cargo build-sbf` |
| Embedded identity | **1 occurrence at `0x606f8`**, as 32 raw bytes |
| Retired identities in the artifact | **0** |
| Base58 ASCII in the artifact | 0 — the check must decode, not string-search |

Toolchain: rustc 1.100.1 (20ddd0171 2026-11-25) · cargo 1.100.1 ·
solana-cli 3.1.14 (Agave, src:ca2c682f) · solana-cargo-build-sbf 3.1.14 ·
platform-tools v1.52.

### 5.0 Correction, 2026-12-05: I used the wrong word

This section originally said **"Reproducible — yes"** on the strength of four
clean builds. All four were on **this machine**. That measures **determinism on
a single host**, which is strictly weaker than **reproducibility**, and I
reported the weaker measurement under the stronger word.

CI run #19 built `5db73c4abf9081de5f499b577b10a3a37689e12e7146695bb6b5cbb2ed111630`
from commit `20c1f61` — the same commit, the same `Cargo.lock`, the same
`cargo build-sbf`, the same `platform-tools v1.52` and the same
`rustc 1.100.1`. The artifacts differ.

A confirmed contributor is embedded path separators: the Windows build writes
`programs\phew-lock\src\lib.rs` into `core::panic::Location` strings where
Linux writes `/`. Flipping those 40 bytes in a copy produces a **third** hash,
so that is a real difference and an incomplete explanation. The remainder is
undiagnosed without the CI binary.

**Consequence for the owner's decision:** a host-deterministic build cannot be
independently verified by an auditor on their own machine, which is most of the
reason to record an artifact hash at all. Everything in §5 below describes
`ec991eb9…` accurately; what it does not describe is a binary anyone else can
reproduce.

### 5.1 The artifact is NOT approved

`scripts/check-artifact.sh` **FAILS**, correctly:

```
expected ad9ffb02982d07d5c108e4dd2e5aebd3959c4b36699ff7023f15c7a87bdaef1f
actual   ec991eb9e4256ed2f282ffe7729df7f9d7faedf8b0fe9c89dfb75814ca5736c7
FAIL    deployable artifact changed and is NOT approved.
```

Approving it requires `--approve`, which the authorization withholds. **The
gate is not broken — it is reporting that an unapproved binary exists**, which
is its job. `artifact-baseline.json` is untouched.

### 5.2 The historical artifact

`54084ac6dc440b53aeadd39a95b9ec78b2b175911fff2e3afe824fb367e9ecc3`
(447,872 bytes, `PhewLock1111…` at `0x605d8`) is retained as historical
evidence, recorded under `historical_artifact` in the manifest, and **not
relabelled**. It could never have been deployed: every instruction would have
failed with `DeclaredProgramIdMismatch` (4100).

### 5.3 The build keypair changed, which is the point

`cargo clean` deleted `target/deploy/phew_lock-keypair.json`, and
`cargo build-sbf` generated a new one deriving
`HpeU4A5NxEsqfbAva8C4czKb4RK8ScjC6yVAoUBtRSGk`. The previously recorded
`2aczuNTKm5sT…` **no longer exists anywhere.**

Unplanned, and useful: it is direct evidence for two earlier claims. That key
was never a durable identity — a routine `cargo clean` destroyed it — which is
why Option 1 was rejected. And a CI build will always produce a throwaway that
cannot match an owner-held address, which is why the gate's keypair check must
stay opt-in rather than mandatory.

---

## 6. Regression results

| Suite | Result | Level | Baseline |
|---|---|---|---|
| Backend unit (`node --test`) | **197 / 197**, 40 suites, 0 fail | A | 197 — unchanged |
| LiteSVM integration (11 binaries) | **108 / 108**, 0 fail | C | 108 — unchanged |
| Validator crate, offline unit tests | **10 / 10**, 0 fail | A | unchanged |
| Program identity gate | **PASS** (first time ever) | A | was FAIL |
| Identity gate regression suite | **22 / 22**, 0 fail | A | 22 — unchanged |
| PDA derivation self-check | **6 / 6** reproduced | A | new |
| Crypto backend guard | **PASS** | A | unchanged |
| Workflow validator | **PASS** — 6 jobs, 86 steps, no duplicate keys | A | unchanged |
| Artifact integrity gate | **FAIL — by design** (§5.1) | A | expected |
| Validator adversarial `a1`–`a13` | **NOT EXECUTED** | — | **gap, see §6.1** |

No test was weakened, skipped, deleted or loosened to obtain a pass. Two
identity-gate cases were *corrected* — see §7.

### 6.0 Superseded, 2026-12-05: level F WAS established — for a different artifact

CI run #19 executed `a1`–`a13` and 40 further scenarios against a real
`solana-test-validator` 3.1.14, with the new Program ID, **all passing**.
§6.1 below, written when no validator could be reached, is retained as the
record of that state.

The catch is in §B of [`run-19-evidence.md`](run-19-evidence.md): those tests
ran against the **CI-built `5db73c4a…`**, not `ec991eb9…`. By this project's
own rule — *tests executed against a different artifact do not establish that
this artifact passes* — level F now attaches to `5db73c4a…` and **not** to the
artifact recorded in `program-identity.json`.

One result does carry across: `f2` printed the live `config` PDA as
`2hws6GTCBkjYVk23S1VggWAd7PkL1CH8CAMoxdXqJJxz`, exactly what
`scripts/derive-pdas.py` derives offline. That depends only on the declared
Program ID, so it holds for any artifact declaring `C1Hcck…`.

### 6.1 Level F was not re-established, and I am not claiming it

The 13 adversarial validator tests (`a1`–`a13`) **did not run**. An attempt to
start `solana-test-validator` locally failed:

```
Os { code: 1314, message: "A required privilege is not held by the client." }
```

That is Windows refusing symlink creation without Developer Mode or elevation.
Level F evidence comes from the Linux `validator` job in CI, which cannot run
without a push — and pushing is prohibited.

The suite **failed rather than skipped**, which is the designed behaviour
(`env_or_fail`, `tests/validator/src/env.rs:600`): *"a suite that silently
passes when it ran nothing is the single most dangerous shape a security test
can take."* Those 13 red tests are the absence of evidence being reported
honestly, not a regression.

**Consequence to be explicit about:** `a1`–`a13` last passed against the *old*
artifact. They have **not** been re-run against `ec991eb9…`. The artifact is
one line different and the gate confirms the only semantic change is the
embedded identity — but that is an argument, not evidence. Level F is an
outstanding item for the next CI run.

One incidental confirmation: the failure message printed the command with
`--bpf-program C1Hcck3u7xMnLQKCWBEbdURZPA6ivJXfYPw8a176Esuk`, which is the new
`enc.rs` constant flowing correctly through the validator harness.

---

## 7. Two tests that needed correcting, and why that is not weakening them

Two identity-gate cases had been written against the repository's *then-current*
state rather than constructing the state they assert. The migration invalidated
their premises:

* **"status PROVISIONAL fails"** relied on the real manifest being
  `PROVISIONAL`. After the migration it is `FINAL`, so the case was asserting
  nothing. It now calls `set_manifest(status="PROVISIONAL")` explicitly.
* **"a RETIRED identity reappearing in CI config fails"** patched `LOCK=<id>`,
  a string the workflow consolidation removed.
* **"`--expect` lets the owner verify a key the manifest does not yet
  record"** had its premise erased: the manifest now *does* record it. Left
  alone it would still have gone green — the stale artifact failing a different
  check — which is exactly the accidental pass this suite exists to catch. It
  now builds the pre-migration state itself.

Each change makes a case assert *more*, not less. The third is the one worth
noting: it would have passed without being fixed, and silently stopped testing
the thing it names.

---

## 8. F-10 status

**Resolved in source and in the artifact. Not closed.**

What is now true, measured:

1. The declared identity is owner-controlled, and the owner has verified the key.
2. Every active configuration source agrees — enforced by CI, not by review.
3. The compiled artifact embeds that identity, verified in **binary**, 1
   occurrence, no retired identity anywhere in it.
4. Two clean builds are byte-identical.
5. No old identity survives outside documentation, where it is history.
6. The program would now actually run: `DeclaredProgramIdMismatch` (4100) is
   gone as a certainty.

What keeps it open:

1. **The artifact is unapproved** (§5.1) — deliberately.
2. **Level F has not been re-established** (§6.1).
3. The identity's provenance is **owner-attested**, not independently
   verifiable from this repository (§1.1), and never can be — that is the
   design.

### 8.1 What this does not mean

F-10 was the blocker in front of several other things. It is not a security
property in itself, and resolving it has made the protocol **no safer against
anything an attacker does.** Specifically still open and untouched by this work:
EXT-1/2/3 external stranding, DET-1, DET-2, Design B, D2 governance, the
external audit, and artifact approval.

The protocol is **not** production-ready. What it now has is one consistent,
reproducible, owner-controlled identity — which is a precondition for the work
that follows, not a substitute for it.

### 8.2 Newly unblocked

* **D2 Option C** — Squads can now be configured against a real identity.
  Not done: explicitly prohibited.
* **Level E** (genuine upgradeable-loader deployment) — previously impossible
  for want of a signing key. Now possible, and still prohibited.
* **The external audit** — would no longer be reviewing bytes guaranteed to be
  replaced.
* **F-15** (18 build warnings) and **F-17** (`security_txt`) were deferred to
  "the F-10 rebuild". That rebuild has happened, so they are now ordinary
  deferred items needing their own decision. The 18 warnings persist unchanged.

---

## 9. Repository state

* Working tree **clean**.
* **Nothing pushed.** `--approve` **not run.** Nothing deployed to any cluster.
* No Squads, no upgrade-authority change, no production state, no collection.
* No Design B, no `PermanentBurnDelegate`, no DET-1, no DET-2.
* No redemption semantics or financial invariant touched — see §2.1.
* The local validator attempt created an ephemeral ledger in a scratch
  directory, which failed to start and was deleted. No cluster was written to.
