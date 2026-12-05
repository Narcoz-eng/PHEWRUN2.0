# Program Identity — Owner Decision Brief (F-10)

**Action required: choose one of three options.** Nothing proceeds until then.

Date: 2026-12-01 · Full technical analysis:
[`program-identity.md`](program-identity.md). This document is the decision
itself, not the analysis.

> **Nothing has been done.** No key generated, no `declare_id!` changed, no
> artifact rebuilt, no deployment. Those actions wait on your signature in §5.

---

## 0. Status — 2026-12-05: MIGRATED

> **This decision is executed.** The owner reported **PASS** on the local
> keypair verification, authorized the migration, and it is complete in
> source and in the artifact. `program_id` is
> `C1Hcck3u7xMnLQKCWBEbdURZPA6ivJXfYPw8a176Esuk`, manifest status
> `FINAL`. See [`f10-migration-report.md`](f10-migration-report.md) for
> the changed-file list, the old-to-new PDA mapping, the reproducibility
> result and the three reasons F-10 is nevertheless still open.
>
> Everything below is retained as the record of how the decision was
> reached, including the parts that were true only before the PASS
> arrived.

## 0. Status — 2026-12-05: the address arrived before the verification

Option 2 was approved on 2026-12-03. On **2026-12-05 the owner supplied the
fresh public Program ID**:

```
C1Hcck3u7xMnLQKCWBEbdURZPA6ivJXfYPw8a176Esuk
```

Recorded in [`program-identity.json`](program-identity.json) under
`decision.owner_supplied_address`. **`program_id` is deliberately NOT yet
changed and `status` remains `PROVISIONAL`**, because the owner's local
verification has not yet been reported back.

### 0.1 Section 2 validation — executed, all seven checks pass

Run locally on 2026-12-05 against the address alone. **No key material of any
kind was involved**; every one of these is a property of the public address.

| # | Check | Result |
|---|---|---|
| 1 | Decodes as canonical base58 | ok |
| 2 | Decodes to exactly 32 bytes | ok — `a383577f0c004cb49db616d7d06cfb5fc76ac5d6066a24347442be762522e193` |
| 2 | Re-encodes to the identical string | ok — canonical, not a padded or ambiguous form |
| 3 | Is a valid ed25519 point | ok — `x²` is a quadratic residue, so the compressed point decompresses |
| 4 | Differs from the provisional `PhewLock1111…` | ok |
| 5 | Is neither retired identity | ok — not `PhewLock1111…`, not `2aczuNTKm5sT…` |
| 6 | Is not a known foreign program ID | ok |
| 7 | Absent from all nine scanned configuration sources | ok — nothing to collide with |

**The one that matters, stated precisely.** Check 3 says the address is *on the
curve*, which is exactly what the retired `PhewLock1111…` literal also was
(§2.5). On-curve is **not** evidence that a key exists in anyone's hands — it is
only evidence that one could. The whole of F-10 is the gap between those two
statements, and **no local check I can run closes it.** Only the owner, holding
the file, can.

### 0.2 What is still missing, and why it is not a formality

The owner must run, on their own machine:

```bash
python3 scripts/check-program-identity.py \
    --keypair <path to the owner-held keypair> \
    --expect  C1Hcck3u7xMnLQKCWBEbdURZPA6ivJXfYPw8a176Esuk
```

and report the one line beginning `build keypair public address`.

**Why `--expect` had to be added first.** Without it the command could not
succeed even with a correct key. Check 7 compares the keypair's public half
against the manifest's `program_id`, which is still the retired
`PhewLock1111…` — so the owner would have read
`keypair is C1Hcck…, approved identity is PhewLock111…`, a correct failure that
says nothing about whether the key matches the address. `--expect` retargets
that one check and nothing else; four regression cases now hold it to that,
including one asserting it does **not** loosen the artifact check.

**What the verification establishes that nothing else can.** That the address
written into `declare_id!` is one the owner can actually sign for. If it is not,
the migration would replace an identity nobody can control with a *different*
identity nobody can control — the same defect, newly minted, and this time with
the appearance of having been fixed.

### 0.3 Still blocked, by the owner's own stop condition

Per §1 of the execution plan, until the owner reports **PASS**:
`programs/` untouched, `declare_id!` unchanged, PDA derivations unchanged,
deployment configuration unchanged, no Squads governance, no `--approve`, no
push, no deploy. All of that holds as of this commit.

---

## 1. What you are deciding, in one paragraph

`programs/phew-lock/src/lib.rs:39` declares the program's address as
`PhewLock11111111111111111111111111111111111`. That string was typed by hand;
**no private key for it exists or can ever be produced.** A program can only be
deployed by signing with its address's private key, so the program as written
cannot be deployed anywhere. You are choosing which address it ships under.

