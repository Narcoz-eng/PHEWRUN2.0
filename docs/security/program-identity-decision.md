# Program Identity — Owner Decision Brief (F-10)

**Action required: choose one of three options.** Nothing proceeds until then.

Date: 2026-12-01 · Full technical analysis:
[`program-identity.md`](program-identity.md). This document is the decision
itself, not the analysis.

> **Nothing has been done.** No key generated, no `declare_id!` changed, no
> artifact rebuilt, no deployment. Those actions wait on your signature in §5.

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
