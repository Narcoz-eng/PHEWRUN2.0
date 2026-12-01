# Reconciliation Architecture (F-11)

**Status: decided and `TESTED LOCALLY`.** The decision changed the documented
architecture; the change is recorded here rather than applied silently.

Date: 2026-12-01 · Companion to
[`reconciliation-results.md`](reconciliation-results.md) (evidence) and
[`../architecture/07-indexing-and-reconciliation.md`](../architecture/07-indexing-and-reconciliation.md)
(the original design, now partly superseded).

---

## 1. The contradiction

`architecture/07` §7 specifies:

```ts
const diff = compare(chain, row);
if (diff.length) {
  await db.repair(chain, diff);   // chain always wins
  metrics.drift.inc(...);
}
```

`drizzle/0002_hardening.sql` installs `positions_guard`:

```sql
IF OLD.unlock_ts       IS DISTINCT FROM NEW.unlock_ts
OR OLD.amount_received IS DISTINCT FROM NEW.amount_received
OR OLD.token_mint      IS DISTINCT FROM NEW.token_mint
OR OLD.product         IS DISTINCT FROM NEW.product
OR OLD.created_ts      IS DISTINCT FROM NEW.created_ts
OR OLD.asset           IS DISTINCT FROM NEW.asset
OR OLD.position_pda    IS DISTINCT FROM NEW.position_pda THEN
  RAISE EXCEPTION 'D4 violation: immutable position field modified on %...';
```

**These cannot both hold.** "The chain always wins, rewrite the row" is
impossible for precisely the seven fields that describe the money. Confirmed by
execution, not by reading — `reconcile-db.test.ts` asserts the trigger's
refusal directly:

```
D4 violation: immutable position field modified on 7a7W4f… (asset 557Zm…)
```

Found by running the repair against a real PostgreSQL. Reading either document
alone would not have surfaced it; reading both would have required noticing
that a list of seven column names overlapped a sentence about repair.

---

## 2. The decision

**The trigger wins. Immutable-field divergences are `ALERT_ONLY`.**

Three candidate resolutions were considered. Only one preserves financial
integrity, which the brief makes non-negotiable.

| Option | What it does | Verdict |
|---|---|---|
| **A. Relax `positions_guard`** so the reconciler can rewrite D4 fields | makes 07 §7 literally true | 🔴 **Rejected.** It means *something in the system can silently rewrite a maturity date or a principal* — the exact capability D4 exists to deny. It also weakens a financial integrity constraint to make a background job convenient, which the engineering rules forbid. |
| **B. Delete and re-insert the row** to route around the trigger | achieves the rewrite | 🔴 **Rejected.** Destroys `created_slot`, `first_sig` and the audit trail of how the wrong value got there — the only evidence of an indexer defect. A repair that erases the evidence of the bug it is repairing is worse than no repair. |
| **C. Report and stop** | the divergence alerts; a human performs an audited correction | ✅ **Adopted** |

### 2.1 Why C is correct rather than merely safe

A D4 divergence is not drift. Drift is a projection falling behind a moving
source. These fields **never move** — no on-chain instruction writes
`amount_received` or `unlock_ts` twice. So a disagreement cannot be explained
by ordering, lag, or a missed event. It means the row was **built from a wrong
event**, which is an indexer defect, not a staleness problem.

The right response to "our indexer wrote a principal that was never on chain"
is to page a human and fix the indexer. Quietly overwriting the symptom would
leave the defect producing wrong rows indefinitely, with the reconciler
dutifully cleaning up after it and nobody ever told.

### 2.2 Enforcement, not convention

`compare.ts` marks these `ALERT_ONLY`, and `planRepairs` **throws** if one is
ever presented as repairable:

```
refusing to plan a repair for immutable-field divergence PRINCIPAL_MISMATCH on
<pda>: positions_guard (D4) forbids rewriting it, and working around that
trigger is exactly the capability D4 exists to deny
```

