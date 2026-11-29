# mpl-core SBF Stack Analysis (R25)

**Date:** 2026-11-29 · **Crate:** `mpl-core 0.12.1` · **Toolchain:** platform-tools v1.52, `solana-cargo-build-sbf 3.1.14`
**Verdict:** 🟢 **Not reachable from `phew_lock`. Proven by static trace + symbol table.**
**Residual:** 🟡 runtime confirmation of the `BaseAssetV1` path with plugin-bearing assets still outstanding.

---

## 1. The finding

Building `phew_lock` emits three SBF diagnostics from inside the dependency:

```
Error: Function ...mpl_core6hooked6plugin31registry_records_to_plugin_list...
       Stack offset of 4240 exceeded max offset of 4096 by 144 bytes
Error: Function ...mpl_core6hooked5asset...Asset...11deserialize...
       Stack offset of 4104 exceeded max offset of 4096 by 8 bytes
Error: Function ...mpl_core6hooked10collection...Collection...11deserialize...
       Stack offset of 4144 exceeded max offset of 4096 by 48 bytes
```

Two properties make this dangerous and easy to miss:

1. The text says `Error:` but **the build still exits 0 and still emits a `.so`.** A CI job gating on exit code would pass.
2. Stack-frame overflow on SBF is not a crash — it is silent corruption of adjacent frame data. The toolchain says so: *"may cause undefined behavior during execution."*

If reached, this would corrupt memory inside the code path that decides **who owns a position**.

---

## 2. Static trace

### 2.1 What we use

`phew_lock` touches mpl-core in exactly two places:

| Use | Type / call |
|---|---|
| Ownership verification in `redeem` | `Account<'info, BaseAssetV1>` |
| Asset creation in `create_token_lock` | `CreateV2CpiBuilder` |

We never reference `mpl_core::Asset`, `mpl_core::Collection`, or anything else from `hooked::advanced_types`.

### 2.2 What `Account<'info, BaseAssetV1>` actually calls

`src/hooked/mod.rs:88`:

```rust
impl AccountDeserialize for BaseAssetV1 {
    fn try_deserialize_unchecked(buf: &mut &[u8]) -> anchor_lang::Result<Self> {
        let base_asset = Self::from_bytes(buf)?;
        Ok(base_asset)
    }
}
```

`src/generated/accounts/base_asset_v1.rs:35`:

```rust
pub fn from_bytes(data: &[u8]) -> Result<Self, std::io::Error> {
    let mut data = data;
    Self::deserialize(&mut data)      // derived borsh, base fields only
}
```

`base_asset_v1.rs` contains **zero** occurrences of `hooked` or `plugin` (verified by `grep -c` → 0). The struct is six fields: `key`, `owner`, `update_authority`, `name`, `uri`, `seq`.

### 2.3 What the overflowing functions are called by

```
registry_records_to_plugin_list   ← hooked/asset.rs:41   (Asset::deserialize)
                                  ← hooked/collection.rs:41 (Collection::deserialize)
```

Only those two. Both are the **plugin-aware advanced types**, disjoint from `BaseAssetV1`.

**Static conclusion:** the dangerous call graph is entered only via `Asset::deserialize` / `Collection::deserialize`, neither of which we reference.

---

## 3. Symbol-table evidence

A static trace proves intent; the symbol table proves what shipped.

### 3.1 A false start, recorded deliberately

The first check ran `llvm-nm --defined-only target/deploy/phew_lock.so` and reported `0` matches. **That was not evidence.** The deployed artifact is stripped — it has `0` defined symbols in total, so *every* query returns zero. A conclusion drawn from it would have been worthless.

### 3.2 The valid test

`target/sbpf-solana-solana/release/phew_lock.so` is unstripped: **1,277 symbols**.

```
$ llvm-nm target/sbpf-solana-solana/release/phew_lock.so | grep -c <symbol>

  registry_records_to_plugin_list                   0
  hooked5asset          (Asset::deserialize)        0
  hooked10collection    (Collection::deserialize)   0
  registry_records_to_external_plugin_adapter_list  0
```

**Control** — confirming the tool works on this binary:

```
  create_token_lock  ✓      redeem         ✓
  finalize_nft       ✓      validate_mint  ✓
```

**Every mpl-core symbol retained (17 total):**

```
mpl_core6hooked11anchor_impl119_...          ← AccountDeserialize for BaseAssetV1
mpl_core9generated12instructions9create_v2...← the CPI builder
```

Only the two surfaces we actually use survived link-time dead-code elimination. Disassembly (`llvm-objdump -d`) likewise yields 0 matches for `hooked` or `registry_records`.

### 3.3 Conclusion

