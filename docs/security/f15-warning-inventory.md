# F-15 — Build Warning Inventory

**Measured 2026-12-05** against commit `a7e7f11`, artifact
`ec991eb9e4256ed2f282ffe7729df7f9d7faedf8b0fe9c89dfb75814ca5736c7`.
Toolchain: `solana-cargo-build-sbf 3.1.14`, platform-tools v1.52,
deployment rustc 1.89.0-sbpf-solana-v1.52.

Captured by `cargo clean -p phew-lock && cargo build-sbf`. The artifact hash
was **unchanged** by that rebuild — the fifth clean build to agree.

---

## 1. The headline count was slightly wrong, and I am correcting it

`cargo build-sbf` ends with:

```
warning: `phew-lock` (lib) generated 18 warnings (5 duplicates)
```

The register recorded this as *"18 warnings (12 unique)"*. Measured: **13
warnings are displayed**, 5 more are suppressed as duplicates (13 + 5 = 18),
and they collapse to **five distinct causes**, not twelve. The register's "12
unique" appears to have been inferred from the arithmetic rather than counted.

Nothing about the risk changes; the number was just wrong, and a security
register that carries a number nobody re-derived is how a wrong number
survives.

---

## 2. Every warning, with its exact site

### 2.1 `unexpected_cfgs` — 11 of 13 warnings, 3 distinct cfg values

| # | Cfg value | File:line | Originates in |
|---|---|---|---|
| 1 | `custom-heap` | `programs/phew-lock/src/lib.rs:46:1` | `$crate::custom_heap_default` ← `#[program]` |
| 2 | `custom-panic` | `programs/phew-lock/src/lib.rs:46:1` | `$crate::custom_panic_default` ← `#[program]` |
| 3 | `anchor-debug` | `lib.rs:46:1` | attribute macro `program` |
| 4 | `anchor-debug` | `lib.rs:46:1` | derive macro `Accounts` |
| 5 | `anchor-debug` | `lib.rs:414:10` | `Accounts` on `Initialize` |
| 6 | `anchor-debug` | `lib.rs:426:10` | `Accounts` on `AdminOnly` |
| 7 | `anchor-debug` | `lib.rs:434:10` | `Accounts` on `AcceptAuthority` |
| 8 | `anchor-debug` | `lib.rs:441:10` | `Accounts` on `AllowMint` |
| 9 | `anchor-debug` | `lib.rs:455:10` | `Accounts` on `CreateTokenLock` |
| 10 | `anchor-debug` | `lib.rs:509:10` | `Accounts` on `Redeem` |
| 11 | `anchor-debug` | `lib.rs:538:10` | `Accounts` on `FinalizeNft` |

**Category:** `unexpected_cfgs`, on by default since Rust 1.80.

**Root cause.** Anchor's macros expand to `#[cfg(feature = "anchor-debug")]`,
`#[cfg(feature = "custom-heap")]` and `#[cfg(feature = "custom-panic")]`. Those
features are declared by `anchor-lang` and `solana-program-entrypoint`, but the
`cfg` is evaluated in **our** crate, which does not declare them. rustc
compares against our `[features]` table — `cpi`, `default`, `idl-build`,
`no-entrypoint`, `no-idl`, `no-log-ix-name` — finds no match, and warns once per
expansion site. Hence seven `Accounts` structs ⇒ seven identical warnings.

**Security relevance: none, and the reasoning matters more than the verdict.**
An undeclared feature is never enabled, so every one of these `cfg` blocks
evaluates **false** and the guarded code is not compiled. The warning is
reporting that debug instrumentation is *definitively absent* — which is the
outcome we want for a production artifact. A world where these warnings
disappeared because the features became declared-and-enabled would be strictly
worse.

**Why the features evaluate false — the exact mechanism.** Asked for
explicitly, because "it is only a warning" is not an argument and the
conclusion rests entirely on this being right.

1. Cargo computes the enabled feature set for `phew-lock` from **our**
   `[features]` table plus whatever a dependent requests. Nothing requests
   `anchor-debug`, `custom-heap` or `custom-panic`, and our table does not
   define them, so none is enabled.
2. For each enabled feature, cargo passes `--cfg feature="<name>"` to rustc.
   Because these three are not enabled, **those flags are never passed.**
3. Cargo separately passes `--check-cfg 'cfg(feature, values("cpi", "default",
   "idl-build", "no-entrypoint", "no-idl", "no-log-ix-name"))'` — our declared
   features, and only those. That list is what rustc echoes back in the
   warning's `expected values for feature are:` note.
