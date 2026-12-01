# Remaining Risks & Verification Evidence

**Updated:** 2026-11-29 · Companion to `risk-register.md`. Holds evidence produced during the M2 validation gate and risks discovered by it.

---

## 1. Evidence: deployable artifact reproducibility

### 1.1 The SBF build is byte-reproducible

Two consecutive clean rebuilds, no source change:

```
build A: 03224582a8b1da3b4e93805280bdc9dc35fe231b5bf42ec056f92273fdd2eea2
build B: 03224582a8b1da3b4e93805280bdc9dc35fe231b5bf42ec056f92273fdd2eea2
```

Determinism established. This matters because it makes the next finding
attributable rather than noise.

### 1.2 Host Rust upgrade did **not** change the artifact

| Build | SHA-256 |
|---|---|
| Baseline (rustc 1.95.0) | `f660f54c7204…6b22` |
| After `rustup update stable` → **1.100.1** | `f660f54c7204…6b22` |

**Unchanged.** The deployment toolchain is `platform-tools v1.52` carrying its
own `rustc 1.89.0-dev` under `~/.cache/solana/`, confirmed independent of the
host toolchain. Upgrading the host to satisfy a test dependency did not touch
the on-chain binary.

### 1.3 🔴 **R26 — a dev-dependency silently changed the deployable binary**

| Manifest state | SHA-256 |
|---|---|
| No dev-dependencies | `f660f54c7204…6b22` |
| `+ litesvm`, `+ solana-sdk` as **dev**-dependencies | `03224582a8b1…eea2` |
| Dev-deps moved to an isolated workspace | `f660f54c7204…6b22` ✅ restored |

**Severity: Critical. Likelihood: Certain (it happened).**

**Mechanism.** Cargo unifies semver-compatible versions across an entire
workspace dependency graph. `dev-dependencies` participate in that resolution.
`litesvm` pulls Agave crates that share transitive dependencies with
`anchor-lang`/`anchor-spl`, so adding a *test-only* dependency bumped a crate
that the program itself compiles against — changing the bytes of the binary
that custodies user funds.

**Why it is dangerous.** The artifact an auditor reviews, the artifact CI
builds, and the artifact a developer builds locally can silently differ based
on nothing but test tooling. Nobody would look for it, and `cargo build-sbf`
reports nothing.

**Mitigation, implemented and verified.**

1. Integration tests moved to `tests/integration/`, declared as a **separate
   workspace** (own `[workspace]` table, own `Cargo.lock`), so its resolution
   cannot reach the program's graph. Hash verified restored to baseline.
2. All test dependencies pinned with `=` (`litesvm = "=0.17.0"`,
   `solana-sdk = "=2.2.2"`, `mpl-core = "=0.12.1"`).
3. `scripts/check-artifact.sh` pins the expected SHA-256 and fails the build on
   any change. Changing it requires a documented justification here.

**Residual.** The guard is a tripwire, not a proof of correctness — a
*legitimate* change also trips it and must be consciously re-baselined.

---

## 2. Evidence: mpl-core binary provenance

Used as a security-test dependency, so it is treated as untrusted until verified.

| Property | Value |
|---|---|
| Program ID | `CoREENxT6tW1HoK8ypY1SxRMZTcVPm7R94rH4PZNhX7d` |
| Local SHA-256 | `51d41542456639a01820c747e72b9d3b4ca258930a5bbb7e78db0cda133dc209` |
| Local size | 848,320 bytes |
| **On-chain `Data Length`** | **848,320 bytes — exact match** ✅ |
| Owner | `BPFLoaderUpgradeab1e11111111111111111111111` |
| ProgramData | `9ZC25KLUrfgSoFVgjE1rrydZBbZns58UXi8A8ZhTdGfr` |
| **Upgrade authority** | **`bfQVv6niKVgEURYqQ1beJmiEQQN7MrvLRvk3mZGFubb`** |
| Last deployed in slot | 455,005,931 |
| Cluster / slot at verification | mainnet-beta, slot 475,353,635 |
| Retrieved | `solana program dump -u m` |

**Limitation, stated honestly.** The byte-length match corroborates the dump
but is **not** a cryptographic attestation. A full verification would compare
against a reproducible build of the published mpl-core source at the deployed
commit. Not done. The binary is preserved at `.tmp/mpl_core.so` and pinned by
hash so every test run uses identical bytes.