**The three overflowing functions are not present in the deployable artifact.** They are compiled while building the crate, trigger the diagnostic, and are then stripped because nothing reaches them. Under the current source they cannot execute.

---

## 4. Consequence: a load-bearing constraint

This elevates an earlier convenience into a hard rule.

> **`phew_lock` must never use `mpl_core::Asset`, `mpl_core::Collection`, or any
> `hooked::advanced_types` item on-chain. Only `BaseAssetV1` and the generated
> `*CpiBuilder`s are permitted.**
>
> Adding a single `use mpl_core::Asset` would link an overflowing function into
> the binary and reintroduce undefined behaviour in the ownership path.

A reviewer will not catch this, so it is enforced mechanically — see §6.

---

## 5. Bearing on R1 (plugin-bearing deserialisation)

R1 asks whether `BaseAssetV1` deserialises correctly for assets carrying plugins. Core packs plugin data **after** the base struct in the same account, so the question is whether the parser tolerates trailing bytes.

**`from_bytes` calls `Self::deserialize(&mut data)`, not `try_from_slice`.**

That distinction is the whole answer on the static side:

| Method | Trailing bytes |
|---|---|
| `BorshDeserialize::deserialize(&mut buf)` | **consumes what it needs, ignores the rest** ✅ |
| `try_from_slice(buf)` | **errors** ❌ |

Had mpl-core used `try_from_slice`, every plugin-bearing asset would fail to deserialise and R1 would be a live bug. It does not.

Two supporting facts:

- `impl Owner for BaseAssetV1 { fn owner() -> Pubkey { crate::ID } }` — Anchor enforces `account.owner == mpl_core::ID`, defeating hand-rolled fakes.
- `DISCRIMINATOR = &[Key::AssetV1 as u8]` — one byte, and `BaseAssetV1.key` *is* that byte, so Anchor's check and the parse offset agree.

**R1 status: static half answered, runtime half still open.** Reading the base fields correctly *in the presence of* real plugin bytes — specifically that `owner` lands at the right offset when `name`/`uri` are non-empty and an Attributes plugin follows — has not been executed. That requires minting real assets on a validator.

---

## 6. Mechanical enforcement

Added to CI so the constraint in §4 cannot regress:

```bash
# forbid the plugin-aware advanced types on-chain
grep -rnE "mpl_core::(Asset|Collection)\b|hooked::advanced_types" programs/*/src/ \
  && { echo "FAIL: advanced Core types overflow the SBF stack (R25)"; exit 1; }

# treat SBF stack diagnostics as build failures, which the toolchain does not
cargo build-sbf 2>&1 | tee build.log
grep -qE "^Error: .*Stack offset" build.log \
  && { echo "FAIL: SBF stack overflow in a reachable function"; exit 1; }
```

The second check matters most: it converts a diagnostic the toolchain prints-and-ignores into a failure. Our own `CreateTokenLock` overflow (fixed by boxing six accounts) would have shipped without it.

---

## 7. Limitations of this analysis

Stated so the evidence is not over-read:

1. **Static + link-time only.** No runtime execution has occurred.
2. **Valid for this source tree and this dependency set.** Adding a dependency that pulls in `hooked` would invalidate it; §6 guards the obvious route, not every route.
3. **Dead-code elimination is a property of this build profile** (`lto = "fat"`, `codegen-units = 1`). A debug or non-LTO build may retain the symbols. They would still be unreachable, but the diagnostic would persist.
4. **Upstream is unfixed.** mpl-core 0.12.1 ships functions that overflow the SBF stack. Any Solana program calling `Asset::deserialize` on-chain today has undefined behaviour. **This should be reported upstream.**
5. **R1's runtime half is not closed by this document.**

---

## 8. Alternatives, if the constraint ever becomes untenable

Recorded now so the decision is not re-litigated under pressure.

| Option | Assessment |
|---|---|
| **Keep `BaseAssetV1` only** (current) | ✅ Proven unreachable. Sufficient for every on-chain need: ownership, collection membership, discriminator. |
| Hand-rolled offset parser | Removes the dependency from the hot path but duplicates a layout that can change upstream. Strictly worse unless mpl-core breaks `BaseAssetV1`. |
| Patch the dependency | Rejected. Forking a crate that handles asset ownership means owning its security surface with no upstream review. |
| Newer mpl-core | Worth monitoring, but 0.12.1 is current stable. Re-run this analysis on every bump. |
| Read plugins off-chain only | **Already our design.** Attributes and rarity are read by the indexer via DAS, never on-chain. The on-chain program needs only `owner` and `update_authority`. |

The last row is why the constraint is comfortable rather than limiting: nothing in the financial path needs plugin data.
