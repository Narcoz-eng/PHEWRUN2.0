# The program identity gate — implementation and evidence

**Mandated by:** owner decision of 2026-12-03, §4 ("Mandatory CI identity
gate").
**Status: implemented, executed, and currently FAILING — by design.** It fails
on exactly one check, and that check is F-10.

`programs/` was not modified. `declare_id!` was not changed. No PDA derivation
was changed. No keypair was generated. `--approve` was not run.

---

## 1. What it is for

A program ID appears in nine places in this repository and is compiled into the
artifact as raw bytes. Nothing previously connected those facts. A migration
that updated `lib.rs` but missed `tests/validator/src/enc.rs` would leave one
suite testing a program nobody deploys, and every test would still be green —
the failure mode `program-identity.md` §4.6 warns about.

The gate makes that class of mistake impossible to commit without CI saying so.

## 2. The authoritative record

`docs/security/program-identity.json` holds the approved identity.

```json
{
  "status": "PROVISIONAL",
  "program_id": "PhewLock11111111111111111111111111111111111",
  "decision": { "option": 2, "decided_at": "2026-12-03",
                "public_address_supplied": false },
  "approved_at": null, "approved_by": null,
  "retired_identities": [ … ], "foreign_program_ids": { … }
}
```

`status` must be **`FINAL`**, with `approved_at` and `approved_by` filled in,
for the gate to pass. Today it is `PROVISIONAL`, which the gate treats as a
failure: **no identity is approved yet, so there is nothing to be consistent
with.**

**What this file guarantees, stated honestly:** that an identity change is
*visible* and *consistent*. **Not** that it is *authorised* — editing this JSON
is exactly as easy as editing `declare_id!`. What it buys is that the two
cannot drift apart silently, and that a change appears as a diff in a security
document under review rather than as a one-character edit in source. That is
the enforcement mechanism for §3's *"Do not change the program ID after the
identity migration is accepted without a new owner decision."*

## 3. The eight checks

`scripts/check-program-identity.py` — exit 0 pass, 1 fail, 2 cannot run.

| # | Check | Why |
|---|---|---|
| 1 | `program_id` is canonical base58 decoding to exactly 32 bytes | §3.1 of the decision: validate format and byte length. Round-trips the encoding, so a non-canonical string is rejected |
| 2 | `program_id` is a point on the ed25519 curve | an **off-curve** address can never have a keypair — it is PDA-class. A program ID that no one can ever sign for is F-10 again, permanently |
| 3 | `status` is `FINAL` with an approver and a date | the decision must be settled before consistency means anything |
| 4 | Each required source states the approved id: `declare_id!`, `Anchor.toml`, both `LOCK_ID` constants | the four load-bearing literals |
| 5 | **No source has gone silent** — a required source with *no* id at all fails | silence is how a half-finished migration passes a consistency check |
| 6 | No stale or unknown address in any of **nine** scanned files | §3.9: *confirm no old identity remains in active configuration.* Any 32-byte base58 address that is neither the approved id nor a known foreign program fails. A `retired_identities` entry reappearing is named as such |
| 7 | **The artifact embeds the approved id, exactly once** — and embeds no retired id | the binary check. See §5 |
| 8 | *(opt-in)* a supplied keypair's **public** address equals the approved id | §3.2: confirm the address matches the owner-controlled keypair |

### 3.1 The nine scanned files

`programs/phew-lock/src/lib.rs`, `Anchor.toml`,
`tests/integration/src/lib.rs`, `tests/integration/tests/smoke.rs`,
`tests/integration/tests/protocol.rs`, `tests/validator/src/enc.rs`,
`tests/validator/src/lib.rs`, `tests/validator/src/rpc.rs`,
`.github/workflows/verify.yml`.

The backend is deliberately **not** scanned: it has no program-ID literal, and
`programId` is a constructor argument. That is the correct pattern, and the
gate must not create pressure to hard-code one there.

## 4. The keypair check is opt-in, and that is deliberate

The decision says *"The check must fail on any mismatch."* The keypair check
deviates, and the reason is mechanical rather than a judgement about rigour:

**`cargo build-sbf` generates a throwaway keypair** into `target/deploy/` when
none exists. In CI the checkout is fresh, so that file is always a brand-new
random key. After the migration it can **never** match the owner's identity —
the owner's keypair will be offline and must never reach CI. Making the check
unconditional would therefore make CI permanently red for something that is
not a defect, and a gate that is always red is a gate everybody learns to skip.

So:

| Invocation | Behaviour |
|---|---|
| no `--keypair` / `PHEW_PROGRAM_KEYPAIR` | reported as **`NOT VERIFIED`** in a summary line — never a silent pass |
| `--keypair <path>` | **hard failure** on mismatch, on a malformed file, or on a missing file |

The check belongs to the **deploy ceremony**, run once by the owner on the
machine holding the key, not to every CI run. It is a check CI structurally
cannot perform.

**Key handling:** the gate reads **bytes 32..64 only** — the public half, the
same bytes `solana-keygen pubkey` prints. The secret half is never compared,
never printed, never written. On a read error it reports the exception *type*
and never echoes file contents.

## 4a. `--expect`, and the one moment it exists for

Added 2026-12-05, when the owner supplied the fresh public Program ID
`C1Hcck3u7xMnLQKCWBEbdURZPA6ivJXfYPw8a176Esuk`.

```bash
python3 scripts/check-program-identity.py --keypair PATH --expect ADDRESS
```

`--expect` makes check 7 compare the keypair's public half against `ADDRESS`
instead of against the manifest's `program_id`. **It retargets that one check
and nothing else**: the configuration scan and the artifact check still compare
against the manifest.

### Why it is necessary rather than convenient

The owner's verification has to happen **before** any source change — that is
the point of it. But before the migration the manifest still records the retired
`PhewLock1111…`, so the default comparison produces:

```
FAIL  build keypair public address   keypair is C1Hcck..., approved identity is PhewLock111...
```

That is a correct failure and a useless one. It reports a mismatch the owner
already knows about, and says nothing about the question actually being asked:
*does the address I sent correspond to the key I hold?* Without `--expect` the
ceremony could not return a meaningful result at any point, because the only
configuration that would make it pass is the configuration it is supposed to
authorise. A verification step that cannot be performed until after the change
it gates is not a verification step.

### Why it is not a hole

The obvious objection is that an argument which overrides a comparison is a
bypass. Four regression cases exist to hold it to its scope:

* **Case 19** — the ceremony as actually run. Check 7 reports a clean match
  **and the gate still exits 1**, because `status` is `PROVISIONAL`. Passing
  here would mean `--expect` had become a way to approve an identity.
* **Case 20** — a keypair that disagrees with `--expect` fails.
* **Case 21** — a malformed `--expect` exits 2. This guards the genuinely
  dangerous outcome: a typo quietly skipping the comparison, letting the owner
  read "no failures" as "my key matches".
* **Case 22** — with `--expect` satisfied and the manifest consistent, an
  artifact embedding a different identity still fails.

`--expect` is **not used in CI**, and after the migration it is unnecessary:
`program_id` will be the owner's address, so the default comparison is the
right one and check 7 goes back to being the deploy-ceremony check described in
section 4.

---

## 5. The binary check decodes, it does not string-search

The decision requires: *"The gate must inspect the binary representation, not
rely only on Base58 string searches."*

A base58 search would find **nothing**. Measured:

```
base58 ASCII text present in the .so?   declared: 0   keypair: 0
```

The compiler emits the ID as 32 raw bytes. So the gate base58-decodes the
approved identity and searches the ELF for that byte sequence:

```
declared ID  PhewLock1111…
  32 bytes   05d0beda6515474b4c4394088edc73673467931042363e7e6d218f6800000000
  occurrence 1, at offset 0x605d8
build key    2aczuNTKm5sT…   0 occurrences
```

**Exactly one** occurrence is required. Zero means the artifact was built from
a different `declare_id!` than the one now in source — a stale binary, which is
the single most dangerous state to deploy from. More than one is unexplained
and must be investigated rather than tolerated.

> **The artifact must never be hand-patched at that offset.** It is one 32-byte
> edit and it would appear to work. It would also produce a binary that no
> `cargo build-sbf` reproduces, destroying the only property the artifact gate
> exists to provide. §3 of the decision says the same: *"Do not hand-patch the
> `.so` binary."*

## 6. Regression evidence — 22 cases, all executed

`scripts/test-program-identity-gate.py`. Each case builds an **isolated copy**
of the relevant files in a temp directory, mutates one thing, and runs the
gate. **The working tree is never modified.**

```
22 passed, 0 failed, 22 cases
IDENTITY GATE REGRESSION TESTS PASSED
```

| # | Case | Expect |
|---|---|---|
| 1 | a consistent **FINAL** configuration | **PASS** |
| 2 | `status: PROVISIONAL` — today's state | FAIL |
| 3 | `FINAL` without `approved_at`/`approved_by` | FAIL |
| 4 | `declare_id!` disagrees with the manifest | FAIL |
| 5 | `Anchor.toml` disagrees | FAIL |
| 6 | `tests/integration` `LOCK_ID` disagrees | FAIL |
| 7 | `tests/validator` `LOCK_ID` disagrees | FAIL |
| 8 | the CI workflow disagrees | FAIL |
| 9 | `declare_id!` removed entirely | FAIL |
| 10 | a **retired** identity reappears in CI config | FAIL |
| 11 | an unrecognised address appears in a scanned source | FAIL |
| 12 | the manifest identity is **off-curve** | FAIL |
| 13 | the artifact was built from a different `declare_id!` | FAIL |
| 14 | a retired identity is embedded in the artifact | FAIL |
| 15 | the artifact is absent | PASS, reported **`NOT VERIFIED`** |
| 16 | a keypair whose public address **matches** | **PASS** |
| 17 | a keypair whose public address differs | FAIL |
| 18 | a malformed keypair file | FAIL — not skipped |
| 19 | `--expect` matching, manifest not yet migrated | check 7 **matches**, gate still FAIL |
| 20 | `--expect` disagreeing with the keypair | FAIL |
| 21 | a malformed `--expect` argument | exit 2 — rejected, not ignored |
| 22 | `--expect` + an artifact built from another ID | FAIL — `--expect` is not a bypass |

**Case 1 is the most important.** Without it, a gate that rejects everything
would look identical to a working one, and today's failure would mean nothing.
Cases 19-22 were added on 2026-12-05 with the `--expect` flag (section 4a).
Case 19 is the shape of the owner's actual ceremony and asserts **both** halves
of the intended behaviour: check 7 reports a clean match while the gate still
fails overall, because F-10 is unresolved and `--expect` must never be a way to
approve an identity. Case 22 is the same concern from the other side — with
`--expect` satisfied and the manifest internally consistent, an artifact
embedding a different identity must still fail. Case 21 guards the dangerous
reading: a typo in the ceremony silently skipping the comparison, so the owner
reads "no failures" as "my key matches".

Case 15 and case 18 guard the two silent-pass holes: an absent artifact and an
unreadable keypair must never read as success.

### 6.1 The suite found a real defect in the gate

The first run was 15/18. Three keypair cases failed with
`unknown argument: …/match.json`. The gate's argument parser incremented its
index twice per flag, so `--root X --keypair Y` silently skipped `Y`. It had
appeared to work because `--keypair` alone happened to land past the end of the
array.

Had the suite only tested negative cases, this would have passed review: the
gate "failed" on every mismatch, for the wrong reason. Fixed at
`scripts/check-program-identity.py:145-152`.

## 7. Where it runs

`.github/workflows/verify.yml`, job `program`, immediately after
`cargo build-sbf` and **before** anything that approves or deploys bytes —
§4's *"The identity gate must run before artifact approval or deployment."*

| Step | Command |
|---|---|
| `program identity gate (positive)` | `python3 scripts/check-program-identity.py` |
| `program identity gate (regression suite — must pass)` | `python3 scripts/test-program-identity-gate.py` |

Both scripts and the manifest are added to the existing *"every security tool
is tracked in git"* assertion, so a future `.gitignore` rule cannot quietly
remove one — the failure mode that assertion was written for.

Workflow validation after the change: **6 jobs, 86 steps, no duplicate keys**
(`program` 8 → 10 steps).

## 8. Current result, in full

> **Updated 2026-12-05: the gate now PASSES.** The migration to
> `C1Hcck3u7xMnLQKCWBEbdURZPA6ivJXfYPw8a176Esuk` closed the one
> failing check (`status=PROVISIONAL`). Every configuration source
> agrees, and the artifact embeds the approved identity as 32 raw bytes,
> 1 occurrence, at `0x606f8`. The single remaining `NOT VERIFIED` is the
> opt-in build-keypair comparison, which is expected outside a deploy
> ceremony — see section 4. The transcript below is the pre-migration
> state, kept because it is the evidence that the gate could fail.
>
> Note what the gate still does **not** assert: that the artifact is
> approved. `check-artifact.sh` fails against `ec991eb9…` by design.
> The two gates are not redundant — see section 9.

```
== program identity gate ==
  ok    program_id is canonical base58, 32 bytes   PhewLock1111…
  ok    program_id is on the ed25519 curve
  FAIL  identity decision is FINAL                 status=PROVISIONAL -
                                                   F-10 is unresolved
  ok    Anchor.toml: [programs.*] phew_lock        matches
  ok    programs/phew-lock/src/lib.rs: declare_id! matches
  ok    tests/integration/src/lib.rs: LOCK_ID      matches
  ok    tests/validator/src/enc.rs: LOCK_ID        matches
  ok    scan  (9 files)                            no stale or unknown identity
  ok    artifact embeds the approved identity      1 occurrence at 0x605d8
  ok    artifact is free of retired identities
  SKIP  build keypair public address               no --keypair given

NOT VERIFIED (1): build keypair public address
PROGRAM IDENTITY GATE FAILED
```

**One failure, and it is F-10.** Everything the repository controls is already
internally consistent; what is missing is an approved identity to be consistent
*with*.

Run with the build keypair supplied, the gate reproduces F-10 directly:

```
FAIL  build keypair public address
      keypair is 2aczuNTKm5sToz7wRLVLTGuFV8PzheH66aUheTvYc9Lb,
      approved identity is PhewLock11111111111111111111111111111111111
```

## 9. What it does not do

| Not covered | Why |
|---|---|
| Authorise an identity change | a manifest edit is as easy as a source edit (§2). It enforces consistency and visibility, not permission |
| Prove the owner controls the key | it proves a *supplied* keypair's public half matches. That the owner holds it, and only the owner, is a custody property no script can check |
| Check a deployed program | nothing is deployed. After deployment, `solana program show` must confirm the on-chain address and its upgrade authority — `program-identity.md` §6 |
| Check the frontend or SDK | neither exists (**R18**). The scan list must be extended when they do |
| Detect a hand-patched artifact | it would detect a patch to a *different* id, but a patch to the approved id passes check 7. Reproducibility is what catches that — `scripts/check-artifact.sh` |

The last row is the important one: **this gate and the artifact gate are not
redundant.** This one proves the artifact carries the right identity; the
artifact gate proves the artifact is the one the source builds. Deployment
needs both.
