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
