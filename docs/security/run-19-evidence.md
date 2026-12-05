# Run #19 — Validator Evidence, and a Reproducibility Finding

**Run:** `https://github.com/Narcoz-eng/PHEWRUN2.0/actions/runs/47527148039`
**Commit:** `20c1f61a3697eb2b4b474cafa933830d3a5ffd57`
**Collected:** 2026-12-05, from `validator-evidence` (`versions.txt`,
harness output) supplied by the owner. The Actions logs and artifacts API
require authentication, which this environment does not have.

**Headline: `a1`–`a13` all passed at level F — against an artifact that is NOT
the locally verified one.**

---

## A. Job results

| Job | Result | Duration |
|---|---|---|
| `backend-unit` | success | 10s |
| `program` | success | 53s |
| `database` | success | 38s |
| `audit` | success | 2m48s |
| `program-runtime` | success | 3m56s |
| `validator` | success | 8m46s |

Nothing skipped, cancelled or inconclusive. All 18 `validator` steps green,
including step 13 `assert the harness actually ran every suite`.

### A.1 Toolchain

```
solana-cli            3.1.14 (src:3134055b; feat:534737035, client:Agave)
solana-test-validator 3.1.14 (src:3134055b; feat:534737035, client:Agave)
rustc                 1.100.1 (20ddd0171 2026-11-25)
solana-cargo-build-sbf 3.1.14
platform-tools        v1.52
cluster               3.1.14
```

Local host for comparison: identical rustc, identical `build-sbf`, identical
platform-tools — but `solana-cli 3.1.14 (src:ca2c682f…)` versus CI's
`src:3134055b`. **Same version string, different source revision.** Noted
because it is a real environmental difference and a candidate explanation in §B.

---

## B. Artifact reproducibility — **FAILED**

| | SHA-256 |
|---|---|
| Local (Windows), 4 clean builds | `ec991eb9e4256ed2f282ffe7729df7f9d7faedf8b0fe9c89dfb75814ca5736c7` |
| **CI (Linux), same commit** | **`5db73c4abf9081de5f499b577b10a3a37689e12e7146695bb6b5cbb2ed111630`** |
| Equal? | **NO** |

Both built from commit `20c1f61`, same `Cargo.lock`, same `cargo build-sbf`,
same declared Program ID.

**Per the owner direction: the reproducibility claim stops here. Neither
artifact is approved. No repeated rebuilding was attempted to produce a
matching hash.**

### B.1 A correction I need to make plainly

`f10-migration-report.md` §5 recorded *"Reproducible — yes, byte-identical"* on
the strength of four clean builds. Those four builds were **all on the same
machine**. That measures **determinism on one host**, which is a strictly
weaker property than **reproducibility**, and I reported the weaker
measurement under the stronger word.

The correct statement is:

* **Deterministic on a single host:** ✅ measured, four builds, byte-identical.
* **Reproducible across hosts:** ❌ **disproved**, by this run.

This matters for the decision in front of the owner: a build that is only
host-deterministic cannot be independently verified by an auditor on their own
machine, which is most of the point of recording an artifact hash at all.

### B.2 Confirmed contributor: embedded path separators

The local artifact embeds source-location strings — `core::panic::Location`
file paths — using the **host's** directory separator:

```
programs\phew-lock\src\lib.rs      ×5
programs\phew-lock\src\state.rs
programs\phew-lock\src\token22.rs
src\lib.rs                         ×3
```

plus relative dependency paths (`src\de\mod.rs`,
`src\generated\instructions\create_v2.rs`, `src\extension\mod.rs`, …). On Linux
every one of those is `/`. 19 such runs, **40 backslashes**, in crates compiled
on this machine.

A further 12 runs are prebuilt Rust std paths carrying
`D:\a\platform-tools\platform-tools\c\out\rust\library\…`. Those are baked into
the std that ships *inside* platform-tools v1.52 — cross-compiled by Anza on a
Windows machine — so they are byte-identical on Linux and are **not** a
divergence.

### B.3 But it is not the whole explanation

