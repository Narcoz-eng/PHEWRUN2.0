# CI-2 — A defective test build became the deployable artifact

| | |
|---|---|
| **Severity** | 🔴 **HIGH** — the pipeline published a binary built from deliberately broken source |
| **Status** | `IMPLEMENTED`, locally `TESTED`, **not CI-tested** |
| **Found** | 2026-12-05, in CI run #20 |
| **Introduced by** | `7ed8d3274b03beb3f2b0f7dafed887792d0f7182` (validator isolation) |
| **Component** | `.github/workflows/verify.yml`, `program` job |
| **Class** | artifact provenance; restored source mistaken for restored output |

---

## 1. What happened

Run #20's `program` job succeeded and published `deployable-artifact`. Both
consuming jobs downloaded it, **verified its SHA-256, and the check passed.**
Then `program-runtime` failed:

```
expected >=108 passing tests, got 2
19 test(s) failed
test binary 'lifecycle'   did not run at all
test binary 'protocol'    did not run at all
test binary 'smoke'       did not run at all
test binary 'token2022'   did not run at all
test binary 'concurrent'  did not run at all
test binary 'transferfee' did not run at all
test binary 'freeze'      did not run at all
test binary 'coreplugins' did not run at all
```

The binary under test was built from **deliberately defective source.**

## 2. The chain, read from the sources

1. `SBF stack gate (negative — must FAIL)` un-boxes six accounts in
   `CreateTokenLock`, reintroducing the stack overflow that boxing fixed.
2. It then runs `scripts/check-sbf.sh`, which **at line 41 runs
   `cargo build-sbf`** as part of its own operation — overwriting
   `target/deploy/phew_lock.so` with a build of the defective source.
3. The step restores the **source**: `cp /tmp/lib.rs.orig …`. Nothing restores
   the artifact.
4. The next step asserted `git diff --exit-code programs/phew-lock/src/lib.rs`
   — which passed, because the source *was* restored.
5. `record and publish` then ran `cp target/deploy/phew_lock.so dist/…` and
   hashed **that**.

`create_token_lock` is used by nearly every LiteSVM test, which is exactly the
19-of-21 pattern, with cargo stopping after the first failing binary and eight
never running.

### 2.1 Why the integrity check did not catch it

**It was never asked the right question.** `dist/phew_lock.so.sha256` is
computed *from* `dist/phew_lock.so`, so comparing them is circular: it proves
the file was not corrupted in transit, which it wasn't. Both consumers
verified the contaminated binary correctly.

That is the lesson worth keeping: **a checksum proves file identity, not source
provenance.** The gate worked perfectly on the wrong object.

### 2.2 What was ruled out, by measurement

* **Mainnet dump drift.** My 2026-11-29 local dumps and run #19's 2026-12-05
  dumps are **byte-identical** across all four programs (`51d41542…`,
  `8190d3f7…`, `15a2e615…`, `6804554e…`). The live-dump hazard is real but was
  not this failure.
* **A protocol regression.** `git diff a7e7f11..HEAD -- programs/` is empty,
  and the LiteSVM suite passes **108/108** locally against `ec991eb9…`.

---

## 3. The fix

### 3.1 The negative test runs in an isolated git worktree

```bash
NEG="$RUNNER_TEMP/neg-sbf"
git worktree add --detach "$NEG" HEAD
python3 scripts/ci2-negative-fixture.py "$NEG"
if ( cd "$NEG" && bash scripts/check-sbf.sh ); then …fail… fi
```

`git worktree add` gives a second checkout of the same commit with its own
directory and therefore its own `target/`. `check-sbf.sh` resolves every path
relative to cwd, so **it needs no modification** and cannot reach the
production artifact.

The production source is never modified, so there is **nothing to restore** —
which removes the failure mode rather than guarding it.

`scripts/ci2-negative-fixture.py` refuses to write to the current working
directory, the repository root, or anything outside the worktree it is given,
and refuses a partial match: a fixture that silently stopped matching would
make the negative test "correctly reject" a defect it never introduced.

### 3.2 The fingerprint, taken once at a known-good moment

Immediately after the production build, before any gate runs:

```
provenance/production.sha256   provenance/production.size   provenance/production.commit
```

### 3.3 The provenance gate, fail-closed

Before publication, it asserts:

| # | Assertion |
|---|---|
| a | the artifact's **re-computed** hash equals the fingerprint |
| b | its size is unchanged |
| c | `HEAD` did not move during the job |
| d | the built commit **is** `$GITHUB_SHA` |
| e | `git diff --exit-code -- programs/ Anchor.toml Cargo.lock` is clean |
| f | the artifact is **not** the negative build's hash |
| g | it declares the approved identity (`check-program-identity.py`) |

Every assertion exits non-zero. No `|| true` anywhere in it.

**§3.1 removes the known contamination route; §3.3 catches the ones nobody
thought of.** That is the division of labour, and §3.3 is the part that
matters — it would have caught run #20 without anyone having diagnosed it.

### 3.4 What is published

The negative step's isolation is *proved*, not assumed: if the worktree
produced a binary, its hash is recorded and asserted **different** from
production. If it were the same, the fixture did not take effect and the job
fails.

Provenance files are copied **into `dist/provenance/`** rather than added as a
second `path:` entry — a multi-line `path:` makes `upload-artifact` use the
least common ancestor as the artifact root, which would turn
`dist/phew_lock.so` into `dist/dist/phew_lock.so` for every consumer.

---

## 4. Regression tests — `scripts/test-artifact-provenance.py`, **18/18**

Three halves, because each catches what the others cannot.

**Structural (19 cases + positive control).** Injects one defect at a time
into a copy of the real workflow and asserts `check-workflow.py` rejects each:
a negative test writing to the production target dir; no worktree at all; a
missing fingerprint; a gate that stops re-computing the hash; a gate that stops
comparing against `$GITHUB_SHA`; a step inserted between the gate and
publication; a step inserted between build and fingerprint; `|| true` on the
gate; the clean-tree assertion dropped; publication without the fingerprint;
and CI-1's fail-closed shell weakened.

**Behavioural (3).** Replaces the binary after its fingerprint in a real
directory and runs the gate's actual comparison in a real shell — caught,
exit 1. An untouched artifact verifies, exit 0. Two separate target
directories cannot collide.

**Fixture (3).** The fixture's own 10 self-checks; its refusal to modify the
repository root; and `git status --porcelain programs/` empty after the suite.

### 4.0 Build isolation is STATED, not inferred (added after review)

The first version relied on working-directory isolation alone. That is not
proof of build isolation, and the review was right to reject it.

Measured: there is no `.cargo/config.toml` in the repository, no `target-dir`
in any tracked file, and the workflow never sets `CARGO_TARGET_DIR` - so cwd
isolation worked. **It worked because of the absence of a setting**, and
relying on something not being configured is the same class of assumption that
produced CI-2.

Now explicit:

```bash
export CARGO_TARGET_DIR=$NEG/target
PROD_TARGET=$(cd target && pwd -P)
NEG_TARGET=$(cd $CARGO_TARGET_DIR && pwd -P)
[ $NEG_TARGET != $PROD_TARGET ] || exit 1
case $NEG_TARGET in $PROD_TARGET/*) exit 1 ;; esac
```

`pwd -P` resolves symlinks, so a link back into the production target is
caught too. Worktree creation failure is handled explicitly rather than left
to `set -e`, because a missing worktree would make the gate run in the
production workspace - the exact defect this step exists to prevent.

### 4.05 Containment is rejected in BOTH directions (added after the second review)

The first corrected version checked that the negative target was not
identical to, and not inside, the production target. **It did not check the
reverse** — a production target nested inside the negative target. Added,
with non-empty guards on both resolved paths, because an empty value makes
every comparison vacuously true.

All three relationships are now rejected:

| # | Relationship | Rejected by |
|---|---|---|
| 1 | identical | `[ "$NEG_TARGET" != "$PROD_TARGET" ]` |
| 2 | negative inside production | `case "$NEG_TARGET" in "$PROD_TARGET"/*)` |
| 3 | production inside negative | `case "$PROD_TARGET" in "$NEG_TARGET"/*)` |

The comparison is boundary-safe by construction: the trailing `/` in
`"$PROD_TARGET"/*` means `/x/target-negative` does **not** match
`/x/target/*`, which a naive prefix test would wrongly flag as nested.
Measured in the suite, not asserted.

#### `CARGO_TARGET_DIR` is a real control — measured, not reasoned

A throwaway crate with `.cargo/config.toml` setting
`build.target-dir` built into that directory. With `CARGO_TARGET_DIR`
also set, it built into the environment's directory instead. **Env wins over
config**, so the export protects against a repository cargo config — which
was the specific concern raised in review. Cargo's documented precedence
says so; this measures it.

