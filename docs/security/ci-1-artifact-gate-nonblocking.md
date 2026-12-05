# CI-1 — The artifact integrity gate does not fail CI

**Found 2026-12-05** while reviewing why run #19's `validator` job progressed
past a step that must fail. **Not fixed:** `.github/workflows/verify.yml` is
artifact-affecting configuration and the owner direction forbids changing it
while run #19 is in flight.

| | |
|---|---|
| **Severity** | 🟠 **HIGH as a control failure**, no runtime impact |
| **Status** | `OPEN` |
| **Component** | `.github/workflows/verify.yml:833` |
| **Class** | exit code discarded by a pipe |

---

## 1. The defect

```yaml
      - name: hash the deployable artifact and check it against the baseline
        run: |
          sha256sum target/deploy/phew_lock.so | tee -a artifacts/versions.txt
          bash scripts/check-artifact.sh 2>&1 | tee artifacts/artifact-gate.log
```

GitHub Actions runs `run:` blocks with `bash -e {0}` — `set -e`, but **not**
`set -o pipefail`. In a pipeline, the shell's status is the status of the
**last** command, which is `tee`, and `tee` succeeds.

So `check-artifact.sh` can exit 1, print `ARTIFACT INTEGRITY FAILED`, and the
step still passes.

### 1.1 Measured, not assumed

```
$ bash -e -c 'bash gate_demo.sh 2>&1 | tee gate.log'
ARTIFACT INTEGRITY FAILED
exit status WITH pipe to tee : 0          <-- the step passes

$ bash -e -c 'set -o pipefail; bash gate_demo.sh 2>&1 | tee gate.log'
exit status WITH pipefail     : 1          <-- the step fails, correctly

$ bash -e -c 'bash gate_demo.sh'
exit status with NO pipe      : 1
```

### 1.2 Confirmed in the live run

Run #19 on `20c1f61` builds a program whose source declares
`C1Hcck3u7xMnLQKCWBEbdURZPA6ivJXfYPw8a176Esuk`, while
`docs/security/artifact-baseline.json` still records the **pre-migration**
baseline `ad9ffb02982d07d5c108e4dd2e5aebd3959c4b36699ff7023f15c7a87bdaef1f`.
`check-artifact.sh` therefore **must** fail — it does so locally, every time.

In run #19 the `validator` job proceeded from that step to
`start solana-test-validator` and on to the RPC harness. The gate's verdict was
written to `artifacts/artifact-gate.log` and discarded.

### 1.3 It is the only one

```
$ grep -c "set -o pipefail" .github/workflows/verify.yml
12
$ grep -n "check-.*\.sh.*| tee\|\.py.*| tee" .github/workflows/verify.yml
833:          bash scripts/check-artifact.sh 2>&1 | tee artifacts/artifact-gate.log
```

Twelve steps set `pipefail` explicitly. Exactly one pipes a security gate to
`tee` without it. There is no `defaults: run: shell:` block that would supply
it globally. That pattern — eleven careful steps and one that forgot — is what
makes this an oversight rather than a deliberate non-blocking choice.

---

## 2. Why this matters more than it looks

The artifact gate exists for one reason, recorded at the top of
`check-artifact.sh`: a **test-only** `litesvm` dev-dependency once silently
changed the deployable binary's SHA-256, and `cargo build-sbf` reported
nothing. The gate's whole purpose is to make an unreviewed change to the
custody program's bytes **fail loudly**.

A gate whose verdict is thrown away does not do that. It produces a log file
nobody reads and a green check everybody does.

**The honest shape of the risk:** today the gate is *supposed* to fail, because
`ec991eb9…` is deliberately unapproved. So CI being green right now is not
hiding a problem — it is hiding the absence of an approval, which is a problem
the owner already knows about. The danger is the general case: after
`ec991eb9…` is approved, an unrelated change that alters the artifact would
also pass CI silently, which is precisely the scenario the gate was written
for.

### 2.1 This is the fourth of its kind

The register already records three gates defeated by a mechanism rather than a
logic error:

| # | Mechanism | Effect |
|---|---|---|
| 1 | ANSI colour codes | suite-accounting grep reported 8 passing LiteSVM binaries as "did not run" |
| 2 | CRLF line endings | `check-sbf.sh` reported reachable overflows as dead-stripped — a **false pass** |
| 3 | `yaml.safe_load` accepting duplicate keys | workflow startup failure: 0 jobs, 0 checks, no annotation |
| **4** | **a pipe discarding an exit code** | **the artifact gate cannot fail CI** |

Numbers 2 and 4 are the same failure mode: a security check that reports
correctly and is believed to have passed. The repository's own note on number 3
says *"third time a formatting-class problem defeated a gate."* This is the
fourth, and the pattern is now strong enough to deserve a structural answer
rather than another one-line fix.

