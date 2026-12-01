# S1-3 — implementation review

**Outcome: stays `RESOLVED_PENDING_REVIEW`. Not `CLOSED`.** The 28 Postgres
tests passing is not the reason to close it, and this review found one real
defect and five residual findings.

Date: 2026-12-01 · Reviewed at HEAD `715d919` · PostgreSQL 17.6
Implementation: `drizzle/0007_reconciliation_findings.sql`,
`src/modules/reconcile/findings.ts`, `findings-store.ts`

---

## 1. Defect found by this review — RLS-1

**Severity: HIGH. Found by review, not by a test — because the tests could not
see it.**

The first version of `0007` set:

```sql
ALTER TABLE reconciliation_findings ENABLE ROW LEVEL SECURITY;
ALTER TABLE reconciliation_findings FORCE ROW LEVEL SECURITY;   -- ← defect
```

`FORCE`'s only effect is to subject the table's **owner** to policies as well.
With **zero policies**, that makes the table unreadable by its own owner — and
the failure is **silent**: a `SELECT` returns zero rows, not an error.

### 1.1 Demonstrated, not argued

Run as a **non-superuser owner** on this schema:

```
CREATE TABLE force_probe (id int);  INSERT INTO force_probe VALUES (1);
ENABLE ROW LEVEL SECURITY;  FORCE ROW LEVEL SECURITY;
  -> with FORCE,    owner sees rows: 0
NO FORCE ROW LEVEL SECURITY;
  -> without FORCE, owner sees rows: 1
```

Same table, same owner, one setting different. Causation isolated.

### 1.2 Why it mattered

`record_finding` is `SECURITY DEFINER` owned by the migration owner. **On
Supabase, `postgres` is not a superuser.** With `FORCE` set, the reconciler
would have read an **empty findings table**, concluded everything was resolved,
and never paged anyone.

That is a silent-empty failure mode in the one component whose entire purpose
is to not be silent — and it is the same shape as the problem S1-3 exists to
solve, arriving by a different route.

### 1.3 Why no test caught it

**The 28 tests connect as `postgres`, which is a superuser on the local
cluster, and superusers bypass RLS entirely.** The tests were structurally
incapable of observing the defect. Worth stating plainly: a suite that runs as
a superuser cannot test an RLS posture, and three other DB suites in this
project share that property.

### 1.4 Fix, and the gate that prevents regression

`FORCE` removed; `ENABLE` retained, which still denies every non-owner role
because no policy exists — so the deny-all posture from `0003` is preserved for
the request path.

A verification block now **fails the migration** if `FORCE` is ever set with
zero policies. Negative-tested:

```
ERROR:  FORCE ROW LEVEL SECURITY is set on reconciliation_findings with 0
        policies. With no policy this makes the table return ZERO ROWS to its
        own owner, silently, which would blind the reconciler. Use ENABLE only.
```

A trap for whoever provisions the reconciler credential (O-2g) is documented in
the migration: **granting `SELECT` without creating a policy produces the same
silent empty read.** A new role needs a POLICY, not just a GRANT.

---

## 2. Review checklist