4. Anchor's macros expand to `#[cfg(feature = "anchor-debug")]` **in our
   crate**, so the predicate is evaluated against our flags, not
   `anchor-lang`'s. With no matching `--cfg`, the predicate is **false**.
5. A false `cfg` predicate causes the item to be **removed during expansion,
   before type checking and before codegen.** The guarded code does not reach
   the binary. It is not compiled-and-unused; it does not exist.
6. The warning fires at step 3/4: rustc sees a `cfg` naming a feature that is
   not in `--check-cfg`, and reports that the condition can never be true.
   **The warning and the safety property are the same fact** — it is telling us
   the debug branch is unreachable.

So the diagnostic is not evidence of a risk; it is evidence of the absence of
one. The only way to make it disappear *by enabling the features* would be to
compile the debug instrumentation **in**, which is the outcome we do not want
in a custody program's deployable artifact.

**Can it affect the artifact?** No. The guarded code is absent from the binary.

**Proposed remediation.** Declare the three cfgs as expected, without enabling
them, in `programs/phew-lock/Cargo.toml`:

```toml
[lints.rust]
unexpected_cfgs = { level = "warn", check-cfg = [
  'cfg(feature, values("anchor-debug"))',
  'cfg(feature, values("custom-heap"))',
  'cfg(feature, values("custom-panic"))',
] }
```

This tells rustc the names are known; it does **not** add them to `[features]`
and does **not** turn them on. Level stays `warn`, not `allow`, so a *different*
unexpected cfg still warns.

