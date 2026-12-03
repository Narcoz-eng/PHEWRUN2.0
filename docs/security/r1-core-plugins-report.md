# R1 - `BaseAssetV1` with real plugin-bearing Metaplex Core assets

**Status: `MITIGATED`, not `CLOSED`.**

Two bodies of evidence now exist, at two different levels, and they must not be
conflated:

| | level | where | tests | executed? |
|---|---|---|---|---|
| **R1 core** | **C** - in-process SVM, real mainnet mpl-core binary | `tests/integration/tests/coreplugins.rs` | **21** | **yes** - locally and on Linux CI |
| **R1-a** | **D/F** - a real cluster over JSON-RPC, genesis-preloaded program | `tests/validator/tests/rpc_core_plugins.rs` | **13** | **YES - 13 passed, 0 failed, run #18** - see section 0 |

Dates: level C 2026-12-01 - R1-a suite written 2026-12-02 -
commit `b4089d1` (R1-a added on top) -
artifact `ad9ffb02982d07d5c108e4dd2e5aebd3959c4b36699ff7023f15c7a87bdaef1f`
Host: Windows 11, rustc 1.100.1, litesvm 0.18.2, mpl-core **0.12.1** binary
dumped from mainnet (`51d41542456639a0...`, 848,320 bytes, slot 455,005,931)

---

## 0. R1-a - EXECUTED on a real validator

`tests/validator/tests/rpc_core_plugins.rs` declares 13 tests, and **all 13
executed and passed** against a real cluster in CI run #18. The scenario-level
evidence matrix is section 0.1; the run-level evidence is immediately below it.

The 13 tests:

```
f1_the_production_asset_is_plugin_bearing_on_a_real_cluster
f2_the_update_authority_chain_ends_at_a_pda
f3_adding_plugins_does_not_shift_the_owner_read
f4_a_frozen_asset_cannot_transfer_but_can_still_be_redeemed
f5_control_the_same_plugin_unfrozen_allows_transfer
f6_freeze_then_thaw_restores_transferability
f7_transfer_of_a_plugin_bearing_asset_moves_the_claim
f8_a_second_redemption_of_a_plugin_bearing_asset_is_refused
f9_no_permanent_delegate_can_be_attached
f10_control_owner_managed_succeeds_where_authority_managed_fails
f11_crossed_asset_and_position_are_refused
f12_a_failed_redemption_changes_no_state_at_all
f13_two_redemptions_in_one_transaction_roll_back_entirely
```

### 0.1 Scenario-to-test-to-evidence matrix

The 13 intended scenarios, the test that carries each, what the test actually
asserts, and — stated separately — whether the assertion proves the claimed
property or only something weaker. Every row executed in run #18
(46949977675, `9390035`).

