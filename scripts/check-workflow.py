#!/usr/bin/env python3
"""Validate the GitHub Actions workflow before it is pushed.

Why this exists
---------------

`yaml.safe_load` is NOT sufficient validation for an Actions workflow. PyYAML
accepts duplicate mapping keys and silently keeps the last one; GitHub Actions
rejects them and fails the run at **startup**, before any job begins. A startup
failure produces zero jobs, zero check runs, and no annotation explaining
itself:

    run 17  dea164d  completed  failure
    jobs: total_count 0
    check-runs: total_count 0

The cause there was two `working-directory: backend` lines on one step, left
behind by an edit that inserted a step between an existing step and its own
trailing `working-directory`. `yaml.safe_load` said the file was fine. This
script would have said it was not.

It also checks the things that have actually gone wrong in this repository
before, rather than a generic schema:

  * duplicate keys anywhere in a mapping            -> Actions startup failure
  * a step with `run` but no `name`                 -> reported as a nit
  * a step whose `run` uses `npm`/`psql` but has no `working-directory`
    and whose job has no default                    -> the dea164d class
  * a suite-accounting guard whose threshold is not a plain integer

Run it with:  python scripts/check-workflow.py
Exit 0 = clean. Exit 1 = do not push.
"""

from __future__ import annotations

import io
import sys

try:
    import yaml
except ImportError:  # pragma: no cover
    print("PyYAML is required: pip install pyyaml", file=sys.stderr)
    raise SystemExit(2)

PATH = ".github/workflows/verify.yml"


class DuplicateKeyError(Exception):
    pass


class StrictLoader(yaml.SafeLoader):
    """A SafeLoader that refuses duplicate mapping keys, as Actions does."""


def _no_duplicates(loader, node, deep=False):
    mapping = {}
    for key_node, value_node in node.value:
        key = loader.construct_object(key_node, deep=deep)
        if key in mapping:
            mark = key_node.start_mark
            raise DuplicateKeyError(
                f"duplicate key {key!r} at line {mark.line + 1}, column {mark.column + 1}"
            )
        mapping[key] = loader.construct_object(value_node, deep=deep)
    return mapping


StrictLoader.add_constructor(
    yaml.resolver.BaseResolver.DEFAULT_MAPPING_TAG, _no_duplicates
)


# ── CI-1 ──────────────────────────────────────────────────────────────────
#
# A `run:` step whose pipeline discards an exit code cannot fail. GitHub
# Actions runs an unspecified shell as `bash -e {0}` - `set -e` WITHOUT
# `pipefail` - so `gate | tee log` reports tee's status and the gate's verdict
# is lost. That is CI-1: run #19 reported success for the artifact integrity
# gate while the gate was failing.
#
# These checks parse the YAML rather than grepping for "pipefail", because the
# property that matters is the EFFECTIVE shell of each step, which comes from
# step override > job defaults > workflow defaults.

# Gates whose verdict must reach the step's exit code. Substring match against
# the step's `run` text.
CRITICAL_GATES = (
    "scripts/check-artifact.sh",
    "scripts/check-sbf.sh",
    "scripts/check-program-identity.py",
    "scripts/test-program-identity-gate.py",
    "scripts/check-crypto-backend.sh",
    "scripts/check-workflow.py",
    "scripts/derive-pdas.py",
    # Added 2026-12-05. This list had fallen behind the gates that exist: the
    # three below were in the workflow and NOT in the enforced scan, so a
    # `|| true` on any of them would have passed review. A gate list that is
    # not maintained is a gate list that quietly shrinks.
    "scripts/decode-programdata.py",
    "scripts/test-ci-fail-closed.py",
    "scripts/test-artifact-provenance.py",
    "scripts/test-ci2-isolation-runtime.py",
    "scripts/test-ci-evidence-channel.py",
    "scripts/ci2-negative-fixture.py",
    "outcome-audit",
)


