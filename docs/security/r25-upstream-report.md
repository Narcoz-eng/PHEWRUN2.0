# Upstream report — SBF stack overflow in `mpl-core` 0.12.1 `hooked`

**Status: PREPARED, NOT SUBMITTED.** Submission is an outward-facing
disclosure to a third party and requires owner authorisation. §9 explains
exactly what is needed and why I stopped.

This document is written for **Metaplex maintainers**, not for the Phew Run
team. Internal context lives in
[`r25-sbf-stack-overflow.md`](r25-sbf-stack-overflow.md).

---

## 0. What is verified, and what is a hypothesis

Everything in this report falls into exactly one of three buckets, and the
bucket is stated at the top so a maintainer does not have to work out which
claims I measured and which I reasoned my way to.

### 0.1 VERIFIED — measured, reproducible, independent of Phew Run

| # | Claim | How it was established |
|---|---|---|
| V1 | `cargo build-sbf` emits `Error:` for three `mpl_core::hooked` symbols | section 3, verbatim output |
| V2 | The exact offsets are **4,240 (+144)**, **4,104 (+8)** and **4,144 (+48)**, with frames of **4,480**, **4,288** and **4,224** bytes | section 3 |
| V3 | Despite the word `Error:`, `cargo build-sbf` **exits 0 and writes a usable `.so`** | section 5a — measured exit code 0, 129,760-byte artifact produced |
| V4 | The overflow is a property of **mpl-core alone**, not of Phew Run's build configuration | section 5a — a 25-line standalone crate whose only dependencies are `mpl-core` and `solana-program` reproduces **byte-identical** offsets and frame sizes |
| V5 | `PluginsList` has 19 `Option<…>` fields, one per `Plugin` variant | `advanced_types.rs:189`, read from the pinned crate source |
| V6 | `registry_records_to_plugin_list` carries that struct **by value** through `try_fold` | `plugin.rs:260`, read from the pinned crate source |
| V7 | Phew Run's own artifact contains **none** of the three symbols | section 7 — `llvm-nm` over the shipped `.so` |

V4 is the claim that matters most for a maintainer deciding whether this is
their bug: it is reproducible without any of our code, with no Anchor, no
custody program and no custom profile beyond what `build-sbf` defaults to.

### 0.2 HYPOTHESIS — reasoned from the source, NOT measured

| # | Hypothesis | What would confirm it | Confidence |
|---|---|---|---|
| H1 | The frame is dominated by the by-value `PluginsList` accumulator plus the `Plugin` temporary in the same frame | box the accumulator and re-measure; if all three symbols drop under 4,096 at once, H1 holds | **high** — all three frames are within 256 bytes of each other and all three construct the same struct |
| H2 | Boxing the accumulator (section 5, option 1) would fix all three | the same experiment | **moderate** — the arithmetic is consistent with it, but I have not patched the crate and measured |
| H3 | The `+8` and `+48` cases are *marginal*, so unrelated layout changes could move them either side of the limit | compile across several rustc / platform-tools versions and compare | **moderate** — inferred from the margin size, not observed across versions |
| H4 | On SBF, exceeding the frame is silent memory corruption rather than a trap | a crafted program that provably overruns and then observes corrupted memory | **moderate** — it is what the toolchain's own message says ("may cause undefined behavior"), and SBF has no stack guard page, but I have not demonstrated corruption |

**I have not patched mpl-core and I have not measured a fix.** The "suggested
direction" in section 5 is a direction, not a tested remedy, and it is offered
because a maintainer will evaluate it faster than I can.

### 0.3 NOT CLAIMED

* **No exploit.** I have not demonstrated that an attacker can reach these
  frames, cause an overflow, or control what the overflow writes. I do not
  know whether a practical attack exists.
* **No upstream remediation.** No patch has been submitted, accepted, or
  released. Nothing in this project's documentation says mpl-core has fixed
  this, and nothing should until a released version demonstrably has.
* **No severity rating assigned on the maintainers' behalf.** The impact
  depends on how an integrator uses the affected path. Section 1 states why it
  matters *for a custody protocol*; that is our context, not a CVSS score.
* **No claim about other versions.** Everything here is `=0.12.1`. Earlier and
  later versions were not tested.

---

## 1. Summary

