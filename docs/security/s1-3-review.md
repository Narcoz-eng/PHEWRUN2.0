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
| 15 | Escalation deadlines enforced | ✅ **fixed in `0008`** | see the RES-4 addendum below. An unresolved finding can no longer exist without a future deadline, and the deadline cannot be pushed past a 7-day horizon — both enforced by trigger |
| 16 | Stop-indexer rule intact | ✅ | `STOP_INDEXER_THRESHOLD = 10`, pinned by a test so a refactor cannot move it |
| 17 | **Clean-database reproducibility** | ✅ | `0000`–`0009` applied to a **fresh** database, all OK; then 28 findings + 26 escalation + 13 reconciliation tests pass against it |
| 18 | Idempotent | ✅ | `0007`, `0008` and `0009` each applied twice **in order**, exit 0 every time. `0009` a third time reports `0 trigger function(s) had PUBLIC EXECUTE`, i.e. a genuine no-op. **Known constraint, recorded rather than papered over:** re-applying `0007` *after* `0008` fails, because both define `findings_overdue` and `CREATE OR REPLACE VIEW` cannot change a column list. Making that not-error would make it silently destructive. In-order idempotency is the requirement and it holds |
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

> **ADDENDUM, 2026-12-02 — RESOLVED IN `0010`, pending review.**
>
> One clause: `SELECT state ... FOR UPDATE` on the read the branch depends on.
> Concurrent callers for the same `finding_key` now serialise and the second
> observes what the first committed; different findings do not contend,
> because the lock is per row.
>
> **Tested with two genuinely separate connections**, not two awaits on one
> — which would serialise anyway and prove nothing. A `RESOLVED` finding, two
> simultaneous `record_finding` calls: both succeed, and `reopen_count`
> advances by exactly **one**.
>
> **A second test asserts `FOR UPDATE` is in the function body**, and that is
> deliberate rather than lazy. The behavioural test *would still pass with the
> lock removed*, because `findings_guard` goes on skipping `OPEN → OPEN`. The
> entire point of RES-1 is that the correctness must stop being accidental, so
> only the lock's presence establishes it. CI asserts it too, from
> `pg_proc.prosrc`.
>
> `escalation-db.test.ts`, 2 tests, as `phew_reconciler`.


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

> **ADDENDUM, 2026-12-02 — PARTIALLY RESOLVED in `0010`. Still open.**
>
> **Denied transitions are now recordable, and the limitation is stated rather
> than hidden.** `record_denied_transition()` is an append-only SECURITY
> DEFINER sink, callable only by `phew_reconciler` and `phew_escalator`.
>
> **It cannot be fixed inside the database alone.** A denied transition
> raises, which aborts the transaction, which rolls back any audit row written
> in it. PL/pgSQL has no autonomous transactions; one would need `dblink` or
> `pg_background` — a new extension and an outbound connection from the
> database, which is more attack surface than this finding justifies. So the
> record comes from the **application's** error handler, in a new transaction,
> after the denial has rolled back.
>
> Two consequences, both recorded in the migration and in the function's own
> `COMMENT`:
>
> * a caller that crashes between the denial and the call records nothing. The
>   denial still happened and was still refused — **the control is intact, only
>   the trace is lost**;
> * the function cannot verify that the denial it is told about occurred, so a
>   role that can call it can record one that did not. It can only ever
>   APPEND.
>
> **Tested**, 4 tests: an operator's attempt to suppress a financial finding is
> refused and then recorded with the actor, the attempted state and
> `session_user` (not `current_user` — inside a definer function that is the
> owner, which tells a reader nothing); three repeated attempts produce three
> records, because *"somebody tried to silence this three times"* is the
> information the finding asked for; **no role can write `audit_log`
> directly**, so the sink did not become a hole; and recording denials did not
> give the escalator the power to author findings.
>
> **Still not recorded:** who *read* the findings table, and the
> `investigation_notes` content at the time of resolution. RES-3 therefore
> stays **open** at reduced scope.


`audit_log` gets a row per successful state change. It does **not** record:

- failed transition attempts (an operator repeatedly trying to suppress a
  financial finding leaves no trace);
- who read the findings table;
- the `investigation_notes` content at the time of resolution — only the final
  value is in the row, and it is mutable on later updates.

For a financial control, "somebody tried to silence this nine times" is
information worth having.

### RES-4 · One escalation deadline, never re-armed, never marked — HIGH

