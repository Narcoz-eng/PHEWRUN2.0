# F-15 §2.2 — `system_instruction` Deprecation: Remediation Proposal

**Prepared 2026-12-05** while CI run #19 validates
`ec991eb9e4256ed2f282ffe7729df7f9d7faedf8b0fe9c89dfb75814ca5736c7`.
**Nothing is applied.** No program source, dependency or build configuration
was touched. This document is the proposal only.

Scope: the **one** first-party deprecation in F-15. The `AccountInfo::realloc`
warning is inside Anchor's macro expansion and is deliberately excluded —
see §6.

---

## 1. The finding

```rust
// programs/phew-lock/src/lib.rs:21
use anchor_lang::solana_program::{program::invoke, system_instruction};

// programs/phew-lock/src/lib.rs:163
&system_instruction::transfer(
```

```
warning: use of deprecated module `anchor_lang::solana_program::system_instruction`:
         Use `solana_system_interface` crate instead
  --> programs\phew-lock\src\lib.rs:21:52
```

One warning, one import, one call site. This is the only F-15 warning in code
we own and can change.

---

## 2. The central claim: this change should be byte-neutral

**I expect the artifact hash to be unchanged, and here is why.**

`solana_program::system_instruction` is not an implementation. The entire
module, in `solana-program 2.3.0`, is **12 lines**:

```rust
#![deprecated(since = "2.3.0", note = "Use `solana_system_interface` crate instead")]

pub use solana_system_interface::{
    error::SystemError,
    instruction::{
        advance_nonce_account, allocate, /* … */ transfer, transfer_many,
        transfer_with_seed, upgrade_nonce_account, withdraw_nonce_account,
        SystemInstruction,
    },
    MAX_PERMITTED_ACCOUNTS_DATA_ALLOCATIONS_PER_TRANSACTION, MAX_PERMITTED_DATA_LENGTH,
};
```

A deprecation attribute and a `pub use`. So
`system_instruction::transfer` **is**
`solana_system_interface::instruction::transfer` — the same function, in the
same crate, at the same version. Changing the import changes the *path the name
resolves through*, not the code that runs.

### 2.1 The version is already fixed, and it is 1.0.0

Measured with `cargo tree --locked -p phew-lock`:

```
solana-system-interface v1.0.0
├── anchor-lang v0.32.3 ──> kaigan v0.5.0 ──> mpl-core v0.12.1 ──> phew-lock
└── solana-example-mocks v2.2.1 ──> solana-program v2.3.0
                                    ├── anchor-lang v0.31.3 ──> anchor-spl ──> phew-lock
                                    └── anchor-lang v0.31.3 ──> phew-lock
```

`solana-system-interface 1.0.0` is **already compiled into this artifact**.
Adding it as a direct dependency adds **no new crate, no new checksum and no
new audit surface** — the same situation as `solana-security-txt` in F-17, and
for the same reason: we are promoting something already in the graph.

### 2.2 Feature unification — the one way this could go wrong

`solana-program 2.3.0` declares it as:

```toml
[dependencies.solana-system-interface]
version = "1.0"
features = ["bincode"]
```

Cargo unifies the **union** of features across all dependents. If our direct
dependency requested *more* than `bincode`, the crate would be compiled
differently and the artifact would change. If it requests the same set, or a
subset, the union is unchanged and so is the compilation.

So the declaration must mirror it exactly:

```toml
solana-system-interface = { version = "=1.0.0", features = ["bincode"] }
```

Pinned with `=`, matching the `mpl-core` convention in this manifest: it
contributes to the deployable artifact, so it must not float.

**`frozen-abi` must not be enabled.** It pulls `solana-frozen-abi`,
`solana-frozen-abi-macro` and `solana-logger`, and would genuinely change the
binary.

### 2.3 This is a prediction, not a measurement

I have **not** built it. §2 is reasoned from the crate sources and the resolved
lockfile. Confidence is **high** — a `pub use` of an already-compiled function
with unchanged features has no mechanism by which to alter codegen — but it is
an argument, and §4 is the experiment that settles it.

If the hash **does** change, that is itself a finding worth having: it would
mean something about the dependency graph is not what §2.1 and §2.2 describe,
and it must be understood before the change is accepted.

---

## 3. The proposed patch

### 3.1 `programs/phew-lock/Cargo.toml`

```toml
[dependencies]
# Already compiled into the artifact via solana-program 2.3.0 and
# anchor-lang 0.32.3 (through kaigan/mpl-core). Promoted to a direct
# dependency so the call site can name it without going through the
# deprecated solana_program re-export. features MUST mirror
# solana-program's own declaration exactly, or feature unification changes
# the compiled output. See docs/security/f15-system-instruction-remediation.md.
solana-system-interface = { version = "=1.0.0", features = ["bincode"] }
```

### 3.2 `programs/phew-lock/src/lib.rs:21`

```diff
-use anchor_lang::solana_program::{program::invoke, system_instruction};
+use anchor_lang::solana_program::program::invoke;
+use solana_system_interface::instruction as system_instruction;
```

The `as system_instruction` alias means **line 163 does not change at all**.
That is deliberate: the call site is in the SOL-transfer path, and a diff that
leaves the financial code untouched is far easier to review than one that
rewrites the call.

