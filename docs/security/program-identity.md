# Program Identity — F-10 analysis and migration plan

**Status: `REQUIRES OWNER DECISION`. Nothing has been changed, generated or
deployed.**

Date: 2026-12-01 · Closes the *analysis* of F-10. The migration itself is
blocked on one owner decision (§2) and must not proceed without it.

---

## 1. The finding, with evidence

`programs/phew-lock/src/lib.rs:39`

```rust
declare_id!("PhewLock11111111111111111111111111111111111");
```

That string is a hand-written vanity literal. It decodes to a syntactically
valid 32-byte address, which is why every tool accepts it — and **no private
key for it is obtainable.** A base58 string typed by a human is not derived
from a keypair; nobody holds the secret that signs for it.

> **Correction, 2026-12-03.** This paragraph previously said no private key
> "exists or can be produced". The first half was wrong, and the distinction
> is worth stating exactly because it is a different *class* of guarantee.
>
> Measured (`scripts/measure-program-id.py`, reproduced in §1.2a): the declared ID
> **is a valid ed25519 curve point**, so a corresponding scalar does exist
> mathematically. It is unobtainable — recovering it means solving the
> ed25519 discrete logarithm — and it is equally unobtainable to an attacker,
> which is why the conclusion below does not change.
>
> What it rules out: this address is **not** off-curve, so it is not a PDA and
> can never be one. Had it been off-curve, "no key can ever exist" would have
> been provable. It is not, so the honest statement is **unobtainable, not
> non-existent.**

The only program keypair in the tree is at
`target/deploy/phew_lock-keypair.json`, generated automatically by
`cargo build-sbf`, and it derives a *different* address:

```
declared in source : PhewLock11111111111111111111111111111111111
keypair on disk    : 2aczuNTKm5sToz7wRLVLTGuFV8PzheH66aUheTvYc9Lb
```

### 1.1 Why it has not failed yet

Both existing harnesses install the program **without signing for it**:

| Harness | Mechanism | Signs for the address? |
|---|---|---|
| LiteSVM (`tests/integration`) | `svm.add_program(id, bytes)` | **No** — writes the account directly |
| `solana-test-validator` (CI) | `--bpf-program <id> <path>` | **No** — preloads the account into genesis |

Neither path goes through the BPF loader, so neither needs the private key.
A real `solana program deploy` does.

### 1.2 Why swapping the keypair in is NOT the fix

This is the part worth being precise about, because "just use the keypair you
have" is the obvious move and it does not work.

Anchor compiles the declared ID into the program and checks it at runtime.
From the pinned dependency's own source,
`anchor-syn-0.31.3/src/codegen/program/entry.rs:46-52`:

```rust
fn try_entry<'info>(program_id: &Pubkey, accounts: &'info [AccountInfo<'info>], data: &[u8])
    -> anchor_lang::Result<()> {
    if *program_id != ID {
        return Err(anchor_lang::error::ErrorCode::DeclaredProgramIdMismatch.into());
    }
```

`DeclaredProgramIdMismatch = 4100` (`anchor-lang-0.31.3/src/error.rs:263`).

So if the **current artifact** were deployed at `2aczuNTKm5sT…`, the program
would load, report itself executable, and then **fail every single
instruction** with custom error 4100. `create_token_lock` would fail. `redeem`
would fail. The deployment would look successful and the protocol would be
entirely non-functional.

**Therefore F-10 is not a configuration problem. It is a source change that
forces a rebuild**, and everything downstream of the bytes moves with it.

### 1.2a Measured in the artifact, not inferred

Everything above §1.2 is read from `anchor-syn`'s source — correct, but still
an argument about what the compiler *would* emit. The claim is now measured
directly against the bytes that exist.

`scripts/measure-program-id.py` base58-decodes both candidate addresses and searches
the built artifact for each 32-byte sequence:

```
artifact          : target/deploy/phew_lock.so
  size            : 447872
  sha256          : 54084ac6dc440b53aeadd39a95b9ec78b2b175911fff2e3afe824fb367e9ecc3

declared ID       : PhewLock11111111111111111111111111111111111
  32 bytes hex    : 05d0beda6515474b4c4394088edc73673467931042363e7e6d218f6800000000
  occurrences     : 1          at offset 394712 (0x605d8)

build keypair pub : 2aczuNTKm5sToz7wRLVLTGuFV8PzheH66aUheTvYc9Lb
  32 bytes hex    : 17788e9bb1e264845a0442b1f55a921aab3ebcd3b570ddb128ae1cd7617bb918
  occurrences     : 0

base58 ASCII text present in the .so? declared: 0   keypair: 0
```

Four facts follow, and they close the root-cause question:

1. **The artifact's identity is `PhewLock1111…`, compiled in as raw bytes.**
   Not a string, not a relocation, not configuration — 32 bytes of data at a
   fixed offset. This is `ID`, the constant Anchor's `try_entry` compares
   `program_id` against.
2. **The only deployable key's address appears nowhere in the artifact.** So
   deploying these exact bytes at `2aczuNTKm5sT…` gives `*program_id != ID`
   on the first instruction and every one after it: error **4100**, as §1.2
   predicts. The prediction is now confirmed against the binary.
3. **Exactly one occurrence.** A 32-byte patch at `0x605d8` would, in
   principle, retarget the artifact. **That must not be done.** Patching a
   hashed binary outside the build produces an artifact no `cargo build-sbf`
   reproduces, which destroys the one property the artifact gate exists to
   provide. The identity changes in `lib.rs:39` and nowhere else.
4. **The base58 text is absent**, so no log line, error message or IDL string
   inside the program leaks the old identity after a rebuild. Nothing to clean
   up beyond the source sites in §4.

### 1.2b The collection's update authority — a second, subtler orphaning

§1.3 and the decision brief's §2.5 both record that positions and vaults move.
There is a third thing that moves, and it is not a PDA the program creates.

`create_token_lock` takes the collection as an `UncheckedAccount`
(`lib.rs:468-470`) with **no address constraint**, and `GlobalConfig` has **no
`collection` field** — the collection is not pinned in configuration. What
makes a collection the *protocol's* collection is one thing only: its mpl-core
update authority is the `config` PDA, which is why `CreateV2` succeeds for
`create_token_lock` and for nobody else. That is the property probe `s10`
measured — four mint attempts into the production collection, by the admin and
by a stranger, all `Custom(26)`.

The `config` PDA is `["config"] + program_id`. So on a program-ID change:

| | |
|---|---|
| The new program derives | a **different** `config` PDA |
| An already-created collection's update authority still points at | the **old** `config` PDA |
| Who can sign for the old `config` PDA | **nobody** — only the old program could, and the old program cannot be deployed at its declared address, which is F-10 itself |
| Result | the collection is **permanently orphaned**: no new position can ever be minted into it, and its authority can never be changed |

This is worse than the position/vault case, because a position has a holder who
at least still owns an asset. An orphaned collection cannot be repaired,
re-authorised or migrated by anyone, including the owner.

**It costs nothing today.** No collection exists outside test harnesses, where
one is created per run. It becomes unrecoverable the moment a collection is
created on a real cluster under an identity that later changes — which is the
sharpest available statement of why F-10 is sequenced first:

> Create the collection before the identity is final, and the collection dies
> with the identity.

### 1.3 Blast radius

| What changes | Why |
|---|---|
| Program bytes | `declare_id!` is compiled in |
| Artifact SHA-256 `ad9ffb02982d07d5…` | consequence of the above |
| `config` PDA | `find_program_address(["config"], program_id)` |
| **Every `position` PDA** | `["position", asset]` + program_id |
| Every `mint_allow` PDA | `["mint_allow", mint]` + program_id |
| **Every vault address** | the vault is the ATA of the position PDA, so it moves when the PDA moves |
| Every golden address in both harnesses | derived at test time, so they follow automatically — but any hard-coded expectation does not |
| The IDL's `address` field | generated from `declare_id!` |