A future edit that flips `TERMS_MISMATCH` to `REPAIR_INDEX` fails a test rather
than reaching the database. Two tests cover it:
`planRepairs THROWS if an immutable-field code is ever marked repairable`, and
`every immutable code is declared ALERT_ONLY by the comparator`.

The guarded UPDATE in `store.ts` also **omits those columns entirely** — not
with matching values, but absent — so the statement's success cannot depend on
the values happening to agree.

---

## 3. The resulting architecture

### 3.1 Source of truth

| Concern | Authority |
|---|---|
| Financial state — principal, maturity, redemption, custody | **the chain.** `LockPosition` and the vault account. Nothing else. |
| Who may redeem | **the chain.** The Core asset's `owner`, read live inside `redeem`. |
| Presentation — display status, rarity, collection, aggregates | the database |
| Settlement decisions | the chain, always. The database is never consulted. |

The protocol's safety does not depend on this document being right: `redeem`
signs against the program directly and reads ownership from the Core account,
so a database that is wrong, stale, or entirely offline cannot prevent a
withdrawal or authorise a wrong one. **That is the property that makes a
cache-shaped architecture acceptable at all.**

### 3.2 Divergence classes and responses

| Class | Examples | Response | Why |
|---|---|---|---|
| **Projection lag** | status behind within tolerance | repair silently | normal for an at-least-once stream racing a sweep |
| **Projection error** | redemption detail wrong, owner wrong, row missing | repair, record, aggregate | the cache is wrong; the chain supplies the truth |
| **Immutable-field divergence** (F-11) | `amount_received`, `unlock_ts`, `asset`, … | **alert only.** Audited manual correction | the row was built from a wrong event; D4 forbids the rewrite |
| **Phantom row** | indexed position with no chain account | **report; never auto-delete** | the indexer invented a record; deleting it destroys the evidence, and the API is serving it |
| **Duplicate rows** | two rows per position or asset | **quarantine** | not trustworthy enough to act on; picking a winner is arbitrary |
| **Custody divergence** | vault short, vault missing, vault not drained | **alert only, CRITICAL, page** | nothing in the database is wrong — the money is missing |
| **Chain self-inconsistent** | REDEEMED with no timestamp; redeemed ≠ par | **alert only, CRITICAL** | either a program defect or a decode defect; both need a human |
| **Undecodable account** | | **quarantine, named** | never guessed at, never skipped silently |

### 3.3 Safe handling of conflicting and stale events

Four independent mechanisms, each sufficient alone:

1. **Natural key.** `chain_events` is keyed `(signature, instruction_index, block_ts)`, insert `ON CONFLICT DO NOTHING`. Replaying a month is a no-op.
2. **Slot-monotonic writes.** Every mutable row carries `updated_slot`; writes are guarded `AND updated_slot < $new`. An older observation can never overwrite a newer one.
3. **Monotonic domain transitions.** `positions_guard` rejects `REDEEMED → ACTIVE`. A correctly-ordered but logically wrong write still fails loudly.
4. **Reconciler slot guard.** Every repair carries the `updated_slot` it was derived from and applies only if the row is unchanged. A concurrent indexer write is never clobbered; the repair reports itself skipped and the next sweep sees the fresher value.

Mechanism 4 is what makes the reconciler safe to run beside a live indexer, and
it is verified against real SQL rather than against a test double.

### 3.4 Immutable audit history

| Record | Property |
|---|---|
| `chain_events` | append-only, partitioned by `block_ts`, natural-keyed |
| `reconciliation_runs` | **append-only.** A rerun adds a row; it never mutates one, so the history of what the reconciler saw is itself evidence |
| `audit_log` | append-only, enforced in `0002`; unreachable from the request path |
| `generation_commitments` | a revision is a new row, never an UPDATE |

A **clean run is recorded too.** A reconciler that stops reporting is itself a
failure mode, so zero drift is evidence rather than silence.

### 3.5 Blocked repairs are distinct from races

Two further cases must not be reported as transient, because they never resolve
themselves:

| Cause | Handling |
|---|---|
| foreign key unsatisfied — the chain's Core collection has no `collections` row (F-13) | `RepairBlockedError`. The collection carries product data (slug, tier, name, royalty) that does not exist on chain, so the reconciler cannot invent it; ingest must create it first |
| a database invariant refuses the chain's own value | `RepairBlockedError`. Either the decoder is wrong or a constraint disagrees with the program. A human looks. |

Returning `false` for either would make a permanently broken position look like
a transient race on every single run, forever — which is the F-14 failure mode
in a different costume.

---

## 4. Amendment required to `architecture/07`

`architecture/07` §7 still contains the superseded `db.repair(chain, diff)`
sketch and the line "The chain always wins. The reconciler never writes to the
chain and never asks a human first."

The first clause is right. The second is wrong for two divergence classes and
must be amended **in place, next to the claim it contradicts** — not corrected
only in a newer document, because a reader who finds §7 first will implement
the wrong thing.

Proposed replacement for that row of its decision table:

> | Authority | **The chain always wins.** The reconciler never writes to the chain. It repairs *projection* divergences without asking; it **alerts and stops** on immutable-field divergences (D4 forbids the rewrite) and on custody divergences (there is nothing in the database to fix). |

Tracked as roadmap item **S1-6**. Not applied in this phase — amending an
architecture document is a change the owner should see rather than find.

---

## 5. Operational resolution path

**Detection without a resolution process is incomplete.** §2 establishes that
the reconciler must *not* auto-repair a financial divergence. That decision is
only defensible if there is a defined, authorized path by which such a
divergence actually gets resolved — otherwise "alert only" means "alert
forever".

> **Status: `DESIGNED, NOT IMPLEMENTED`.** The classification and the refusal
> are implemented and tested. Everything in this section is a procedure, and
> none of it is wired to a pager, a ticket system or a credential, because
> none of those exist yet (O-2d). It is written now so the gap is a known
> missing implementation rather than an undefined one.

### 5.1 A clarification to §2, stated rather than buried

§2 rejected "delete and re-insert" because it destroys `created_slot`,
`first_sig` and the audit trail. That objection is about doing it
**automatically, from a background job, with no record**. It is not an
objection to the operation itself.

The authorized resolution below *does* re-derive the row — but it snapshots the
wrong row into immutable history first, requires two-person authorization, and
produces closure evidence. The distinction is between an unattended write and
an audited correction, not between two SQL statements.

### 5.2 Severity, ownership and response time

| Class | Severity | Owner | Acknowledge | Resolve |
|---|---|---|---|---|
| `VAULT_SHORTFALL`, `VAULT_MISSING`, `VAULT_NOT_DRAINED` | **SEV-1** | on-call protocol engineer, escalate to the security owner immediately | **15 min** | no fixed target — see 5.6 |
| `CHAIN_SELF_INCONSISTENT` | **SEV-1** | same | 15 min | same |
| `TERMS_MISMATCH`, `PRINCIPAL_MISMATCH` (the F-11 class) | **SEV-2** | on-call backend engineer; indexer owner informed | **1 h** | 5 business days |
| `STATUS_MISMATCH` beyond tolerance, `PHANTOM_IN_INDEX` | SEV-2 | on-call backend engineer | 1 h | 5 business days |
| `DUPLICATE_IN_INDEX`, `UNDECODABLE` | SEV-3 | indexer owner | 1 business day | 10 business days |
| `OWNER_MISMATCH` (non-stale) | SEV-3 | indexer owner | 1 business day | 10 business days |
| `STALE_PROJECTION` | none | — | not alerted | auto-repaired |

**Why SEV-1 and SEV-2 differ in kind, not just degree.** A SEV-2 means *our
database is wrong*: the user's money is safe, the display is lying. A SEV-1
means *the chain is wrong*: the display may be perfectly accurate and the money
is not there. Those need different people and different first actions, which is
why they are not one "critical" bucket.

### 5.3 Escalation

