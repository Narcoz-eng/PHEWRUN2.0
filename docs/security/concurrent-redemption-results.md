# Concurrent redemption — one position pays exactly once

Date: 2026-11-30
Command: `cd tests/integration && cargo test --test concurrent -- --nocapture`
**Result: 8 tests, 8 passed, 0 failed, exit 0.**

The invariant under test is absolute: **one position can pay its principal
exactly once.** Every test asserts final vault balance, recipient balance and
position state, not merely that the second attempt errored.

## The methodological problem, and how it is handled

Two completely different things can reject a second redemption:

| Outcome | Meaning | Evidential value |
|---|---|---|
| `AlreadyProcessed` | The **runtime** deduplicated an identical transaction. The program was never invoked. | **None.** Proves nothing about the protocol. |
| `Custom(6005)` | The **program's** `AlreadyRedeemed` guard fired. | This is the actual protection. |

Conflating them is the easiest way to produce a passing concurrency result
that means nothing — and it already happened once in this project: the first
version of the lifecycle test "passed" a double-redemption assertion on
`AlreadyProcessed`.

So every test here classifies the rejection and asserts **which mechanism**
produced it:

```rust
pub enum Reject {
    RuntimeDedup,            // AlreadyProcessed  -> NOT protection
    ProgramAlreadyRedeemed,  // Custom(6005)      -> the real guard
    BlockhashExpired,        // BlockhashNotFound -> also not protection
    Other(String),
}
```

### How two genuinely competing transactions are built

Differentiating by blockhash does **not** work in LiteSVM:
`expire_blockhash()` invalidates the previous hash outright rather than
maintaining a recent-blockhash queue, so a transaction built before the call
dies with `BlockhashNotFound` and never reaches the program. The first version
of this suite failed six of eight tests that way.

Transactions are instead differentiated by **fee payer**: two independently
funded keypayers, each paying for its own transaction, with the NFT owner
signing both as claimant. The result is two distinct messages with distinct
signatures that are *both valid on the current blockhash* — which is what two
competing clients actually look like.

## Results

| # | Scenario | Rejection mechanism | Code | Vault after | Claimant | Position | Status |
|---|---|---|---|---|---|---|---|
| c0 | **Control:** identical transaction resubmitted | `RuntimeDedup` | `AlreadyProcessed` | 0 | +principal once | REDEEMED | **PASSED** |
| c1 | Two independent transactions, distinct signatures | **`ProgramAlreadyRedeemed`** | `6005` | 0 | +principal once | REDEEMED | **PASSED** |
| c2 | Same-slot competition (no slot advance) | **`ProgramAlreadyRedeemed`** | `6005` | 0 | +principal once | REDEEMED | **PASSED** |
| c3 | Consecutive-slot competition | **`ProgramAlreadyRedeemed`** | `6005` | 0 | +principal once | REDEEMED | **PASSED** |
| c4 | Delayed transaction prepared before the first redemption, submitted 5 slots later | **`ProgramAlreadyRedeemed`** | `6005` | 0 | +principal once | REDEEMED | **PASSED** |
| c5 | Retry storm: 10 distinct transactions | 1 success, **9 × `ProgramAlreadyRedeemed`** | `6005` | 0 | +principal once | REDEEMED | **PASSED** |
| c6 | Two different claimants racing the same position | attacker rejected `NotAssetOwner`; owner succeeds | `6000` then ok | 0 | owner +principal, attacker **0** | REDEEMED | **PASSED** |
| c7 | Competing transactions with conflicting conditions | **`ProgramAlreadyRedeemed`** | `6005` | 0 | +principal once | REDEEMED | **PASSED** |

Observed output:

```
c0 identical resubmit      -> RuntimeDedup (AlreadyProcessed)  [NOT program protection]
c1 two distinct txs        -> ProgramAlreadyRedeemed (InstructionError(0, Custom(6005)))
c2 same-slot competition   -> ProgramAlreadyRedeemed (slot 459648000)
c3 consecutive slots       -> ProgramAlreadyRedeemed (slot 459648000 -> 459648001)
c4 delayed (5 slots)       -> ProgramAlreadyRedeemed (InstructionError(0, Custom(6005)))
c5 retry storm (10 txs)    -> 1 ok, 9 program rejects, other []
c6 two claimants racing    -> attacker 6000, owner paid once
c7 conflicting conditions  -> ProgramAlreadyRedeemed
```

