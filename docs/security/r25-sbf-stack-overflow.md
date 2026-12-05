# R25 — mpl-core plugin deserialisation overflows the SBF stack

**Status: `MITIGATED`.** Investigated before remediating, as required. The
smallest safe remediation is applied; the real closure step is an upstream
report that has not been made.

Date: 2026-12-01 · Artifact `ad9ffb02982d07d5c108e4dd2e5aebd3959c4b36699ff7023f15c7a87bdaef1f`
(unchanged by this work — verified, see §7.2)

---

## 1. Exact description

`cargo build-sbf` emits three **`Error:`** diagnostics and **still exits 0 with
a usable `.so`**. Verbatim, from a build at this commit:

```
Error: Function _ZN8mpl_core6hooked6plugin31registry_records_to_plugin_list17hf6116cfcd4b244d6E
  Stack offset of 4240 exceeded max offset of 4096 by 144 bytes,
  please minimize large stack variables.
  Estimated function frame size: 4480 bytes.
  Exceeding the maximum stack offset may cause undefined behavior during execution.

Error: Function _ZN8mpl_core6hooked5asset57_$LT$impl$u20$mpl_core..hooked..advanced_types..Asset$GT$11deserialize17hdfa947afd740be5dE
  Stack offset of 4104 exceeded max offset of 4096 by 8 bytes.
  Estimated function frame size: 4288 bytes.

Error: Function _ZN8mpl_core6hooked10collection62_$LT$impl$u20$mpl_core..hooked..advanced_types..Collection$GT$11deserialize17h0d4cb314939eaeb0E
  Stack offset of 4144 exceeded max offset of 4096 by 48 bytes.
  Estimated function frame size: 4224 bytes.
```

| Function | Stack offset | Limit | Over by | Frame |
|---|---:|---:|---:|---:|
| `mpl_core::hooked::plugin::registry_records_to_plugin_list` | 4,240 | 4,096 | **+144** | 4,480 |
| `mpl_core::hooked::advanced_types::Asset::deserialize` | 4,104 | 4,096 | **+8** | 4,288 |
| `mpl_core::hooked::advanced_types::Collection::deserialize` | 4,144 | 4,096 | **+48** | 4,224 |

## 2. Affected component

**Not our code.** `mpl-core` **0.12.1**, the `hooked` module — the
plugin-aware "advanced types" (`Asset`, `Collection`) and the helper that turns
a plugin registry into a plugin list.

Dependency declaration (`programs/phew-lock/Cargo.toml`):

```toml
mpl-core = { version = "=0.12.1", default-features = false, features = ["anchor"] }
```

The `anchor` feature is required: `redeem` uses
`Account<'info, BaseAssetV1>`, which needs mpl-core's Anchor
`AccountDeserialize` impls. The feature also compiles `hooked`, which is where
the overflow lives. **The overflow cannot be removed by dropping a feature we
do not need — we need the feature.**

## 3. Severity

**Critical**, held. Not because it is currently exploitable, but because of
what the failure mode is:

SBF stack overflow is **not a crash**. It is silent memory corruption. There is
no panic, no returned error, no log line — execution continues with a
corrupted frame. And the code in question is *plugin deserialisation*, which in
a correct integration is the code that decides **who owns a Core asset**.

In this protocol the Core asset owner is the redemption claimant. A corrupted
read there is not a display bug; it is "the program pays the wrong party".

## 4. Failure scenario

**The scenario requires a code change we have not made, which is precisely why
severity is held rather than lowered.**

1. A developer needs richer asset data — plugin state, say, for a marketplace
   view — and reaches for `mpl_core::Asset` instead of `BaseAssetV1`, which is
   the obvious and documented way to get it.
2. The build prints `Error:` and **exits 0**. A `.so` is produced.
3. Nothing fails. Tests pass, because LiteSVM and a test validator both
   execute the same corrupted frame deterministically on small inputs, and the
   overflow only manifests with enough plugin data to reach past the frame.
4. On mainnet, an asset with sufficient plugin data corrupts the frame during
   deserialisation, and the owner check reads corrupted memory.

**There is no attacker step 0.** The trigger is ordinary development, and the
build system reports the problem using the word "Error" while succeeding.

## 5. Reproducibility

**Certain, and reproduced at this commit.** Every `cargo build-sbf` emits all
three diagnostics. Not intermittent, not environment-specific — observed on
Windows locally and on Linux in CI.

## 6. Existing mitigation, and its evidence

### 6.1 Structural: the program never calls the overflowing code

`redeem` uses `mpl_core::accounts::BaseAssetV1` — the base struct only, which
does not route through `hooked`. `create_token_lock` uses
`CreateV2CpiBuilder`, which builds an instruction rather than deserialising.

**That choice was originally a convenience. It is now load-bearing and must not
change.**

