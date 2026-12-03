# External stranding: can the protocol prevent it? No.

**Mandate:** §9 and §10 of the owner brief of 2026-12-03.
**Evidence:** `tests/integration/tests/strandprobe.rs`, 10 probes, **all
executed**, level **C** — the real pinned mpl-core 0.12.1 mainnet binary loaded
into LiteSVM. LiteSVM is an in-process SVM, **not** a validator: `s1`, `s4` and
`s7` are the three that should be re-run at level **F** before anything is
signed. **No production code was changed to produce this document.**

---

## 0. The finding

The mandate asked the right question and warned against the comfortable
answer: *do not assume the monitoring fix is sufficient, and do not claim the
protocol is protected merely because its own redeem instruction performs an
atomic burn.* Measured answer:

> **Three stranding paths are open today, on the current unmodified program,
> with no `PermanentBurnDelegate`, no Design B and no upgrade authority
> involved. Design B neither opens nor closes any of them.**

They are open because burning happens **entirely inside mpl-core**. `phew_lock`
is not a party to the transaction, has no hook, and cannot refuse. The vault
and the credential are separate accounts under separate programs, and only one
of them is ours.

What stranding costs, measured in `p8` and re-measured in `s7`: `redeem` fails
with `BorshIoError` because `Account<'info, BaseAssetV1>` cannot load a burned
account; the vault keeps the full principal; the position still reads ACTIVE;
and no instruction in the program can reach the vault without the asset. It is
permanent, and it is permanent for a reason that cannot be patched away — a
recovery instruction would be an administrative route to user principal, which
**I10** forbids.

---

## 1. The seven questions, answered by measurement

| # | §9 question | Answer | Probe |
|---|---|---|---|
| 1 | Can the owner burn without the `PermanentBurnDelegate`? | **Yes**, matured (`p1`) **and immature** (`s1`) | `s1`, `p1` |
| 2 | Can a marketplace or other delegated authority burn it? | **Yes**, with only `BurnDelegate` | `s2` |
| 3 | Can the collection update authority burn it directly? | No *human* can: the update authority is the `config` PDA and no key signs for it | `s3` |
| 4 | Can a third-party plugin or delegate create another burn path? | **Yes — `TransferDelegate` is a burn path in two steps** | `s4` |
| 5 | Can any authority detach, replace or bypass the delegate? | The **owner cannot**; the **update authority can** | `s5`, `s6` |
| 6 | Can an external instruction destroy the NFT before maturity? | **Yes**, and maturity does not heal it | `s1`, `s7` |
| 7 | Can a malicious marketplace use a plugin configuration to strand? | **Yes — an ordinary escrowless listing is sufficient** | `s4` |

### Q1, Q6 — `s1`: the holder, before maturity, with nothing attached

```
S1 owner burns an IMMATURE position NFT: Ok("OK")
S1 asset account after: len=1 lamports=2155320
                        owner=CoREENxT6tW1HoK8ypY1SxRMZTcVPm7R94rH4PZNhX7d nonzero=0
vault 250000 unchanged · position status ACTIVE
```

One mpl-core instruction. 250,000 base units permanently unreachable. The
program never saw the transaction.

`s7` repeats it across the maturity boundary — burn at T, warp past unlock,
redeem — and gets `BorshIoError` with 500,000 still in the vault. **Maturity
does not heal a destroyed credential.**

### Q2 — `s2`: a marketplace holding only `BurnDelegate`

```
S2 owner grants BurnDelegate to a marketplace: Ok("OK")
S2 marketplace burns using the delegated BurnDelegate: Ok("OK")
vault 150000 unchanged
```

`BurnDelegate` (plugin variant 2) is **owner-managed**, so a holder can grant
it, and an integration can ask them to. The holder consented to a listing; the
counterparty destroyed their claim.

### Q4, Q7 — `s4`: the one to read twice

```
S4 step 1 - owner lists: grants TransferDelegate to a marketplace: Ok("OK")
S4 step 2 - marketplace transfers the asset TO ITSELF:              Ok("OK")
S4 step 3 - marketplace burns it as the owner:                      Ok("OK")
vault 400000 unchanged · position status ACTIVE
```