> **ADDENDUM, 2026-12-02 — RESOLVED IN `0008`, pending review.**
>
> The finding below stands as written; this is what was done about it.
>
> **The invariant, enforced by trigger rather than by application code:** an
> unresolved finding always has a future `next_escalation_at`, and that
> deadline can never be pushed beyond a bounded 7-day horizon. So "make the
> overdue list empty" cannot be achieved by nulling a timestamp or deferring
> to next year — both are refused with a message that says so. The only exit
> is a terminal state: `RESOLVED` with evidence, or `SUPPRESSED`, which a
> financial finding can never be.
>
> **Acknowledging buys time; it does not silence.** The deadline moves to the
> next rung with doubling back-off capped at 16×, `escalation_level` advances,
> and `escalation_count` is a monotonic lifetime total that acknowledgement
> cannot erase. Reopening resets the level — a recurrence is a new occurrence
> — but never the count. `findings_overdue` no longer treats a finding
> somebody is actively working as permanently overdue.
>
> **Leases, not reads.** `claim_escalations` uses `FOR UPDATE SKIP LOCKED`
> with a lease expiry, which gives three properties, each tested against a
> real database: concurrent workers get **disjoint** batches; a duplicate
> scheduler claims **nothing**, because everything due is leased; a crashed
> worker loses its lease on expiry and the row is **retried**. A live lease
> cannot be stolen, even by a direct `UPDATE` as the owner.
>
> **Executed:** 26 tests as `phew_reconciler` and `phew_escalator`, both
> `NOSUPERUSER` and `NOBYPASSRLS`. Measurements and the per-role access matrix
> are in [`role-access-matrix.md`](role-access-matrix.md).
>
> **Two further `0007` defects surfaced only because the suite runs as the
> real roles** — the same family as RLS-1, a control that worked only for an
> identity nothing in production uses:
>
> * `record_finding` predated `next_escalation_at`, so every newly created
>   finding had a NULL deadline: recorded, and never paged. **9 of 201**
>   unresolved findings were affected. Backfilled, with a `BEFORE INSERT` guard
>   making the class impossible and a CI assertion that the count is 0.
> * `findings_guard` wrote the transition to `audit_log` as SECURITY INVOKER,
>   so any non-superuser transition got `permission denied for table
>   audit_log` — **the lifecycle was unusable by the exact roles it was built
>   for.** Now SECURITY DEFINER, which is also the stronger posture: a role can
>   *cause* an audit row without holding `INSERT`, so it cannot forge entries.
>
> **And that fix introduced one of its own.** Making `findings_guard` SECURITY
> DEFINER left PostgreSQL's default `EXECUTE` grant to PUBLIC in place, because
> an `ALTER` revokes nothing. Severity LOW — the function returns `trigger`,
> which PostgreSQL refuses to call directly — but fixed in `0009`, because the
> protection was a property of the return type and not of anything the schema
> asserted. **Found by the preflight tool's SDF-02 check, by no test.** Details
> in [`finding-register.md`](finding-register.md).
>
> **RES-4 is `RESOLVED_PENDING_REVIEW`, not closed.** It is not closed by its
> own tests, and this document is still a self-review.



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

> **ADDENDUM, 2026-12-02 — RESOLVED, pending review.**
>
> The stated fix was "extend `runtime-role.test.ts` to cover the findings table
> once the reconciler credential exists". The credential now exists, and the
> coverage went further than the fix asked for:
>
> | | |
> |---|---|
> | `escalation-db.test.ts` | **34 tests** connecting as `phew_reconciler`, `phew_escalator` and `phew_api_login` — all `NOSUPERUSER`, all `NOBYPASSRLS`. The S1-3 lifecycle itself (record → acknowledge → investigate → resolve → reopen) is exercised by a real policy-governed role. |
> | [`role-access-matrix.md`](role-access-matrix.md) | every privilege measured per role per statement against a from-empty database, rather than read off a `GRANT` line |
> | `runtime-role.test.ts` | 13 tests, unchanged, as `phew_api_login` |
>
> **Two latent `0007` defects were found by exactly this change**, which is the
> argument for it: `record_finding` left `next_escalation_at` NULL so new
> findings could never page (9 of 201 affected), and `findings_guard` was
> SECURITY INVOKER so any non-superuser transition hit `permission denied for
> table audit_log` — the lifecycle was unusable by the roles it was built for.
> Neither was visible to a superuser.
>
> **`findings-db.test.ts` still connects as the owner**, and that is now a
> deliberate division rather than an oversight: it tests constraint and trigger
> *semantics*, where RLS is noise, while `escalation-db.test.ts` tests the
> *posture*. The posture is no longer untested, which is what the finding said.


The defect in §1 existed because every DB suite connects as `postgres`, a
superuser, which bypasses RLS. `findings-db.test.ts`, `reconcile-db.test.ts`
and `invariants.test.ts` all share this. The `runtime-role.test.ts` suite is
the exception: it opens a connection **as `phew_api_login`** and is the only
place RLS behaviour is genuinely exercised.

**Fix:** add a non-superuser probe connection to the DB suites, or extend
`runtime-role.test.ts` to cover the findings table once the reconciler
credential exists.

### RES-6 · `detail` is mutable and overwritten on every detection — LOW