**Explicitly not recommended:** adding them to `[features]` (they would become
enableable), or `#![allow(unexpected_cfgs)]` (blanket-suppresses a real lint —
the brief's "do not suppress warnings merely to obtain a clean build").

**Regression test required.** A CI assertion that the three names appear in
`check-cfg` and **not** in `[features]`, plus a build-log assertion that the
`unexpected_cfgs` count is 0. Without the second, the suppression could silently
stop working.

### 2.2 Deprecation 1 — `system_instruction`, first-party

| | |
|---|---|
| **Site** | `programs/phew-lock/src/lib.rs:21:52` (import), used at `lib.rs:163` |
| **Category** | `deprecated` |
| **Code** | `use anchor_lang::solana_program::{program::invoke, system_instruction};` then `&system_instruction::transfer(…)` |

**Root cause.** Solana is splitting monolithic `solana-program` into focused
crates. `system_instruction` moved to `solana-system-interface`.

**Security relevance: none today, a maintenance risk later.** The function is
`system_instruction::transfer`, whose instruction encoding is defined by the
System program and fixed by the runtime's wire format. A deprecated re-export
produces identical bytes. The risk is that the module is eventually *removed*,
breaking the build at an inconvenient moment.

**Can it affect the artifact?** Yes. This is first-party code in the
instruction path, so any change here changes the compiled bytes.

**Proposed remediation.** Add `solana-system-interface` and switch the
import. **Full proposal, with the dependency analysis, the byte-neutrality
prediction and the verification procedure:**
[`f15-system-instruction-remediation.md`](f15-system-instruction-remediation.md).
**Deliberately not applied** — see §3 and that document's §5.

**Regression test required.** The existing lock/redeem SOL-transfer coverage
already exercises this path; the meaningful addition is asserting the artifact
hash changes **exactly once** and deliberately, with the new hash re-approved.

### 2.3 Deprecation 2 — `AccountInfo::realloc`, **not** first-party

| | |
|---|---|
| **Site** | reported at `lib.rs:46:1`, originating in attribute macro `program` |
| **Category** | `deprecated` |

**The register was wrong about this one.** It recorded *"2 are deprecations in
first-party code."* Measured: `grep -n "realloc\|\.resize(" programs/phew-lock/src/*.rs`
returns **nothing**. The call is inside Anchor 0.31.2's own expansion of
`#[program]`. We cannot fix it; only an Anchor upgrade can.

**Security relevance: none directly, but it is a dependency signal.** It says
Anchor 0.31.2 uses an API Solana has deprecated. It will be resolved by
upstream, or inherited by us at the next Anchor bump — which is a far larger
change than this warning.

**Can it affect the artifact?** Yes, but only via an Anchor version change.

**Proposed remediation.** **None. Accept and record.** Attempting to silence a
third-party macro's internal deprecation would mean `#[allow(deprecated)]` over
our entire program module, which would also hide §2.2 and any future
first-party deprecation. That trade is clearly bad.

---

## 3. Recommendation: fix §2.2 only, and not yet

The three remediations divide cleanly:

| Cause | Fix available | Changes the artifact | Recommendation |
|---|---|---|---|
| `unexpected_cfgs` × 3 | yes, `Cargo.toml` only | **no** | do it, low risk |
| `system_instruction` | yes, first-party | **yes** | do it, but **after** level F and artifact approval |
| `realloc` | no — upstream | only via Anchor bump | accept and record |

**Why the timing matters more than the fix.** `ec991eb9…` is the artifact the
owner is about to validate on Linux at level F and then decide whether to
approve. Changing `lib.rs:21` now produces a *different* binary, which would:

1. invalidate the level-F run before it happens,
2. require a sixth-through-tenth round of clean builds, and
3. mean the approved artifact is not the one the adversarial suite ran against.

**Clearing 2 of 13 warnings is not worth re-opening the artifact that F-10 was
just resolved to pin down.** The right sequence is: level F on `ec991eb9…` →
approval → then F-15 §2.2 and F-17 together in one deliberate rebuild with one
re-approval.

The `Cargo.toml`-only fix in §2.1 would clear 11 of 13 warnings without
touching the binary, and could be done at any time — but it is a change to the
program's manifest during an identity-validation window, so it is **proposed,
not applied**, pending authorization.

---

## 4. Three diagnostics that are NOT warnings, and matter more

The build also emits three lines beginning `Error:` while **exiting 0**:

```
Error: Function ..mpl_core..registry_records_to_plugin_list..
       Stack offset of 4240 exceeded max offset of 4096 by 144 bytes
Error: Function ..mpl_core..hooked..advanced_types..Asset..deserialize..
       Stack offset of 4104 exceeded max offset of 4096 by 8 bytes
Error: Function ..mpl_core..hooked..advanced_types..Collection..deserialize..
       Stack offset of 4144 exceeded max offset of 4096 by 48 bytes
```

These are **not** part of F-15's 18 and are **not new**: they are **R25**, with
a dedicated analysis (`mpl-core-stack-analysis.md`) and a prepared, unsubmitted
upstream report (`r25-upstream-report.md`). Recorded here only because an
inventory of build output that omitted the one serious thing in it would be
misleading.

**Re-verified against the new artifact on 2026-12-05**, since the previous
measurement was made against the retired one:

```
$ bash scripts/check-sbf.sh
== 1. forbid plugin-aware Core types on-chain ==
   ok: only BaseAssetV1 / CpiBuilders referenced
== 3. stack diagnostics, cross-checked against the linked binary ==
   warn (stripped):  ..collection..deserialize..
   warn (stripped):  ..asset..deserialize..
   warn (stripped):  ..registry_records_to_plugin_list..
   checked 3 symbol(s) against 1296-symbol binary
SBF CHECKS PASS
```

All three overflowing symbols are **absent from the linked binary** —
dead-stripped, because the program uses `BaseAssetV1` rather than the
plugin-aware advanced types. The check is a genuine reachability test against
1,296 symbols in the **unstripped** binary, not an allow-list, and not the
deployed `.so` (which has 0 symbols, so every query there returns zero — a
false start recorded in `mpl-core-stack-analysis.md` §3.1).

**Unchanged by the identity migration, as expected and now measured.**

---

## 5. One stale comment found incidentally

`programs/phew-lock/Cargo.toml` ends with a comment explaining that litesvm
`0.17.0` is pinned *"because 0.18.x raises MSRV to 1.97.1 while our host
toolchain is 1.95.0."*

All three facts are now false: the host is **1.100.1**, the integration crate
uses litesvm **0.18.2**, and this crate has **no `[dev-dependencies]` section
at all** — it was removed deliberately under R26, because a dev-dependency here
silently changed the artifact's hash. The comment describes a dependency that
no longer exists in this file.

Harmless to the build, misleading to a reader, and exactly the kind of comment
an auditor would reasonably treat as current. Flagged, not fixed — it is
outside this phase's scope.

---

## 6. F-15 status

**`OPEN`, fully inventoried, nothing fixed.** 13 warnings measured across 5
distinct causes; 11 fixable without touching the binary, 1 fixable in
first-party code, 1 not fixable by us. No warning indicates a defect in the
deployable artifact. Two register inaccuracies corrected (the unique count, and
the claim that both deprecations are first-party).