### 6.2 Enforced: `scripts/check-sbf.sh`

Two checks, both executed in CI (`program` job):

1. **Source ban.** `grep` refuses any reference to `mpl_core::Asset`,
   `mpl_core::Collection` or `hooked::advanced_types` under `programs/*/src/`.
   A developer taking the step in §4.1 fails the build.
2. **Reachability.** Each overflowing symbol is extracted from the build log
   and looked up in the *unstripped* binary with `llvm-nm`:
   present → **FAIL**; absent → warn.

### 6.3 Verified independently, this investigation

```
binary: target/sbpf-solana-solana/release/phew_lock.so   1,296 symbols
  registry_records_to_plugin_list  absent (stripped)
  hooked::asset::…::deserialize    absent (stripped)
  hooked::collection::…::deserialize absent (stripped)
```

All three are dead-stripped from the linked artifact. So the overflowing code
is compiled and then discarded — it cannot execute, because it is not there.

### 6.4 The gate's own history is part of the evidence

`check-sbf.sh`'s **first version passed its negative test**: CRLF in the
Windows toolchain output left a trailing `\r` on every symbol, so every
`grep -F` lookup missed and reachable overflows were reported as
"dead-stripped". Fixed with `tr -d '\r'`, now commented as load-bearing, and
the fix is verified by a negative test that reverts the boxing and expects
`FAIL (reachable)`.

Worth stating because it is the second instance of a pattern in this project:
terminal output formatting defeating a grep-based gate (the other being ANSI
colour codes vs the CI suite-accounting guard). Both produced **false
negatives on exactly the bug class the gate exists to catch.**

## 7. Financial and custody implications

| | |
|---|---|
| **Today** | **None.** The overflowing functions are absent from the deployed bytes. Every R1 test redeems plugin-bearing assets through `BaseAssetV1` and reads the correct owner (289 → 301 → 312-byte layouts). |
| **If the ban were removed** | Ownership reads become unreliable under sufficient plugin data → the program could pay a non-owner → total vault loss for the affected positions. |
| **Detectability in production** | Very poor. No panic, no error, no log. A wrong payout would look like a correct one. |

## 8. Dependencies

| Dependency | Relevance |
|---|---|
| `mpl-core` 0.12.1 | where the overflow is |
| `anchor-lang` 0.31.2 | `Account<BaseAssetV1>` needs mpl-core's `anchor` feature, which compiles `hooked` |
| `platform-tools` v1.52 (`rustc 1.89.0-dev`) | the toolchain that reports and tolerates the overflow |
| **R27** | mpl-core is upgradeable by Metaplex. A new deployed Core version could change `hooked`; our *compiled* dependency is separate and pinned, so this affects the R1 test matrix rather than the overflow |

## 9. Remediation applied — the smallest safe change

### 9.1 Exact version pin

`mpl-core = { version = "0.12.1", … }` was a **caret** requirement: a
`cargo update` could resolve 0.12.x. `Cargo.lock` pinned 0.12.1, but the
manifest permitted drift, and the overflow set is a property of the exact
version.

Changed to `=0.12.1`, matching the discipline already applied to the test
workspaces' dependencies (R26).

**Artifact impact: none, measured.** Rebuilt after the change:

```
ad9ffb02982d07d5c108e4dd2e5aebd3959c4b36699ff7023f15c7a87bdaef1f  (after pin)
ad9ffb02982d07d5c108e4dd2e5aebd3959c4b36699ff7023f15c7a87bdaef1f  (approved baseline)
```

Byte-identical, so the approved baseline is preserved and no re-baseline is
needed. Verified rather than assumed, because "a manifest edit cannot change
the binary" is the kind of belief R26 already disproved once.

### 9.2 What was deliberately NOT done

| Rejected | Why |
|---|---|
| Drop the `anchor` feature | `Account<BaseAssetV1>` needs it (§2) |
| Fork/patch mpl-core to box the large locals | a protocol holding user funds should not carry a private fork of its NFT standard. The correct fix is upstream. |
| Vendor `hooked` with boxing | same, plus it would diverge from the deployed Core program's behaviour |
| Lower the severity | the symbols being stripped today is a property of *current* source, not a guarantee. The ban is what holds it. |

## 10. Closure criteria

R25 is `MITIGATED`, not closed. To close:

| # | Criterion | Status |
|---|---|---|
| **R25-a** | **Reported upstream to Metaplex**, with the three symbols, offsets and frame sizes from §1 | ❌ **not done.** The one remaining action, and it is free. |
| **R25-b** | Runtime proof at **level F** (real validator) that no path from our entrypoints reaches the three symbols | ❌ symbol absence is strong but is static evidence |
| **R25-c** | The source ban and reachability check green in CI on the exact audited artifact | ✅ `program` job, every run |
| **R25-d** | Exact version pin so the overflow set cannot drift | ✅ §9.1 |
| **R25-e** | Upstream fix released and adopted, **or** a documented decision to stay on 0.12.1 | ❌ blocked on R25-a |