def _shell_is_fail_closed(shell: object) -> bool:
    """Does this `shell:` value give bash with -e AND pipefail?

    Actions' own `shell: bash` expands to
    `bash --noprofile --norc -eo pipefail {0}`, so the bare word is safe. A
    custom command line must say both itself. `sh` is never accepted: it has
    no pipefail.
    """
    if shell is None:
        return False                      # unspecified => `bash -e {0}`
    if not isinstance(shell, str):
        return False
    t = shell.strip()
    if t == "bash":
        return True
    if not t.startswith("bash"):
        return False                      # sh, pwsh, python, ...
    if "pipefail" not in t:
        return False
    # -e may appear alone or folded into a cluster such as -eo / -euo.
    flags = [w for w in t.split() if w.startswith("-") and not w.startswith("--")]
    return any("e" in w.lstrip("-") for w in flags)


def _effective_shell(doc: dict, job: dict, step: dict):
    for src in (step, job, doc):
        d = src.get("defaults") if src is not doc or True else None
        # step has `shell` directly; job/workflow carry defaults.run.shell
        if src is step:
            if "shell" in src:
                return src.get("shell"), "step"
            continue
        run = ((src.get("defaults") or {}).get("run") or {})
        if "shell" in run:
            return run.get("shell"), "job" if src is job else "workflow"
    return None, "unspecified"


def _has_pipeline(run_text: str, needle: str) -> bool:
    """Is `needle` on a line that pipes into something else?"""
    for line in run_text.split("\n"):
        if needle in line and "|" in line.split(needle, 1)[1]:
            return True
    return False


def check_fail_closed(doc, jobs, problems):
    # 1. the workflow-level guarantee must exist and be fail-closed
    wf = ((doc.get("defaults") or {}).get("run") or {})
    if "shell" not in wf:
        problems.append(
            "no workflow-level `defaults.run.shell`. Without it Actions uses "
            "`bash -e {0}` (no pipefail) and any `cmd | tee log` silently "
            "discards cmd's exit code. This is CI-1. Add:\n"
            "        defaults:\n          run:\n"
            "            shell: bash --noprofile --norc -eo pipefail {0}"
        )
    elif not _shell_is_fail_closed(wf.get("shell")):
        problems.append(
            "workflow `defaults.run.shell` is %r, which is not fail-closed: it "
            "must be bash with BOTH -e and pipefail (CI-1)." % (wf.get("shell"),)
        )

    # 2. no job or step may override it with something weaker
    for jn, job in jobs.items():
        jrun = ((job.get("defaults") or {}).get("run") or {})
        if "shell" in jrun and not _shell_is_fail_closed(jrun.get("shell")):
            problems.append(
                "job `%s` overrides defaults.run.shell with %r, which is not "
                "fail-closed (CI-1)." % (jn, jrun.get("shell"))
            )
        for i, step in enumerate(job.get("steps") or [], 1):
            if "run" not in step:
                continue
            if "shell" in step and not _shell_is_fail_closed(step.get("shell")):
                problems.append(
                    "%s step %d (%s) sets shell %r, which is not fail-closed "
                    "(CI-1)." % (jn, i, step.get("name", "unnamed"),
                                 step.get("shell"))
                )

    # 3. every critical gate must be able to fail the step
    for jn, job in jobs.items():
        for i, step in enumerate(job.get("steps") or [], 1):
            run = step.get("run")
            if not isinstance(run, str):
                continue
            shell, origin = _effective_shell(doc, job, step)
            closed = _shell_is_fail_closed(shell)
            for gate in CRITICAL_GATES:
                if gate not in run:
                    continue
                piped = _has_pipeline(run, gate)
                if piped and not closed:
                    problems.append(
                        "%s step %d (%s) pipes the critical gate `%s` into "
                        "another command under a shell that is not "
                        "fail-closed (%s: %r). The gate's exit code is "
                        "discarded and the step passes even when the gate "
                        "fails. This is exactly CI-1."
                        % (jn, i, step.get("name", "unnamed"), gate, origin,
                           shell)
                    )
                # A gate explicitly neutered with `|| true` is never acceptable.
                for line in run.split("\n"):
                    if gate in line and "|| true" in line:
                        problems.append(
                            "%s step %d (%s) runs the critical gate `%s` with "
                            "`|| true`, which makes it unconditionally "
                            "advisory. Gates must be able to fail."
                            % (jn, i, step.get("name", "unnamed"), gate)
                        )

                # `set +e` reaches the same place by another route: it disables
                # -e, so a failing gate no longer ends the step. That is only
                # acceptable when the step then INSPECTS the code itself.
                #
                # Comments are stripped first, and the INSPECTION FORM is what
                # is required - `PIPESTATUS[` or `$?`, not the bare word. The
                # first version of this rule checked `"PIPESTATUS" in run`, and
                # a comment in the artifact-approval step reading "read from
                # PIPESTATUS and re-raised below" satisfied it even after the
                # real assignment was deleted. Fifth time a check in this file
                # was satisfied by text that does not execute.
                code = _strip_comments(run)
                if "set +e" in code and not (
                    "PIPESTATUS[" in code or "$?" in code
                ):
                    problems.append(
                        "%s step %d (%s) disables `set +e` around the critical "
                        "gate `%s` without inspecting an exit code "
                        "(PIPESTATUS or $?). The gate's verdict is discarded - "
                        "this is CI-1 reached by a different route."
                        % (jn, i, step.get("name", "unnamed"), gate)
                    )


