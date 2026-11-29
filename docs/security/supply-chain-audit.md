# Supply-chain audit — disposition of every advisory

Status date: 2026-11-29
Tool: `cargo-deny 0.22.2` (pinned), `npm audit --audit-level=high`
Command reproduced locally, byte-for-byte as CI runs it:

```
cargo deny check advisories bans
```

## Why the job was failing

Two separate problems, only one of which was an advisory.

1. **CI ran `cargo install cargo-deny --locked` with no `--version`.** The job's
   result therefore depended on whatever cargo-deny had published most
   recently. A green badge did not mean the same thing twice. Now pinned to
   `0.22.2`.

2. **There was no `deny.toml` at all.** cargo-deny logged
   `unable to find a config path, falling back to default config` and ran with
   defaults. Under defaults the `bans` check passes trivially and
   `unmaintained` advisories are not surfaced, so the job was reporting on a
   narrower question than it appeared to.

Result of the faithful local reproduction: **exit 1**, `advisories FAILED, bans ok`,
with one `error[vulnerability]` and 83 `warning[duplicate]`.

Once a config existed and `unmaintained = "all"` was set, **two further
advisories appeared that CI had never shown**. All three are dispositioned
below. Final state: `advisories ok, bans ok`, **exit 0**.

## Disposition table

| Advisory | Crate | Class | In shipped artifact? | Disposition |
|---|---|---|---|---|
| RUSTSEC-2026-0620 | curve25519-dalek 4.1.3 | vulnerability | **No** (0 symbols) | Accepted — unreachable, guarded |
| RUSTSEC-2025-0141 | bincode 1.3.3 | unmaintained | **Yes** (2 symbols) | Accepted on the merits — no defect |
| RUSTSEC-2025-0161 | libsecp256k1 0.6.0 | unmaintained | **No** (0 symbols) | Accepted — unreachable |

There is **no blanket allowlist**: `deny.toml` names three explicit advisory
IDs. There is no severity threshold, no wildcard, and no `--ignore` flag.
`yanked = "deny"` and `unmaintained = "all"` make the policy *stricter* than
the default CI configuration it replaces.

---

### RUSTSEC-2026-0620 — curve25519-dalek 4.1.3, AVX-512 scalar multiplication

**The defect.** On the AVX-512 backend only, Edwards/Ristretto computations
involving scalar multiplication with an attacker-chosen point can produce
incorrect results. The advisory states plainly that the `serial`, `fiat` and
`simd` (AVX2) backends are **all unaffected**.

**Reachability — three independent verifications, not one argument.**

1. *Absent from the deployable artifact.* The unstripped on-chain binary
   `target/sbpf-solana-solana/release/phew_lock.so` carries 1,277 symbols.
   Of those, the count matching `curve25519|dalek|ristretto|edwards` is **0**,
   and matching `avx512|avx2|ifma` is **0**.

   This check is run against the *unstripped* artifact deliberately. The
   deployed `target/deploy/phew_lock.so` is stripped to 0 symbols, so running
   `llvm-nm` against it returns 0 matches for *everything* and would produce a
   false proof. That mistake was made once in this project and is the reason
   the symbol count is asserted (`-lt 100` → refuse) rather than assumed.

2. *The affected backend is not compiled.* curve25519-dalek's own build script
   emitted `cargo:rustc-cfg=curve25519_dalek_backend="simd"` — the AVX2
   backend, which the advisory lists as unaffected.

3. *The AVX-512 path cannot exist on this toolchain.* For the 4.0.0–4.1.3
   range the advisory requires a **nightly** compiler for the AVX-512 backend
   to be selectable at all. The host toolchain is stable `1.100.1`, and no
   `RUSTFLAGS`, `.cargo/config.toml` or workflow sets `target-cpu` or any
   `target-feature`.

**Why it is not upgraded.** The affected range `1.1.0–5.0.0` is *inclusive*, so
no 4.x release is patched; the fix is `5.1.0`. Five upstream crates pin
`^4.1.3`, which excludes 5.x:

- `solana-curve25519 2.3.13`
- `solana-pubkey 2.4.0`
- `solana-zk-sdk 2.3.13`
- `spl-token-confidential-transfer-proof-generation 0.2.0`
- `spl-token-confidential-transfer-proof-generation 0.3.0`

Forcing 5.1.0 means vendoring forks of five cryptographic Solana crates. That
is a materially larger supply-chain risk than an unreachable bug in a backend
this build does not compile, so it is rejected as a remedy.

**Guard against the exception going stale.** An allowlist entry that outlives
its justification is worse than no entry, because it reads as a decision
somebody checked. `scripts/check-crypto-backend.sh` runs in CI and fails if:

- any build unit selects `curve25519_dalek_backend="avx512"` (or `unstable_avx512`)
- `target-cpu=native` or an `avx512` target-feature appears in config or `RUSTFLAGS`

**The guard is verified in both directions.** Positive: `CRYPTO BACKEND GUARD PASS`,
exit 0. Negative: with `simd` rewritten to `avx512` in the build output, the
guard printed `FAIL: the AVX-512 backend is selected` and exited non-zero. A
gate that has never failed is indistinguishable from one that cannot.

### RUSTSEC-2025-0141 — bincode 1.3.3, unmaintained

Not a vulnerability. The advisory records that the bincode team ceased
development after a harassment incident and that they "consider version 1.3.3
a complete version of bincode that is not in need of any updates". No
memory-safety defect, no CVE, no exploitable condition. Solution field:
*"No safe upgrade is available!"*