Note what does **not** change: no account layout, no instruction encoding, no
Anchor discriminator (those are `sha256("global:<handler>")`, independent of
the program ID). So the migration is mechanical, not semantic — which is good
news, and is why it is cheap to do correctly and expensive to do late.

### 1.4 Why this blocks the audit, not just the deployment

An audit's value is that it covers *the bytes that will run*. Today the only
artifact that exists is one that cannot be deployed anywhere. Auditing it
would produce a report about an artifact that is guaranteed to be replaced.

**Required order: decide the identity → rebuild → re-baseline → re-run every
suite → then audit → then deploy.** In any other order the audit result does
not apply to the deployed program.

It also blocks the *genuine loader deployment* evidence that would distinguish
the validator harness from LiteSVM — see `validator-results.md`. Both existing
harnesses bypass the loader precisely because no key exists.

---

## 2. The decision: which address ships

`REQUIRES OWNER DECISION.` Three options. I have a recommendation; I am not
taking the decision.

### Option 1 — Adopt the existing build keypair `2aczuNTKm5sT…`

| | |
|---|---|
| Cost | zero — the key already exists |
| Risk | **the key lives in `target/deploy/`, which is git-ignored and is deleted by `cargo clean`.** It has existed on one developer workstation, in plaintext, for the life of the project. Its exposure history is unknown and unknowable. |
| Verdict | **Acceptable for devnet. Not acceptable for mainnet.** |

A production program's upgrade identity must not be a key that a routine
`cargo clean` can destroy and a stray backup can leak. If it is lost, the
address can never be deployed to again; if it leaks before the authority is
moved to a multisig, an attacker can deploy *first*.

### Option 2 — Generate a fresh keypair for production ← **recommended**

| | |
|---|---|
| Cost | one `solana-keygen new`, performed by the owner |
| Risk | controlled: the key is created where it will live, with a known exposure history |
| Verdict | **recommended** |

The program keypair is only needed for the *initial* deploy. Immediately after
that, `--upgrade-authority` moves control to the multisig and the program
keypair becomes inert for upgrades. That makes a one-time ceremony the right
shape: generate, deploy, hand over, archive offline.

### Option 3 — Grind a vanity address (`phew…`)

| | |
|---|---|
| Cost | `solana-keygen grind` CPU time; a 4-character case-insensitive prefix is minutes, longer prefixes grow exponentially |
| Risk | none beyond Option 2, **provided the grind runs on the owner's own trusted machine.** Never use a third-party vanity service: it has seen the private key. |
| Verdict | acceptable; cosmetic |

A vanity prefix is a real usability benefit for a protocol users will see in
explorers — `PhewLock1111…` was presumably chosen for exactly that reason. If
it is wanted, grind it **now**, before the re-baseline, so the identity change
happens once rather than twice.

### Recommendation

**Option 2, or Option 3 if a vanity prefix is wanted.** Use Option 1's
existing key for devnet rehearsal only, and treat it as compromised-by-default.

Two identities, deliberately:

| Environment | Identity |
|---|---|
| devnet / local rehearsal | the existing `2aczuNTKm5sT…`, disposable |
| mainnet | a fresh or ground key, generated by the owner, never on a build machine |

This costs one extra rebuild and buys a production key with a clean history.

---

## 3. Keypair custody

Applies to whichever key becomes the mainnet identity.

| Requirement | Detail |
|---|---|
| Generation | on the owner's trusted machine, by the owner. Not in CI, not in a container, not by this agent. |
| Storage | offline. Hardware wallet or an encrypted offline medium, with a tested restore. |
| Copies | at least two, geographically separated, both tested. |
| Never | in git, in `target/`, in a `.env`, in a password manager that syncs to a browser, in CI secrets, or in any cloud KMS reachable by automation. |
| Scope | used **once**, for the initial deploy, then archived. Upgrades are authorised by the multisig, not by this key. |
| Rotation | impossible. The address *is* the public half. Losing the private key after the authority has moved to the multisig is survivable (the multisig upgrades); losing it before is not. |
| Disclosure | the **public** address is published and verified. The private key is never written to a log, a document, a commit or a chat message. |