It is not a configuration change. Anchor compiles the declared address into the
binary and checks it at runtime
(`anchor-syn-0.31.3/src/codegen/program/entry.rs:51`), so deploying today's
artifact under a different key would load successfully and then fail **every
instruction** with `DeclaredProgramIdMismatch` (4100). The source must change,
which changes the bytes, which changes the pinned artifact hash and **every PDA
in the system — including every vault address**.

---

## 2. The three options, across the six dimensions

### Option 1 — adopt the existing build keypair `2aczuNTKm5sToz7wRLVLTGuFV8PzheH66aUheTvYc9Lb`

| Dimension | Assessment |
|---|---|
| **Key ownership** | Already exists at `target/deploy/phew_lock-keypair.json`, generated automatically by `cargo build-sbf`. Currently held by whoever has the developer workstation. |
| **Security** | 🔴 **Weak.** It has sat in plaintext in a build directory for the life of the project. Its exposure history is unknown and unknowable — backups, sync clients, crash dumps. It lives in a **git-ignored** directory that `cargo clean` deletes, so it can be destroyed by a routine command. If it leaks before the upgrade authority moves to a multisig, an attacker can deploy to that address first. |
| **Reproducibility** | Fine. The address is fixed; builds are already byte-reproducible. |
| **Deployment implications** | Fastest path — deploy today. But the key doubles as the initial upgrade authority, so a weak key is a weak authority until handover completes. |
| **PDA migration** | Full migration required: new bytes, new artifact hash, new `config`/`position`/`mint_allow` PDAs, **new vault addresses**. Identical cost to the other two options. |
| **Long-term upgrade authority** | Acceptable *only* if the authority is transferred to the multisig in the same session as the deploy. Until then the protocol has a single-EOA authority held by a key of unknown provenance. |
| **Verdict** | **Devnet only.** Treat as compromised-by-default. |

### Option 2 — generate a fresh keypair for production ← **recommended**

| Dimension | Assessment |
|---|---|
| **Key ownership** | You generate it, on your own trusted machine, with `solana-keygen new`. Nobody else — including this agent — ever sees it. |
| **Security** | ✅ **Strongest.** Known provenance, known exposure history (none), created where it will live. Stored offline per the custody rules in `program-identity.md` §3: hardware or encrypted offline medium, two geographically separated copies, both restore-tested. |
| **Reproducibility** | Identical to the others. The address is a constant in source; builds stay byte-reproducible and the hash is re-baselined once. |
| **Deployment implications** | One extra step (a key ceremony) before deploy. The key is needed **once**, for the initial deploy, then archived — upgrades are authorised by the multisig, not by this key. |
| **PDA migration** | Same full migration as every option. |
| **Long-term upgrade authority** | Cleanest. A one-time ceremony — generate, deploy, hand over to the multisig, archive — matches how the key is actually used. |
| **Verdict** | ✅ **Recommended for mainnet.** |

### Option 3 — grind a vanity address (e.g. a `phew…` prefix)

| Dimension | Assessment |
|---|---|
| **Key ownership** | Same as Option 2 — you generate it, via `solana-keygen grind`. |
| **Security** | ✅ Equal to Option 2, **with one absolute condition: the grind must run on your own machine.** Never use a third-party vanity service; it has seen the private key. Grinding does not weaken the key — it is ordinary keypair generation, repeated until the public half matches a prefix. |
| **Reproducibility** | Identical. |
| **Deployment implications** | Adds CPU time before the ceremony. A 4-character case-insensitive prefix is minutes; each additional character multiplies the work by ~58 (case-sensitive) and gets expensive fast. |
| **PDA migration** | Same. |
| **Long-term upgrade authority** | Same as Option 2. |
| **Verdict** | ✅ Acceptable. Cosmetic, and a genuine usability benefit for an address users will see in explorers — presumably why `PhewLock1111…` was chosen in the first place. **If you want it, decide now**, so the identity changes once rather than twice. |

---

## 2.4 The ten dimensions, side by side

Requested explicitly. Dimensions 2, 3, 4 and 7 are **identical** across all
three options and are proven in §2.5 rather than repeated per option.

