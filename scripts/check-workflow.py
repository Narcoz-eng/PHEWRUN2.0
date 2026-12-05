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
                if "set +e" in run and not (
                    "PIPESTATUS" in run or "$?" in run
                ):
                    problems.append(
                        "%s step %d (%s) disables `set +e` around the critical "
                        "gate `%s` without inspecting an exit code "
                        "(PIPESTATUS or $?). The gate's verdict is discarded - "
                        "this is CI-1 reached by a different route."
                        % (jn, i, step.get("name", "unnamed"), gate)
                    )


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