---

## 3. Proposed fix

### 3.1 The immediate correction

```diff
       - name: hash the deployable artifact and check it against the baseline
         run: |
+          set -o pipefail
           sha256sum target/deploy/phew_lock.so | tee -a artifacts/versions.txt
           bash scripts/check-artifact.sh 2>&1 | tee artifacts/artifact-gate.log
```

### 3.2 The structural answer, which is the one that matters

Add to the top of the workflow:

```yaml
defaults:
  run:
    shell: bash -eo pipefail {0}
```

This makes `pipefail` the default for **every** `run:` step in all six jobs, so
the next `| tee` cannot reintroduce the bug. The twelve existing
`set -o pipefail` lines become redundant but harmless.

**One caution, stated because it is a real risk and not hypothetical.** Turning
on `pipefail` globally can make steps fail that currently pass by accident —
for example any pipeline ending in `head`, which exits on SIGPIPE once it has
its lines. A global change must be made deliberately and the whole run watched,
not merged on the assumption it is a no-op.

Steps that genuinely want to tolerate failure should say so explicitly with
`|| true`, which this workflow already does at line 827
(`cargo build-sbf --version | tee -a … || true`) — the right pattern, already
in use in the same job.

### 3.3 Required regression test

`scripts/check-workflow.py` should refuse the pattern. It already rejects
duplicate keys — the defect that caused run #17's startup failure — so it is
the established home for workflow-shape assertions:

* Fail if any `run:` block pipes `scripts/*.sh` or `scripts/*.py` into another
  command without `set -o pipefail` in the same block, unless a global
  `defaults.run.shell` supplies it.
* Fail if `defaults.run.shell` is present but omits `pipefail`.

Without this, the fix in §3.1 or §3.2 can regress exactly as silently as the
defect arrived.

---

## 4. What this does NOT change

* **No artifact, no source, no dependency** is affected. This is a CI
  configuration defect.
* **It does not invalidate run #19's test results.** The individual gates
  (`program` job: identity gate, identity regression suite, SBF stack gate)
  report their own exit codes without pipes and genuinely passed. What was
  discarded is the artifact-baseline comparison, whose expected answer — FAIL,
  because the artifact is unapproved — is already known and documented.
* **It does not mean `ec991eb9…` is approved.** It means CI never asked.

---

## 5. Remediation applied, 2026-12-05

Run #19 completed (all six jobs green) before anything here was touched.

### 5.1 The fail-closed default

```yaml
defaults:
  run:
    shell: bash --noprofile --norc -eo pipefail {0}
```

Workflow-level, so all six jobs inherit it. Verified beforehand that **no step
or job overrides `shell:`** — `grep -n "shell:" verify.yml` returned nothing —
so there is no step the default fails to reach. The 16 `uses:` steps are
actions, not shells, and are unaffected.

**A detail worth recording:** writing `shell: bash` would also have fixed this,
because Actions expands an explicit `shell: bash` to
`bash --noprofile --norc -eo pipefail {0}`. The unsafe form is the one you get
by **not specifying a shell at all**. The bug was an omission, not a wrong
value. The full command line is spelled out anyway so the guarantee is visible
rather than inherited from a default that could change.

### 5.2 Ten steps had their tolerance made explicit — the part that makes §5.1 safe

A global `pipefail` is not a no-op, and assuming it is would have been the
mistake. Ten `run:` steps **relied** on the exit code being discarded:

| Steps | Pattern | Why they tolerate failure |
|---|---|---|
| 7 × `npm test` / `npm run test:*` piped to `tee` | `npm … 2>&1 \| tee /tmp/x.log` | each is followed by a parsed-count assertion that emits a precise `::error::` annotation and sets the exit code |
| 2 × `psql … -f …_test.sql` piped to `tee` | `ON_ERROR_STOP=1` makes psql exit nonzero on a SQL error | the real gate is the following `grep -c PASS` threshold |
| 1 × the aftermath count query | four `SELECT count(*)` into `tee` | the step parses the output afterwards |

Under `pipefail` every one of those would have aborted **at the pipe**, before
its assertion ran — still red, but with a raw shell failure instead of the
designed annotation. So each now carries an explicit `|| true`.

That preserves today's behaviour exactly **and states an intent that was
previously accidental**: these steps tolerate the command's exit code because
they assert on its output instead. Previously that only worked because
`pipefail` happened to be off.

**Net behavioural change: exactly one step** — the artifact gate, which is the
defect.

#### 5.2a One step deliberately left to gain fail-fast