| # | Requirement | Verdict | Evidence |
|---|---|---|---|
| 1 | Valid state transitions defined | ✅ | 8 valid of 20 ordered pairs; the other 12 refused, asserted exhaustively |
| 2 | **Database** enforcement | ✅ | `findings_guard()` trigger; tested with **raw SQL and no application validation in the path** |
| 3 | **Application** enforcement | ✅ | `assertTransition`; 25 pure tests |
| 4 | Both layers agree | ✅ | the DB test issues the same invalid transitions the pure test refuses, and gets the same answer |
| 5 | `is_financial` immutable | ✅ | trigger raises `is_financial is immutable`; tested |
| 6 | Financial findings cannot be suppressed | ✅ | CHECK `findings_financial_never_suppressed` + trigger + app; tested by raw SQL **with** a reason and an authoriser supplied |
| 7 | Repeated detection deduplicates | ✅ | `finding_key` UNIQUE; 3 detections → 1 row, `detection_count = 3` |
| 8 | Re-detection does not reset state | ✅ | an ACKNOWLEDGED finding stays ACKNOWLEDGED |
| 9 | Resolved findings reopen | ✅ | `reopen_count` incremented, stale resolution fields cleared |
| 10 | Suppressed findings reopen | ✅ | same, for non-financial |
| 11 | Concurrent updates safe | 🟡 | see **RES-1** |
| 12 | Authorization enforced | 🔴 | see **RES-2** — this is the weakest item |
| 13 | Audit records immutable and sufficient | 🟡 | see **RES-3** |
| 14 | Append-only; no deletion | ✅ | `findings_no_delete` trigger; `finding_key` and `first_detected_at` immutable; `detection_count` monotonic |
| 15 | Escalation deadlines enforced | 🔴 | see **RES-4** |
| 16 | Stop-indexer rule intact | ✅ | `STOP_INDEXER_THRESHOLD = 10`, pinned by a test so a refactor cannot move it |
| 17 | **Clean-database reproducibility** | ✅ | `0000`–`0007` applied to a **fresh** database, all OK; then 28 findings + 13 reconciliation tests pass against it |
| 18 | Idempotent | ✅ | `0007` applied twice, exit 0 both times |
| 19 | `positions_guard` untouched | ✅ | no change to `0002` |
| 20 | No unattended delete-and-reinsert of financial records | ✅ | nothing in this change deletes a `positions` row |
| 21 | RLS posture correct | ✅ **after RLS-1 fix** | §1 |

---

## 3. Race conditions — examined specifically

The brief asked for attention here. Each pair was traced through the actual SQL.

| Race | Outcome | Safe? |
|---|---|---|
| **detect ‖ detect** (two sweeps) | both take the non-recurrence branch; `detection_count` increments once or twice depending on `now()`; no state change | ✅ benign |
| **detect ‖ acknowledge** | detection's `else` branch does not touch `state`; acknowledge is guarded on `state = 'OPEN'` | ✅ |
| **acknowledge ‖ acknowledge** | one wins; the loser's UPDATE matches 0 rows → `ConcurrentTransitionError`. Tested with `Promise.allSettled`: exactly 1 fulfilled, 1 rejected, one owner recorded, not a mixture | ✅ |
| **resolve ‖ detect** | resolve expects `INVESTIGATING`; detection on INVESTIGATING only bumps counters | ✅ |
| **resolve ‖ reopen** | reopen only fires from RESOLVED/SUPPRESSED, so it is ordered after resolve by definition | ✅ |
| **suppress ‖ detect** (non-financial) | whichever lands first, the other is a valid transition (`OPEN→SUPPRESSED` or `SUPPRESSED→OPEN`); no invalid state is reachable | ✅ |
| **two concurrent reopens** | first sets OPEN and `reopen_count+1`; second is `OPEN→OPEN`, so the trigger's transition branch is skipped and the count is **not** double-incremented | ✅ correct, but **incidental** — see RES-1 |
| **failed transaction** | trigger-written audit row rolls back with the transition; tested — no orphan ledger row | ✅ |

---

## 4. Residual findings

### RES-1 · `record_finding` takes no row lock — MEDIUM

It performs `INSERT … ON CONFLICT DO NOTHING`, then `SELECT state`, then
`UPDATE`, as three statements with no `FOR UPDATE`. Two concurrent detections
can both read `RESOLVED` and both attempt a reopen.

The outcome is currently benign — the second reopen is an `OPEN → OPEN`
no-op, so `reopen_count` is not double-incremented — but **that correctness is
incidental to the trigger skipping same-state transitions, not intentional**.
A future change that made `OPEN → OPEN` meaningful would silently break it.

**Fix:** `SELECT … FOR UPDATE` on the existing row before branching.
**Not applied** — it is a behavioural change to the detection hot path and
belongs with the runner work (O-2a), where it can be load-tested.

