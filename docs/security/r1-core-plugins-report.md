# R1 — `BaseAssetV1` with real plugin-bearing Metaplex Core assets

**Status: `MITIGATED`, not `CLOSED`.** The LiteSVM evidence below is executed
and reproducible. R1 cannot be closed until the same scenarios run against a
real validator, which is a separate category of evidence.

Date: 2026-12-01 · Commit `4a74492` (tests added on top) ·
Artifact `ad9ffb02982d07d5c108e4dd2e5aebd3959c4b36699ff7023f15c7a87bdaef1f`
Host: Windows 11, rustc 1.100.1, litesvm 0.18.2, mpl-core **0.12.1** binary
dumped from mainnet (`51d41542456639a0…`, 848,320 bytes, slot 455,005,931)

---

## 1. The finding, and what actually needed proving

R1 has been the oldest open Critical since M1:

> `BaseAssetV1` mis-deserialises for plugin-bearing Core assets → ownership
> read wrong → **total vault loss**. Runtime PoC never executed.

### 1.1 The fact that reframes it

`create_token_lock` attaches a plugin **itself**, at creation
(`programs/phew-lock/src/lib.rs:230-256`):

```rust
let attrs = Plugin::Attributes(Attributes { attribute_list: vec![ /* 6 entries */ ] });
CreateV2CpiBuilder::new(&ctx.accounts.mpl_core_program)
    .plugins(vec![PluginAuthorityPair {
        plugin: attrs,
        authority: Some(PluginAuthority::UpdateAuthority),
    }])
```

**The production plugin set is exactly one plugin: `Attributes`, variant index
6, authority `UpdateAuthority`.** Determined by reading the implementation, not
the blueprint, as required.

Therefore **every asset this protocol creates is already plugin-bearing**, and
every prior lifecycle test has been redeeming plugin-bearing assets without
anyone connecting that to R1. That is a real reduction in the finding's
likelihood — but it is not a closure, because the previous suites never
*measured* the plugin's presence and never varied the plugin set.

### 1.2 What was therefore left to prove

| # | Question | Covered by |
|---|---|---|
| 1 | Is the production asset genuinely plugin-bearing, measured rather than assumed? | R1-1 |
| 2 | Does `BaseAssetV1` still read the owner correctly once FURTHER plugins shift the layout? | R1-3, R1-4 |
| 3 | Can a Core plugin that blocks NFT transfer block REDEMPTION? | **R1-5, R1-5b, R1-14** |
| 4 | Does ownership transfer correctly on a plugin-bearing asset? | R1-7 |
| 5 | Are adversarial plugin/account substitutions still refused? | R1-9, R1-10, R1-11 |
| 6 | Is a failed instruction atomic with respect to plugin state? | R1-12, R1-13 |

---

## 2. Executed results

`tests/integration/tests/coreplugins.rs` · **15 tests, 15 passed, 0 failed,
0 warnings** · `cargo test --test coreplugins`

Full suite after this addition: **76 tests across 9 binaries, 0 failures.**

| Test | Expected | Actual | Evidence |
|---|---|---|---|
| R1-1 production asset is plugin-bearing | account ≫ bare base | **289 bytes** (a bare `BaseAssetV1` with this name/uri is ~100) | measured |
| R1-1 owner readable at base offset | = depositor | = depositor | ✅ |
| R1-2 redemption on the production asset | full payout | +150,000, vault 0, status REDEEMED | ✅ |
| R1-3 add FreezeDelegate → owner unshifted | same owner | **289 → 301 bytes**, owner unchanged, redeem paid 120,000 | ✅ |
| R1-4 three plugins total → owner unshifted | same owner | **301 → 312 bytes**, owner unchanged, redeem paid 90,000 | ✅ |
| **R1-5 frozen asset: transfer refused, redeem SUCCEEDS** | transfer err, redeem ok | transfer `Custom(9)`; **redeem paid 200,000 in full** | ✅ |
| **R1-5b control: same plugin, `frozen:false`** | transfer **succeeds** | transfer succeeded, ownership moved | ✅ |
| R1-14 freeze → blocked, thaw → transfers | both | both | ✅ |
| R1-6 frozen + still locked | refused `6004`, custody intact | `Custom(6004)`, vault 70,000 | ✅ |
| R1-7 transfer moves the claim | old owner `6000`, new owner paid | `Custom(6000)`; buyer received 160,000 | ✅ |
| R1-8 second redemption | `6005`, paid once | `Custom(6005)`, balance unchanged | ✅ |
| R1-9 collection substituted for asset | refused | `BorshIoError`, vault intact | ✅ |
| R1-10 asset A + position B (both ways) | refused | `Custom(2006)` ConstraintSeeds, both vaults intact | ✅ |
| R1-11 stranger adds a plugin | refused | `Custom(26)` "Neither the asset or any plugins have approved" | ✅ |
| R1-12 failed redeem changes nothing | no state change at all | vault, ATA, **asset length**, owner and full position struct all unchanged | ✅ |
| R1-13 two redeems in one tx | whole tx rolls back | `Custom(6005)`, vault refilled, status ACTIVE, then redeemable | ✅ |

All error codes verified against the pinned sources:
`mpl-core-0.12.1/src/generated/errors/mpl_core.rs` (9 = Invalid Authority,
10 = Cannot transfer a frozen asset, 26 = no approval) and Anchor's
`ConstraintSeeds = 2006`.

### 2.1 The result that matters most

**A frozen NFT cannot block redemption.**

`FreezeDelegate { frozen: true }` makes mpl-core refuse `TransferV1`. If
redemption touched the Core program in any way, a freeze would strand the
principal — structurally the same failure as T-1b, but on the NFT side instead
of the token side, and reachable by anyone holding a freeze delegation.