Tested rather than assumed. Flipping `\` → `/` in exactly those 19 non-std runs
of a copy of the local artifact (length-preserving, so no structural shift):

```
local          ec991eb9e4256ed2f282ffe7729df7f9d7faedf8b0fe9c89dfb75814ca5736c7
after flipping 0f2bc51d66adbe532ce92d9639f8ef04a65e17d8249072428dbf324a8b2f790b
CI             5db73c4abf9081de5f499b577b10a3a37689e12e7146695bb6b5cbb2ed111630
```

A third hash. **So path separators are a real difference and an insufficient
one.** At least one further source of divergence exists and I have not
identified it.

### B.4 What remains unexplained, and the honest limit

I cannot finish this diagnosis without the CI binary. Candidates, none
confirmed:

| Candidate | Why plausible | How to test |
|---|---|---|
| A different `build-sbf`/platform-tools build behind the same version string | CI's `solana-cli` is `src:3134055b`, the local one `src:ca2c682f`; the installer ships the toolchain, so its LLVM/std could differ too | compare `.so` section sizes; ask CI to print `llvm --version` |
| `-C metadata` / unit hashes differing because the **workspace path** is part of a path-dependency's unit hash | our program is a path dependency, and its absolute path differs | a `trim-paths` build on both hosts |
| Host-dependent codegen in a proc-macro-generated constant | proc macros run on the host | compare the two binaries' `.rodata` |
| Section padding or link order | platform-dependent linking | section-by-section diff |

**The single decisive artefact is the CI-built `phew_lock.so`.** It is not in
`validator-evidence`. With it, a byte diff settles this in minutes.

### B.5 The fix that would make the question go away

Path-independent builds, via `trim-paths` in the release profile or
`--remap-path-prefix`. That is a **build configuration change** which alters the
artifact, so it is proposed, not applied, and it needs its own authorization and
its own measurement on both hosts.

Worth stating: had this been in place from the start, §B.2 would not exist and
§B.3 might have been the whole story.

### B.6 What IS verified about the CI artifact

| Check | Result |
|---|---|
| Deployed bytes == built bytes | ✅ `built=5db73c4a…`, `onchain=5db73c4a…` |
| Program executable on the cluster | ✅ `Executable: true` |
| Program ID actually running | ✅ `C1Hcck3u7xMnLQKCWBEbdURZPA6ivJXfYPw8a176Esuk` (compute report header) |
| Embedded Program ID verified | ⚠️ **not directly.** The `program` job's identity gate passed, which checks the 32 raw bytes in the artifact it built — the same build as the validator job's. Not an independent binary inspection of `5db73c4a…`. |
| Retired IDs absent | ⚠️ same basis — the gate's `artifact is free of retired identities` check passed in CI, not re-measured here |

---

## C. Validator matrix

Artifact under test: **`5db73c4a…`** (CI-built) — **not** `ec991eb9…`.
Execution level **F** throughout: real `solana-test-validator` 3.1.14 over
JSON-RPC at `http://127.0.0.1:8899`, against a genesis-preloaded program whose
on-chain bytes match the build.

Command: `cargo test` in `tests/validator` (harness step 12). Exit code 0 for
every binary.

### C.1 `a1`–`a13` — `tests/rpc_adversarial.rs`, 13 passed / 0 failed, 70.03s