> **ADDENDUM, 2026-12-02 — RESOLVED IN `0010`, pending review.**
>
> `first_detail` is written once by `record_finding` and made immutable by
> trigger: settable `NULL → value` exactly once, never `value → other value`
> and never `value → NULL`. `detail` keeps its meaning as the latest
> observation.
>
> **Tested**, 2 tests: a shortfall of 400 that grows to 490 leaves
> `detail.shortfall = 490` and `first_detail.shortfall = 400`; and the
> reconciler — the role that owns these rows — is refused when it tries to
> rewrite *or* erase `first_detail`.
>
> **Backfill was deliberately partial.** Rows with `detection_count <= 1` got
> `first_detail = detail`, because for those the current detail *is* the first.
> Rows that had already recurred keep `first_detail = NULL`, because the
> original is gone and cannot be invented — and the NULL is itself the honest
> record of that. The column comment says so.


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
| 6 | **RES-4 escalation re-arming** | ✅ **done in `0008`**, `RESOLVED_PENDING_REVIEW` — see the addendum |
| 7 | **RES-2 real authorization, not attribution** | ❌ blocked on O-2g |
| 8 | Executed on Linux CI | 🟡 **partly.** The S1-3 findings suite is green at `bd76d27` (run #14, 46716520422) and `47991b7` (run #15). The **RES-4 escalation suite has never run on Linux**: run #16 failed in `database` and `audit`, run #17 failed at startup. Both diagnosed and fixed; neither re-verified at the time of writing. [`test-inventory.md`](test-inventory.md) §5.1-5.2 |
| 9 | Independent review by someone who did not write it | ❌ **this review is a self-review** |

**Criterion 9 is worth naming.** This review found a HIGH defect and five
residual findings in code I wrote hours earlier, which is evidence that
self-review has some value — and also evidence that it should not be the last
word. An external reviewer should repeat it.

**What has happened since strengthens the point rather than weakening it.**
Fixing RES-4 surfaced two more `0007` defects, and the RES-4 fix introduced
SDF-02, which **no test in this suite could see** and which only a catalog
assertion in a separate tool caught. Three defects in this area have now been
found by something other than its 54 tests:

| Defect | Found by | Why the tests could not see it |
|---|---|---|
| RLS-1 — `FORCE ROW LEVEL SECURITY` returned zero rows to the table's own owner, silently | self-review | all 28 tests connected as the superuser owner, for whom RLS is not enforced |
| `record_finding` left `next_escalation_at` NULL | running the new suite **as the real roles** | the lifecycle tests never asked whether a new finding was claimable |
| SDF-02 — definer function executable by PUBLIC | the **preflight tool's** catalog check | the lifecycle behaves identically either way |

The common shape: each was a property of an **identity or a catalog**, not of
a behaviour, and behavioural tests are blind to those by construction. That is
an argument for keeping the non-behavioural assertions — the preflight checks,
the migration verification blocks, the catalog tests — as first-class evidence
rather than folding them into a test count, which is why
[`test-inventory.md`](test-inventory.md) keeps four separate categories.

### Residual findings still open

| ID | Status |
|---|---|
| ID | Status | Evidence |
|---|---|---|
| **RES-1** — `record_finding` takes no row lock | **`RESOLVED_PENDING_REVIEW`** | `0010` adds `FOR UPDATE`; 2 tests, one behavioural with two separate connections, one asserting the lock is in the function body because the behavioural test cannot distinguish correct from accidentally-correct |
| **RES-2** — authorisation is attribution, not authorisation | **OPEN**, **blocked on O-2g** | **untouched, deliberately.** The lifecycle records *who* acted; it does not verify they were *entitled* to. No fix is attempted, because a fix that looked like authorisation without being it would be worse than the open finding |
| **RES-3** — the audit trail records transitions, not attempts | **OPEN**, scope reduced | denied transitions are now recordable (4 tests); who *read* the table, and notes-at-resolution, are still not recorded. Cannot be fully fixed in-database: a denial aborts its own transaction and PostgreSQL has no autonomous transactions |
| **RES-4** — escalation deadline never re-armed | **`RESOLVED_PENDING_REVIEW`** | `0008`; 26 tests as real non-superuser roles |
| **RES-5** — DB tests run as superuser, so no RLS posture is tested | **`RESOLVED_PENDING_REVIEW`** | 34 tests across three real `NOSUPERUSER`/`NOBYPASSRLS` roles, plus the measured role-access matrix. Two latent `0007` defects were found by this change alone |
| **RES-6** — `detail` overwritten on every detection | **`RESOLVED_PENDING_REVIEW`** | `0010` adds immutable `first_detail`; 2 tests |

**Four of six resolved pending review, one open at reduced scope, one
untouched and blocked.** None is `CLOSED`: every one of them was fixed by the
same person who found it, and this document is still a self-review.
