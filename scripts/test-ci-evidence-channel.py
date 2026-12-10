#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Guard the evidence channel: every suite must annotate what it measured.

    python3 scripts/test-ci-evidence-channel.py

## Why this exists

Run #21 executed every CI-2 control on Linux and exited 0. Its per-case
results were **unreadable**: the Actions logs API returns 403 and artifact
downloads 401 without credentials. So the strongest honest verdict was
INCONCLUSIVE - the controls had run and nobody outside the runner could see
what they said.

Check-run annotations are publicly readable; run #20's decisive evidence came
from them. The suites now emit their results as annotations. **That channel is
itself a control**, and a control with no test rots: deleting one
`annotate(...)` call would silently return the project to "exited 0, trust
me".

So this runs each suite with `GITHUB_ACTIONS=true` and asserts the annotation
really appears, with the right level, carrying real content. It tests the
suites as executed, not their source text.

## What it deliberately does not do

It does not re-check what the suites assert - they do that. It checks only
that their findings leave the runner.
"""
import io
import os
import re
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(HERE)

# (script, expected annotation title, expected level when the suite passes)
SUITES = [
    ("test-ci-fail-closed.py", "CI-1 fail-closed suite", "notice"),
    ("test-artifact-provenance.py", "CI-2 provenance suite", "notice"),
    ("test-ci2-isolation-runtime.py", "CI-2 runtime isolation", "notice"),
]

# A workflow command, as Actions parses it: one line, `%0A` for newlines.
CMD = re.compile(r"^::(notice|warning|error) title=([^:]+)::(.*)$", re.M)

results = []


def record(name, ok, detail=""):
    results.append((name, ok, detail))
    sys.stdout.write("  %-4s %-56s %s\n" % ("ok" if ok else "FAIL", name, detail))


def run_suite(script):
    env = dict(os.environ)
    env["GITHUB_ACTIONS"] = "true"
    env["GITHUB_SHA"] = env.get("GITHUB_SHA", "0" * 40)
    p = subprocess.run([sys.executable, "-I", os.path.join(HERE, script)],
                       cwd=REPO, capture_output=True, text=True, env=env)
    return p.returncode, (p.stdout or "") + (p.stderr or "")


def main():
    sys.stdout.write("== CI evidence channel: suites must annotate ==\n\n")

    for script, title, level in SUITES:
        rc, out = run_suite(script)
        found = [m for m in CMD.finditer(out) if m.group(2).strip() == title]

        record("%s exits as expected" % script, rc in (0, 1), "exit %d" % rc)
        record("%s emits its annotation" % script, len(found) == 1,
               "%d annotation(s) titled %r" % (len(found), title))
        if not found:
            # Show what it did emit, so a rename is obvious rather than opaque.
            others = [m.group(2).strip() for m in CMD.finditer(out)]
            sys.stdout.write("         emitted titles: %r\n" % (others or None))
            continue

        m = found[0]
        body = m.group(3)

        # A passing suite must not shout; a failing one must not whisper.
        want = level if rc == 0 else "error"
        record("%s uses the %r level" % (script, want), m.group(1) == want,
               "got %r" % m.group(1))

        # One line, newlines encoded - otherwise Actions truncates at the
        # first newline and the evidence is silently lost.
        record("%s keeps the annotation on ONE line" % script,
               "\n" not in body and "%0A" in body,
               "%d encoded newline(s)" % body.count("%0A"))

        # It must carry findings, not just a header.
        record("%s annotation carries per-check results" % script,
               body.count("%0A") >= 3 and ("PASS" in body or "FAIL" in body),
               "%d line(s)" % (body.count("%0A") + 1))

        # And it must name the commit, so evidence can be tied to a revision.
        record("%s annotation names the commit" % script, "commit:" in body)

    # The annotator's own contract.
    p = subprocess.run([sys.executable, "-I",
                        os.path.join(HERE, "ci_annotate.py"), "--self-test"],
                       cwd=REPO, capture_output=True, text=True)
    record("ci_annotate self-test", p.returncode == 0,
           (p.stdout or "").strip().splitlines()[-1] if p.stdout else "")

    # Outside Actions nothing may be emitted as a workflow command, or local
    # runs would inject commands into any log that happens to be parsed.
    env = dict(os.environ)
    env.pop("GITHUB_ACTIONS", None)
    p = subprocess.run([sys.executable, "-I",
                        os.path.join(HERE, "test-ci-fail-closed.py")],
                       cwd=REPO, capture_output=True, text=True, env=env)
    record("no workflow command is emitted outside Actions",
           "::notice" not in (p.stdout or "") and "::error title=" not in (p.stdout or ""),
           "plain text locally")

    bad = [n for n, ok, _ in results if not ok]
    sys.stdout.write("\n%d passed, %d failed, %d checks\n"
                     % (len(results) - len(bad), len(bad), len(results)))

    sys.path.insert(0, HERE)
    from ci_annotate import annotate  # noqa: E402
    annotate("CI evidence channel",
             ["commit: %s" % (os.environ.get("GITHUB_SHA") or "<local>")]
             + ["%-4s %s" % ("PASS" if ok else "FAIL", n)
                for n, ok, _ in results]
             + ["totals: %d passed, %d failed"
                % (len(results) - len(bad), len(bad))],
             level="error" if bad else "notice")

    if bad:
        sys.stdout.write("CI EVIDENCE CHANNEL TESTS FAILED\n")
        for n in bad:
            sys.stdout.write("  - %s\n" % n)
        return 1
    sys.stdout.write("CI EVIDENCE CHANNEL TESTS PASSED\n")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
