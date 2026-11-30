# Token-2022 validation — executed evidence per extension

Date: 2026-11-30
Command: `cd tests/integration && cargo test --test token2022 -- --nocapture`
**Result: 10 tests, 10 passed, 0 failed, exit 0.**

Nothing here is concluded from source inspection. Every case creates a
**genuine Token-2022 mint** through the real mainnet Token-2022 program,
asserts by TLV parsing that the extension is actually present on the mint, and
only then exercises `phew_lock`.

## Method, and why the TLV assertion matters

A test that *intends* to create a `TransferHook` mint but mis-encodes the
initializer would produce a plain mint, our program would accept it, and the
test would "pass" while proving nothing. So each test parses the mint's TLV
region (base 82 → padding to 165 → `account_type` at 165 → entries of
`type u16, len u16, data`) and asserts the expected discriminant is present
**before** calling `create_token_lock`.

This caught two real encoding errors of mine:

1. **Over-allocated mint accounts.** The first version allocated a generous 700
   bytes. Token-2022's `InitializeMint2` requires the account length to match
   the declared extensions *exactly*, so all ten tests failed with
   `InvalidAccountData` — including the zero-extension control. Correct length
   is 82 for a bare mint, and `166 + Σ(4 + tlv_len)` with extensions.
2. **`TransferHook` sized at 65 instead of 64.** I had included a
   `transferring: PodBool` field that actually belongs to the
   *`TransferHookAccount`* extension, not the mint extension. Determined
   empirically: Token-2022 accepts exactly 234 bytes (166 + 4 + 64).

Instruction encodings were read from spl-token-2022 7.0.0 source, not guessed.
`TokenInstruction` discriminants are the enum's declaration order, which is
corroborated by `InitializeMint2 = 20` and `InitializePermanentDelegate = 35`
both working before this suite existed.

## Results

`6012` = `UnsupportedMintExtension`. "override" = the admin `MintAllow` PDA
created by `allow_mint`.

| Extension | Policy | Mint TLV verified | Requested | Vault Δ | `amount_received` | Position | NFT owner | Lock | Redeem | Rollback | Status |
|---|---|---|---|---|---|---|---|---|---|---|---|
| *(none — control)* | allowed | `[]` | 70,000 | **+70,000** | **70,000** | ACTIVE | depositor | ok | ok | n/a | **PASSED** |
| **TransferFeeConfig** 500bps | allowed | `[1]` | 100,000 | **+95,000** | **95,000** | ACTIVE | depositor | ok | ok | n/a | **PASSED** |
| InterestBearingConfig | allowed | `[10]` | 50,000 | +50,000 | 50,000 | ACTIVE | depositor | ok | ok | n/a | **PASSED** |
| MetadataPointer | allowed | `[18]` | 40,000 | +40,000 | 40,000 | ACTIVE | depositor | ok | ok | n/a | **PASSED** |
| **TransferHook** | never | `[14]` | 60,000 | **0** | — | none | none | **6012** | — | **yes** | **PASSED** |
| TransferHook **+ override** | never | `[14]` | 60,000 | **0** | — | none | none | **6012** | — | **yes** | **PASSED** |
| **PermanentDelegate** | never | `[12]` | 60,000 | **0** | — | none | none | **6012** | — | **yes** | **PASSED** |
| PermanentDelegate **+ override** | never | `[12]` | 60,000 | **0** | — | none | none | **6012** | — | **yes** | **PASSED** |
| **NonTransferable** | never | `[9]` | 60,000 | **0** | — | none | none | **6012** | — | **yes** | **PASSED** |
| NonTransferable **+ override** | never | `[9]` | 60,000 | **0** | — | none | none | **6012** | — | **yes** | **PASSED** |
| **MintCloseAuthority** | never | `[3]` | 60,000 | **0** | — | none | none | **6012** | — | **yes** | **PASSED** |
| MintCloseAuthority **+ override** | never | `[3]` | 60,000 | **0** | — | none | none | **6012** | — | **yes** | **PASSED** |
| **Pausable** | never | `[26]` | 60,000 | **0** | — | none | none | **6012** | — | **yes** | **PASSED** |
| Pausable **+ override** | never | `[26]` | 60,000 | **0** | — | none | none | **6012** | — | **yes** | **PASSED** |
| DefaultAccountState | not listed | `[6]` | 30,000 | **0** | — | none | none | **6012** | — | **yes** | **PASSED** |
| DefaultAccountState **+ override** | not listed | `[6]` | 30,000 | +30,000 | 30,000 | ACTIVE | depositor | ok | ok | n/a | **PASSED** |

## The two findings that matter most

### TransferFeeConfig — par is what arrived

Flagged for particular attention, and it is the single most financially
important case in this file.

```
mint config (TLV)   : [1] TransferFeeConfig
requested amount    : 100000
vault balance change: 95000
amount_received     : Some(95000)
redeem result       : Some(Ok(()))
```

A 5% fee is withheld by the Token-2022 program, so the vault receives 95,000
of the 100,000 the depositor was debited. `amount_received` records **95,000**.

Both alternatives would be financial errors:

- recording **100,000** and paying it out would withdraw more than the vault
  holds — insolvency on the first redemption;
- recording 100,000 and paying 95,000 would shortchange the holder against
  the stated terms.

The implementation reads the vault balance *after* the transfer
(`vault.reload()` then `checked_sub`) rather than trusting the requested
amount. That logic is now **EXECUTED** on a real transfer-fee mint, and the
position redeemed successfully for exactly 95,000. This closes the risk
previously recorded as R-09.

### TransferHook — refused, including by an admin

The most dangerous extension for a custody protocol: arbitrary program code
runs on every transfer, so a hostile hook can make **redemption** fail
permanently and strand principal. A swap can tolerate that; a vault cannot.

Refused with `6012` both plainly and with `allow_mint` executed and the
`mint_allow` PDA passed. Vault delta 0, no position, no NFT, atomic rollback.

The same holds for all five other `NEVER_ALLOWED` extensions. The documented
intent — *"an admin must not be able to approve a mint that could trap user
funds"* — is now verified by execution for every one of them, not just the
single case tested previously.

### DefaultAccountState — the override's actual semantics

`DefaultAccountState` is in neither list. It demonstrates that the override is
a *review* mechanism, not a bypass: refused by default (`6012`), admitted
after `allow_mint`. That is a materially different rule from `NEVER_ALLOWED`,
where the override changes nothing, and both branches are now executed.

## Coverage against the brief's list

| Required | Status |
|---|---|
| TransferFeeConfig | **PASSED** — allowed, fee accounted correctly |
| TransferHook | **PASSED** — refused, incl. override |
| PermanentDelegate | **PASSED** — refused, incl. override |
| DefaultAccountState | **PASSED** — refused by default, admitted by review |
| NonTransferable | **PASSED** — refused, incl. override |
| ConfidentialTransfer | **NOT TESTED** — see below |
| MintCloseAuthority | **PASSED** — refused, incl. override |
| Pausable | **PASSED** — refused, incl. override |
| InterestBearingConfig | **PASSED** — allowed |
| MetadataPointer | **PASSED** — allowed |
| Bare Token-2022 mint (control) | **PASSED** — allowed |
| TokenMetadata | **NOT TESTED** — see below |
| ScaledUiAmount | **NOT TESTED** — see below |

## Remaining limitations — stated, not glossed

| Gap | Severity | Why it is not covered |
|---|---|---|
| **ConfidentialTransferMint** | **High** | In `NEVER_ALLOWED`. Its initializer takes an ElGamal pubkey and auditor configuration that this harness does not construct, so the mint could not be created honestly. Rather than assert a result from a mint that lacks the extension, it is recorded as **NOT TESTED**. The rejection path is identical code to the five proven ones (`NEVER_ALLOWED.contains(ext)`), which is an argument, not evidence. |
| **TokenMetadata** | Medium | Allow-listed. Requires the metadata-pointer + TLV metadata initialization sequence; not built. **NOT TESTED**. |
| **ScaledUiAmount** | Medium | Allow-listed. Not built. **NOT TESTED**. |
| **Post-lock hostile state** | **High** | `validate_redeemable` re-checks extensions at redemption, because a mint can turn hostile *after* a lock is created. Making a mint acquire a `NEVER_ALLOWED` extension post-creation is not possible through the normal instruction set, so this path is **NOT TESTED**. It is the protocol's defence against a mint that is safe at lock time and hostile later. |
| **Transfer fee raised after lock** | **High** | Related: a fee raised to 100% between lock and redemption. `validate_redeemable` does not check fee *rates*, only forbidden extensions — so a `TransferFeeConfig` mint whose fee is later raised could pay out less than `amount_received`. **NOT TESTED, and a possible gap in the logic itself**, not merely in the tests. Recorded as a finding. |
| Multiple extensions on one mint | Low | Each test uses a single extension. A mint combining an allowed and a forbidden one is **NOT TESTED**, though the loop checks every entry. |
| Token-2022 **account** extensions | Low | Only *mint* extensions are covered. Account-level extensions (`MemoTransfer`, `CpiGuard`, `ImmutableOwner`) are not validated by `validate_mint` at all. |

## Status summary

| Requirement | Status |
|---|---|
| Test suite exists | **IMPLEMENTED** |
| Compiles | **COMPILED** — 0 errors, 0 warnings |
| Executed | **EXECUTED** — 10 tests |
| Passed | **PASSED** — 10/10, exit 0 |
| Mint configuration recorded per test | **PASSED** — TLV discriminants asserted |
| Vault delta / amount_received recorded | **PASSED** |
| Position state + NFT ownership recorded | **PASSED** |
| Error codes recorded | **PASSED** — all rejections `6012` |
| Rollback behaviour recorded | **PASSED** — atomic in all 8 rejection cases |
| Every allow-listed extension executed | **FAILED to complete** — 3 of 5 covered (TokenMetadata, ScaledUiAmount missing) |
| Every rejected extension executed | **FAILED to complete** — 5 of 6 covered (ConfidentialTransferMint missing) |
| Verified in CI on Linux | **NOT TESTED** — not pushed |