**This one IS in the shipped artifact**, and is accepted on the merits rather
than on unreachability. The unstripped `.so` contains 2 bincode symbols:

```
_ZN18solana_instruction11Instruction16new_with_bincode...
_ZN4core3ptr71drop_in_place$LT$alloc..boxed..Box$LT$bincode..error..ErrorKind$GT$$GT$...
```

Stating that plainly matters: an exception justified by the wrong reason is not
an exception that was checked. The other two entries rest on unreachability;
this one does not, and must not be read as if it did.

Our own program source references bincode nowhere — on-chain serialisation is
borsh (23 borsh symbols in the artifact). bincode arrives transitively through
`anchor-lang` 0.31.3 and 0.32.3 and effectively the whole `solana-program` 2.x
stack, so it cannot be removed without replacing Anchor and the Solana SDK.

Accept and monitor. `unmaintained = "all"` means that if this advisory is ever
reclassified as a vulnerability, the next CI run surfaces it.

### RUSTSEC-2025-0161 — libsecp256k1 0.6.0, unmaintained

Not a vulnerability; maintainers recommend `k256`. Solution field:
*"No safe upgrade is available!"*

Unreachable: **0** symbols matching `secp256k1|libsecp256k1|k256` in the
1,277-symbol artifact. Single path in:

```
libsecp256k1 0.6.0 -> solana-secp256k1-recover 2.2.1 -> solana-program 2.3.0
```

On SBF, `secp256k1_recover` is a runtime syscall, so the pure-Rust fallback is
compiled only for non-SBF targets and is dead-stripped from the program. Our
program source references secp256k1 nowhere.

---

## The 83 duplicate-crate warnings

`bans` reports `ok`; these are warnings, and `multiple-versions = "warn"` is a
recorded decision rather than an oversight.

Every one of the 83 traces to a single upstream feature:

```
mpl-core 0.12.1 (feature "anchor") -> kaigan 0.5.0 -> anchor-lang 0.32.3
```

coexisting with our own `anchor-lang 0.31.3`. Both versions *are* compiled for
the SBF target — `target/sbpf-solana-solana/release/deps/` contains
`anchor_lang-6950bd59a9818456` (0.32.3) and `anchor_lang-e4dbfe566fa898d6`
(0.31.3), plus a `kaigan` unit.

The duplicate Anchor runtime does not reach the linked program: `kaigan`
contributes **0** symbols to the `.so`, and `kaigan` is the *sole* dependent of
`anchor-lang 0.32.3`, so with kaigan dead-stripped the second Anchor has no
live entry point.

Setting `multiple-versions = "deny"` would fail CI on an upstream graph we do
not control, which is why it is `warn`.

**Open option, not yet taken (R29).** Dropping `features = ["anchor"]` from our
`mpl-core` dependency would remove kaigan, `anchor-lang 0.32.3` and all 83
duplicates outright. It is not done here because it changes the deployable
artifact and therefore its hash, which must go through the deliberate
`scripts/check-artifact.sh --approve REASON=...` flow (R26). Flagged for a
decision, not performed silently.

## Licences — trialled, then deliberately left unconfigured

CI gates `advisories bans`. A `[licenses]` section was trialled and produced
exactly two failures, both benign:

- `phew-lock 0.1.0` — our own crate has no `license` field (**R30**, open)
- `mpl-core 0.12.1` — upstream manifest omits `license`; the repository is Apache-2.0

The only copyleft hit, `r-efi 6.0.0` (LGPL-2.1-or-later), is dual-licensed
`MIT OR LGPL-2.1-or-later` and is taken under MIT, so no obligation attaches.

Shipping a red licence gate that was never asked for would obscure the advisory
signal this file exists to protect, so the section is omitted and the findings
recorded here instead.

## Reproducing this

```bash
cargo install cargo-deny --locked --version 0.22.2
cargo deny check advisories bans          # expect: advisories ok, bans ok   (exit 0)
bash scripts/check-crypto-backend.sh      # expect: CRYPTO BACKEND GUARD PASS (exit 0)
```

To re-verify artifact reachability (requires the SBF toolchain):

```bash
cargo build-sbf
llvm-nm target/sbpf-solana-solana/release/phew_lock.so | tr -d '\r' > /tmp/syms.txt
wc -l < /tmp/syms.txt                                   # must be >> 100, else stripped
grep -icE 'curve25519|dalek|secp256k1|k256' /tmp/syms.txt   # expect 0
grep -icE 'bincode' /tmp/syms.txt                            # expect 2
```

## Evidence classification

| Claim | Level |
|---|---|
| cargo-deny 0.22.2 reproduces CI's failure locally | **Executed** — exit 1, `advisories FAILED` |
| All three advisories dispositioned, gate passes | **Executed** — exit 0, `advisories ok, bans ok` |
| curve25519/secp256k1 absent from artifact | **Executed** — `llvm-nm`, 0 of 1,277 symbols |
| bincode present in artifact | **Executed** — 2 named symbols |
| `simd` backend selected, not `avx512` | **Executed** — build-script output |
| Crypto guard fails on an avx512 selection | **Executed** — negative test, non-zero exit |
| The whole audit job passes in CI on Linux | **NOT verified** — not yet run on a Linux runner |

The last row is the honest limit of this document: every check above was run on
the Windows development host. The CI job has not been re-run since these
changes, so the job itself is *expected* to pass, not *known* to.
