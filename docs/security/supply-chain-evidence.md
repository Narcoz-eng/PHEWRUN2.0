# Supply-chain audit — reachability evidence per exception

Date: 2026-11-30 · Tool: `cargo-deny 0.22.2` (pinned)
Command: `cargo deny check advisories bans` → **exit 0**, `advisories ok, bans ok`
Guard: `bash scripts/check-crypto-backend.sh` → **exit 0**, `CRYPTO BACKEND GUARD PASS`

Three explicitly named advisory IDs in `deny.toml`. No blanket allowlist, no
severity threshold, no wildcard. The policy is **stricter** than the default
configuration it replaced (`yanked = "deny"`, `unmaintained = "all"`), which
is how two of these three were discovered at all — CI's unconfigured default
never surfaced them.

> The brief says: *do not treat a zero-symbol search result as sufficient
> proof by itself.* Accordingly each exception below carries the compile-time
> evidence (is the crate even built for the target?), the architectural
> evidence (can the vulnerable instructions exist in this ISA?), and the
> call-path evidence — not only a symbol count.

---

## RUSTSEC-2026-0620 — curve25519-dalek 4.1.3

**Dependency and version:** `curve25519-dalek 4.1.3`, reached transitively via
`solana-curve25519 2.3.13`, `solana-pubkey 2.4.0`, `solana-zk-sdk 2.3.13`, and
`spl-token-confidential-transfer-proof-generation` 0.2.0 / 0.3.0.

**The defect:** on the **AVX-512 backend only**, Edwards/Ristretto computations
involving scalar multiplication with an attacker-chosen point can return
incorrect results. The advisory states explicitly that the `serial`, `fiat`
and `simd` (AVX2) backends are **all unaffected**.

### Is it present in the deployable artifact? **No — it is not even compiled for the target.**

This is the strongest form of the evidence, and it is stronger than the
symbol count I relied on previously.

| Evidence | Result |
|---|---|
| `curve25519-dalek` artifacts in the SBF target tree (`target/sbpf-solana-solana/**`) | **NONE** |
| Total rlibs in that tree, i.e. is the absence meaningful or an empty dir? | **224 rlibs** — the tree is fully populated |
| Control: is a comparable crate present? | `libsolana_curve25519` ✓, `libspl_token_2022` ✓ |
| `curve25519-dalek` rlibs in the **host** tree | 2 (`target/debug/build/curve25519-dalek/**`) |

So the crate is compiled **for the host only**. `cargo build-sbf` never builds
it for sBPF. An absence measured against a 224-rlib populated tree, with
positive controls, is a compile-graph fact rather than a failed grep.

### What *is* compiled for SBF, and what it does

`solana-curve25519` (2 units) is in the SBF tree. Its symbols are **syscall
wrappers**:

```
sol_curve_group_op
sol_curve_multiscalar_mul
sol_curve_validate_point
```

On-chain curve arithmetic is therefore performed by **the validator**, via
syscall, not by Rust code linked into our program.

Honest nuance: that intermediate rlib does contain **10** dalek-named symbols
(type definitions and off-chain paths it references). **Zero** of them survive
into the final linked artifact — which is the point of reporting the rlib
count rather than only the final one.

### Actual compiled symbols in the deployable artifact

`llvm-nm target/sbpf-solana-solana/release/phew_lock.so` — **1,277 symbols**
(asserted `> 100`; the stripped `target/deploy/phew_lock.so` has 0 and would
give a false negative, a mistake made once in this project):

| Pattern | Count |
|---|---|
| `curve25519` | **0** |
| `dalek` | **0** |
| `ristretto` | **0** |
| `edwards` | **0** |
| `scalar_mul` | **0** |
| `montgomery` | **0** |
| `ed25519` | **0** |
| `avx512` / `ifma` | **0** |
| `sol_ed25519` / `ed25519_program` syscalls | **0** |

### Why the vulnerable functionality cannot execute in the SBF program

Four independent reasons, any one of which is sufficient:

1. **Wrong instruction set.** The artifact's ELF header is
   `e_machine = 263` (sBPF). AVX-512 is an x86-64 extension; its instructions
   (`vpmadd52luq` and friends) have no encoding in sBPF. `llvm-objdump -d` over
   the artifact finds **0** occurrences of `vpmadd|vpaddq|zmm|ymm|xmm`. The
   dalek AVX-512 module is `#[cfg]`-gated on `target_arch = "x86_64"`, so it
   is not compiled for this target even in principle.