`TransferDelegate` is what every **escrowless** listing requires — the normal,
expected, well-behaved way to list an NFT for sale. The delegate assigns
ownership to itself, becomes the owner, and an owner can burn (`p1`). **No burn
delegation is needed anywhere in this path.**

This is the strongest result in the file. It means position-NFT stranding is
reachable by a counterparty the holder deliberately interacted with, through a
permission the holder deliberately granted, for a purpose that is entirely
legitimate — and it is reachable **now**, on the shipped design, with
unrestricted transferability as an explicit product invariant (**I16**).

### Q3 — `s3`: no human holds the collection's power

```
S3 config.authority (the human admin) tries to burn: Err("InstructionError(0, Custom(26))")
```

Refused. But be precise about what this does *not* prove: it does not show the
update authority lacks the power, only that **nobody can exercise it**, because
no private key can sign for a PDA. Design B is exactly the change that gives
program code a route to it.

`s10` is the complement, and it is load-bearing for Design B:

```
S10 config.authority mints into the production collection (permanent_burn=false): Err(Custom(26))
S10 config.authority mints into the production collection (permanent_burn=true):  Err(Custom(26))
S10 a stranger mints … (false): Err(Custom(26))   S10 a stranger mints … (true): Err(Custom(26))
```

Nothing enters the production collection except through `create_token_lock`
signing as the `config` PDA. So Design B's mint-time delegate can never be
attached to an asset the program did not create, and no third-party asset can
be made to look like a Phew Run position.

### Q5 — `s5`, `s6`: "Permanent" does not mean immutable

```
S5 RemovePluginV1(PermanentBurnDelegate) by the asset OWNER:      Err(Custom(26))
S5 control - the delegate burns while attached:                   Ok("OK")
S5 RemovePluginV1(PermanentBurnDelegate) by the UPDATE AUTHORITY: Ok("** REMOVED **")
S5 the same authority burns AFTER removing the delegate:          Err(Custom(26))
S6 RevokePluginAuthorityV1(PermanentBurnDelegate) by the owner:   Err(Custom(26))
S9 stranger burns a Design-B asset:                               Err(Custom(26))
```

Two things, and the first is the one Design B needs:

1. **The holder cannot detach it.** So a holder cannot strip the delegate and
   then redeem without a burn, which is the state the mandate forbids. This
   necessary condition holds.
2. **The update authority can detach it**, and afterwards can no longer burn.
   My first version of `s5` asserted the opposite and failed; the assertion was
   wrong and the chain was right. "Permanent" in `PermanentBurnDelegate` means
   permanent against the *owner*.

Point 2 runs in the benign direction — it is the power to give up burn
capability, not to gain it — but it means Design B's "every position NFT is
burnable by the protocol" is a property of **the program never exposing a
remove path**, not a property of mpl-core. It is one more line inside the
upgrade-authority trust boundary, and §8a item 9 now says so instead of
implying the delegate is fixed once minted.

The discriminators used here were read from the pinned crate rather than
guessed: `RemovePluginV1` = **4** (not 3, which its position in the enum would
suggest), `RevokePluginAuthorityV1` = **10**,
`ApprovePluginAuthorityV1` = **8**.

---

## 2. What this means for Design B

Design B's purpose was never to prevent external stranding, and it does not.
Its purpose is to make *our own* redemption atomic, and to do so without the
marketplace-freeze lockout Design A would create (`p5`). Measured against that
purpose it still works.

| | Reachable today | Design B changes it? |
|---|---|---|
| Holder burns their own NFT (`s1`) | **Yes** | No |
| Marketplace with `BurnDelegate` burns (`s2`) | **Yes** | No |
| Marketplace with `TransferDelegate` takes + burns (`s4`) | **Yes** | No |
| Stranger burns (`p3`, `s9`) | No | No |
| Protocol admin burns (`s3`) | No | No |
| Third party mints a lookalike position (`s10`) | No | No |
| **Upgrade authority burns any holder's NFT** | **No** | **Yes — this is the delta** |

So the delta Design B introduces is exactly one row, and it is the row the D2
decision is about. Everything else was already true.