#### Symlink case: NOT VERIFIED LOCALLY

This host cannot create symlinks without elevation — the same privilege that
blocks `solana-test-validator` (OS error 1314). `pwd -P`
resolves symlinks, so the logic is unchanged, but **the assertion is
unverified here** and first executes on Linux in CI. The suite reports it as
untested rather than passing it.

### 4.1 The suite found seven defects, six of them in my own checks

1. **A structural check that its negative test could not break.** The
   `$GITHUB_SHA` check looked for the string anywhere in the step — and the
   error message *inside* the comparison mentions it, so deleting the
   comparison left the check satisfied. Now it requires `= "$GITHUB_SHA" ]`.
2. **The same mistake again** on the publish fingerprint: the step also
   *copies* `provenance/production.sha256`, which satisfied a substring check
   after the manifest line was replaced with a literal.
3. **A third instance of the same pattern, twice over.** The
   `CARGO_TARGET_DIR` and `pwd -P` checks added after review were satisfied by
   an `echo`, a `mkdir` and a subshell `cd` that mention the same
   identifiers, so deleting the `export` and the comparison left both checks
   green. Now they match the load-bearing forms,
   `export CARGO_TARGET_DIR=$NEG/target` and
   `PROD_TARGET=$(cd target && pwd -P)`.

   **The lesson, stated because I made this mistake three times:** a
   structural check on shell text must match the assignment or comparison that
   carries the behaviour, never the identifier - which also appears in echoes,
   mkdirs and comments.

4. **The suite's own hash computation.** Given a native Windows path, Git's
   `sha256sum` prefixes its output with a **literal backslash** — GNU
   coreutils' escaping convention for filenames containing backslashes — so
   the expected hash was `\5497bd0e…` and could never match. Now computed with
   `hashlib`.

Defect 4 is the sixth member of a family already in the register: ANSI colour
codes, CRLF, `yaml.safe_load`, a pipe discarding an exit code, and WSL's
`bash.exe` shadowing Git Bash. **A tool's output format quietly invalidating a
comparison.** Worth stating plainly: two of my three structural checks were
decoration until their own negative tests ran.

---

## 4.9 Run #21 — executed on Linux, and the evidence gap it exposed

Run #21 (`47561481314`, head `e2a30f4cae616761c293a3c3f49a3a2a35217eb0`)
ran the CI-2 architecture on ubuntu-latest for the first time.

| Job | Run #20 | Run #21 |
|---|---|---|
| `program` | success | **success** — 13 steps, including the fingerprint, the negative test in its worktree, and the provenance gate |
| **`program-runtime`** | **FAILURE** — 2 passed, 19 failed, 8 binaries never ran | **success** |
| `audit` | success | **success** — CI-1, CI-2 provenance and CI-2 runtime isolation all executed |
| `artifact-approval` | FAILURE | **FAILURE** — fail-closed, by design |
| `validator` | FAILURE | **FAILURE** — step 10, D2, unchanged |

**The contamination is gone.** Run #20's `program-runtime` tested a binary
built from deliberately defective source and failed 19 of 21 tests in its
first binary. Run #21's downloaded the published artifact, verified its
SHA-256, and passed.

### 4.9a What run #21 could not prove, and why

Every control executed and the per-case results were **unreadable**. The
Actions logs API returns **403** and artifact downloads **401** without
credentials, so the strongest available claim was “the step exited 0”.
That is not per-case evidence, and five results had to be reported
**INCONCLUSIVE**: the POSIX symlink cases, the production artifact hash,
the published artifact identity, the approval gate's actual reason, and
`program-runtime`'s test counts.

Classification: **missing evidence**, not a defect in the controls.

### 4.9b The fix: annotations, which are publicly readable

Run #20's decisive evidence — *expected >=108 passing tests, got 2* and
the eight test binaries that never ran — came from
`GET /check-runs/{id}/annotations`, **with no credentials**. So every
finding that matters now goes into an annotation as well as the log.

`scripts/ci_annotate.py` emits one consolidated annotation per caller
(GitHub caps them at 10 per level per step), percent-encodes newlines as
`%0A` — without which Actions truncates at the first newline — and
prints a plain block outside Actions so it is never a silent no-op.