Plus, from `adversarial.rs`: two redemption instructions in a **single**
transaction → `InstructionError(1, Custom(6005))`, whole transaction rolled
back, **zero** payouts, position still ACTIVE and still legitimately
redeemable afterwards.

## Notes on individual cases

**c4 uses a 5-slot delay, not 50.** At 50 slots the blockhash expires and the
rejection comes from the runtime (`BlockhashNotFound`) instead of the program —
which would prove nothing. The delay is deliberately short enough that the
transaction still reaches the program. This is recorded because the first
version of the test did warp 50 slots and "passed" on blockhash expiry.

**c5 asserts exactly one success**, not "at least one failure". Ten genuinely
distinct transactions; `ok == 1` and `program_rejects == 9`, with an empty
`other` bucket, so none of the nine was rejected by dedup or expiry.

**c6 is not a duplicate-transaction case at all.** Two different signers, two
different destination token accounts, racing for the same principal. The
attacker is rejected `6000` `NotAssetOwner`, their ATA ends at **0**, and the
vault is untouched by the losing attempt — then the real owner still redeems
successfully. This is the "cannot claim another user's principal" half of the
invariant.

## Why the program is safe here, in design terms

`redeem` writes terminal state **before** value moves:

```rust
require!(!p.is_redeemed(), PhewError::AlreadyRedeemed);   // check
...
p.stored_status = StoredStatus::Redeemed;                 // commit
p.redeemed_ts = now;
p.redeemed_amount = amount;
...
token_interface::transfer_checked(...)                    // then pay
```

Solana serialises transactions that write the same account, and `position` is
writable in every redemption, so two redemptions of one position can never
execute concurrently — the second observes `stored_status == Redeemed`. The
ordering (commit before pay) additionally means no re-entrant CPI could
observe an ACTIVE position with an in-flight payout.

## An observed flake, recorded rather than smoothed over

During one full-suite run on 2026-11-30 (`cargo test`, all seven binaries)
the `concurrent` binary exited non-zero with no failing test named. It passed
in isolation immediately afterwards, and three consecutive full-suite runs
then gave 56 passed / 0 failed / exit 0.

The likely cause is resource pressure: each test builds a fresh LiteSVM with
five program binaries, and eight of them run in parallel within the binary
while six other binaries run in sequence. It is recorded as an **observed
one-off**, not as a diagnosed and fixed problem. The suite is therefore not
claimed to be deterministic. If it recurs in CI the fix is to bound
`--test-threads` for this binary rather than to retry it.

## Remaining limitations

| Gap | Severity | Detail |
|---|---|---|
| **True parallel submission** | **Medium** | LiteSVM executes transactions sequentially in one thread. These tests prove the program rejects competing transactions that *arrive* in sequence within the same and adjacent slots, which is the state-machine property. They do **not** exercise a real banking stage scheduling two transactions into the same block in parallel. That requires `solana-test-validator` — **BLOCKED**, see `validator-results.md`. |
| Account-lock contention | Low | Not observed directly: Solana's write-lock serialisation is assumed, not measured. |
| Cross-slot leader change / fork | Low | **NOT TESTED**. A reorg that un-does a redemption and replays it is a validator-level concern outside LiteSVM. |
| Compute-budget exhaustion mid-redemption | Low | **NOT TESTED**. |

The honest summary: the program's double-redemption guard is now
**verified by execution** across seven distinct competition shapes, and the
"exactly once" invariant held in all of them. What is still unproven is
behaviour under a real validator's concurrent scheduler.

## Status summary

| Requirement | Status |
|---|---|
| Two independently submitted transactions | **PASSED** (c1) |
| Same position | **PASSED** (all) |
| Different blockhashes | **BLOCKED → substituted** — LiteSVM invalidates the old hash; distinct fee payers used instead, documented |
| Same-slot competition | **PASSED** (c2) |
| Consecutive-slot competition | **PASSED** (c3) |
| Delayed transactions | **PASSED** (c4) |
| Retry and resubmission | **PASSED** (c0 control, c5 storm) |
| Conflicting execution conditions | **PASSED** (c7) |
| Vault balances verified | **PASSED** |
| Recipient balances verified | **PASSED** |
| Position state verified | **PASSED** |
| Transaction outcomes verified | **PASSED** |
| Dedup not confused with program protection | **PASSED** — c0 is an explicit control; every other test asserts `ProgramAlreadyRedeemed` |
| Verified under a real validator | **BLOCKED** |