| # | Scenario | Test | What is actually asserted | Proves the claim? |
|---|---|---|---|---|
| 1 | Production Attributes-bearing asset creation | `f1` | raw account length **> 120 bytes** read over RPC (a bare `BaseAssetV1` with this name/uri is ~100); `asset.owner == depositor`; vault == 250,000; `amount_received == 250,000`; status ACTIVE; `position.asset == asset` | **Yes**, indirectly. The length is the only observable proof plugin data exists without deserialising the registry — which is the very code path R25 makes unsafe. It does **not** assert the plugin is specifically `Attributes`; that is asserted at level C by `r1_1` against the same program. |
| 2 | Account growth preserving the owner read | `f3` | three measured lengths `len1 < len2 < len3` after adding `FreezeDelegate` then `TransferDelegate`; `asset.owner` **identical** across all three layouts; then a full redemption pays 120,000 and sets REDEEMED | **Yes.** This is the core R1 hazard: if `BaseAssetV1` were length-sensitive the owner field would move. Three distinct layouts, one owner value, and a payout that lands correctly in the third. |
| 3 | Frozen NFT cannot transfer but can still redeem | `f4` | `AddPluginV1 FreezeDelegate{frozen:true}` succeeds; `TransferV1` is refused with mpl-core `9` or `10`; `asset.owner` unchanged; **then redemption pays 200,000/200,000 and empties the vault** | **Yes**, and this is the sharpest result in the suite. It is the measurement of invariant I8/I14: a metadata-layer freeze must not be able to strand principal. |
| 4 | Unfrozen control transfer | `f5` | identical plugin with `frozen:false`; `TransferV1` **succeeds**; ownership moves to the buyer | **Yes**, and it is load-bearing. Without it, `f4`'s refusal could be the plugin's *presence*, the account order or the signer set. One bit differs between `f4` and `f5`, so the refusal is attributable to the flag. |
| 5 | Freeze/thaw | `f6` | freeze → `TransferV1` refused with some `ForeignCustom`; `UpdatePluginV1` thaw; → `TransferV1` succeeds and ownership moves | **Yes.** Shows the block is a reversible state rather than a permanent property of the asset. |
| 6 | Transfer changes the claim owner | `f7` | `TransferDelegate` added; `TransferV1` succeeds; `asset.owner == buyer`; **terms untouched** (`amount_received == 160,000`, ACTIVE, vault still 160,000) | **Yes**, and it separates the two ownerships the brief asks about: the **asset** moved, the **financial claim** followed it, and the **terms** did not change. |
| 7 | Former owner cannot redeem | `f7` (same test) | redemption by the former owner refused with program `6000` `NotAssetOwner`; then redemption by the new owner pays the full 160,000 to the buyer's ATA and empties the vault | **Yes.** The positive and negative are in one test against one position, so there is no possibility of the refusal and the payout describing different states. |
| 8 | Double redemption rejected | `f8` | first redemption pays 110,000; second refused with program `6005` `AlreadyRedeemed`; balance asserted **unchanged after the refusal** | **Yes.** The balance re-check is what distinguishes "rejected" from "rejected but paid anyway". |
| 9 | Permanent delegate refused — owner | `f9` | the asset's **owner** attempts `AddPluginV1` for `PermanentTransferDelegate` (7), `PermanentBurnDelegate` (8) and `PermanentFreezeDelegate` (5); each refused with a `ForeignCustom` | **Yes** for the three variants named. Not a claim about the other 16. |
| 10 | Permanent delegate refused — stranger | `f9` (same test) | a funded **stranger** attempts the same three; each refused. Then the asset is confirmed unchanged and still redeemable by its owner | **Yes.** The post-attempt redemption matters: it shows the failed attacks left the position usable, not merely unexploited. |
| 11 | Owner-managed control for the authority class | `f10` | **same caller, same accounts, same instruction**: owner-managed `FreezeDelegate` **accepted**; authority-managed `PermanentTransferDelegate` refused with exactly mpl-core `9` `INVALID_AUTHORITY` | **Yes**, and this is what makes rows 9–10 meaningful. Without it those refusals could be a generic authorization failure, a wrong signer or a bad account order. Here only the plugin's **authority class** differs, so the refusal is attributable to the authority model. |
| 12 | Crossed asset/position rejected | `f11` | two independent locks; asset A with position B **and** asset B with position A; both refused by an **Anchor** constraint (`Reject::Anchor(_)`, i.e. `ConstraintSeeds`); both vaults asserted intact at 100,000 and 200,000 | **Yes**, and the assertion on the *class* of rejection is deliberate: an Anchor seeds failure means the PDA could not derive, which is structural, rather than a program-level check that could be deleted. |
| 13 | Atomicity of failed operations | `f12`, `f13` | `f12`: redemption while still locked refused `6004`; vault, claimant ATA, **asset byte length**, `asset.owner` and the **entire position struct** all equal to their pre-attempt values. `f13`: two redemptions in one transaction → `6005`, the first transfer **rolls back** (vault refilled, status ACTIVE), then a genuine redemption succeeds | **Yes.** `f12` includes the asset length and the full struct, so a partial write would be caught. `f13` is a real transaction rollback on a real banking stage, which is precisely what level C could not establish. |