### 10.1 On R25-b, honestly

`remaining-risks.md` §3 already states the limit of the static argument: a
function could in principle be inlined into a caller rather than eliminated,
leaving no symbol while the code still executes. For these three it is
implausible — each exceeds the 4 KB frame alone, so inlining would make the
caller overflow and be reported in turn, and no such diagnostic appears.

**That is reasoning, not proof**, and it is why R25 is not closed on static
evidence. The R1 suite's 21 tests are the closest thing to runtime evidence:
they redeem plugin-bearing assets repeatedly and read the correct owner every
time, which is consistent with `hooked` never executing — but consistency is
not proof either.

### 10.2 Re-measured against the new artifact, 2026-12-05

Recorded here **separately from the upstream source finding** in §1, because
they are different claims about different things and conflating them is how a
contained bug gets mistaken for a fixed one.

* **§1 is a statement about `mpl-core 0.12.1`.** Three functions overflow the
  SBF stack. That is upstream, unreported and **unchanged** by anything in this
  repository. It is as true today as before the F-10 migration.
* **§10.2 is a statement about one binary.** Specifically that
  `ec991eb9e4256ed2f282ffe7729df7f9d7faedf8b0fe9c89dfb75814ca5736c7` does not
  link those functions in.

The second says nothing about the first.

#### Why it was re-measured at all

The previous measurement was taken against artifact `54084ac6…`, which the
F-10 identity migration retired. Carrying a symbol-absence result forward
across a rebuild would be assuming the thing worth checking — the link step is
exactly where dead-stripping is decided.

#### Measurement

`bash scripts/check-sbf.sh`, 2026-12-05, against `ec991eb9…`:

```
== 1. forbid plugin-aware Core types on-chain ==
   ok: only BaseAssetV1 / CpiBuilders referenced
== 2. build ==
   built
== 3. stack diagnostics, cross-checked against the linked binary ==
   warn (stripped):  ..hooked..collection..Collection..deserialize..
   warn (stripped):  ..hooked..asset..Asset..deserialize..
   warn (stripped):  ..hooked..plugin..registry_records_to_plugin_list..
   checked 3 symbol(s) against 1296-symbol binary
SBF CHECKS PASS
```

| | Old artifact `54084ac6…` | New artifact `ec991eb9…` |
|---|---|---|
| Overflow diagnostics emitted | 3 | **3 — identical offsets** (+144/+8/+48) |
| Symbols present in linked binary | 0 of 3 | **0 of 3** |
| Unstripped symbol count | 1,296 | **1,296** |
| Source ban | ok | **ok** |
| Gate result | PASS | **PASS** |

The three symbols are checked against the **unstripped**
`target/sbpf-solana-solana/release/phew_lock.so`, not the deployed `.so` — the
latter has 0 symbols in total, so every query against it returns zero and
proves nothing. That false start is recorded in `mpl-core-stack-analysis.md`
§3.1 and the distinction still matters.

#### What this does NOT do

**It does not close R25, and it does not advance a single closure criterion.**
Re-stating the table above with this measurement applied:

| # | Criterion | Status after 2026-12-05 |
|---|---|---|
| **R25-a** | reported upstream | ❌ **still not done** — unchanged |
| **R25-b** | runtime proof at level F | ❌ **still static evidence.** §10.1's limitation is untouched: a function inlined rather than eliminated leaves no symbol while still executing. Implausible here, and still not proof. |
| **R25-c** | ban + reachability green on the audited artifact | ✅ now green on **this** artifact specifically |
| **R25-d** | exact version pin | ✅ unchanged |
| **R25-e** | upstream fix or documented decision | ❌ blocked on R25-a |

Only **R25-c** moved, and only in the narrow sense that it now refers to the
current binary rather than a retired one. **R25 remains `MITIGATED`.**

A future refactor reaching for `mpl_core::Asset` or `mpl_core::Collection`
would link the overflowing code in, and the CI guard would fail the build —
because it is a reachability test against the linked binary, not an allow-list
of known-bad symbols. That property is the mitigation, and it survived the
migration intact.

## 11. Test plan for closure

| Test | Level | Exists? |
|---|---|---|
| source ban refuses `mpl_core::Asset` | static, CI | ✅ |
| reachability: symbols absent from the linked binary | static, CI | ✅ |
| negative test: revert the boxing → gate reports `FAIL (reachable)` | static | ✅ |
| **owner read correct on assets with many plugins, on a real validator** | **F** | ❌ R1-a |
| owner read correct at the plugin-registry size boundary | C then F | ❌ R1-e |
| upstream report acknowledged | — | ❌ R25-a |

The first two are the controls that actually hold the risk down today. The
third is what proves they work.