### RES-2 · "Authorised" means "a name was supplied" — HIGH

`resolve(key, evidence, authorizer)` and `suppress(key, …, authorizer)` take
the authoriser as a **string**. Nothing verifies that the string names a real
person, that they are permitted to authorise, or that they are not the same
person who raised the finding.

So the control is an **audit record, not an authorisation check**. A compromised
reconciler process could resolve any non-D4 finding by passing a plausible
name.

Real authorization needs an operator identity model and the reconciler
credential, **neither of which exists** (O-2g). Until then this is correctly
described as *attributable*, not *authorised*, and the documentation should not
claim more. **This is the weakest part of S1-3 and the main reason it is not
`CLOSED`.**

### RES-3 · The audit trail records transitions, not reads or attempts — MEDIUM

`audit_log` gets a row per successful state change. It does **not** record:

- failed transition attempts (an operator repeatedly trying to suppress a
  financial finding leaves no trace);
- who read the findings table;
- the `investigation_notes` content at the time of resolution — only the final
  value is in the row, and it is mutable on later updates.

For a financial control, "somebody tried to silence this nine times" is
information worth having.

### RES-4 · One escalation deadline, never re-armed, never marked — HIGH

`escalation_due_at` is set at detection and **never updated** by
acknowledge/investigate. The `findings_overdue` view includes `ACKNOWLEDGED`
and `INVESTIGATING`. So a finding that someone is actively working **stays
overdue forever**, and the `escalated_at` column exists but **is never
written**.

A pager reading this view would fire on every poll for a finding that is being
handled — which is **the exact alert-fatigue problem S1-3 was built to
prevent**, reappearing one level up.

**This is the most consequential residual finding.** The lifecycle fixed
duplicate *findings* but not duplicate *escalations*.

**Fix:** separate acknowledge-deadline from resolve-deadline; write
`escalated_at` when the pager fires and exclude already-escalated findings
until the next deadline. **Not applied** — it needs the pager integration
(O-2d) to be meaningful, and guessing the contract now would likely be wrong.

### RES-5 · DB tests run as superuser, so no RLS posture is tested — MEDIUM

The defect in §1 existed because every DB suite connects as `postgres`, a
superuser, which bypasses RLS. `findings-db.test.ts`, `reconcile-db.test.ts`
and `invariants.test.ts` all share this. The `runtime-role.test.ts` suite is
the exception: it opens a connection **as `phew_api_login`** and is the only
place RLS behaviour is genuinely exercised.

**Fix:** add a non-superuser probe connection to the DB suites, or extend
`runtime-role.test.ts` to cover the findings table once the reconciler
credential exists.

### RES-6 · `detail` is mutable and overwritten on every detection — LOW

`record_finding` sets `detail = p_detail` each time, so the **first** observed
divergence values are lost once it recurs with different numbers. For a vault
shortfall that grows, the original shortfall is not recoverable from the row.

**Fix:** keep `first_detail` immutable alongside a mutable `last_detail`.

---

## 5. Closure criteria for S1-3

| # | Criterion | Status |
|---|---|---|
| 1 | 5 states, transitions enforced in DB and app | ✅ |
| 2 | Financial findings un-suppressible | ✅ |
| 3 | Dedup, reopen, append-only, immutability | ✅ |
| 4 | Clean-DB reproducibility | ✅ |
| 5 | RLS posture correct and regression-gated | ✅ (after §1) |
| 6 | **RES-4 escalation re-arming** | ❌ |
| 7 | **RES-2 real authorization, not attribution** | ❌ blocked on O-2g |
| 8 | Executed on Linux CI | ❌ unverified (API rate limit) |
| 9 | Independent review by someone who did not write it | ❌ **this review is a self-review** |

**Criterion 9 is worth naming.** This review found a HIGH defect and five
residual findings in code I wrote hours earlier, which is evidence that
self-review has some value — and also evidence that it should not be the last
word. An external reviewer should repeat it.
