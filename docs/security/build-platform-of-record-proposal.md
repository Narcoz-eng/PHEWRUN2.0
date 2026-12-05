# Proposal — A Single Build Platform of Record

**Status: PROPOSED. NOT OWNER-APPROVED. Nothing has been changed on the
strength of it.**
`program-identity.json` still records the Windows artifact
`ec991eb9e4256ed2f282ffe7729df7f9d7faedf8b0fe9c89dfb75814ca5736c7`, and
`trim-paths` has **not** been applied.

Written 2026-12-05 because REPRO-1's diagnosis points at a policy question
rather than a build flag.

---

## 1. The problem, stated as narrowly as the evidence allows

One commit, `20c1f61`, produces two different binaries:

| Platform | SHA-256 |
|---|---|
| Windows, local, 4 builds | `ec991eb9…` |
| Linux, GitHub Actions run #19 | `5db73c4a…` |

Same `Cargo.lock`, same `cargo build-sbf`, same `platform-tools v1.52`, same
`rustc 1.100.1`.

**Confirmed:** 40 directory-separator bytes across 19 `.rodata`
panic-location strings. **Insufficient** — flipping them yields a third hash.

**Ruled out by measurement:** absolute workspace path (a build at an entirely
different path is byte-identical), `-C metadata` (no symbol table), other
absolute paths (zero occurrences), dependency resolution.

**Leading hypothesis:** the artifact carries five copies of
`D:\a\platform-tools\platform-tools\c\out\rust\library\…` — Azure **Windows**
runner paths baked into the **prebuilt Rust std** that platform-tools ships.
If the Linux toolchain ships a std built on a Linux runner, those strings
differ in **length**, and `.rodata` is a merge-strings section, so everything
after them shifts.

**Not confirmed.** The decisive measurement is now in CI
(`dist/embedded-paths.txt`) and needs one run.

---

## 2. Why Windows/Linux byte-identity may be impractical

If §1's hypothesis holds, the divergence lives **inside a prebuilt artifact we
do not compile**.

* `trim-paths` and `--remap-path-prefix` rewrite paths *as recorded while
  compiling a crate*. The std was compiled months ago on someone else's
  machine; its strings are already inside the shipped `.rlib`.
* Rewriting them would mean building std from source per host
  (`-Zbuild-std`), which `cargo build-sbf` does not do and which would change
  the artifact far more than the problem it solves.
* So the achievable property is not "the same bytes everywhere". It is **"the
  same bytes on a named platform, reproducible by anyone who uses it"**.

That is also the property that actually matters. Nobody deploys from this
Windows laptop. An auditor will not reproduce this Windows laptop. What an
auditor needs is an environment they can stand up and get the same hash from.

**Honest counterweight:** if the measurement disproves the hypothesis — if the
Linux binary also carries `D:\a\…` paths — then the divergence is somewhere
else, possibly in `.text`, and that would be a more serious finding than a
policy question. **This proposal should not be adopted before that
measurement.** It is written now so the decision is ready, not so it can be
taken early.

---

## 3. The proposal

**Linux GitHub Actions becomes the sole authoritative build platform.** The
artifact of record is the one the `program` job builds and publishes. Windows
builds remain a development convenience with no evidential standing.

Grounds that are already true, not invented for this proposal:

* The workflow's own header states *"Linux CI is the authoritative test
  environment."* This aligns the artifact with the tests.
* Deployment will happen from Linux.
* **Level-F evidence already exists only for the Linux artifact.** Run #19's
  63 tests ran against `5db73c4a…`. Designating Linux makes the tested
  artifact and the recorded artifact the same object — which they are not
  today, and that mismatch is the sharpest open problem in F-10.
* An auditor can reproduce a pinned Linux container. They cannot reproduce
  this host.

### 3.1 How an auditor reproduces it

1. Check out the exact commit recorded in `program-identity.json`.
2. Start the pinned image from `dist/toolchain-manifest.txt`
   (`runner-image` + `version`), or a container pinned by digest.
3. Install the Solana release pinned in the workflow's `SOLANA_VERSION`.
4. `cargo build-sbf` with no `RUSTFLAGS` — asserted unset by
   `check-crypto-backend.sh`.
5. `sha256sum target/deploy/phew_lock.so` and compare with the manifest.

Step 2 is the weak link today: `ubuntu-latest` is a **moving** label. GitHub
rotates the image, and a rotation can change system libraries. This is why
§3.2 exists and why this proposal is not complete without it.