# ── CI-2 ──────────────────────────────────────────────────────────────────
#
# Run #20 published a binary built from deliberately defective source. The
# negative SBF test un-boxed six accounts, `check-sbf.sh` rebuilt as part of
# its own operation, `target/deploy/phew_lock.so` was overwritten, the source
# was restored and the artifact was not. `git diff --exit-code` proved the
# source clean and said nothing about the binary.
#
# These assert the structure that makes that impossible. They parse the YAML
# and STRIP COMMENTS before looking for commands - the first version of an
# ad-hoc scanner for this reported a build step because a comment mentioned
# `cargo build-sbf`, which is exactly the kind of false positive that makes a
# checker untrustworthy.

PROD_ARTIFACT = "target/deploy/phew_lock.so"


def _strip_comments(run: str) -> str:
    """Shell source with whole-line comments removed.

    Only whole-line comments: a `#` inside a string or after a command is not
    safely removable without parsing shell, and over-eager stripping would
    hide real commands.
    """
    out = []
    for line in run.split("\n"):
        if line.lstrip().startswith("#"):
            continue
        out.append(line)
    return "\n".join(out)


def _find_step(steps, needle):
    for i, st in enumerate(steps):
        if needle in (st.get("name") or ""):
            return i, st
    return None, None


def check_artifact_provenance(doc, jobs, problems):
    job = jobs.get("program")
    if job is None:
        problems.append("no `program` job: CI-2 cannot be asserted")
        return
    steps = job.get("steps") or []

    i_build, s_build = _find_step(steps, "build (release/SBF")
    i_fp, s_fp = _find_step(steps, "fingerprint the production build")
    i_neg, s_neg = _find_step(steps, "SBF stack gate (negative")
    i_prov, s_prov = _find_step(steps, "artifact provenance gate")
    i_pub, s_pub = _find_step(steps, "record and publish the deployable artifact")

    for name, idx in [("production build", i_build),
                      ("fingerprint the production build", i_fp),
                      ("SBF stack gate (negative", i_neg),
                      ("artifact provenance gate", i_prov),
                      ("record and publish", i_pub)]:
        if idx is None:
            problems.append(
                "CI-2: the `program` job has no step named like %r. The "
                "provenance chain is incomplete." % name)
    if None in (i_build, i_fp, i_prov, i_pub):
        return

    # 1. ordering: build -> fingerprint -> ... -> provenance -> publish
    if i_fp != i_build + 1:
        problems.append(
            "CI-2: the fingerprint step must come IMMEDIATELY after the "
            "production build (build at %d, fingerprint at %d). Anything in "
            "between could change the binary before it is recorded."
            % (i_build + 1, i_fp + 1))
    if not (i_prov < i_pub):
        problems.append(
            "CI-2: the provenance gate (%d) must precede publication (%d)."
            % (i_prov + 1, i_pub + 1))
    if i_pub != i_prov + 1:
        problems.append(
            "CI-2: publication must come IMMEDIATELY after the provenance "
            "gate (gate at %d, publish at %d). A step in between could "
            "replace the binary after it was verified."
            % (i_prov + 1, i_pub + 1))
    if i_neg is not None and not (i_neg < i_prov):
        problems.append(
            "CI-2: the negative SBF test (%d) must run BEFORE the provenance "
            "gate (%d), so that contamination is caught."
            % (i_neg + 1, i_prov + 1))

    # 2. the fingerprint step must record a hash, a size and a commit
    fp = _strip_comments(str(s_fp.get("run") or ""))
    for needed, why in [
        ("provenance/production.sha256", "the recorded hash"),
        ("provenance/production.commit", "the commit it was built from"),
        ("sha256sum", "an actual hash computation"),
    ]:
        if needed not in fp:
            problems.append(
                "CI-2: the fingerprint step does not record %s (%r missing)."
                % (why, needed))

    # 3. the provenance gate must RE-COMPUTE and COMPARE, and fail closed
    pv = _strip_comments(str(s_prov.get("run") or ""))
    if "sha256sum " + PROD_ARTIFACT not in pv:
        problems.append(
            "CI-2: the provenance gate does not re-compute the artifact's "
            "hash. Comparing a checksum with the file it was taken from "
            "proves nothing.")
    if "provenance/production.sha256" not in pv:
        problems.append(
            "CI-2: the provenance gate does not read the recorded fingerprint.")
    if "exit 1" not in pv:
        problems.append(
            "CI-2: the provenance gate never exits non-zero; it cannot fail.")
    if "|| true" in pv:
        problems.append(
            "CI-2: the provenance gate contains `|| true`, which makes it "
            "advisory.")
    # Looks for the COMPARISON, not the mere mention. The first version
    # checked for "$GITHUB_SHA" anywhere in the step, and the error message
    # inside the comparison mentions it - so removing the comparison left the
    # check satisfied. A check that its own negative test cannot break is not
    # a check.
    if '= "$GITHUB_SHA" ]' not in pv:
        problems.append(
            "CI-2: the provenance gate does not COMPARE the built commit with "
            "the commit under test ($GITHUB_SHA). A checksum proves file "
            "identity, not source provenance.")
    if "git diff --exit-code" not in pv:
        problems.append(
            "CI-2: the provenance gate does not assert the production source "
            "tree is clean.")

    # 4. the negative test must be isolated, and must not build in production
    if i_neg is not None:
        ng = _strip_comments(str(s_neg.get("run") or ""))
        # Build isolation must be STATED. cwd isolation depends on the
        # absence of a `target-dir` setting and of an inherited
        # CARGO_TARGET_DIR; relying on something not being configured is how
        # CI-2 happened.
        # The SPECIFIC form, not the identifier. Third time this trap has
        # caught me: `CARGO_TARGET_DIR` also appears in an echo, a mkdir and a
        # subshell cd, so a check for the bare name stayed satisfied when the
        # export was deleted. A structural check must match the load-bearing
        # assignment or comparison, never just the variable's name.
        if 'export CARGO_TARGET_DIR="$NEG/target"' not in ng:
            problems.append(
                "CI-2: the negative SBF test does not set CARGO_TARGET_DIR. "
                "Working-directory isolation alone is not build isolation: a "
                "`.cargo/config.toml` target-dir or an inherited "
                "CARGO_TARGET_DIR would send both builds to the same place.")
        if "PROD_TARGET=$(cd target && pwd -P)" not in ng:
            problems.append(
                "CI-2: the negative SBF test does not resolve its target "
                "directory with `pwd -P`, so a symlink back to the production "
                "target would go undetected.")
        # Each of these matches the EXECUTABLE form - the assignment, the
        # test, the case pattern - never the identifier. Three earlier
        # versions of checks in this file were satisfied by an echo, an error
        # message and a mkdir mentioning the same names.

        # The three containment relationships must ALL be rejected. The
        # production-inside-negative direction was missing until review.
        if '[ "$NEG_TARGET" != "$PROD_TARGET" ]' not in ng:
            problems.append(
                "CI-2: the negative SBF test does not reject identical target "
                "directories (the `identical` comparison is missing).")
        # A containment test is the case SUBJECT plus the PATTERN. Checking
        # the pattern alone let a mutation of the subject through - the fourth
        # time a fragment-matching check in this file proved hollow.
        neg_in_prod = ('case "$NEG_TARGET" in', '"$PROD_TARGET"/*)')
        prod_in_neg = ('case "$PROD_TARGET" in', '"$NEG_TARGET"/*)')

        if not all(frag in ng for frag in neg_in_prod):
            problems.append(
                "CI-2: the negative SBF test does not reject a "
                "negative-inside-production target (needs both %r and %r). "
                "The trailing `/` in the pattern is what makes it a "
                "path-boundary test rather than a string prefix."
                % neg_in_prod)
        if not all(frag in ng for frag in prod_in_neg):
            problems.append(
                "CI-2: the negative SBF test does not reject a "
                "production-inside-negative target (needs both %r and %r). "
                "Containment must be rejected in BOTH directions; checking one "
                "proves nothing about the other." % prod_in_neg)

        # Empty resolved paths would make every comparison vacuously true.
        if '[ -n "$PROD_TARGET" ]' not in ng or '[ -n "$NEG_TARGET" ]' not in ng:
            problems.append(
                "CI-2: the negative SBF test does not assert its resolved "
                "target paths are non-empty. An empty value makes the "
                "containment comparisons vacuously pass.")

        # A worktree that was not created would send the gate into the
        # production workspace - the defect the step exists to prevent.
        if "git worktree prune" not in ng:
            problems.append(
                "CI-2: the negative SBF test does not run `git worktree "
                "prune` before adding. A previous invocation that died "
                "between add and remove leaves the path REGISTERED while the "
                "directory is gone, and `worktree add` then refuses - "
                "measured in scripts/test-ci2-isolation-runtime.py.")
        if 'git worktree add --detach "$NEG" HEAD || {' not in ng:
            problems.append(
                "CI-2: worktree creation failure is not explicitly handled. "
                "If the worktree is absent the gate runs in the production "
                "workspace.")

        # The worktree must be the commit under test, and say so.
        if 'git -C "$NEG" rev-parse HEAD' not in ng:
            problems.append(
                "CI-2: the negative SBF test does not record the worktree "
                "commit, so there is no evidence it tested the intended "
                "source.")

        if "git worktree add" not in ng:
            problems.append(
                "CI-2: the negative SBF test does not create an isolated git "
                "worktree. Restoring the source after a shared-workspace build "
                "does NOT restore the artifact - that is the run #20 defect.")
        if "check-sbf.sh" in ng and "cd " not in ng:
            problems.append(
                "CI-2: the negative SBF test runs check-sbf.sh without "
                "changing directory into the isolated worktree, so its "
                "`cargo build-sbf` writes to the production target/.")
        # The negative step legitimately names "$NEG/target/deploy/..." - the
        # WORKTREE's own binary - to prove the isolation held. What must not
        # appear is the BARE production path. Checked by what precedes each
        # occurrence rather than by forbidding the substring, which flagged
        # the isolation proof itself on the first attempt.
        for k, line in enumerate(ng.splitlines()):
            col = 0
            while True:
                col = line.find(PROD_ARTIFACT, col)
                if col < 0:
                    break
                if "$NEG/" not in line[:col][-8:]:
                    problems.append(
                        "CI-2: the negative SBF test references the BARE "
                        "production artifact path %r (line %d: %r). It may "
                        "only reference the worktree copy, $NEG/..."
                        % (PROD_ARTIFACT, k + 1, line.strip()[:70]))
                col += 1

    # 5. no step between fingerprint and the provenance gate may write the
    #    production artifact directly.
    for k in range(i_fp + 1, i_prov):
        st = steps[k]
        run = _strip_comments(str(st.get("run") or ""))
        for line in run.split("\n"):
            if PROD_ARTIFACT in line and (">" in line or line.strip().startswith("cp ")):
                problems.append(
                    "CI-2: `program` step %d (%s) writes %s between the "
                    "fingerprint and the provenance gate: %r"
                    % (k + 1, st.get("name", "unnamed"), PROD_ARTIFACT,
                       line.strip()[:70]))

    # 6. publication must use the verified file and carry its provenance
    pb = _strip_comments(str(s_pub.get("run") or ""))
    # Again the specific form, not the substring: the publish step also
    # COPIES provenance/production.sha256 into dist/, which satisfied a loose
    # check even when the manifest line was replaced with a literal.
    if 'production-build-sha256=$(cat provenance/production.sha256)' not in pb:
        problems.append(
            "CI-2: the published manifest does not record the production "
            "fingerprint, so the artifact has no recorded provenance.")
    if "$GITHUB_SHA" not in pb:
        problems.append(
            "CI-2: the published manifest does not record the source commit.")


