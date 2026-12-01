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

## 5. Status

| Item | Status |
|---|---|
| Contradiction identified and reproduced against real Postgres | ✅ `TESTED LOCALLY` |
| Resolution decided (option C) with the alternatives recorded | ✅ |
| Enforced in code so a future edit fails a test | ✅ `TESTED LOCALLY` |
| Divergence taxonomy and responses defined | ✅ `IMPLEMENTED` |
| Stale/conflicting event handling | ✅ `IMPLEMENTED` · `TESTED LOCALLY` |
| Immutable audit history | ✅ `IMPLEMENTED` |
| `architecture/07` amended in place | ❌ **S1-6, not done** |
| Runner, scheduler, escalation | ❌ `DESIGNED, NOT IMPLEMENTED` (O-2a, O-2d) |
| Financial integrity constraint weakened to achieve any of this | ❌ **none** |