### 🟡 R27 — mpl-core is upgradeable, not frozen

`Authority: bfQVv6niKVgEURYqQ1beJmiEQQN7MrvLRvk3mZGFubb` — Metaplex can
redeploy Core at any time. Consequences:

- Every R1 result is valid **only for the binary at slot 455,005,931**.
- An upgrade could alter account layout or plugin behaviour beneath us.
- The SBF stack overflows in `hooked` (R25) may be fixed — or may worsen.

**Mitigation:** pin the tested hash; add a CI job that re-dumps mainnet Core
and fails if the hash moves, forcing a re-run of the R1 matrix before anything
ships. Not yet implemented.

---

## 3. Evidence: SBF safety gate

| Test | Result |
|---|---|
| Positive (boxing applied) | `SBF CHECKS PASS`, exit 0 |
| Negative (boxing reverted → known reachable overflow) | `FAIL (reachable): …CreateTokenLock…try_accounts`, exit 1 |

The gate's **first version passed the negative test** — a false negative caused
by CRLF in the toolchain's Windows output making every `grep -F` symbol lookup
miss. Fixed with `tr -d '\r'`, now commented as load-bearing. Had this shipped,
it would have given permanent false assurance on exactly the bug class it
exists to catch.

**Caveat on the reachability method.** Symbol absence after LTO is strong but
not absolute: a function could in principle be inlined into a caller rather
than eliminated, leaving no symbol while the code still executes. For the three
mpl-core functions this is implausible — all exceed the 4 KB frame alone, so
inlining them into a caller would make the caller overflow and be reported in
turn, and no such diagnostic appears. This is reasoning, not proof, and is why
R1 is **not** closed on static evidence alone.

---

## 4. Environment constraints (factual)

> **STALE as of 2026-12-01.** This section and R28 below describe the
> environment as it was on 2026-11-29 and are now wrong in two places. They
> are corrected here rather than rewritten, so the record of what was believed
> when stays intact:
>
> | Claim below | Current fact |
> |---|---|
> | "Git repository / GitHub remote: ❌ none — CI cannot execute" | **Wrong.** The repository exists with remote `Narcoz-eng/PHEWRUN2.0`, and CI has executed — see `closure-phase-report.md` §6. **R28 is closed.** |
> | "PostgreSQL / Docker: ❌ absent" | A portable PostgreSQL **17.6** was run from an unpacked binary archive with no administrative install. Docker is still absent. |
> | "`solana-test-validator` on Windows: ❌ OS error 1314" | **Still true.** Re-verified 2026-12-01. |
> | "LiteSVM (Rust) 0.17.0 … MSRV" | Superseded: the suite is on litesvm 0.18.2. |

| Capability | Status |
|---|---|
| `solana-test-validator` on Windows | ❌ `OS error 1314` — symlink privilege. Needs Developer Mode or Administrator. |
| LiteSVM (JS) | ❌ no Windows binary published (darwin + linux only) |
| LiteSVM (Rust) 0.17.0 | ⚠️ crate MSRV claims 1.89.0, transitive Agave deps require **1.98.1** |
| Host rustc | ✅ upgraded 1.95.0 → 1.100.1, artifact proven unaffected |
| PostgreSQL / Docker | ❌ absent |
| **Git repository / GitHub remote** | ❌ **none — CI cannot execute** |

### 🔴 R28 — no version control

The project is not a git repository. Consequences: the CI workflow at
`.github/workflows/verify.yml` **cannot run**; there is no commit history,
no review trail, and no way to attribute or revert a change. For a codebase
intended for independent security audit this is itself a blocking finding.

---

## 5. Open items for M2

| # | Item | State |
|---|---|---|
| 1 | R1 runtime matrix on real plugin-bearing assets | ❌ not executed |
| 2 | T1–T18 | ❌ not written |
| 3 | Token Lock E2E | ❌ not executed |
| 4 | Atomicity / injected failure / CU measurement | ❌ not executed |
| 5 | Redemption ownership × timing matrix | ❌ not executed |
| 6 | NFT lifecycle (`finalize_nft` still event-only) | ❌ not implemented |
| 7 | PostgreSQL migrations + constraints | ❌ blocked (no PG locally, no CI) |
| 8 | This document | ✅ |

**M2 remains open.** Nothing above may be reported as complete.
