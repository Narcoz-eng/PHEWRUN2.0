# Push Review Package — 6 held commits

**Requested before any push** (owner decision 4, 2026-12-03). Nothing has been
pushed. `origin/security/closure-phase` is still at `9390035`.

Date: 2026-12-03 · branch `security/closure-phase` · working tree **clean**

---

## 1. Ordered commit list, oldest first

| # | SHA | Subject |
|---|---|---|
| 1 | `98415d8150bbad6de46c897a6ea1fad2c6b8d574` | Record RES-4, SDF-02 and the CI failures in the register and the S1-3 review |
| 2 | `51b01b4a46f866741f96613e48ec6d56418e96e1` | D5: R25 upstream disclosure as an owner decision, not a task |
| 3 | `68020d3c299e24072a4f055d1f285c0b5ddb2826` | R1-a EXECUTED on a real validator (run #18); invariant register; 2 gaps closed |
| 4 | `dd83c1b9c0be02944399cfe6abcb2c6e2bbe9bc4` | RES-1, RES-5, RES-6 resolved; RES-3 partial; RES-2 untouched by design |
| 5 | `5fc6eae46965bf409de5debd3f6ac3340180526f` | I16: unrestricted NFT transferability as a product invariant, and the one conflict |
| 6 | `dd5f99316ae3ebeb9498968234baa3a388f1c111` | Decision 1: finalization can never destroy an NFT. Decision 2: a21 corrected. |

Linear history, each the parent of the next. `HEAD` = `dd5f993`.

Commits 1 and 2 are **documentation only**. Commits 3–5 add tests, one
migration and documentation. **Commit 6 is the only one that touches the
program.**

---

## 2. Diff summary

`19 files changed, 3288 insertions(+), 127 deletions(-)`

| File | ± | What |
|---|---|---|
| `programs/phew-lock/src/lib.rs` | 35 | **2 functional lines**, rest doc comments |
| `programs/phew-lock/src/state.rs` | 33 | **doc comments only** |
| `backend/drizzle/0010_residual_findings.sql` | +317 | new migration — RES-1, RES-6, RES-3 |
| `backend/src/modules/reconcile/escalation-db.test.ts` | +213 | +8 tests |
| `tests/integration/tests/adversarial.rs` | +486 | +8 tests (a19–a26) |
| `tests/integration/src/lib.rs` | +86 | `send_logged`, `transfer_asset_logged`, `finalize_nft_ix` |
| `tests/validator/tests/rpc_transferability.rs` | +377 | new suite, 6 tests, **never executed** |
| `tests/validator/src/enc.rs` | +35 | `spl_transfer_checked_ix` |
| `tests/validator/tests/rpc_lifecycle.rs` | 11 | one assertion updated, `Some(0)` → `Some(1)` |
| `.github/workflows/verify.yml` | 73 | 0010 steps, guards raised |
| `docs/security/*.md` | ~1750 | 2 new documents, 7 updated |

**No files deleted. No files renamed.**

---

## 3. Every functional program change — the complete set

```diff
-            p.disposition = Some(disposition);
+            let _ = disposition;
+            p.disposition = Some(Disposition::Keep);
```

**That is the entire functional diff across `programs/`.** Everything else in
those two files is a doc comment. Verified by filtering the diff for
non-comment changed lines.

### Instruction signatures and account constraints

**None changed.** The diff contains no `+`/`-` line matching `#[account`,
`seeds`, `constraint`, `pub fn`, `pub struct` or `Accounts` in `programs/`.

| Instruction | Signature | Accounts |
|---|---|---|
| `initialize` | unchanged | unchanged |
| `set_lock_fee`, `set_creation_paused`, `set_max_positions` | unchanged | unchanged |
| `allow_mint`, `propose_authority`, `accept_authority` | unchanged | unchanged |
| `create_token_lock(amount, lock_seconds)` | unchanged | unchanged |
| `redeem(disposition)` | **unchanged** — the argument is still accepted, and now ignored | unchanged |
| `finalize_nft` | unchanged | **unchanged — still exactly `position` (readonly) + `cranker` (signer)** |

The IDL is therefore wire-compatible: no client needs changing.

### Account layout — proven identical

Mechanically compared against `origin/security/closure-phase`:

```
GlobalConfig   IDENTICAL (13 fields)
LockPosition   IDENTICAL (18 fields)
MintAllow      IDENTICAL (6 fields)
StoredStatus   IDENTICAL ['Active', 'Redeemed']
ProductKind    IDENTICAL ['TokenLock', 'LpCpmm', 'LpClmm']
Disposition    IDENTICAL ['Burn', 'Keep']
FinancialTier  IDENTICAL ['Bronze', 'Silver', 'Gold', 'Diamond']
```

No field added, removed, resized or reordered. No enum variant renumbered —
`Disposition::Burn` is still discriminant `0`, so existing accounts holding it
still deserialise. `InitSpace` is unchanged, so no account needs
reallocation. Independently corroborated by the LiteSVM suites, which read the
position at **fixed byte offsets** and all pass.

**Conclusion: no on-chain migration is required, and the conclusion is drawn
from the schema rather than assumed.**

---

## 4. ⚠️ The artifact hash changed

| | |
|---|---|
| Approved baseline | `ad9ffb02982d07d5c108e4dd2e5aebd3959c4b36699ff7023f15c7a87bdaef1f` |
| **Current build** | **`54084ac6dc440b53aeadd39a95b9ec78b2b175911fff2e3afe824fb367e9ecc3`** |
| Reproducible | **yes** — `scripts/check-artifact.sh` builds it twice to the same hash |
| Gate result | **`ARTIFACT INTEGRITY FAILED`** |
| `--approve` run? | **NO.** `docs/security/artifact-baseline.json` is untouched. |

**If these commits are pushed as they stand, the `program` CI job will fail.**
That is correct and deliberate: the gate exists so that an artifact change
cannot reach CI as a green result without an owner approving it. It must not
be bypassed by re-baselining first.

Two options, and the choice is yours:

1. **Approve the new hash, then push.** `REASON='...' scripts/check-artifact.sh --approve`
   records the new baseline with a reason, and CI goes green. I have not run it.
2. **Push and let `program` fail.** The other five jobs still run, so the
   database, LiteSVM and validator evidence is still produced. The failure
   stands as a visible, unresolved owner decision.

I recommend **option 1 only after you have read the two-line diff in §3**,
because approving the baseline is approving that diff.

---

## 5. Migration 0010 review

`backend/drizzle/0010_residual_findings.sql`, 317 lines. **A database
migration, nothing to do with the program or the chain.**

| Section | Change | Reversible? |
|---|---|---|
| 1 | `ALTER TABLE reconciliation_findings ADD COLUMN IF NOT EXISTS first_detail jsonb` | yes — `DROP COLUMN` |
| 1 | Backfill `first_detail = detail` **only where `detection_count <= 1`** | yes, and deliberately partial |
| 1 | `findings_first_detail_immutable()` trigger | yes — `DROP TRIGGER` |
| 2 | `CREATE OR REPLACE FUNCTION record_finding(...)` — adds `FOR UPDATE` and `first_detail` | yes — replace with the 0008 body |
| 3 | `CREATE OR REPLACE FUNCTION record_denied_transition(...)` | yes — `DROP FUNCTION` |
| 4 | Verification `DO` block | n/a, read-only |

### Upgrade

* **Idempotent.** Applied three times to the same database; the third run is a
  clean no-op. `ADD COLUMN IF NOT EXISTS` plus `CREATE OR REPLACE` throughout.
* **Clean-database path verified:** `0000`–`0010` applied to an empty
  PostgreSQL 17.6, all OK, then 28 findings + 34 escalation + 13 reconciliation
  tests pass against it.
* **No table rewrite.** `ADD COLUMN` with no default and no `NOT NULL` is a
  catalog-only operation in PostgreSQL 11+, so it takes no `ACCESS EXCLUSIVE`
  rewrite and is safe on a large table.
* **Lock profile:** brief `ACCESS EXCLUSIVE` for the `ALTER TABLE` and
  `CREATE TRIGGER`; the backfill `UPDATE` takes row locks proportional to rows
  with `detection_count <= 1`.

### Downgrade

Mechanically reversible, and the order matters:

```sql
DROP TRIGGER IF EXISTS findings_first_detail_trg ON reconciliation_findings;
DROP FUNCTION IF EXISTS findings_first_detail_immutable();
DROP FUNCTION IF EXISTS record_denied_transition(text,text,text,text);
-- restore record_finding from 0008 §5b, then:
ALTER TABLE reconciliation_findings DROP COLUMN IF EXISTS first_detail;
```

**What a downgrade would lose:** every `first_detail` value, i.e. the original
divergence for findings recorded after the upgrade — which is the data RES-6
exists to preserve. Denial records already written to `audit_log` survive, since
`audit_log` is append-only and untouched.

### Production data implications

| | |
|---|---|
| Existing rows | gain `first_detail`; set where `detection_count <= 1`, **NULL** where the finding had already recurred — the original is genuinely gone and is not invented. The column comment says so. |
| Existing behaviour | `record_finding` keeps its signature and return type. Callers need no change. |
| New failure mode | an `UPDATE` that rewrites or clears `first_detail` now **raises**. Nothing in the codebase does this; `escalation-db.test.ts` asserts both attempts are refused. |
| `FOR UPDATE` | concurrent `record_finding` calls for the **same** `finding_key` now serialise. Different keys do not contend. On a reconciliation sweep this is a per-finding lock held for the duration of one function call. |
| Rollback safety | no destructive DDL, no data deleted, no constraint added that existing rows could violate. |

**Not applied to any production database.** Everything above was measured on a
local PostgreSQL 17.6.

---

## 6. Test inventory — five states kept apart

| State | Count | Detail |
|---|---:|---|
| **Written** | 494 | everything in the inventory |
| **Compiled** | 494 | Rust suites compile with no warnings; `tsc` clean |
| **Executed locally (level A)** | **441** | `341` node:test + `90` LiteSVM + `10` harness unit |
| **Executed in CI (level B)** | **472** | run #18 at `9390035` |
| **Executed against a real validator (D/F)** | **47** | run #18, `rpc_*` suites |
| **Never executed anywhere** | **6** | `rpc_transferability.rs` t1–t6 |

`341 + 90 + 10 = 441`; `441 + 47 + 6 = 494`. **488 of 494 have executed at
least once, 0 failures, 0 skipped, 0 ignored, 0 filtered.**

**16 locally-executed tests have not reached CI:** `adversarial.rs` a19–a26
(8) and the 8 residual-finding tests in `escalation-db.test.ts`. A further **6
have executed nowhere** (`rpc_transferability.rs`), so **22 of the 494 are
unverified by CI** in one way or the other.
Guards were raised so a run omitting any of them fails: **LiteSVM ≥ 90,
escalation ≥ 34, validator ≥ 63** with `rpc_transferability` required by name.

**A raised guard is a promise about the next run, not evidence from a past
one.**

Note that run #18's level-C/D/F evidence describes the **old** artifact
`ad9ffb02…`. The 9 LiteSVM suites were re-run against the new artifact (90
passed, 0 failed); the 47 validator scenarios have **not** been re-run against
it.

---

## 7. Confirmation of what was NOT done

| | |
|---|---|
| Program ID changed? | **No.** `declare_id!` untouched; no diff line touches it. |
| Keys generated or replaced? | **No.** No keypair file created, read or written. The only keypair the build produces is `target/deploy/*-keypair.json`, which is gitignored and was not committed. |
| Deployed anywhere? | **No.** Not devnet, not mainnet, not a local validator — this host cannot start one. |
| Production migration run? | **No.** `0010` was applied only to local scratch databases. |
| `main` modified? | **No.** `origin/main` untouched; every commit is on `security/closure-phase`. |
| PR opened or merged? | **No.** |
| Anything pushed? | **No.** `origin/security/closure-phase` is still `9390035`. |
| Artifact baseline re-approved? | **No.** `artifact-baseline.json` is byte-identical to the approved version. |
| Tests weakened or security controls relaxed? | **No.** No assertion was loosened, no test removed, no `#[ignore]` added. `AlreadyRedeemed` is intact. Every guard threshold moved **up**. |
| R25 disclosure sent? | **No.** D5 is unsigned; nothing left the repository. |

---

## 8. What I am asking for

1. **Read the two-line program diff in §3.**
2. **Decide the artifact baseline** (§4) — approve the new hash, or push and
   let `program` fail visibly.
3. **Approve the push** of these 6 commits to `security/closure-phase` only.

On approval I will push and run CI against the exact pushed `HEAD`, then report
each requirement as PASS / FAIL / NOT EXECUTED / BLOCKED against that run's id.

Until then: **I7 is not closed** (t1–t6 unexecuted), **unrestricted
transferability is PASS at level C and NOT EXECUTED at level F**, and no claim
of production readiness, audit readiness or security certification is made.