| Test | Description | Executed | Result | Level | Artifact |
|---|---|---|---|---|---|
| `a1` | a forged asset derives an uninitialised position | ✅ | **PASS** | F | `5db73c4a…` |
| `a2` | another position's vault cannot be drained | ✅ | **PASS** | F | `5db73c4a…` |
| `a3` | a mint that is not the position's mint is refused | ✅ | **PASS** | F | `5db73c4a…` |
| `a4` | the wrong token program is refused | ✅ | **PASS** | F | `5db73c4a…` |
| `a5` | a destination owned by someone else is refused | ✅ | **PASS** | F | `5db73c4a…` |
| `a6` | an account that is not a Core asset is refused | ✅ | **PASS** | F | `5db73c4a…` |
| `a7` | a substituted treasury is refused at lock time | ✅ | **PASS** | F | `5db73c4a…` |
| `a8` | a fake mpl-core program is refused | ✅ | **PASS** | F | `5db73c4a…` |
| `a9` | two redemptions in one transaction roll everything back | ✅ | **PASS** | F | `5db73c4a…` |
| `a10` | a failed lock leaves no position, no NFT, no debit | ✅ | **PASS** | F | `5db73c4a…` |
| `a11` | a zero-amount lock is refused | ✅ | **PASS** | F | `5db73c4a…` |
| `a12` | a lock longer than the configured maximum is refused | ✅ | **PASS** | F | `5db73c4a…` |
| `a13` | redeem takes no admin account, so there is nothing to pause | ✅ | **PASS** | F | `5db73c4a…` |

**13 of 13 executed. 13 PASS. 0 FAIL, 0 NOT EXECUTED, 0 BLOCKED.**

### C.2 The rest of the harness — 63 tests total, all passed

| Binary | Tests | Result | Level |
|---|---|---|---|
| `src/lib.rs` unit (enc, rpc) | 10 | pass | A/B — offline, no cluster |
| `tests/rpc_adversarial.rs` (`a1`–`a13`) | 13 | pass | **F** |
| `tests/rpc_compute.rs` | 1 | pass | **F** |
| `tests/rpc_concurrency.rs` (`c1`–`c3`) | 3 | pass | **F** |
| `tests/rpc_core_plugins.rs` (`f1`–`f13`) | 13 | pass | **F** |
| `tests/rpc_lifecycle.rs` (`v1`–`v10`) | 7 | pass | **F** |
| `tests/rpc_token2022.rs` (`t1`–`t10`) | 10 | pass | **F** |
| `tests/rpc_transferability.rs` (`t1`–`t6`) | 6 | pass | **F** |
| **Total** | **63** | **63 pass, 0 fail** | |

### C.3 One test passed without testing its subject

`t10_the_admin_override_cannot_admit_a_never_allowed_extension` printed:

```
t10: allow_mint not available on this cluster ({"InstructionError":[0,{"Custom":6003}]});
     override path not exercised
```

It is reported `ok`, and it **did not exercise the admin override path**. For
its stated purpose it is **INCONCLUSIVE**, not PASS. It degraded rather than
failed, which is the shape that quietly erodes a suite's meaning — the same
class of problem as a gate whose exit code is discarded. Recorded so the
63/63 is not read as 63 propositions established.

`O-14` (account-level Token-2022 extensions never inspected) is unaffected and
remains open.

### C.4 Independent confirmation of the new PDA derivation

`f2_the_update_authority_chain_ends_at_a_pda` printed, from a live cluster:

```
F2 asset -> collection GF1veWFi9VVYVTHboKTM1yF8KxqTVKBiqgHMLhpFGwpZ
        -> config PDA 2hws6GTCBkjYVk23S1VggWAd7PkL1CH8CAMoxdXqJJxz
```

`2hws6GTCBkjYVk23S1VggWAd7PkL1CH8CAMoxdXqJJxz` is **exactly** the new `config`
PDA that `scripts/derive-pdas.py` derives offline. `f10-impact-inventory.md`
§C.4 recorded that this cross-check had *not* been re-run against the new
identity at level F. **It now has, and it matches** — the running program
computes the same address the offline derivation does.

That closes the one gap §C.4 named. It does so for `5db73c4a…`, and since the
`config` PDA depends only on the declared Program ID, it holds for any artifact
declaring `C1Hcck…`.

### C.5 Compute units, re-measured at level F

`O-6` required re-measurement after F-10. Done, against the new Program ID:

| Instruction | CU | % of 200,000 |
|---|---:|---:|
| `create_token_lock` (SPL Token, new vault) | 83,852 | 41.9% |
| `create_token_lock` (Token-2022, new vault) | 76,619 | 38.3% |
| `create_token_lock` REJECTED (6022, freeze authority) | 42,907 | 21.5% |
| `redeem` (SPL Token) | 18,680 | 9.3% |
| `redeem` (Token-2022) | 14,792 | 7.4% |
| `finalize_nft` | 3,571 | 1.8% |