**This document deliberately contains no private key material and no path from
which one could be reconstructed.** The one public address printed above is
public by definition.

---

## 4. Full reference map — every site to change

Enumerated from the repository, not from memory:

```
grep -rn "PhewLock11111111111111111111111111111111111" \
  --include="*.rs" --include="*.toml" --include="*.yml" --include="*.md"
```

### 4.1 Authoritative source — must change

| File | Line | Role |
|---|---|---|
| `programs/phew-lock/src/lib.rs` | 39 | `declare_id!` — **the only semantically load-bearing occurrence** |
| `Anchor.toml` | `[programs.localnet]` | `phew_lock = "…"` |

### 4.2 Test harness constants — must change together

| File | Role |
|---|---|
| `tests/integration/src/lib.rs` | `LOCK_ID` const; every PDA in the LiteSVM suite derives from it |
| `tests/validator/src/enc.rs` | `LOCK_ID` const (duplicated by design — R26 isolation) |
| `tests/integration/tests/smoke.rs` | asserts the loaded program id |
| `tests/integration/tests/protocol.rs` | asserts the loaded program id |
| `tests/validator/src/rpc.rs` | **test fixtures only** — a fake log line in a unit test. Cosmetic, but it should match or the test reads as if it were real output. |
| `tests/validator/src/lib.rs` | the doc-comment's example `solana-test-validator` command |

### 4.3 CI — 3 occurrences

`.github/workflows/verify.yml`: the `--bpf-program` argument, the
`solana program show` loop, and the byte-comparison step.

### 4.4 Documentation — update after the decision

`upgrade-authority-policy.md` §2, `closure-phase-report.md` F-10,
`validator-results.md`, and this document.

### 4.5 Backend / client — nothing hard-coded today

Verified: `backend/src/modules/reconcile/service.ts` takes `programId` as a
constructor argument, and no program ID literal appears anywhere under
`backend/src/`. **This is the correct pattern and should be preserved** — the
program ID belongs in configuration, not in source. It is the reason the
backend needs no change at all.

### 4.6 Recommended structural improvement

The ID is currently a literal in four Rust files. After the migration it will
be a *different* literal in four Rust files, with the same drift risk. Both
harnesses should read it from one place — ideally an `include_str!` of a single
`program-id.txt`, or `env!` at build time — so a future change cannot leave one
harness pointed at the old address while the other passes.

Not done in this phase: it touches the test harnesses, and it should land with
the migration rather than before it.

---

## 5. Migration procedure

Execute **only after** the §2 decision. Steps 1–3 are the owner's.

1. **Owner generates the keypair** (`solana-keygen new -o <offline path>`, or
   `solana-keygen grind`). Records the **public** address. Stores the secret per
   §3. Does not share it.
2. **Owner provides the public address only.**
3. **Owner confirms** the address in writing, as the mainnet identity.
4. Update `lib.rs:39` and `Anchor.toml`.
5. Update the four harness constants and the CI occurrences (§4).
6. `cargo build-sbf`. **Expect `scripts/check-artifact.sh` to FAIL** — that is
   the tripwire working correctly, not a problem.
7. Re-baseline `docs/security/artifact-baseline.json` with the new hash and a
   written justification, as `remaining-risks.md` §1.3 requires.
8. Confirm reproducibility: two clean rebuilds, identical SHA-256.
9. Re-run **everything**: 158 backend unit, 18 db, 29 auth, 13 role, 23 http,
   13 reconcile, 14 + 8 SQL, 61 LiteSVM, 7 harness unit. All must stay green —
   the PDAs move, so a suite that hard-codes an address will fail here, which
   is the point of running them.