**Total diff: 2 lines of source, 1 line of manifest.** No instruction
semantics, no account constraint, no seed, no maturity rule, no redemption
logic.

---

## 4. Verification procedure

In order. Step 3 is the gate on everything after it.

1. Apply §3. Confirm `git diff` is exactly 3 lines across 2 files.
2. `cargo build-sbf` and confirm the `system_instruction` warning is gone and
   the displayed warning count has dropped **13 → 12**.
3. **`sha256sum target/deploy/phew_lock.so`.**
   * **`ec991eb9…`** → the prediction holds. The change is artifact-neutral:
     no new reproducibility round and no new approval decision beyond the one
     already pending.
   * **anything else** → **STOP.** Do not proceed, do not approve. Record both
     hashes, diff the two binaries, and establish which crate recompiled
     differently and why. Report before continuing.
4. `cargo clean && cargo build-sbf` twice; confirm byte-identical via `cmp`.
5. `bash scripts/check-sbf.sh` — the three R25 symbols must still be absent
   from the linked binary.
6. `python3 scripts/check-program-identity.py` — must still PASS, with the
   embedded identity still at 1 occurrence. (The offset **may** move if the
   binary changes at all; the occurrence count must not.)
7. `cd tests/integration && cargo test --release` — expect 108/108.
8. `cd backend && npm test` — expect 197/197.
9. Re-run `a1`–`a13` at level F. **Required if and only if step 3 produced a
   different hash.** If the artifact is byte-identical, run #19's level-F
   evidence already applies to it — that is the whole value of the prediction.

### 4.1 Regression tests required

| Test | Asserts | Why |
|---|---|---|
| Build-log assertion in CI | `deprecated.*system_instruction` count is **0** | the fix cannot silently regress |
| Build-log assertion in CI | total displayed warnings ≤ 12 | catches a *new* warning being masked by the old count |
| Manifest assertion | `solana-system-interface` is pinned with `=` and has exactly `["bincode"]` | a later feature addition would change the artifact invisibly |
| Existing SOL-transfer coverage | unchanged behaviour | the encoding must be identical; no new test is needed because the function is literally the same one |

No new behavioural test is proposed, and that is the honest position: if §2 is
right, there is **no behaviour change to test**. Writing a test that passes
identically before and after would be theatre. The meaningful assertion is the
artifact hash in step 3.

### 4.2 `Cargo.lock`

The lock gains a dependency **edge** (`phew-lock → solana-system-interface
1.0.0`). No new `[[package]]` entry, because the package is already there.

`scripts/check-artifact.sh` **records** `cargo_lock_sha256` at `--approve` time
but does **not** compare it, so a changed lock hash does not trip the artifact
gate. Worth stating explicitly so nobody later mistakes the absence of a
failure for the absence of a change.

---

## 5. Sequencing recommendation

**Do not apply this until run #19's level-F evidence is in hand and the artifact
decision is made.**

Even though §2 predicts a byte-identical artifact, the prediction is unverified.
Applying it now would mean the binary under adversarial test at level F is not
the binary in the working tree — and if the prediction were wrong, run #19's
evidence would attach to a superseded artifact. The cost of waiting is one
warning; the cost of being wrong is the evidence.

**Recommended order:**

1. Run #19 completes → level-F evidence for `ec991eb9…`. **Done; the evidence
   itself is still blocked on retrieval.**
2. Owner decides on the artifact.
3. Apply **this change alone**, in its own commit, and run §4.
4. F-17 separately, in its own commit, after its four values arrive.

> **Changed, 2026-12-05.** This section previously recommended applying this
> change together with F-17 to spend one approval cycle instead of two. The
> owner direction requires them separate (§5.1 *"Do not bundle this change
> with CI-1"*, §7 *"Keep the implementation separate from CI-1 and F-15"*).
> Complying.
>
> The cost of separating is smaller than it first appears, and §2 is why: if
> this change is byte-neutral as predicted, it consumes **no** artifact
> decision, so separating it costs nothing at all. The prediction is exactly
> what makes the owner's sequencing cheap. If the prediction fails, §4 step 3
> stops the work — and in that case it is far better to be holding a
> single-purpose three-line diff than one bundled with F-17's new embedded
> strings, because the cause would be unambiguous.
>
> That reverses my earlier reasoning. Separate is better here, and the
> bundling argument only looked right while the byte-neutrality prediction was
> being treated as uncertain.

---

## 6. Explicitly out of scope

* **`AccountInfo::realloc`.** Inside Anchor 0.31.2's `#[program]` expansion.
  `grep -n "realloc" programs/phew-lock/src/*.rs` returns nothing. The only
  ways to silence it are an Anchor upgrade or `#[allow(deprecated)]` over the
  whole program module — the latter would also hide §1 and every future
  first-party deprecation, which is strictly worse than the warning. **No
  action. Accept and record.**
* **The 11 `unexpected_cfgs` warnings.** `Cargo.toml`-only, treated separately
  in [`f15-warning-inventory.md`](f15-warning-inventory.md) §2.1.
* **Suppression of any kind.** No `#[allow]`, no `--cap-lints`, no filtering of
  build output.