2. **Not compiled for the target at all** (above).
3. **No call path.** Our program source references `curve25519`, `dalek`,
   `ed25519` and `secp256k1` nowhere; zero such symbols link in; and no
   ed25519 syscall is referenced. There is no route from any of our nine
   instructions to a scalar multiplication.
4. **The backend selected is unaffected anyway.** The only build-script run
   emits `curve25519_dalek_backend="simd"` with `bits="64"` — AVX2, which the
   advisory lists as unaffected. The host toolchain is **stable 1.100.1**, and
   for the 4.0.0–4.1.3 range the advisory requires a **nightly** compiler for
   the AVX-512 path to be selectable at all. No `RUSTFLAGS`, `.cargo/config.toml`
   or workflow sets `target-cpu` or any `target-feature`.

### Why it is not upgraded

The affected range `1.1.0–5.0.0` is **inclusive**, so no 4.x release is
patched; the fix is `5.1.0`. Five upstream crates pin `^4.1.3`, which excludes
5.x. Forcing it means vendoring forks of five cryptographic Solana crates — a
materially larger supply-chain risk than code that is not compiled for the
target.

### What would invalidate this exception

| Change | Why it matters |
|---|---|
| The build selects `curve25519_dalek_backend="avx512"` or `unstable_avx512` | the vulnerable module becomes compilable |
| `RUSTFLAGS`/config sets `target-cpu=native` or an `avx512` target-feature | same, implicitly |
| The toolchain moves to nightly **and** an AVX-512 target | precondition 4 collapses |
| `curve25519-dalek` starts appearing in the SBF target tree | precondition 2 collapses |
| Our program starts doing Edwards/Ristretto scalar multiplication in Rust | precondition 3 collapses |
| A host-side service (indexer, API) links dalek and does curve math on attacker-chosen points | **the exception says nothing about this** — it is scoped to the on-chain artifact |

### How CI detects such a change

`scripts/check-crypto-backend.sh`, wired into the `audit` job directly after
`cargo deny`, fails if:

- any build unit selects `curve25519_dalek_backend="avx512"` / `"unstable_avx512"`
- `target-cpu=native` or an `avx512` target-feature appears in
  `.cargo/config.toml`, `Cargo.toml`, the workflows, or `RUSTFLAGS`

**Verified to fail closed.** Positive run: `CRYPTO BACKEND GUARD PASS`, exit 0.
Negative run, with `simd` rewritten to `avx512` in the build output:

```
cargo:rustc-cfg=curve25519_dalek_backend="avx512"
FAIL: the AVX-512 backend is selected. RUSTSEC-2026-0620 is now
      REACHABLE and its exception in deny.toml is void.
CRYPTO BACKEND GUARD FAILED
```

non-zero exit. A gate that has never failed is indistinguishable from one that
cannot.

**Residual risk, stated rather than hidden:** the validator performs the
scalar multiplication behind `sol_curve_multiscalar_mul`. A validator built
against an AVX-512 dalek backend would be affected at the validator layer.
That is outside our artifact and outside our control, and no exception here
can cover it.

---

## RUSTSEC-2025-0141 — bincode 1.3.3 (unmaintained)

**Not a vulnerability.** The advisory records that the team ceased development
and considers 1.3.3 complete. No memory-safety defect, no CVE, no exploitable
condition. `Solution: No safe upgrade is available!`

**Present in the deployable artifact: YES.** This exception is accepted on the
merits, *not* on unreachability, and must not be read as if it borrowed the
curve25519 argument. The 1,277-symbol artifact contains 2 bincode symbols:

```
_ZN18solana_instruction11Instruction16new_with_bincode17h132b93e38d254911E
_ZN4core3ptr71drop_in_place$LT$alloc..boxed..Box$LT$bincode..error..ErrorKind$GT$$GT$...
```

The first is live code (local text symbol); the second is drop glue.

**Reachable call path:** `Instruction::new_with_bincode` is a constructor in
`solana-instruction`. Our program source references bincode nowhere, and
on-chain serialisation is borsh (23 borsh symbols). The symbol is retained via
the `solana-instruction` codegen unit rather than called from our handlers.

**Why the "vulnerable functionality" cannot cause harm:** there is no
vulnerable functionality. The advisory is a maintenance-status notice. The
risk it represents is *future* — nobody will ship a fix if one becomes
necessary.

**Not removable:** arrives through `anchor-lang` 0.31.3 and 0.32.3 plus
essentially the whole `solana-program` 2.x stack. Removing it means replacing
Anchor and the Solana SDK.

**What would invalidate the exception:** reclassification from `unmaintained`
to `vulnerability`, or a concrete deserialisation CVE.