| # | Dimension | Option 1 — existing build key | Option 2 — fresh key | Option 3 — vanity grind |
|---|---|---|---|---|
| **1** | **Exact technical implementation** | set `declare_id!` to `2aczuNTKm5sT…`; no key ceremony | `solana-keygen new -o <offline>`; set `declare_id!` to the new public address | `solana-keygen grind --starts-with <prefix>:1`; otherwise as Option 2 |
| **2** | **Program ID implications** | identical in kind: the ID is compiled into the binary and checked at entry (`DeclaredProgramIdMismatch` 4100). Any change forces a rebuild. | same | same |
| **3** | **PDA derivation** | **every PDA changes** — proven in §2.5 | same | same |
| **4** | **Vault and position addresses** | **every vault changes**, because a vault is the ATA of the position PDA — proven in §2.5 | same | same |
| **5** | **Key generation and ownership** | 🔴 already exists in `target/deploy/`, git-ignored, plaintext, on one workstation, for the project's whole life. Exposure history **unknown and unknowable**. `cargo clean` deletes it. | ✅ generated by the owner on a trusted machine; nobody else, including this agent, ever sees it | ✅ same as 2; **must be ground locally** — never a third-party vanity service, which has seen the private key |
| **6** | **Upgrade-authority security** | 🔴 the deploy key becomes the initial upgrade authority, so a key of unknown provenance holds total power until handover completes | ✅ clean provenance; used once, then archived; upgrades authorised by the multisig | ✅ same as 2 |
| **7** | **Reproducibility and build** | identical: byte-reproducible builds already demonstrated across two clean rebuilds and a host `rustc` upgrade. One re-baseline of `artifact-baseline.json`, with written justification. | same | same |
| **8** | **Deployment and rollback** | fastest — deploy today. **Rollback of an identity is impossible**: a deployed address is permanent, and a closed program's address cannot be reused. | one extra ceremony step before deploy; same rollback properties | grind time, then as 2 |
| **9** | **Mainnet operational risk** | 🔴 **highest.** If the key leaks before handover, an attacker can deploy to that address first. If it is lost before handover, the address is permanently undeployable. | ✅ lowest: single-use, offline, 2+ tested copies | ✅ same as 2 |
| **10** | **Long-term maintainability** | 🟡 acceptable *only* if handover happens in the same session as the deploy; otherwise the protocol runs on a single EOA of unknown history | ✅ cleanest: the key's only job is the first deploy | ✅ same as 2, plus a recognisable address users can verify in an explorer |

### Explicit identifications, as requested

| Question | Answer |
|---|---|
| **Cleanest long-term identity** | **Option 3**, narrowly — identical security to Option 2 plus an address users can recognise and verify at a glance, which has real anti-phishing value for a protocol holding funds. **Option 2** is equally clean technically. |
| **Lowest operational complexity** | **Option 1.** No ceremony, no grind, no custody procedure. That is its only advantage, and it is bought with dimension 5, 6 and 9. |
| **Greatest migration risk** | **None of the three differ.** The migration is identical in all cases (§2.5). The greatest *operational* risk is Option 1, via key provenance — which is a different thing from migration risk and should not be conflated with it. |
| **Does any option preserve existing PDA addresses?** | **No. None.** Proven by derivation in §2.5. Any claim of address preservation would be false. |

## 2.5 PDA claims, proven by derivation

Not asserted. `find_program_address` takes the program ID as an input, so
changing the ID changes every derived address. Derived with `@solana/kit`
against both candidate IDs, with a fixed asset and mint so the comparison is
like for like:

```
declared (no private key)  PhewLock11111111111111111111111111111111111
  config      EcJg91o79QacTH7PJJdS43NH1qBsJPJx33fkm9buWqqp
  position    GGVW6XpAE2oGqm6p72oGJwBxaLNbVhsureM2ZKYD8z1g
  vault (ATA) 39hCpWGLsz73Rco22fcb54UXezgtLnWPtFvjyfy4jhsK

build keypair              2aczuNTKm5sToz7wRLVLTGuFV8PzheH66aUheTvYc9Lb
  config      EKkFfnCb9gBUhcRWXWG3hSq5BoNPJbaLyVVKSXJHegV8
  position    AAD1r6dXrstfc5Q6wcrTJp3HudpNgNiTbzQ3Uv9iPMnX
  vault (ATA) Cb29GWPsYHkJhj8zmPKycQ88owmcZq84JquEa1uXiw1a
```

**All three differ completely.** No shared prefix, no relationship — a PDA is a
hash, so a one-byte change in any seed input redistributes the output.

Cross-check that the derivation matches what the program actually computes:
the `config` PDA under the declared ID,
`EcJg91o79QacTH7PJJdS43NH1qBsJPJx33fkm9buWqqp`, is the same value the live
R1-15 test prints from the running program
(`tests/integration/tests/coreplugins.rs`, "asset → collection → config PDA").
So this is the derivation the protocol uses, not a parallel calculation.

Code-level evidence for the seeds themselves —
`programs/phew-lock/src/state.rs`:

```rust
pub const CONFIG_SEED: &[u8] = b"config";
pub const POSITION_SEED: &[u8] = b"position";
pub const MINT_ALLOW_SEED: &[u8] = b"mint_allow";
```

and `lib.rs`: `seeds = [POSITION_SEED, asset.key().as_ref()]` with the vault
declared `associated_token::authority = position`. The vault therefore inherits
the position PDA as an ATA seed, which is why it moves too.

### Consequence

Because no PDA is preserved, **there is no migration path for existing
positions** — and none is needed, because nothing has ever been deployed.
Settling F-10 before any deployment is what keeps that true. After a mainnet
deployment, changing the program ID would orphan every live vault, with no
recovery: the PDAs the old program can sign for would no longer be derivable
by the new one.

## 3. What is identical across all three

Worth stating so the decision is made on the dimensions that actually differ:

| Consequence | Applies to |
|---|---|
| `declare_id!` + `Anchor.toml` + 4 harness constants + 3 CI occurrences change | all three |
| Program bytes change | all three |
| Artifact hash `ad9ffb02982d07d5…` changes; `check-artifact.sh` **will fail** until re-baselined with a written justification | all three |
| `config`, every `position`, every `mint_allow` PDA changes | all three |
| **Every vault address changes** (the vault is the ATA of the position PDA) | all three |
| All 344 tests must be re-run; the suite is what catches a hard-coded address | all three |
| IDL regenerated | all three |
| Audit must happen **after** this, not before | all three |

Nothing is preserved by choosing Option 1. It saves a key ceremony and costs a
key of unknown provenance.

---

## 4. Recommendation

**Option 2, or Option 3 if a vanity prefix is wanted — with Option 1's existing
key used for devnet rehearsal only.**

Two identities on purpose:

| Environment | Identity |
|---|---|
| devnet / local rehearsal | existing `2aczuNTKm5sT…`, disposable, assumed compromised |
| mainnet | fresh or ground, generated by you, never on a build machine |

Cost: one extra rebuild. Benefit: a production key with a clean history, and a
devnet environment you can treat carelessly without consequence.

### 4.1 Coupled decision

The program identity and the upgrade authority should be settled **together**,
because the deploy and the authority handover must happen in one session. A
deploy followed by "we'll move it to the multisig tomorrow" is a single-EOA
authority holding real funds for a day. See
[`upgrade-authority-policy.md`](upgrade-authority-policy.md) §9 for the six
authority decisions.

---

## 5. Sign-off

Fill this in, or tell me the answers and I will record them here.

```
PROGRAM IDENTITY DECISION

  Option chosen:           [ ] 1 existing key   [ ] 2 fresh key   [ ] 3 vanity grind

  Mainnet program ID:      ____________________________________________
                           (PUBLIC address only — never the private key)

  Vanity prefix wanted:    [ ] no    [ ] yes, prefix: ______________

  Devnet identity:         [ ] reuse 2aczuNTKm5sT…    [ ] separate: ____________

  Key custody confirmed:   [ ] generated on a trusted machine by the owner
                           [ ] stored offline, 2+ separated copies
                           [ ] restore tested
                           [ ] absent from git, CI, .env and any cloud KMS

  Artifact re-baseline authorised:   [ ] yes

  Authorised by:  ______________________    Date: ____________
```

### 5.1 What I will do once this is signed, and not before

1. Change `declare_id!` and `Anchor.toml` to the approved **public** address.
2. Update the 4 harness constants and 3 CI occurrences; add the single-source
   improvement so the address cannot drift between harnesses again.
3. Rebuild; confirm two clean rebuilds produce an identical hash.
4. Re-baseline `artifact-baseline.json` with a written justification.
5. Re-run all 344 tests and every gate.
6. Add `security_txt` (F-17).
7. Regenerate the IDL and confirm its `address`.
8. Report the new hash and every moved PDA.

### 5.2 What I will not do, with or without this signature

- Generate, store, handle or display a private key.
- Deploy anywhere, including devnet, without separate explicit authorisation.
- Choose `--final`, or any irreversible deployment option.
- Push to `main`, or open a pull request.

---

## 6. Cost of delay

| Blocked by this decision | Impact |
|---|---|
| Genuine upgradeable-loader deployment validation (category E) | the one evidence class that distinguishes the validator harness from LiteSVM |
| External audit | an audit of today's artifact reviews bytes that are guaranteed to be replaced |
| Any deployment, devnet included | the program cannot be deployed at its declared address |
| `security_txt` | lands with the same rebuild |

Not blocked: everything in roadmap S1 (reconciliation), S3 (deployment
isolation), the remaining validator scenario coverage, and the NFT engine
workstream. **This decision gates the protocol's release path, not the
engineering queue.**