#### What the matrix does not claim

* **Plugin coverage is 6 of 19.** Rows 9–11 cover three permanent delegates;
  rows 2–7 cover `FreezeDelegate`, `TransferDelegate` and `Attributes`. The
  other **13 variants and all 4 external plugin adapters are untested** —
  section 4.1 names them. No row above should be read as coverage of a variant
  it does not name.
* **Row 1 infers rather than decodes.** It measures account length, not the
  plugin registry's contents, because decoding the registry is the R25 path.
  The `Attributes` plugin's identity is established at level C.
* **Rows 9–10 do not prove a permanent delegate would be harmful if attached.**
  They prove it cannot be attached. The harm is argued (a permanent transfer
  delegate could move the redemption credential) and not demonstrated, because
  demonstrating it would require attaching one.
* **Independent review has not happened.** Every row above was written by the
  same author as the test it describes, which is the weakest part of this
  matrix and the reason R1 stays `MITIGATED`.

---

### EXECUTED, run #18, 2026-12-02

```
Running tests/rpc_core_plugins.rs
  (target/debug/build/phew-validator-tests/28901c7a1487189d/out/rpc_core_plugins-28901c7a1487189d)
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out;
             finished in 82.41s
```

| | |
|---|---|
| Run | **#18**, id **46949977675** |
| Commit | **`9390035d4ae3bef2d3a67cd390de0d490a76ea9c`** |
| Job | `validator`, **success** |
| Result | **13 passed / 0 failed / 0 ignored / 0 measured / 0 filtered out** |
| Wall time | **82.41 s** for 13 tests, single-threaded, against a real cluster |
| Source | the `validator harness suite totals` notice annotation, readable without an authenticated GitHub session |

**Nothing was skipped, ignored or filtered.** `0 ignored` and `0 filtered out`
come from the runner's own line, and the harness has no skip path: it panics
when the cluster is unreachable rather than passing vacuously.

The job's earlier steps establish that the tests ran against the real thing.
Each is a separate green step of run #18:

| Step | What it establishes |
|---|---|
| `hash the deployable artifact and check it against the baseline` | the `.so` under test is `ad9ffb02...`, the approved artifact |
| `dump real mainnet programs` | mpl-core and Token-2022 are the real mainnet binaries, not stubs |
| `start solana-test-validator` | a real cluster is up, with a real banking stage |
| `confirm the programs are deployed and executable on the cluster` | all three programs present and executable |
| `assert the deployed program is executable and matches the artifact` | the cluster runs the hashed artifact, not a stale build |
| `build the RPC scenario harness` | the test binary was built |
| `RPC scenario harness against the real validator` | the test binary was invoked |
| `assert the harness actually ran every suite` | `rpc_core_plugins` appears in the output **and** the total is >= 57 |

That last step is what makes the claim falsifiable: it requires the binary **by
name**, so a suite silently dropped from the run fails the job rather than
passing quietly.

Suite totals from the same annotation:

| Binary | Passed | Time |
|---|---:|---:|
| `src/lib.rs` unit tests | 10 | 0.00 s |
| `rpc_adversarial.rs` | 13 | 70.04 s |
| `rpc_compute.rs` | 1 | 9.08 s |
| `rpc_concurrency.rs` | 3 | 21.34 s |
| **`rpc_core_plugins.rs`** | **13** | **82.41 s** |
| `rpc_lifecycle.rs` | 7 | 62.74 s |
| `rpc_token2022.rs` | 10 | 51.15 s |
| **total** | **57** | **~296 s** |

`10 + 13 + 1 + 3 + 13 + 7 + 10 = 57`, 0 failed in every binary.

