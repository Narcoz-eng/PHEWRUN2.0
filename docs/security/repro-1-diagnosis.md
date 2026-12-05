# REPRO-1 — Cross-Platform Build Divergence: Diagnosis

**Investigated 2026-12-05** at HEAD `6142ba4`, working tree clean.
`programs/`, `Cargo.lock` and `Anchor.toml` verified unchanged since `a7e7f11`
(`git diff --stat a7e7f11..HEAD --` over all three: empty). Program ID
unchanged. No keypair generated. Nothing deployed, nothing approved.

| | SHA-256 |
|---|---|
| Local, Windows | `ec991eb9e4256ed2f282ffe7729df7f9d7faedf8b0fe9c89dfb75814ca5736c7` |
| CI, Linux (run #19) | `5db73c4abf9081de5f499b577b10a3a37689e12e7146695bb6b5cbb2ed111630` |

**Status: cause not resolved. One contributor confirmed, one strongly
supported, five ruled out.**

---

## 1. §2 — the CI binary cannot be recovered. Permanently.

Not an authentication problem. **The `.so` was never uploaded.**

`validator-evidence` publishes `path: artifacts/`, and every file written there
is a log:

```
artifact-gate.log  compute-units.txt  deployed.txt  harness-build.log
phew-account.txt   phew-deployed.txt  validator-scenarios.log
validator-scenarios.raw.log  validator.log  versions.txt
```

The artifact is **12,567 bytes**; the binary is **448,160**. No `cp` of any
`.so` into `artifacts/` exists in the workflow.

So the binary comparison §3 asks for **cannot be performed on run #19 by
anyone**, including with full credentials. No locally rebuilt binary was
substituted.

**Fixed for future runs** — the `program` job now publishes
`dist/phew_lock.so` plus its SHA-256 as the `deployable-artifact` artifact
(§7 work, below). The next run makes this diagnosis finishable.

---

## 1a. Status of each claim, 2026-12-05

Separated because they are different claims and an earlier report of mine ran
them together.

| Claim | Status |
|---|---|
| Diagnostic instrumentation exists | **IMPLEMENTED LOCALLY** |
| It has run in GitHub Actions | **NOT EXECUTED** |
| Prebuilt-std path hypothesis (§2.2) | **UNCONFIRMED** |
| Ruled-out causes (§2.3–2.6) | **MEASURED LOCALLY** — these are confirmed |
| Confirmed contributor (§2.1) | **MEASURED LOCALLY** |
| Independent reproduction, any platform | **NOT DEMONSTRATED** |
| Linux platform-of-record policy | **PROPOSED, NOT APPROVED** |
| `trim-paths` | **PROPOSED, NOT APPLIED** |

I previously wrote that the hypothesis was "measured in CI". It is
**instrumented**, not measured: the step that would count the path strings is
in the workflow and has never run. That is the same category of overstatement
as calling four same-host builds "reproducible", and it is corrected here
rather than quietly reworded.

---

## 2. §3 — classified findings

### 2.1 CONFIRMED: embedded source paths differ by separator

All path strings live in **`.rodata`**, not `.text`:

| String | Occurrences | Section |
|---|---|---|
| `programs\phew-lock\src\lib.rs` | 2 | `.rodata` |
| `programs\phew-lock\src\state.rs` | 1 | `.rodata` |
| `src\lib.rs` | 3 | `.rodata` |
| `src\token22.rs`, `src\state.rs`, dependency paths | 13 more runs | `.rodata` |

19 runs, **40 backslashes**, all from `core::panic::Location` records for
crates compiled on this host. On Linux each is `/`.

Length-preserving, so a pure separator change does not shift the section.
**Confirmed as a real difference, and §2.7 shows it is not sufficient.**

### 2.2 STRONGLY SUPPORTED, UNCONFIRMED: platform-tools ships a host-built std

This is the leading hypothesis and it reframes the whole problem.

The artifact contains **5 occurrences** of paths like:

```
0x05f69e  len=72  D:\a\platform-tools\platform-tools\c\out\rust\library\core\src\option.rs
0x05f81c  len=93  D:\a\platform-tools\platform-tools\c\out\rust\library\alloc\src\collections\btree\navigate.rs
0x05f935  len=73  D:\a\platform-tools\platform-tools\c\out\rust\library\alloc\src\string.rs
0x05f9d4  len=78  D:\a\platform-tools\platform-tools\c\out\rust\library\alloc\src\raw_vec\mod.rs
0x05f6e7  len=72  D:\a\platform-tools\platform-tools\c\out\rust\library\alloc\src\slice.rs
```

**`D:\a\` is the Azure *Windows* GitHub Actions runner work directory.** These
strings are not ours and were not produced on this machine: they are baked into
the **prebuilt Rust standard library** that platform-tools v1.52 ships, built
by Anza on a Windows runner.

The Linux platform-tools v1.52 almost certainly ships a std built on a **Linux**
runner, whose paths look like `/home/runner/work/platform-tools/...` — a
**different separator and a different length**.

`.rodata` is flagged `AMS` — **merge, strings**. Change the length of strings
near the start of it and everything after shifts. That would move far more than
40 bytes, which is exactly what §2.7 measured.

**Why this matters more than the diagnosis:** if correct, **no change to our
build configuration can make Windows and Linux agree.** `trim-paths` and
`--remap-path-prefix` rewrite paths recorded while compiling *our* crates. They
cannot rewrite strings already compiled into a prebuilt `.rlib` shipped by the
toolchain. Cross-platform byte-identity would require building std from source
per host, which platform-tools does not do.

**The decisive test**, cheap and available on the next run: check the CI binary
for `D:\a\` versus `/home/runner`.

```bash
strings target/deploy/phew_lock.so | grep -c 'D:.a.platform-tools' || true
strings target/deploy/phew_lock.so | grep -c '/home/runner'       || true
```

Local counts: `D:\a\` = **5**, `/home/runner` = **0**. If CI reports the
mirror image, the hypothesis is confirmed.

### 2.3 RULED OUT: absolute workspace path

**Measured.** `Cargo.toml`, `Cargo.lock` and `programs/` were copied to a
completely different absolute path
(`…/scratchpad/pathprobe/phewrun-elsewhere`) and built with
`cargo build-sbf -- --locked`:

```
ec991eb9e4256ed2f282ffe7729df7f9d7faedf8b0fe9c89dfb75814ca5736c7
```

**Byte-identical.** So the absolute path of the workspace does not reach the
artifact, which also rules out `CARGO_MANIFEST_DIR` leakage and any
path-derived unit-hash effect on the output. Only the *relative* paths in §2.1
are embedded.

### 2.4 RULED OUT: `-C metadata` and compiler unit hashes

The deployable artifact has **no symbol table**:

```
There are 9 section headers
  [1] .text         05f430 bytes  AX
  [2] .rodata       004a64 bytes  AMS
  [3] .data.rel.ro  002050 bytes  WA
  [4] .dynamic      [5] .dynsym (16 entries)  [6] .dynstr  [7] .rel.dyn  [8] .shstrtab
```

`llvm-nm` reports **1 line** total. Unit hashes appear in mangled symbol names,
and there are none to differ. §2.3's identical hash across different paths
confirms it independently.

### 2.5 RULED OUT: absolute paths of any other kind

Counted in the artifact: `C:\` **0**, `C:/` **0**, `Desktop` **0**, `renga`
**0**, `.cargo` **0**, `registry/src` **0**, `PHEWRUN` **0**. The only absolute
paths present are the five prebuilt-std ones in §2.2, which are not ours.

### 2.6 RULED OUT: dependency resolution

Both builds used the committed `Cargo.lock`; the local re-verification used
`--locked`. `Cargo.lock` is unchanged since `a7e7f11`.

### 2.7 CONFIRMED NEGATIVE: separators alone do not explain it

Flipping `\` → `/` in exactly the 19 non-std runs of a **copy** of the local
artifact — length-preserving, so no structural shift:

```
local            ec991eb9e4256ed2f282ffe7729df7f9d7faedf8b0fe9c89dfb75814ca5736c7
after flipping   0f2bc51d66adbe532ce92d9639f8ef04a65e17d8249072428dbf324a8b2f790b
CI               5db73c4abf9081de5f499b577b10a3a37689e12e7146695bb6b5cbb2ed111630
```

A third hash. §2.1 is real and incomplete.

### 2.8 PLAUSIBLE, UNCONFIRMED: a different toolchain build behind one version string

CI reports `solana-cli 3.1.14 (src:3134055b)`; this host reports
`3.1.14 (src:ca2c682f)`. Same version, **different source revision**. The
installer ships platform-tools, so its LLVM and prebuilt std may also differ.
`cargo build-sbf --version` prints `3.1.14` on both with no revision, so the
version strings cannot distinguish them.

Closely related to §2.2 and testable the same way.

### 2.9 NOT INVESTIGATED

`.text` content, `.rodata` content beyond path strings, link order and padding —
all require the CI binary. The local layout is recorded above so that the
comparison is immediate once it exists.

### 2.10 Summary

| # | Candidate | Classification |
|---|---|---|
| 1 | Embedded source-path separators | **CONFIRMED** contributor, insufficient |
| 2 | Prebuilt std carries the toolchain build host's paths | **PLAUSIBLE — leading hypothesis** |
| 3 | Absolute workspace path | **RULED OUT** (measured) |
| 4 | `-C metadata` / unit hashes | **RULED OUT** (no symbol table) |
| 5 | Other absolute paths | **RULED OUT** (zero occurrences) |
| 6 | Dependency resolution | **RULED OUT** (same lock, `--locked`) |
| 7 | Different toolchain build, same version string | **PLAUSIBLE** |
| 8 | Proc-macro-generated constants | **PLAUSIBLE** — weakened by #3 |
| 9 | `.text` / machine code | **NOT INVESTIGATED** — needs the CI binary |
| 10 | Link order and padding | **NOT INVESTIGATED** — needs the CI binary |

**The cause is not resolved and is not being claimed as resolved.**

---

## 3. §4 — path-independent builds: proposal only, NOT applied

### 3.1 The minimal patch

`Cargo.toml` (workspace root), release profile:

```diff
 [profile.release]
 overflow-checks = true
 lto = "fat"
 codegen-units = 1
+# Strip local path prefixes from embedded source locations so the artifact
+# does not depend on where it was built. Addresses the CONFIRMED contributor
+# in repro-1-diagnosis.md §2.1. Does NOT address §2.2.
+trim-paths = "all"
```

Alternative, if `trim-paths` is unavailable in this Cargo:

```
RUSTFLAGS="--remap-path-prefix=$(pwd)=/phew --remap-path-prefix=$HOME/.cargo=/cargo"
```

**`--remap-path-prefix` is the worse option here** and the reason is already in
the repo: `scripts/check-crypto-backend.sh` asserts `RUSTFLAGS` is unset,
because an unexpected `RUSTFLAGS` is how a non-SIMD crypto backend could be
swapped in. Using it would mean weakening a gate to fix a reproducibility
problem. `trim-paths` is a profile setting with no such collision.

### 3.2 What it changes

| Question | Answer |
|---|---|
| Which build configuration changes? | `[profile.release]` in the root `Cargo.toml` only. No dependency, no feature, no source file. |
| Does it affect the artifact? | **Yes, certainly.** It rewrites the `.rodata` strings in §2.1, and their lengths change, so `.rodata` shifts. `ec991eb9…` would be superseded. |
| Does it affect debug information? | The artifact carries no symbol table and is not debugged in place. It changes the **panic message paths**: a panic would report `/phew/programs/phew-lock/src/lib.rs` or similar instead of the local path. |
| Does it change executable code? | **Expected not to.** Path strings are `.rodata`; `.text` should be unaffected except for relocations against moved string addresses. **Expected, not measured** — the verification below is what would establish it. |
| Only metadata? | That is the expectation, and it must be verified rather than assumed, by comparing `.text` size and content before and after. |

### 3.3 How it would be tested on both platforms

1. Record `ec991eb9…` and the CI hash as the pre-change baseline.
2. Apply the patch. Confirm `git diff` is the three added lines.
3. Windows: `cargo clean && cargo build-sbf`, twice. Record and confirm
   determinism.
4. Compare `.text` size and SHA-256 of the `.text` section before and after. If
   `.text` changed, stop — the change is not metadata-only and needs
   explaining.
5. Confirm no local path strings remain:
   `strings … | grep -cE 'PHEWRUN|renga|C:\\\\'` must be 0.
6. Push and let CI build. Record the Linux hash.
7. **Compare Windows and Linux.**
   * Equal → cross-platform reproducibility achieved; §2.2 was wrong.
   * Still different → **§2.2 is confirmed**, and the achievable goal is not
     cross-platform byte-identity.
8. Re-run the full regression set and level F against whichever artifact is
   then designated.

### 3.4 The recommendation this diagnosis actually points to

If §2.2 holds, chasing a single hash across Windows and Linux is chasing
something the toolchain does not offer. The useful property is **one designated
build platform of record, reproducible on that platform, by anyone**.

That platform should be **Linux CI**, for reasons already true:

* the workflow's own header states *"Linux CI is the authoritative test
  environment"*;
* deployment will happen from Linux;
* an auditor can reproduce a Linux build in a container, and cannot easily
  reproduce this Windows host;
* level-F evidence already exists only for the Linux artifact.

That implies a change to `program-identity.json`: `candidate_sha256` should
record the **Linux CI** artifact, with the Windows hash kept as a development
observation. **Not done** — it is a policy change, and the owner's to make.

`trim-paths` remains worth applying regardless, because it removes a real
host dependency and makes the remaining divergence a clean single question.

---

## 4. §6 — loader classification stays at level F

`versions.txt` from run #19:

```
phew_lock loader/owner=BPFLoaderUpgradeab1e11111111111111111111111
deployment-path=upgradeable-loader
```

The `deployment-path` line is produced by a `case` on **one field** — the
account's `Owner:` — in the "assert the deployed program is executable" step.

| Requirement for level E | Status |
|---|---|
| Account owned by the upgradeable loader | ✅ measured |
| A `ProgramData` account exists | ❓ **unknown** |
| Its address is the correct derivation | ❓ **unknown** |
| Its owner is correct | ❓ **unknown** |
| An upgrade authority is present | ❓ **unknown** |
| Deployed through the loader's deploy path | ❌ **no** — started with `--bpf-program` |
| `solana program deploy` executed | ❌ **no** |

**Classification remains level F.** An account can be *owned by* the
upgradeable loader without the loader's write/finalize path ever running.

The four unknowns are all in `artifacts/phew-deployed.txt` and
`phew-account.txt`, which **are** in the run #19 artifact. Supplying those two
files settles this without another run.

### 4.1 The workflow comment is now wrong and is corrected

The comment above that step states that `--bpf-program` *"does NOT go through
the upgradeable BPF loader, so the account has no ProgramData and no upgrade
authority."* On test-validator 3.1.14 the first clause's consequence is at least
partly false — the account **is** owned by the upgradeable loader.

Corrected in place: the comment now records the measurement and keeps the
level-E distinction explicit, rather than asserting an absence that the evidence
contradicts.

**If `ProgramData` does exist, D2's verification surface grows.** An upgrade
authority that exists on a cluster — even a test cluster, even defaulted to the
validator's faucet key — is something to enumerate and verify, not assume
absent. That is a D2 input, recorded as **LOADER-1**.