`cargo build --tests --locked 2>&1 | tee …/harness-build.log` (validator step
12) has **no** `|| true`. If the harness cannot build, failing at the build is
better than failing at the scenario run that needs its binary. Declared here
rather than hidden, because it is a behaviour change beyond the defect — a
small, safe one, and the only one.

### 5.3 Structural regression test

`scripts/check-workflow.py` gained `check_fail_closed()`. It **parses the
YAML**; it does not grep for the word `pipefail`, because the property that
matters is the *effective* shell of each step — step override > job defaults >
workflow defaults.

It asserts:

1. a workflow-level `defaults.run.shell` exists and is fail-closed;
2. no job overrides it with something weaker;
3. no step overrides it with something weaker;
4. no step pipes a **critical gate** into another command under a
   non-fail-closed shell;
5. no critical gate is neutered with `|| true`.

`_shell_is_fail_closed()` accepts the bare word `bash` (Actions' expansion
includes both flags), requires both `-e` and `pipefail` in any custom command
line — handling folded clusters such as `-eo` and `-euo` — and rejects `sh`
outright, which has no `pipefail`.

Duplicate-key detection and every pre-existing check are preserved.

### 5.4 Behavioural regression test

`scripts/test-ci-fail-closed.py` — **17 checks, 17 passed.**

The behavioural half runs real shells and asserts real exit codes, reading the
shell command line **out of the workflow** so the test cannot drift from what
CI uses:

```
ok  the workflow declares defaults.run.shell     …bash.EXE --noprofile --norc -eo pipefail
ok  a failing gate exits nonzero on its own                       exit 1
ok  tee itself succeeds                                           exit 0
ok  failing gate | tee STILL fails under the declared shell       exit 1
ok  the gate's output still reaches the log                       tee is not bypassed
ok  passing gate | tee still succeeds                             exit 0
ok  the UNSAFE shell (bash -e) would have passed it               exit 0 - this is CI-1
```

The last line is the defect, reproduced on purpose: **it is what makes this
suite fail if `pipefail` is ever removed.** A suite that only tested the fixed
form would pass just as happily against the broken workflow.

The structural half injects **nine** separate defects into a copy of the real
workflow and asserts `check-workflow.py` rejects each, plus a positive control
on the unmodified file. All in temp directories; the working tree is never
modified.

Uses a **controlled fixture** throughout. The real artifact gate is never made
to fail on purpose.

#### 5.4a The suite caught a defect in itself

The first run was 13/17, with four behavioural failures including the
nonsensical *"tee itself succeeds — exit 1"*. Cause: on Windows,
`subprocess` uses `CreateProcess`, which searches `System32` **before** `PATH`,
and `System32\bash.exe` is the **WSL launcher**. With no WSL distribution
installed it printed *"Windows Subsystem for Linux has no installed
distributions"* as UTF-16 and exited 1. Every probe was failing for a reason
that had nothing to do with `pipefail`.

Fixed by resolving `shutil.which("bash")` and passing the absolute path.

Worth recording for the same reason as the other four entries in this family:
it is a **fifth** case of a mechanism, not a logic error, producing a wrong
answer from a correct-looking check — and this time in the very test written to
catch the fourth.

### 5.5 CI wiring

A new step in the `audit` job, immediately after the workflow validator:

```yaml
      - name: CI-1 regression suite (a failed gate must fail its step)
        run: python3 scripts/test-ci-fail-closed.py
```

`scripts/test-ci-fail-closed.py` was added to the tracked-security-tooling
guard, so a future `.gitignore` rule cannot silently remove it. The workflow is
now **6 jobs, 87 steps**, no duplicate keys.

---

## 6. Status against the acceptance criteria

The owner set five conditions. Four are met locally; the fifth needs a push.

| # | Criterion | Status |
|---|---|---|
| 1 | structural workflow validation passes | ✅ `check-workflow.py` OK, 6 jobs / 87 steps |
| 2 | behavioural regression test passes | ✅ 17/17 |
| 3 | **a real Actions run executes the corrected workflow** | ❌ **requires a push — not authorized** |
| 4 | a deliberately failing fixture proves propagation | ✅ §5.4, controlled fixture |
| 5 | no critical gate can report success when its check fails | ✅ asserted structurally for 7 named gates |

**CI-1 is therefore `IMPLEMENTED` and locally `TESTED`, not accepted.**
Criterion 3 cannot be satisfied from this machine, and the owner's standing
instruction is no further push without authorization.

Note also what the next CI run will do: with the fix in place, the artifact
integrity gate **will fail** the `validator` job, because `ec991eb9…` is
deliberately unapproved. **That is the fix working.** It is the expected and
correct outcome, and it should not be mistaken for a broken workflow — the same
situation the identity gate was in before F-10 was resolved.

Commit: recorded in the final report. CI run proving remediation: **pending
authorization.**