Clients need no additional compute request. Headroom is comfortable — which is
also the measurement that `anchor-debug` would erode (F-15 §2.4b), since it adds
a `sol_log` per account to exactly these paths.

### C.6 Concurrency, recorded because the numbers are the evidence

```
c1 tally: succeeded: 1, program_already_redeemed: 1, runtime_dedup: 0
c2 tally: succeeded: 1, program_already_redeemed: 3, runtime_dedup: 0
c3 tally: succeeded: 1, program_already_redeemed: 0, other: ["landed: Program(6000)"]
```

Exactly one payout under 2-way and 4-way races, and under two different
claimants racing one position. **The program itself rejected the duplicates
(`program_already_redeemed`), not the runtime's dedup** — which is the stronger
of the two outcomes.

---

## D. The loader question — NOT level E

`versions.txt` contains:

```
phew_lock loader/owner=BPFLoaderUpgradeab1e11111111111111111111111
deployment-path=upgradeable-loader
```

This is new, and it **contradicts a comment block in the workflow** which
states that `--bpf-program` preloads via genesis with no `ProgramData` and no
upgrade authority. On solana-test-validator **3.1.14** the preloaded account's
owner is the **upgradeable** loader.

**This does not establish level E, and I am not claiming it.**

The workflow derives `deployment-path=upgradeable-loader` from a single field —
the account's `Owner:` — in a `case` statement. An account can be *owned by*
the upgradeable loader without ever having been deployed *through* it. Level E
means the loader's own write/finalize path was exercised, producing a
`ProgramData` account with an upgrade authority.

| Question | Answer |
|---|---|
| Is the account owned by the upgradeable loader? | ✅ measured |
| Does a `ProgramData` account exist? | ❓ **unknown** — in `phew-deployed.txt`, not supplied |
| Is an upgrade authority set, and to what? | ❓ **unknown** — same file |
| Was `solana program deploy` executed? | ❌ **no.** The program was started with `--bpf-program`. |
| Level E? | ❌ **no** |

**To settle it, one more file from the same artifact zip:
`artifacts/phew-deployed.txt`** (and `phew-account.txt`). If `solana program
show` prints a ProgramData address and an Authority, the workflow's comment
needs correcting and D2's verification surface grows — because an upgrade
authority that exists on a test cluster is a thing to verify rather than assume
absent.

Until then: **level F, as `--bpf-program` genesis preload with an
upgradeable-loader-owned account. Not level E.**

---

## E. Conclusions

1. **Did all 13 tests execute?** Yes. 13/13, all PASS, level F.
2. **Which tests ran against the new artifact?** All 63, against
   **`5db73c4a…`**. **None against `ec991eb9…`.**
3. **Which ran at level F?** 53 (everything except the 10 offline unit tests).
4. **Did any test use level E?** **No.**
5. **Is the artifact byte-identical to the local reference?** **No** — §B.
6. **Is F-10 eligible for closure?** **No**, and the reason is now sharper than
   before: one commit produces two different artifacts, and the one with
   level-F evidence is not the one that was locally verified and recorded.

### E.1 What this run did establish

Real-validator evidence, against the new Program ID, that the custody
invariants hold: 13 adversarial refusals, exactly-once redemption under
concurrency, the full lifecycle, Token-2022 extension gating, transferability
without restoring redemption rights, and a live confirmation that the program's
`config` PDA is the one the offline derivation computes.

That is substantially more than existed yesterday, and it is attached to
`5db73c4a…`.

### E.2 What it did not establish

That `ec991eb9…` — the artifact recorded in `program-identity.json`, the one
four local builds agree on — passes any of it. The two binaries come from the
same source and almost certainly behave identically. **"Almost certainly" is
not the standard this project has been holding**, and it is precisely the
standard that an unexplained hash difference is designed to protect.