**Why this took three runs.** The suite was written at `dea164d` and executed
at `9390035`. Run #16 (`b4089d1`) failed in two unrelated jobs; run #17
(`dea164d`) failed at **startup** with zero jobs, from duplicate YAML keys that
`yaml.safe_load` accepted. Neither failure touched this suite, and neither is
claimed as evidence for it. Only run #18 executed it.

**Local execution remains impossible**, unchanged:

```
thread 'main' panicked at validator/src/bin/solana-test-validator.rs:119:86:
called `Result::unwrap()` on an `Err` value:
  Os { code: 1314, kind: Uncategorized,
       message: "A required privilege is not held by the client." }
```

`1314` is `ERROR_PRIVILEGE_NOT_HELD`: the validator creates a symlink in its
ledger directory, which this Windows host does not permit without
administrator rights or Developer Mode. R1-a is therefore evidence level
**B + D + F** and **not A**, and the inventory counts it as CI-only.

What the level-F suite adds over level C - the reasons it is not a duplicate:

* a real banking stage, real slot progression and a real fee payer, so f13's
  two-instruction rollback is a genuine transaction rollback rather than a VM
  rewind;
* real account reads over RPC, so f1 and f3 measure the asset's byte length as
  the cluster stores it, not as a VM reports it;
* real compute metering, so redeeming a plugin-laden asset is subject to the
  same budget production would impose.

What it does **not** add: the program is a genesis preload (`--bpf-program`),
so there is no `ProgramData` account and no upgrade authority. That is evidence
level **D**, not **E**. Genuine upgradeable-loader deployment is blocked by
F-10 and is tracked separately.

---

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

`tests/integration/tests/coreplugins.rs` · **21 tests, 21 passed, 0 failed,
0 warnings** · `cargo test --test coreplugins`

Full LiteSVM suite: **82 tests across 9 binaries, 0 failures** - adversarial 13,
concurrent 8, coreplugins 21, freeze 5, lifecycle 5, protocol 9, smoke 1,
token2022 13, transferfee 7. Re-executed 2026-12-02 on the Windows host.

(An earlier revision of this section said "15 tests / 76 across 9 binaries".
That was the count on 2026-12-01, before R1-15 through R1-20 were added - stale
rather than wrong at the time. The numbers above come from a run on the date of
this revision.)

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
| R1-15 update authority chain ends at a PDA | asset → collection → `config` PDA | collection update authority = `EcJg91o79QacTH7PJJdS43NH1qBsJPJx33fkm9buWqqp`, the derived `config` PDA | measured |
| **R1-16 owner adds `PermanentTransferDelegate`** | refused | `Custom(9)` Invalid Authority | ✅ |
| **R1-17 stranger adds `PermanentTransferDelegate`** | refused | `Custom(9)` | ✅ |
| **R1-18 owner and stranger add `PermanentBurnDelegate`** | both refused | `Custom(9)` for both | ✅ |
| **R1-19 owner and stranger add `PermanentFreezeDelegate`** | both refused | `Custom(9)` for both | ✅ |
| **R1-20 control: owner-managed accepted, authority-managed refused, same caller** | accept then refuse | `FreezeDelegate` accepted; `PermanentTransferDelegate` `Custom(9)` | ✅ |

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
| **R1-a** | **CLOSED as a gap.** The 13-test level-F suite executed on a real cluster in run #18 (`9390035`): 13 passed, 0 failed, 0 ignored, 0 filtered, 82.41 s. What remains is **independent review**, which is R1's closure gate rather than an R1-a gap. | - |
| **R1-b** | **6 of the 19 `Plugin` variants exercised.** The table in section 4.1 names all nineteen and marks which six. The 4 external plugin adapters are a separate gap, R1-c. | the three permanent delegates ARE now covered - executed at level C, written at level F - and those are the ones that could move or burn an asset out from under a holder |
| **R1-c** | **External plugin adapters never tested** (Oracle, AppData, LinkedAppData, DataSection). An Oracle adapter can reject lifecycle events, which is the Core-side analogue of a Token-2022 `TransferHook`. | could make the NFT untransferable by third-party decision |
| **R1-d** | **R25 is untouched.** `mpl_core::hooked::{Asset::deserialize, Collection::deserialize, registry_records_to_plugin_list}` exceed the 4 KB SBF frame. The program avoids them by using `BaseAssetV1`, and these tests confirm the avoidance works — they do **not** prove the overflow is unreachable, and R25 is still unreported upstream. | a future refactor that reaches for `mpl_core::Asset` would hit it |
| **R1-e** | **Max-size assets not tested.** No test with the plugin registry near account-size limits, or with a very large `Attributes` list. | reallocation and rent behaviour unknown at the boundary |
| **R1-f** | **Burned assets.** `finalize_nft` is event-only, so the burn path does not exist to test. If the asset is burned, `Account<BaseAssetV1>` would fail to load and redemption of an un-redeemed position would be impossible. | the reconciler flags this as `CHAIN_SELF_INCONSISTENT`; the on-chain path is untested |