`redeem` performs **zero Core CPI** by design (invariant I8 / SI-2.4). R1-5
turns that design claim into a measurement: with the asset frozen and
untransferable, the owner redeemed **200,000 of 200,000**, vault drained to 0.

### 2.2 A weakness in my own first version of R1-5, corrected

The first version asserted only `transfer.is_err()` and claimed the error
confirmed the plugin was a freeze. It does not: mpl-core reports
**`Custom(9)` "Invalid Authority"**, a *generic* authority rejection, **not**
its dedicated `Custom(10)` "Cannot transfer a frozen asset". On that evidence
alone the block could have come from the plugin's presence, the account order,
or a signer problem.

**R1-5b** was added as the control: the same plugin, `frozen: false`, one bit
different — and the transfer **succeeds**. R1-14 adds a third point by thawing
an already-frozen asset and transferring it. Together they attribute the block
to the flag rather than to the plugin's existence.

Recorded because the error-code surprise is worth knowing, and because a test
whose assertion is weaker than its comment claims is the kind of thing that
makes a whole suite untrustworthy.

---

## 3. Classification of every non-success observed

No test failed. The non-success *outcomes* that tests asserted are classified
as the brief requires:

| Observation | Classification |
|---|---|
| `Custom(9)` on transferring a frozen asset | **expected dependency behaviour.** mpl-core's choice of a generic code over its specific one. Not a defect in Phew Run. |
| `BorshIoError` when a collection account is passed as the asset | **expected.** Anchor's `Account<BaseAssetV1>` refuses to deserialise it. |
| `Custom(2006)` on crossed asset/position | **expected.** Anchor `ConstraintSeeds`: the PDA is seeded by the asset, so a mismatch cannot derive. |
| `Custom(26)` on an unauthorized plugin add | **expected dependency behaviour**, and the correct one. |

---

## 4. What is still NOT proven — why R1 stays open

| ID | Gap | Why it matters |
|---|---|---|
| **R1-a** | **No real-validator execution.** All 15 tests are LiteSVM (category C). LiteSVM runs the real mainnet mpl-core binary, so plugin behaviour is genuine, but there is no banking stage, no loader and no real compute metering. | the project's own standing rule is that LiteSVM must not replace validator tests |
| **R1-b** | **Only 3 of 19 `Plugin` variants exercised**: `Attributes` (production), `FreezeDelegate`, `TransferDelegate`. Untested: `Royalties`, `UpdateDelegate`, `PermanentFreezeDelegate`, `PermanentTransferDelegate`, `PermanentBurnDelegate`, `Edition`, `MasterEdition`, `AddBlocker`, `ImmutableMetadata`, `VerifiedCreators`, `Autograph`, `BubblegumV2`, `FreezeExecute`, `PermanentFreezeExecute`, `Groups`, `BurnDelegate`. | `PermanentTransferDelegate` and `PermanentBurnDelegate` are the dangerous ones — a permanent delegate could move or burn the asset out from under a holder |
| **R1-c** | **External plugin adapters never tested** (Oracle, AppData, LinkedAppData, DataSection). An Oracle adapter can reject lifecycle events, which is the Core-side analogue of a Token-2022 `TransferHook`. | could make the NFT untransferable by third-party decision |
| **R1-d** | **R25 is untouched.** `mpl_core::hooked::{Asset::deserialize, Collection::deserialize, registry_records_to_plugin_list}` exceed the 4 KB SBF frame. The program avoids them by using `BaseAssetV1`, and these tests confirm the avoidance works — they do **not** prove the overflow is unreachable, and R25 is still unreported upstream. | a future refactor that reaches for `mpl_core::Asset` would hit it |
| **R1-e** | **Max-size assets not tested.** No test with the plugin registry near account-size limits, or with a very large `Attributes` list. | reallocation and rent behaviour unknown at the boundary |
| **R1-f** | **Burned assets.** `finalize_nft` is event-only, so the burn path does not exist to test. If the asset is burned, `Account<BaseAssetV1>` would fail to load and redemption of an un-redeemed position would be impossible. | the reconciler flags this as `CHAIN_SELF_INCONSISTENT`; the on-chain path is untested |

---

## 5. Status change proposed

| Field | Before | After |
|---|---|---|
| R1 severity | Critical | **Critical** (unchanged) |
| R1 status | `OPEN` — runtime PoC never executed | **`MITIGATED`** |
| Evidence | none | 15 tests, LiteSVM, real mpl-core 0.12.1 binary, executed |
| Closure criteria | — | **R1-a** (real validator) **and R1-b** for at least the permanent-delegate variants |

**Not `CLOSED`.** Closure requires the real-validator run (R1-a) and coverage
of the permanent-delegate plugin variants (R1-b), which are the ones that could
move an asset away from its holder. A finding is not closed because a test was
added, nor because a test passed in LiteSVM.

---

## 6. Reproducing

```bash
cargo build-sbf                       # artifact must match the baseline
cd tests/integration
cargo test --test coreplugins -- --nocapture    # 15 tests
cargo test                                      # 76 across 9 binaries
```

Plugin encodings used by the harness are read from the pinned crate source,
not guessed — `AddPluginV1` discriminator 2, `UpdatePluginV1` 6,
`Plugin::FreezeDelegate` 1, `Plugin::TransferDelegate` 3,
`Plugin::Attributes` 6, `PluginAuthority::{None,Owner,UpdateAuthority,Address}`
= 0/1/2/3. Citations are in the comment block at the end of
`tests/integration/src/lib.rs`.