Three functions in `mpl-core`'s `hooked` module exceed Solana's 4,096-byte SBF
stack frame limit when compiled for the SBF target. `cargo build-sbf` reports
each as **`Error:`** and **still exits 0 with a usable `.so`**.

Any program that calls `mpl_core::Asset::deserialize`,
`mpl_core::Collection::deserialize`, or reaches
`registry_records_to_plugin_list`, therefore ships with a frame that can
overflow. On SBF an overflow is **not a trap** — it is silent memory
corruption, with no panic and no log line.

The affected code path is plugin deserialisation, which in most integrations is
what determines **asset ownership**. For a custody protocol that is the value
that decides who may withdraw.

## 2. Affected crate and version

| | |
|---|---|
| Crate | `mpl-core` |
| Version | **0.12.1** (crates.io registry) |
| Features | `default-features = false`, `features = ["anchor"]` |
| Also present in | likely 0.12.x and any version with the same `hooked` implementation — **not verified beyond 0.12.1** |

## 3. Exact diagnostics

Verbatim from `cargo build-sbf`:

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

| Symbol | Offset | Limit | Over | Frame |
|---|---:|---:|---:|---:|
| `hooked::plugin::registry_records_to_plugin_list` | 4,240 | 4,096 | **+144** | 4,480 |
| `hooked::asset::<Asset>::deserialize` | 4,104 | 4,096 | **+8** | 4,288 |
| `hooked::collection::<Collection>::deserialize` | 4,144 | 4,096 | **+48** | 4,224 |

## 4. Source locations

| Function | File | Line |
|---|---|---|
| `registry_records_to_plugin_list` | `src/hooked/plugin.rs` | **260** |
| `Asset::deserialize` | `src/hooked/asset.rs` | ~30 (calls the above at **41**) |
| `Collection::deserialize` | `src/hooked/collection.rs` | ~30 (calls the above at **41**) |
| `PluginsList` | `src/hooked/advanced_types.rs` | **189** |

## 5. Likely root cause

`registry_records_to_plugin_list` (`src/hooked/plugin.rs:260`) folds a
`PluginsList` **by value** through a closure:

```rust
let result = registry_records
    .iter()
    .try_fold(PluginsList::default(), |mut acc, record| {
        ...
        let plugin = Plugin::deserialize(&mut &account_data[record.offset as usize..])?;
        match plugin { /* 19 arms, each writing one Option field of acc */ }
```

`PluginsList` (`advanced_types.rs:189`) has **19 `Option<…Plugin>` fields**,
one per plugin variant. Each is a struct containing a `BasePlugin` plus the
plugin's own payload, and several payloads are themselves large
(`Royalties` carries a creator vector and a rule set; `Attributes` carries a
vector; `VerifiedCreators` likewise).

Carrying that accumulator by value through `try_fold`, **plus** the
`Plugin` temporary produced by `Plugin::deserialize` in the same frame, is what
pushes the frame to 4,480 bytes. The two `deserialize` functions inherit the
problem because each constructs a `PluginsList` in its own frame as well
(`asset.rs:41`, `collection.rs:41`).

The +8 and +48 byte overruns suggest those two are marginal — small layout
changes would move them either side of the limit, which makes them fragile
rather than merely broken.

### Suggested direction

Not a patch, because it should be the maintainers' call:

1. **Box the accumulator** — `try_fold(Box::new(PluginsList::default()), …)`,
   or build it on the heap and populate through `&mut`.
2. **Box the large variants** inside `PluginsList`, so the struct is a set of
   pointers rather than inline payloads.
3. **Avoid the by-value fold** — a plain `for` loop writing into a
   heap-allocated `PluginsList` keeps the accumulator out of the frame.

Option 1 is the smallest change and would likely bring all three symbols under
the limit at once, since all three frames are dominated by the same struct.

## 5a. Minimal reproduction

The repository contains a standalone crate, `docs/security/r25-repro/`, whose
only purpose is to reproduce V1-V4 without any Phew Run code. It is detached
from this repository's Cargo workspace (`[workspace]` in its own
`Cargo.toml`), so it can be copied out and built anywhere.

`Cargo.toml` — two dependencies:

```toml
[workspace]

[package]
name = "r25-repro"
version = "0.0.0"
edition = "2021"

[lib]
crate-type = ["cdylib", "lib"]

[dependencies]
mpl-core = "=0.12.1"
solana-program = "2.3.0"

[profile.release]
overflow-checks = true
lto = "fat"
codegen-units = 1
```

`src/lib.rs` — one call:

```rust
use solana_program::{
    account_info::AccountInfo, entrypoint, entrypoint::ProgramResult, pubkey::Pubkey,
};

entrypoint!(process);

pub fn process(_id: &Pubkey, accounts: &[AccountInfo], _d: &[u8]) -> ProgramResult {
    let data = accounts[0].try_borrow_data()?;
    let asset = mpl_core::Asset::deserialize(&data).map_err(|_| {
        solana_program::program_error::ProgramError::InvalidAccountData
    })?;
    solana_program::msg!("owner {}", asset.base.owner);
    Ok(())
}
```

Build it:

```bash
cd docs/security/r25-repro
cargo build-sbf
echo "exit=$?"
```

### What it produced, 2026-12-02

```
Error: Function _ZN8mpl_core6hooked6plugin31registry_records_to_plugin_list17h1fd266ab698378bbE
  Stack offset of 4240 exceeded max offset of 4096 by 144 bytes, ...
  Estimated function frame size: 4480 bytes.

Error: Function _ZN8mpl_core6hooked5asset57_$LT$impl$u20$...Asset$GT$11deserialize17hb8a896810c45235bE
  Stack offset of 4104 exceeded max offset of 4096 by 8 bytes, ...
  Estimated function frame size: 4288 bytes.

Error: Function _ZN8mpl_core6hooked10collection62_$LT$impl$u20$...Collection$GT$11deserialize17h650802b37c96d912E
  Stack offset of 4144 exceeded max offset of 4096 by 48 bytes, ...
  Estimated function frame size: 4224 bytes.

    Finished `release` profile [optimized] target(s) in 32.72s
exit=0
```

Three observations, each of which is a separate point for a maintainer:

1. **The offsets and frame sizes are byte-identical** to those from Phew Run's
   own build (section 3): 4,240/+144/4,480; 4,104/+8/4,288; 4,144/+48/4,224.
   Only the symbol hashes differ, as they must. The overflow is therefore not
   an artefact of our Anchor version, our profile, or our program's code. This
   is V4.

2. **`exit=0`.** A build that prints the word `Error:` three times succeeds,
   and `target/deploy/r25_repro.so` (129,760 bytes) is produced and
   deployable. Any CI that checks only the exit status reports this build as
   clean. This is V3, and it is arguably the more serious half of the finding:
   a diagnostic nobody is forced to read is a diagnostic that will not be
   read. Phew Run's own `scripts/check-sbf.sh` exists because of this.

3. **The whole program is 25 lines and calls one mpl-core function.** There is
   no configuration to rule out and no integration to blame.

---

## 6. Build configuration

| | |
|---|---|
| Toolchain | Solana `platform-tools` **v1.52** (`rustc 1.89.0-dev`) |
| Command | `cargo build-sbf` |
| Target | `sbpf-solana-solana`, release profile |
| Host | reproduced on **Windows 11** and on **ubuntu-latest** (GitHub Actions) |
| Consumer | `anchor-lang` 0.31.2, `mpl-core` 0.12.1 with the `anchor` feature |
| Reproducibility | **certain** — every build emits all three diagnostics |

The `anchor` feature is what compiles `hooked` into the graph. It is required
by any program using `Account<'info, BaseAssetV1>`, so a consumer that only
needs the *base* account type still compiles the overflowing code.

## 7. Why the symbols are dead-stripped in our build

Our program deliberately uses **only** `mpl_core::accounts::BaseAssetV1` and
the `CpiBuilder` types. It never references `mpl_core::Asset`,
`mpl_core::Collection`, or `hooked::advanced_types`. LTO therefore eliminates
all three functions.

Verified with `llvm-nm` against the unstripped artifact:

```
target/sbpf-solana-solana/release/phew_lock.so    1,296 symbols
  registry_records_to_plugin_list            absent
  hooked::asset::<Asset>::deserialize        absent
  hooked::collection::<Collection>::deserialize absent
```