### 3.2 How the environment is pinned

| Element | Today | Under this proposal |
|---|---|---|
| Runner image | `ubuntu-latest` — moving | pin `ubuntu-24.04`, and record `ImageOS`/`ImageVersion` in the manifest |
| Solana release | `SOLANA_VERSION: "3.1.14"` | keep, and additionally record the `src:` revision, which run #19 proved differs under one version string |
| platform-tools | implied by the installer | record the resolved version **and** the embedded-path fingerprint from `dist/embedded-paths.txt` |
| Rust | `dtolnay/rust-toolchain@stable` — moving | the SBF build uses platform-tools' own rustc; the host toolchain only runs `cargo`, but it should still be pinned for the manifest to mean anything |
| `Cargo.lock` | committed | already hashed into the manifest |

**`ubuntu-latest` and `stable` are both moving targets.** Keeping them while
claiming reproducibility would be the same category of error as calling four
same-host builds "reproducible". Pinning them is part of the proposal, not an
optional extra.

### 3.3 How the artifact is attested

Already implemented in the seven commits under audit:

* the `program` job publishes `dist/phew_lock.so`, its SHA-256,
  `toolchain-manifest.txt` and `embedded-paths.txt`;
* the `validator` job **downloads** that exact binary, verifies the hash
  before use, and records `artifact-under-test=` beside every report;
* no job other than `program` builds the program for validator evidence.

Still missing, and worth saying: **nothing is cryptographically signed.** The
attestation is "GitHub says this artifact came from this run". A stronger
form, such as Actions' provenance attestations, would be a separate decision.

### 3.4 How the hash is tied to the commit and the evidence

`toolchain-manifest.txt` carries `commit=$GITHUB_SHA`,
`cargo-lock-sha256`, `source-tree-sha256` and `artifact-sha256` in one file,
published with the binary. `versions.txt` carries `artifact-under-test=` in
the validator job. A reader can therefore answer *"which source produced the
binary these tests ran against"* from the artifacts alone.

### 3.5 How future toolchain changes are reviewed

1. A change to `SOLANA_VERSION`, the runner image, or the Rust toolchain is a
   reviewed change, not a drive-by.
2. It will change the artifact hash, so it goes through the existing artifact
   approval path with a written reason — the same mechanism that caught the
   `litesvm` dev-dependency changing the binary.
3. `dist/embedded-paths.txt` is a cheap fingerprint of the shipped std; a
   change there with no source change is a toolchain change, visible without a
   byte diff.

---

## 4. What adopting it would change

| Item | Change |
|---|---|
| `program-identity.json` | `candidate_sha256` becomes the Linux artifact; the Windows hash moves to a development note |
| `artifact-baseline.json` | the eventual `--approve` records the Linux hash |
| F-10 | the "one commit, two artifacts" objection resolves — the recorded artifact becomes the tested one |
| REPRO-1 | narrows from "builds diverge" to "Windows builds have no evidential standing, and here is the measured reason" |
| Windows development | unaffected for building and testing; its hashes simply stop being evidence |

**What it does not change:** nothing about the program, the identity, the PDAs,
custody, redemption, or any gate. It is a change to which measurement counts.

---

## 5. What I am not proposing

* **Not** applying `trim-paths` — it addresses the confirmed 40-byte
  contributor but not §1's hypothesis, it changes the artifact, and it needs
  its own authorization and its own two-platform measurement.
* **Not** `--remap-path-prefix` — `check-crypto-backend.sh` asserts
  `RUSTFLAGS` is unset so a crypto backend cannot be swapped in. Using it
  would mean weakening a security gate to fix a reproducibility problem. That
  trade is not worth making and the gate stays as it is.
* **Not** editing `program-identity.json` now. The manifest keeps the Windows
  hash until the owner approves this policy **and** the Linux artifact has
  been verified against it.
* **Not** claiming reproducibility has been demonstrated. It has not, on any
  platform, by anyone other than this host.

---

## 6. The decision requested

1. Measure first: authorize one CI run so `dist/embedded-paths.txt` and
   `dist/toolchain-manifest.txt` exist and the hypothesis is settled.
2. Then decide on the platform of record.
3. Then, separately, decide on `trim-paths` and on pinning `ubuntu-latest`.

Step 1 requires a push. Steps 2 and 3 should not be taken before step 1.
