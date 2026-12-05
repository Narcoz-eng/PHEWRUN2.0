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

## 5. Status

`OPEN`. Diagnosed, measured and proposed; **not fixed**, because the fix
touches `.github/workflows/verify.yml` while run #19 is still validating
`ec991eb9…`. Applying it mid-run would change the workflow under a run already
in progress and would require authorization and a push.

**Recommended:** apply §3.1, §3.2 and §3.3 together in the same commit as the
F-15/F-17 batch, after run #19's evidence is in hand.