### 4.1 Every one of the 19 `Plugin` variants, by name

Enumerated from `mpl_core::types::Plugin` in the pinned `mpl-core-0.12.1`
source (`src/generated/types/plugin.rs:36`) in declaration order, because the
index **is** the Borsh discriminator.

| # | variant | level C (executed) | level F (written) | authority class |
|---|---|---|---|---|
| 0 | `Royalties` | no | no | update authority |
| 1 | `FreezeDelegate` | **yes** | **yes, executed** - f3, f4, f5, f6, f8, f10, f12 | owner |
| 2 | `BurnDelegate` | no | no | owner |
| 3 | `TransferDelegate` | **yes** | **yes** - f3, f7, f13 | owner |
| 4 | `UpdateDelegate` | no | no | update authority |
| 5 | `PermanentFreezeDelegate` | **yes** - R1-19 | **yes** - f9 | update authority |
| 6 | `Attributes` | **yes** - *the production configuration* | **yes** - f1, and implicitly every test | update authority |
| 7 | `PermanentTransferDelegate` | **yes** - R1-16, R1-17, R1-20 | **yes** - f9, f10 | update authority |
| 8 | `PermanentBurnDelegate` | **yes** - R1-18 | **yes** - f9 | update authority |
| 9 | `Edition` | no | no | update authority |
| 10 | `MasterEdition` | no | no | update authority |
| 11 | `AddBlocker` | no | no | update authority |
| 12 | `ImmutableMetadata` | no | no | update authority |
| 13 | `VerifiedCreators` | no | no | update authority |
| 14 | `Autograph` | no | no | owner |
| 15 | `BubblegumV2` | no | no | update authority |
| 16 | `FreezeExecute` | no | no | update authority |
| 17 | `PermanentFreezeExecute` | no | no | update authority |
| 18 | `Groups` | no | no | update authority |

**6 exercised, 13 untested.** No claim is made about the 13, and no claim is
made that 6 is sufficient. Those 6 were chosen because they are the variants
that can change who controls the asset or how large its account is - the two
things the program's `BaseAssetV1` owner read depends on.

The structural argument that would cover the other 13 is R1-15 / f2: the
asset's update authority is the collection, and the collection's update
authority is the `config` PDA, for which no external key can sign. Every
update-authority-class variant in the table is therefore unattachable by an
outside party. That is an argument about the authority chain. It is
**measured** for the three permanent delegates and **not measured** for the
remaining ten. An argument is not a test, and this report does not present it
as one.

---

## 5. Status change proposed