**Design B does not need to be rejected because of external stranding, and it
must not be approved on the grounds that it fixes it.**

---

## 3. Residual risk requiring explicit owner acceptance

The mandate's instruction for this case is to document it as an accepted
residual risk requiring explicit owner acceptance. It is, and the honest
framing is that it follows from a decision the owner has already made
deliberately.

**I16 declares unrestricted transferability a product invariant**, in all three
lifecycle states, and explicitly forbids solving vault security by restricting
transfers. A freely transferable credential is a credential its holder can
destroy, and can authorise others to destroy. The two cannot be separated
inside mpl-core 0.12.1: there is no plugin that permits transfer while
forbidding burn, and `AddBlocker` (variant 11) blocks *adding plugins*, not
burning.

What can be done, and what is actually worth doing:

| Option | Effect | Cost | Recommendation |
|---|---|---|---|
| Accept it, detect it, disclose it | Stranding stays possible; incidents are caught at CRITICAL within 15 minutes and explained | None technical | **Recommended** |
| Forbid `BurnDelegate` in integration guidance | Removes `s2` for honest integrations | Documentation only; no enforcement | **Recommended alongside** |
| Warn in the UI before any delegation | Reduces `s2` and `s4` by informed consent | Product work | Recommended |
| `AddBlocker` at mint | Prevents `s2` by preventing plugin addition — **and would also block `TransferDelegate`, i.e. escrowless listings.** Directly contradicts I16 | Breaks the product invariant | **Rejected** — not ours to trade |
| A recovery instruction | Would restore stranded principal | An administrative route to user principal; violates **I10** | **Rejected, firmly** |

**Nothing here claims funds are safe because vault balances are unchanged.**
The vault balance is intact in every one of these scenarios, and in every one
of them the user has lost their money. That is precisely why redeemability
needs its own metric, separate from solvency — see
[`burned-nft-incident-policy.md`](burned-nft-incident-policy.md).

---

## 4. §10 — rent and lamport accounting, measured

```
S8 asset account:  len 289 -> 1   lamports 3618360 -> Some(2155320)
S8 asset shape after: len=1 lamports=2155320 owner=CoRE… nonzero=0
S8 burner lamports: 99992815640 -> 99994273680 (delta +1458040)
S8 collection lamports: 1122680 -> 1122680 (unchanged)
```

Measured facts:

1. **The account is not closed.** It survives at 1 byte, zeroed, still owned by
   mpl-core. `get_account()` returns `Some`. Any test asserting absence is
   wrong, and none does.
2. **Rent is partially returned, to the burn's payer.** The account shrinks
   289 → 1 byte and sheds 3,618,360 → 2,155,320 lamports; the payer gains
   1,458,040. The difference from the full 3,618,360 is the retained rent plus
   the transaction fee.
3. **2,155,320 lamports stay stranded in the dead account**, permanently.
4. **The collection account's lamports do not change**, although it is writable
   because `current_size` is decremented (`p4`).

Derived, and labelled as arithmetic on measured numbers rather than as an
independent measurement: **≈ 2.155 SOL per 1,000 redemptions**, paid as
unrecoverable rent.

5. **There is no supported cleanup mechanism** in mpl-core 0.12.1. `BurnV1`
   *is* the cleanup. Do not add an unsafe rent-reclamation path, and do not
   introduce a new authority to recover it.

**Principal accounting is independent of this.** The stranded lamports are SOL
rent paid by the burner, not user principal, and no vault or position
arithmetic depends on them. It is a cost, not a vulnerability.

---

## 5. Evidence level, stated exactly

| Claim | Level | Note |
|---|---|---|
| `s1`–`s10` behaviour of mpl-core | **C** | Real pinned mainnet binary, in-process SVM |
| `p8`/`s7` stranding consequence | **C** | |
| `f1`–`f13` plugin behaviour | **F** | Real validator RPC, run #18 |
| Design B implementation | — | **Not implemented.** Nothing here is evidence about code that does not exist. |
| Independent audit | **G** | **Does not exist.** |

Levels **D** and **F** are not **E**: no genuine upgradeable-loader deployment
has ever been performed in this project.