10. Re-run every gate: SBF stack, `cargo deny`, crypto backend, artifact.
11. Regenerate and commit the IDL; confirm its `address` field matches.
12. **Devnet rehearsal** with the disposable key, including a genuine
    `solana program deploy`, a `--upgrade-authority` handover, and the §7
    verification.
13. Only then: audit, and separately, mainnet.

### 5.1 What must NOT happen

- Deploying the current artifact at `2aczuNTKm5sT…` (every instruction → 4100).
- Re-baselining the artifact hash without a written justification.
- Changing the ID in `lib.rs` but not in a harness — one suite would then test
  a program nobody deploys.
- Generating the production key in CI, in a container, or by this agent.
- Any mainnet action before the upgrade-authority decisions
  (`upgrade-authority-policy.md` §9) are also settled. The two decisions are
  coupled: the deploy and the authority handover should be one session.

---

## 6. Genuine loader deployment — the evidence this unblocks

Currently **`BLOCKED`**. Once the identity is settled, these become testable
for the first time, and they are the only things that distinguish a real
deployment from a preload:

| Check | Why it needs the key |
|---|---|
| `solana program deploy` succeeds | the loader requires the program keypair's signature |
| the program account is owned by `BPFLoaderUpgradeab1e1111…` | a preload is owned by loader-v2 |
| a `ProgramData` account exists | only the upgradeable loader creates one |
| `upgrade_authority` is the expected key | there is no authority on a preload |
| instructions actually execute | proves `declare_id!` matches the deployed address — i.e. **no 4100** |
| PDAs derived off-chain match the ones the program writes | catches a half-finished migration |
| `solana program dump` == the hash-gated artifact | already covered for preloads; now also for a real deploy |
| an upgrade, and an authority transfer, both succeed | rehearses the §5 of the upgrade policy |

These must be a **separate CI test category** from the preload checks, and must
never be reported under one "validator tested" label. See
`validator-results.md`.

---

## 7. Independent verification of the final identity

So that a third party can confirm the deployed program is the audited one,
without trusting us:

1. **Publish** the program ID, the artifact SHA-256, the exact commit, and the
   toolchain versions (`platform-tools v1.52`, Anchor 0.31.2).
2. **Reproducible build**: a third party runs `cargo build-sbf` at that commit
   and obtains the same SHA-256. Already demonstrated byte-reproducible across
   two clean rebuilds and across a host `rustc` upgrade
   (`remaining-risks.md` §1.1–1.2).
3. **On-chain comparison**: `solana program dump <id>`, trim to the built
   length, compare hashes. The CI validator job already performs exactly this
   comparison and is the tool to reuse.
4. **Authority check**: `solana program show <id>` reports the expected
   `Authority` — the multisig, not an individual.
5. **`security_txt`** in the program, carrying the contact, the policy URL and
   the source repository, so the on-chain artifact points back at all of the
   above. Currently missing (F-17).
6. **PDA spot-check**: derive `config` and a known `position` independently and
   confirm they match live accounts.

Steps 2–4 are mechanical and should be published as a verification script so
"verify it yourself" is a command, not a paragraph.

---

## 8. Status

| Item | Status |
|---|---|
| F-10 root cause established, with source evidence | ✅ `IMPLEMENTED` (analysis) |
| `DeclaredProgramIdMismatch` consequence verified in the pinned Anchor source | ✅ |
| Full reference map enumerated from the repository | ✅ |
| Blast radius (bytes, hash, all PDAs, vaults) established | ✅ |
| Custody requirements defined | ✅ |
| Migration procedure written | ✅ |
| Independent-verification procedure written | ✅ |
| **The identity itself** | 🔴 **`REQUIRES OWNER DECISION`** (§2) |
| Keypair generated | ❌ not done, and not this agent's to do |
| Source changed | ❌ deliberately not changed |
| Artifact re-baselined | ❌ blocked on the decision |
| Genuine loader deployment validated | 🔴 `BLOCKED` by the above |

**Nothing irreversible has been done.** No key was generated, no ID changed, no
artifact re-baselined, nothing deployed.