**How CI detects it:** `unmaintained = "all"` in `deny.toml` keeps this
advisory in scope on every run; a severity change makes
`cargo deny check advisories` fail. This is precisely why the setting was not
loosened to make the job green.

---

## RUSTSEC-2025-0161 — libsecp256k1 0.6.0 (unmaintained)

**Not a vulnerability.** Maintainers recommend `k256`.
`Solution: No safe upgrade is available!`

**Present in the deployable artifact: NO.** 0 symbols matching
`secp256k1|libsecp256k1|k256` in the 1,277-symbol artifact.

**Single call path:**

```
libsecp256k1 0.6.0 -> solana-secp256k1-recover 2.2.1 -> solana-program 2.3.0
```

**Why it cannot execute on SBF:** `secp256k1_recover` is a **runtime syscall**
on Solana. The pure-Rust fallback in `libsecp256k1` is compiled only for
non-SBF targets and is dead-stripped from the program. Our program source
references secp256k1 nowhere, and none of the nine instructions performs
signature recovery.

**What would invalidate it:** our program calling `secp256k1_recover`, or the
crate appearing in the SBF target tree.

**How CI detects it:** same `unmaintained = "all"` scope; plus the SBF stack
gate's symbol cross-check runs against the unstripped artifact on every
`program` job.

---

## `bans`: 83 duplicate crates — a recorded decision

`cargo deny check bans` → **ok**. `multiple-versions = "warn"`, deliberately.

Every one of the 83 traces to a single upstream feature:

```
mpl-core 0.12.1 (feature "anchor") -> kaigan 0.5.0 -> anchor-lang 0.32.3
```

coexisting with our `anchor-lang 0.31.3`. Both **are** compiled for SBF
(`anchor_lang-6950bd59a9818456` = 0.32.3, `anchor_lang-e4dbfe566fa898d6` =
0.31.3, plus a `kaigan` unit). The duplicate Anchor runtime does not reach the
link: `kaigan` contributes **0** symbols to the `.so`, and `kaigan` is the
**sole** dependent of `anchor-lang 0.32.3`, so with kaigan stripped the second
Anchor has no live entry point.

`deny` would fail CI on an upstream graph we do not control. **Open option
(R29):** dropping `features = ["anchor"]` from our `mpl-core` dependency
removes kaigan, `anchor-lang 0.32.3` and all 83 duplicates outright — at the
cost of a deliberate artifact-hash change, which must go through
`scripts/check-artifact.sh --approve REASON=...` (R26). Flagged for decision,
not performed silently.

---

## npm: 4 moderate advisories, below the `high` gate

`npm audit --audit-level=high` → **exit 0**. Totals: 0 critical, 0 high,
**4 moderate**, 0 low.

All four are one root cause:

```
esbuild  ->  @esbuild-kit/core-utils  ->  @esbuild-kit/esm-loader  ->  drizzle-kit
```

The advisory: *"esbuild enables any website to send any requests to the
development server and read the response."* It affects the esbuild **dev
server**, which this project never runs — `drizzle-kit` is a
**devDependency** used for `generate`/`migrate`, and CI invokes it headlessly.

Not in any shipped artifact: `drizzle-kit` is not a runtime dependency of the
backend and nothing from it reaches the on-chain program.

**Not suppressed.** The gate stays at `--audit-level=high` so these remain
visible on every run; they are recorded here rather than allowlisted. They
clear when drizzle-kit updates its esbuild-kit chain.

---

## Status summary

| Requirement | Status |
|---|---|
| Explicit cargo-deny dispositions kept | **PASSED** — 3 named IDs, exit 0 |
| Exact dependency and version per exception | **PASSED** |
| Presence in the deployable artifact stated per exception | **PASSED** — 1 of 3 *is* present, and says so |
| Actual compiled symbols | **PASSED** — 1,277-symbol artifact, per-pattern counts |
| Reachable call paths | **PASSED** — incl. syscall-vs-Rust distinction |
| Why the vulnerable functionality cannot execute on SBF | **PASSED** — ISA, compile graph, call path, backend cfg |
| What would invalidate each exception | **PASSED** |
| How CI detects such a change | **PASSED** |
| Crypto-backend check fails closed | **PASSED** — negative test executed |
| Evidence beyond a zero-symbol search | **PASSED** — SBF tree absence against 224 populated rlibs with positive controls; ELF `e_machine`; 0 x86 SIMD mnemonics |
| Verified in CI on Linux | **NOT TESTED** — not pushed |