| Field | Before | After |
|---|---|---|
| R1 severity | Critical | **Critical** (unchanged) |
| R1 status | `OPEN` - runtime PoC never executed | **`MITIGATED`** |
| Evidence | none | level C: **21 tests executed**, LiteSVM, real mpl-core 0.12.1 binary. level **F: 13 tests executed**, run #18 / `9390035`, 13 passed 0 failed |
| Closure criteria | - | ~~R1-a executed and green on CI~~ **MET at run #18**; **independent review** of both suites **NOT met** |

**Not `CLOSED`.** Closure required two things:

1. ~~the Linux CI `validator` job to execute `rpc_core_plugins` and report it
   green, with the run id and commit SHA recorded here~~ - **MET.** Run #18,
   id 46949977675, commit `9390035`, 13 passed / 0 failed / 0 ignored /
   0 filtered, 82.41 s. Section 0.
2. **independent review of what those 13 tests actually assert** - **NOT MET.**

R1 therefore stays **`MITIGATED`**. The remaining gate is review by someone who
did not write the tests, and R1-b's 13 untested plugin variants are still
untested. A finding is not closed because its tests went green; it is closed
when someone else agrees the tests prove what they claim.

---

## 5a. Relation to the unrestricted-transferability requirement (I16)

The owner requirement of 2026-12-02 makes **unrestricted NFT transferability in
every lifecycle state** a product invariant. Three results in this report bear
on it directly, and all three **support** it:

| Result | Why it supports unrestricted transferability |
|---|---|
| `f9` / `r1_16`–`r1_19` — **no permanent delegate can be attached**, by owner or stranger, `Custom(9)` | Nobody — including this protocol — can seize, burn or permanently freeze a holder's asset. The structural protection against a hostile seizure is the same thing that guarantees transferability. |
| `f2` / `r1_15` — the update-authority chain ends at the `config` PDA | An authority-managed restriction cannot be attached by any external party, because no external key can sign for the PDA. |
| `f4` / `r1_5` — a **frozen** asset still redeems in full | A transfer restriction, even one the owner chose, cannot strand principal. Freezing and redeeming are independent. |

**The one place it cuts the other way is not a plugin finding.** It is
`Disposition::Burn`: `redeem` stores a claimant-chosen burn instruction and
`finalize_nft` is permissionless. See **I16-C** in
[`finding-register.md`](finding-register.md) and §3 of
[`nft-lifecycle-and-transferability.md`](nft-lifecycle-and-transferability.md).

Note the asymmetry that makes this safe today: the protocol **cannot** hold a
`PermanentBurnDelegate` — `r1_18` measures the refusal — so a burn would need
the current owner's signature anyway. The structural limit that blocks an
attacker also blocks us.

An owner may still attach `FreezeDelegate` to their **own** asset (`f3`, `f4`)
and block their own transfers until they thaw it. That is their choice on their
own property, not a protocol restriction, and the asset remains redeemable
throughout.

---

## 6. Reproducing

```bash
cargo build-sbf                       # artifact must match the baseline

# level C - runs anywhere, including Windows
cd tests/integration
cargo test --test coreplugins -- --nocapture    # 21 tests
cargo test                                      # 82 across 9 binaries

# level F - needs a reachable cluster; fails loudly, never skips
cd ../validator
cargo test --test rpc_core_plugins -- --test-threads=1 --nocapture   # 13 tests
```

`--test-threads=1` is required, not a tuning choice: `config` is a singleton
PDA and `position_count` is shared mutable state on it, so concurrent suites
interfere through the chain itself. The level-F harness panics when the cluster
is unreachable rather than skipping, so a green result there cannot mean "ran
nothing".


Plugin encodings used by the harness are read from the pinned crate source,
not guessed — `AddPluginV1` discriminator 2, `UpdatePluginV1` 6,
`Plugin::FreezeDelegate` 1, `Plugin::TransferDelegate` 3,
`Plugin::Attributes` 6, `PluginAuthority::{None,Owner,UpdateAuthority,Address}`
= 0/1/2/3. Citations are in the comment block at the end of
`tests/integration/src/lib.rs`.