| Condition | Escalates to |
|---|---|
| SEV-1 unacknowledged after 15 min | security owner, then the upgrade-authority signer set |
| SEV-1 affecting more than one position | treat as a protocol incident: `set_creation_paused(true)` is the first action (it is deliberately not timelocked — see `upgrade-authority-policy.md` §7) |
| SEV-2 unresolved after 5 business days | engineering lead; the finding is added to the risk register rather than left open in a queue |
| The same position alerts in 3 consecutive runs with no acknowledgement | auto-escalate one level |
| Alert volume exceeds 10 positions in one run | **stop the indexer.** A systemic divergence is an indexer defect, and letting it keep writing makes the blast radius grow while the queue is triaged |

### 5.4 Investigation

The first question is always *which side is wrong*, and it is answerable
without guessing because the chain is independently readable.

```
1. Re-read the position, vault and Core asset accounts directly
   (solana account / getAccountInfo), at `finalized`.
   -> rules out a transient RPC read and a decode bug in the reconciler.

2. Does the chain record satisfy the program's own invariants?
      NO  -> SEV-1. Program defect or decode defect. Go to 5.6.
      YES -> the database is wrong. Continue.

3. Replay the position's chain_events in slot order through the pure
   projector (`projectPosition`) and compare the result with the stored row.
      differs -> the APPLY layer is wrong (a write that bypassed the projector,
                 or a guard that did not fire).
      agrees  -> the EVENTS are wrong: a decoder bug, a missed instruction
                 variant, or a truncated backfill. Check `slot_gaps`.

4. Determine the blast radius: how many other positions share the same
   decoder path, event kind, or backfill window? Query by `updated_slot`
   range and by `token_program`.
```

Step 3 is the reason the projector is a pure function with no database access:
it can be replayed against historical events to reproduce exactly what the
indexer decided, which makes "is the apply layer or the decoder at fault" a
mechanical question.

### 5.5 Authorized resolution — the F-11 class

For `TERMS_MISMATCH` / `PRINCIPAL_MISMATCH`, once investigation has established
the chain is correct and the row is wrong:

**Preconditions, all required**

| # | Precondition |
|---|---|
| 1 | The chain record has been confirmed self-consistent at `finalized` |
| 2 | The **root cause in the indexer is identified**, and a fix is merged or an explicit decision is recorded not to fix it |
| 3 | Blast radius is known — every affected position is enumerated, not just the one that alerted |
| 4 | **Two-person authorization**: the investigating engineer plus the security owner. Recorded, not verbal |
| 5 | The correction runs under the **migration-owner credential**, never the reconciler's and never the API's. The reconciler's inability to do this is the control, and borrowing a stronger credential for the job is the point, not a workaround |

**Procedure**

```sql
BEGIN;
  -- 1. Snapshot the wrong row into immutable history FIRST. This is what
  --    makes the operation an audited correction rather than a quiet rewrite.
  INSERT INTO audit_log (actor, action, target, before, after)
  VALUES ('ops:<engineer>', 'position_correction', :position_pda,
          to_jsonb((SELECT p FROM positions p WHERE position_pda = :position_pda)),
          :chain_derived_row);

  -- 2. Re-derive from chain. created_slot and first_sig are taken from the
  --    position's EARLIEST chain_event, not invented and not carried over
  --    from the corrupt row.
  DELETE FROM positions WHERE position_pda = :position_pda;
  INSERT INTO positions (...) VALUES (...);   -- values from the chain account
COMMIT;
```

The `DELETE` is permitted here and refused to the reconciler because this
transaction (a) records the prior state in an append-only ledger, (b) runs
under a credential the request path and the reconciler do not hold, and
(c) has two named authorizers. None of those can be arranged by a cron job.

**Afterwards**

1. Run a scoped reconciliation over every position in the blast radius.
2. Run a full sweep.
3. Confirm the alert does not recur on the next scheduled run.

### 5.6 Authorized resolution — the SEV-1 custody class

There is no database procedure, because the database is not wrong. The
procedure is an incident response:

1. `set_creation_paused(true)` — stops exposure growing. No timelock.
2. Enumerate every affected position and the total shortfall.
3. Determine the mechanism. The known paths are a transfer fee re-priced after
   the lock (R-06, closed), a frozen vault (T-1b, closed) and a permanent
   delegate (rejected at lock). **A SEV-1 here means a path not on that list**,
   which is a finding about the program.
4. Disclose to affected holders with specific guidance. Holders of *unlocked*
   positions can always redeem and nobody can stop them, so telling them to do
   so is a real mitigation rather than advice to wait.
5. Remediation requires a program upgrade and therefore the upgrade authority,
   the timelock and the §5 process in `upgrade-authority-policy.md`.

**Honest limitation:** if the shortfall is already realised, no process
recovers the tokens. The protocol holds no insurance fund and has no claw-back
capability — by design, since a claw-back capability is a seizure capability.
This is a risk acceptance, and it belongs with the owner rather than inside an
engineering runbook.

### 5.7 Closure evidence

A finding is closed only with all of:

| # | Evidence |
|---|---|
| 1 | An `audit_log` row for the correction, with `before` and `after` |
| 2 | A `reconciliation_runs` row showing **zero** divergences for the affected positions after the correction |
| 3 | The indexer root cause: a merged fix with a **regression test**, or a recorded decision not to fix |
| 4 | The blast-radius enumeration, with every member confirmed corrected |
| 5 | Two named authorizers |
| 6 | For SEV-1: an incident write-up, and a new entry in `risk-register.md` if the mechanism was previously unknown |

Criterion 3 is the one that prevents the reconciler from becoming a permanent
cleanup crew for a defect nobody fixes. **Drift is an alarm, not a feature** —
the metric to watch is not "drift repaired" trending down, it is "drift
repaired" being flatly zero.

### 5.8 Preventing an alert from repeating forever

This is the F-14 failure mode generalised from the repair path to the alert
path, and it needs its own state because an `ALERT_ONLY` finding has no repair
to make it stop.

| Requirement | Design |
|---|---|
| A finding has identity | stable key `(position_pda, code, field)` so the same divergence is recognised across runs rather than re-reported as new |
| A finding has state | `OPEN → ACKNOWLEDGED → RESOLVED`, in a table, not in a log line |
| An acknowledged finding does not re-page | still counted in every run's totals, so it cannot be forgotten, but it pages once |
| A resolved finding that recurs **re-opens and escalates** | recurrence after a correction means the fix did not work |
| Every run records its full finding set | including unchanged ones, so "still open" is visible without reading history |

**Not implemented.** `reconciliation_runs.details` currently holds the full
divergence list per run, which is the raw material but not the state machine.
Tracked as roadmap **S1-3**; without it, a single unfixable position would page
on-call on every sweep and the alert would be muted by a human, which is the
worst possible outcome of a correct detector.

---

## 6. Status

| Item | Status |
|---|---|
| Contradiction identified and reproduced against real Postgres | ✅ `TESTED LOCALLY` |
| Resolution decided (option C) with the alternatives recorded | ✅ |
| Enforced in code so a future edit fails a test | ✅ `TESTED LOCALLY` |
| Divergence taxonomy and responses defined | ✅ `IMPLEMENTED` |
| Stale/conflicting event handling | ✅ `IMPLEMENTED` · `TESTED LOCALLY` |
| Immutable audit history | ✅ `IMPLEMENTED` |
| `architecture/07` amended in place | ❌ **S1-6, not done** |
| Operational resolution path defined (§5) | ✅ `DESIGNED, NOT IMPLEMENTED` |
| Severity, ownership, escalation, investigation, authorized correction, closure evidence | ✅ §5.2–5.7 |
| Finding state machine, so an ALERT_ONLY finding cannot page forever | ❌ **S1-3, not implemented** — the single most important gap in §5 |
| Runner, scheduler, pager integration | ❌ `DESIGNED, NOT IMPLEMENTED` (O-2a, O-2d) |
| Financial integrity constraint weakened to achieve any of this | ❌ **none** |