def main() -> int:
    text = io.open(PATH, encoding="utf-8", newline="").read()
    problems: list[str] = []
    nits: list[str] = []

    # ── 1. the check that would have caught the dea164d startup failure ────
    try:
        doc = yaml.load(text, Loader=StrictLoader)
    except DuplicateKeyError as e:
        print(f"FAIL  {PATH}: {e}")
        print(
            "      GitHub Actions rejects duplicate keys and fails the run at "
            "STARTUP, with zero jobs and no annotation. Fix this before pushing."
        )
        return 1
    except yaml.YAMLError as e:
        print(f"FAIL  {PATH} is not valid YAML: {e}")
        return 1

    jobs = doc.get("jobs") or {}
    if not jobs:
        print(f"FAIL  {PATH} declares no jobs")
        return 1

    # ── 2. per-step checks ─────────────────────────────────────────────────
    needs_dir = ("npm ", "npm\n", "psql ", "node ")
    for job_name, job in jobs.items():
        job_default = ((job.get("defaults") or {}).get("run") or {}).get(
            "working-directory"
        )
        for n, step in enumerate(job.get("steps") or [], 1):
            run = step.get("run")
            if run is None:
                continue
            if not step.get("name"):
                # A nit, not a failure: an unnamed step shows up in the API as
                # "Run cargo deny check advisories bans", which is readable
                # enough. Worth surfacing, not worth blocking a push.
                nits.append(
                    f"{job_name} step {n}: `run` step with no `name` "
                    f"({run.splitlines()[0][:50]!r})"
                )
            if (
                any(tok in run for tok in needs_dir)
                and not step.get("working-directory")
                and not job_default
                and "cd " not in run
            ):
                problems.append(
                    f"{job_name} step {n} ({step.get('name')!r}): runs npm/psql/node "
                    f"with no `working-directory` and the job sets no default."
                )

    # ── 3. suite-accounting thresholds must be literal integers ────────────
    # `-ge $SOMETHING` has silently passed before when the variable was empty.
    import re

    for m in re.finditer(r"-ge\s+(\S+)\s*\]", text):
        tok = m.group(1)
        if not tok.isdigit():
            line = text[: m.start()].count("\n") + 1
            problems.append(
                f"line {line}: suite-accounting threshold `-ge {tok}` is not a "
                f"literal integer; an empty variable here makes the guard pass "
                f"on zero tests."
            )

    # ── CI-1: gates must be able to fail ──────────────────────────────
    check_fail_closed(doc, jobs, problems)

    # ── CI-2: a defective test build must never be published ─────────
    check_artifact_provenance(doc, jobs, problems)

    if nits:
        print(f"NOTE  {len(nits)} unnamed `run` step(s):")
        for x in nits:
            print(f"      - {x}")

    if problems:
        print(f"FAIL  {PATH}: {len(problems)} problem(s)")
        for p in problems:
            print(f"      - {p}")
        return 1

    total_steps = sum(len(j.get("steps") or []) for j in jobs.values())
    print(
        f"OK    {PATH}: {len(jobs)} jobs, {total_steps} steps, no duplicate keys"
    )
    for job_name, job in jobs.items():
        print(f"        {job_name}: {len(job.get('steps') or [])} steps")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
