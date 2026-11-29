# Security Invariants

**Phase 2 deliverable.** These rules must always hold. Each is mapped to the
code that enforces it and the test that proves it.

**Status key:** 🟢 enforced + tested · 🟡 enforced, untested · 🔴 not enforced (no code yet)

> **Honest reading of this table: almost everything is 🔴.** That is the point
> of writing it before the program exists — the enforcement column is the
> specification `phew_lock` must satisfy, and the test column is its acceptance
> criteria. An invariant with no enforcement point is a bug waiting to be built.

---

## SI-1 · Financial ownership

| # | Invariant | Enforced by | Test | Status |
|---|---|---|---|---|
| 1.1 | On-chain `LockPosition` is the sole authority on position state | `phew_lock::redeem` reads only chain accounts | `T-redeem-*` | 🔴 |
| 1.2 | The authentic associated NFT carries the transferable rights | PDA binding `["position", asset]` — the address *is* the proof | `T-fake-nft` | 🔴 |
| 1.3 | Only the current NFT owner may exercise rights | `require_keys_eq!(asset.owner, claimant.key())` | `T-wrong-owner` | 🔴 |
| 1.4 | Backend records are never proof of ownership | API `/tx/redeem` validates against RPC, not DB | `T-api-stale-db` | 🔴 |
| 1.5 | Frontend state is never proof of ownership | No client-supplied amount or owner is trusted | `T-api-forged-body` | 🔴 |
| 1.6 | Tickers and metadata are never identifiers | Mint address is the key everywhere | `tokens.mint` PK; domain glossary | 🟡 |

## SI-2 · Principal protection

| # | Invariant | Enforced by | Test | Status |
|---|---|---|---|---|
| 2.1 | Principal is never silently reduced | `amount_received` recorded from **post-transfer vault balance**; redeem pays exactly it | `T-transfer-fee-mint` | 🔴 |
| 2.2 | No unauthorised account withdraws principal | Vault ATA owned by the position PDA; only `redeem` signs | `T-vault-drain-*` | 🔴 |
| 2.3 | A position can never be redeemed twice | `stored_status` monotonic; account never closed | `T-double-redeem` | 🟡 partial — DB trigger + TS guard exist, no program |
| 2.4 | A failed operation never strands assets | Lock is a single atomic tx; redeem is tx-1-moves-funds | `T-rollback-*` | 🔴 |
| 2.5 | All token transfers are verified | `transfer_checked` with explicit mint + decimals | `T-wrong-decimals` | 🔴 |
| 2.6 | Base units only; no float ever | `u64`/`u128` on-chain, `bigint`/`NUMERIC(39,0)` off-chain | `domain.test.ts` money suite | 🟢 |

## SI-3 · Lock conditions

| # | Invariant | Enforced by | Test | Status |
|---|---|---|---|---|
| 3.1 | `unlock_ts` is authoritative and immutable | No instruction writes it after creation | `T-immutable-terms` | 🟡 TS + SQL guards exist |
| 3.2 | NFT transfer never resets or extends the lock | Phew Run is not in the transfer path at all | `ingest.test.ts` "transfer touches NOTHING" | 🟢 off-chain; 🔴 on-chain |
| 3.3 | An active lock cannot be bypassed | `require!(now >= unlock_ts)` — no admin override exists | `T-early-redeem` | 🔴 |
| 3.4 | No active lock ⇒ immediately redeemable | `redeem` has **no pause flag and no admin account** in its `Accounts` struct | `T-zero-duration`, `T-admin-cannot-block` | 🔴 |
| 3.5 | Expired lock ⇒ immediately redeemable | same | `T-redeem-after-expiry` | 🔴 |
| 3.6 | Rarity never changes financial rights | No financial instruction reads `rarity_band` | CI grep + `T-rarity-irrelevant` | 🟡 grep only |

## SI-4 · NFT association

| # | Invariant | Enforced by | Test | Status |
|---|---|---|---|---|
| 4.1 | Every financial NFT has exactly one valid position | `UNIQUE(asset)` + PDA derivation | `T-one-position-per-asset` | 🟡 DB only |
| 4.2 | Fake NFTs are rejected | `Account<'info, BaseAssetV1>` (owner = `mpl_core::ID`) **+ PDA binding** | `T-fake-nft`, **PoC-1 runtime** | 🔴 **R1 open** |
| 4.3 | Wrong collection membership is rejected | `UpdateAuthority::Collection(c) == position.collection` | `T-wrong-collection` | 🔴 |
| 4.4 | Transfer moves the rights | Rights derive from `asset.owner`, read live | `T-transfer-then-redeem` | 🔴 |
| 4.5 | Previous owner loses rights | same check; nothing caches the depositor as authority | `T-old-owner-rejected` | 🔴 |
| 4.6 | Redeemed NFTs retain no active claim | `stored_status = REDEEMED` checked before payout | `T-redeemed-no-claim` | 🔴 |

## SI-5 · Protocol administration

| # | Invariant | Enforced by | Test | Status |
|---|---|---|---|---|
| 5.1 | Admin permissions explicitly enumerated | `docs/security/authority-matrix.md` | — | 🔴 doc pending |
| 5.2 | **No admin may withdraw user principal** | No instruction moves vault tokens to a non-owner destination | `T-admin-drain-sweep` (negative test over *every* admin ix) | 🔴 |
| 5.3 | Critical config changes are timelocked | `GlobalConfig.pending_change` + `effective_slot` | `T-timelock` | 🔴 |
| 5.4 | Emergency controls are narrowly scoped | Pause covers `create_*` only — **never `redeem`** | `T-pause-scope` | 🔴 |
| 5.5 | Upgrade authority treated as critical risk | Squads multisig + published "admin cannot" list | deployment checklist | 🔴 |

---

## The three that gate everything

If only three invariants were tested before an audit, these are the ones. Each
is a direct path to total loss of user funds.

**SI-4.2 — fake NFT rejection.** Mitigated structurally: `pda(["position", asset])`
means a forged asset derives an *uninitialised* PDA with nothing in it. But the
mitigation assumes `BaseAssetV1` deserialises correctly for plugin-bearing
assets, and **that has never been executed** (risk R1). This is the single most
important unverified assumption in the protocol.

**SI-5.2 — no admin exit.** Must be proven by a *negative sweep*: iterate every
admin-callable instruction, attempt to route vault tokens to an attacker
destination, assert all fail. A per-instruction spot check is not sufficient —
the property is about the whole instruction set.

**SI-3.4 — unlocked means redeemable, unconditionally.** Proven by the absence
of a capability, which means the test must assert on the *account struct shape*,
not just on behaviour: `redeem`'s `Accounts` must contain no config account and
no admin signer. A behavioural test would pass today and silently regress the
day someone adds a pause check.

---

## Enforcement philosophy

Where a property can be made **structurally impossible to violate**, prefer that
over a runtime check:

| Property | Structural mechanism |
|---|---|
| One position per asset | PDA seeded by the asset pubkey |
| No admin can block redemption | No admin account in the instruction's account list |
| Position state can't go stale | State derived from `Clock`, never stored |
| An OPEN collection can't advertise a cap | `CHECK` constraint forbids storing one |
| Rewards can't punish redeeming | Every gamification counter is monotonic |
| Replay can't double-count | `(signature, instruction_index)` natural primary key |

A check can be removed in a refactor. A missing account cannot be used.