A build gate (`scripts/check-sbf.sh`) enforces both halves on every CI run: it
refuses any source reference to the advanced types, and it fails the build if
any reported overflowing symbol is present in the linked binary.

## 8. Is any reachable instruction path able to reference them?

**In our program: no, by construction and by check.**

| Evidence | Strength |
|---|---|
| No source reference to the advanced types; grep-enforced in CI | strong |
| All three symbols absent from the linked binary | strong |
| 21 runtime tests redeem **plugin-bearing** Core assets and read the correct owner every time, across 289/301/312-byte account layouts | supporting |
| Inlining could in principle remove a symbol while keeping the code | **the gap** |

On the last point: each function exceeds 4 KB **alone**, so inlining one into
a caller would make the caller overflow and be reported in turn. No such
diagnostic appears. **That is reasoning, not proof**, and it is why we hold the
finding open internally rather than closing it on static evidence.

**For other consumers: yes, trivially.** Calling `Asset::deserialize` is the
documented way to read plugin state, and the build does not stop you — it
prints `Error:` and succeeds.

## 9. Hashes, for exact reproduction

| Item | Value |
|---|---|
| Our artifact (`phew_lock.so`, stripped) | `ad9ffb02982d07d5c108e4dd2e5aebd3959c4b36699ff7023f15c7a87bdaef1f` |
| Our unstripped artifact | `target/sbpf-solana-solana/release/phew_lock.so`, 1,296 symbols, 564,904 bytes |
| mpl-core source | crates.io `mpl-core` **0.12.1** — maintainers can verify against their own published tarball; we have not computed a tarball digest and should not assert one |
| Deployed mainnet Core binary (context, not the compiled dependency) | `51d41542456639a01820c747e72b9d3b4ca258930a5bbb7e78db0cda133dc209`, 848,320 bytes, program `CoREENxT6tW1HoK8ypY1SxRMZTcVPm7R94rH4PZNhX7d`, slot 455,005,931 |

Minimal reproduction for a maintainer: any Anchor program depending on
`mpl-core = { version = "=0.12.1", default-features = false, features = ["anchor"] }`
that uses `Account<'info, BaseAssetV1>`, built with `cargo build-sbf` under
platform-tools v1.52.

## 10. Submission status — NOT SUBMITTED

**This is now decision D5 on the owner sign-off surface**
([`owner-decisions.md`](owner-decisions.md) §4a), with a checkbox for approved
/ approved-with-changes / declined and a line for the attribution to use. It
was previously only a paragraph here, which made it easy to read as a task
rather than as a decision.

| Requirement | State |
|---|---|
| Report prepared | ✅ this document |
| Appropriate channel identified | ⚠️ **not confirmed.** Metaplex publishes a GitHub repository and has a security policy; I have **not verified** the current preferred channel for a memory-safety report, and I will not guess between a public issue and a private disclosure address. |
| Submitted | ❌ **No.** |
| Submission reference | — |
| Upstream response | — |
| Upstream fix confirmed | ❌ **No. Do not record one.** |

### Why I stopped here

Two reasons, both deliberate:

1. **It is an outward-facing disclosure.** Filing a memory-safety report
   against a third party's code, under this project's name, is a published
   communication. That is the owner's call, not mine.
2. **Public vs private matters.** This is a latent memory-safety issue in a
   widely used NFT standard. Filing it as a **public** GitHub issue discloses
   it to everyone simultaneously, including anyone who might use it against a
   consumer who *does* call the affected functions. A private channel is
   likely the responsible route, and I could not verify which one Metaplex
   currently prefers.

### What is needed from the owner

| # | Decision |
|---|---|
| 1 | Approve submission at all |
| 2 | Choose the channel: Metaplex's security contact (private) or a GitHub issue (public). **Recommendation: private first**, escalating to public only if there is no response within a stated window |
| 3 | Confirm the attribution to use, if any |

Once submitted, record the reference and any response in §10 and update
**R25-a** in [`finding-register.md`](finding-register.md). **R25 stays
`MITIGATED` until then.**

### What was explicitly not done

- No dependency upgrade to make the diagnostic disappear. `0.12.1` is now
  pinned exactly (`=0.12.1`), with the artifact **measured unchanged**.
- No fork, no vendored patch.
- No claim of an upstream fix.