| Evidence | Annotation |
|---|---|
| CI-1 suite | per-case results + the shell under test |
| CI-2 provenance suite | per-case results, 33 checks |
| CI-2 runtime isolation | per-case results **and the aliasing mechanism** |
| production fingerprint | sha256, size, commit, `$GITHUB_SHA` |
| published artifact | the toolchain manifest |
| REPRO-1 | the embedded path counts |
| approval gate | the **failing assertion**, at `error` level |
| runtime job | artifact under test + test counts + binaries that ran |
| validator step 10 | `solana program show`'s actual output |

**No verdict, exit code or control changed.** Each added `set +e` reads
the code back from `PIPESTATUS` and re-raises it, so the approval gate and
the validator step remain fail-closed. **D2 is not fixed** —
`solana program show` is untouched and still fails the step; only its
output became readable.

### 4.9c The channel is itself a control, so it has a test

`scripts/test-ci-evidence-channel.py` — **20 checks**. It runs each suite
with `GITHUB_ACTIONS=true` and asserts the annotation appears exactly
once, at the right level, **on one line** with encoded newlines, carrying
per-check results and the commit; that the annotator's own contract holds;
and that **no workflow command is emitted outside Actions**.

Deleting an `annotate(...)` call would otherwise return the project to
“exited 0, trust me” — silently.

### 4.9d A fifth instance of the same defect class, caused by my own comment

The CI-1 rule for `set +e` read:

```python
if "set +e" in run and not ("PIPESTATUS" in run or "$?" in run):
```

The comment I added to the artifact-approval step says *“…read from
PIPESTATUS and re-raised below…”*. So when the CI-1 suite mutated the real
`rc=${PIPESTATUS[0]}` assignment to `rc=0`, the word still appeared —
**in prose** — and the check stayed satisfied.

The suite caught it: a case that had been passing began to fail, for the
right reason. Fixed by stripping comments before inspecting the code, and
by requiring the inspection **form** (`PIPESTATUS[` or `$?`) rather
than a bare identifier prose can contain.

**Fifth time a check in this project was satisfied by text that does not
execute**, after `$GITHUB_SHA` in an error message, the fingerprint in a
`cp`, bare identifiers in an `echo`/`mkdir`, and a `case`
pattern without its subject. The rule now reads: **match the construct
that carries the behaviour, never the identifier.**

---
## 5. Local validation

| Check | Result |
|---|---|
| `check-workflow.py` | **OK** — 7 jobs, 98 steps, no duplicate keys |
| CI-2 provenance suite | **33 / 33** |
| CI-1 fail-closed suite | **19 / 19** |
| identity gate + regression suite | **PASS**, 22 / 22 |
| `check-sbf.sh` | **PASS** |
| `derive-pdas.py` | 6 / 6 |
| `derive-programdata.py`, `decode-programdata.py` | exit 0, **29 / 29** |
| `ci2-negative-fixture.py` self-test | **10 / 10** |
| crypto backend guard | **PASS**, `RUSTFLAGS` unset |
| backend unit | **197 / 197** |
| validator crate unit | **19 / 19** |
| **LiteSVM integration** | **108 / 108** against `ec991eb9…` |
| `check-artifact.sh` | **FAIL — expected**, artifact unapproved |

**Artifact unchanged by all of it:**
`ec991eb9e4256ed2f282ffe7729df7f9d7faedf8b0fe9c89dfb75814ca5736c7` before and
after. `programs/`, `Anchor.toml` and all three lockfiles untouched.

**No validator evidence is claimed.** The validator did not run; `a1`–`a13`
remain NOT EXECUTED since run #19, which is tied to `5db73c4a…`.

---

## 6. Status and what closing requires

`IMPLEMENTED`, locally `TESTED`, **NOT CI-tested**. CI-2 cannot be closed
until a real Actions run shows:

1. the `program` job passing with the provenance gate in place;
2. the negative test running in its worktree and still **failing** the SBF
   gate, as it must;
3. the published artifact's hash equal to the recorded production fingerprint;
4. `program-runtime` completing its 11 binaries against that artifact;
5. the CI-2 suite passing in Actions.

Until then this is a design that passes its own tests on one machine.

## 7. Not in scope

**D2** — the validator step-10 remediation (`solana program show` →
`solana account`) is deliberately **not** in this change. Its output format and
semantics for a *preloaded* program have not been verified on a live cluster,
and I will not swap one unverified command for another in the same commit that
fixes artifact provenance.
