#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""CI-1 regression suite: a failed gate must fail its step.

    python3 scripts/test-ci-fail-closed.py

Two independent halves, because either one alone is insufficient:

  BEHAVIOURAL  Runs real shells and checks real exit codes. Proves that the
               shell command line the workflow declares actually propagates a
               failure through a pipe, and that the unsafe form does not. This
               is the measurement; everything else is inference.

  STRUCTURAL   Copies the real workflow into a temp directory, injects one
               defect at a time, and asserts that check-workflow.py REJECTS
               each. A validator that cannot fail is decoration, so the
               negative cases are the point.

Nothing here touches the working tree. Exit 0 = all passed.

Background: Actions runs an unspecified `run:` shell as `bash -e {0}` - set -e
without pipefail - so `gate | tee log` returns tee's status and the gate's
verdict is discarded. Run #19's artifact integrity gate reported success while
failing. See docs/security/ci-1-artifact-gate-nonblocking.md.
"""
import io
import os
import shutil
import subprocess
import sys
import tempfile

def bashpath(p):
    """A path a bash script can use.

    tempfile.gettempdir() returns a native Windows path, and backslashes in a
    bash script are escape characters, so the unconverted form silently breaks
    every redirection. Forward slashes work on both platforms.
    """
    return p.replace(chr(92), "/")


HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(HERE)
WF = os.path.join(".github", "workflows", "verify.yml")
CHECKER = os.path.join(HERE, "check-workflow.py")

# The exact shell command line the workflow declares, and the unsafe default
# it replaced. Read from the workflow rather than retyped, so this suite cannot
# drift from what CI actually uses.
# Resolve bash EXPLICITLY. On Windows, subprocess uses CreateProcess, which
# searches System32 BEFORE PATH - and System32\bash.exe is the WSL launcher.
# With no WSL distribution installed it prints "Windows Subsystem for Linux has
# no installed distributions" as UTF-16 and exits 1, so every probe here failed
# for a reason that had nothing to do with pipefail. shutil.which() follows
# PATH and finds the real bash.
BASH = shutil.which("bash") or "bash"

UNSAFE = [BASH, "-e"]

# Annotations are the only channel out of Actions that needs no credentials:
# logs return 403 and artifact downloads 401. Run #21 executed every case and
# exited 0, and the per-case results were unreadable - so the honest verdict
# was INCONCLUSIVE. See scripts/ci_annotate.py.
sys.path.insert(0, HERE)
from ci_annotate import annotate  # noqa: E402

results = []


def record(name, ok, detail=""):
    results.append((name, ok, detail))
    sys.stdout.write("  %-4s %-62s %s\n" % ("ok" if ok else "FAIL", name, detail))


# ─────────────────────────────────────────────────────────────────────────────
# Behavioural
# ─────────────────────────────────────────────────────────────────────────────

def declared_shell():
    """The `defaults.run.shell` argv the workflow declares, minus `{0}`."""
    import yaml
    doc = yaml.safe_load(io.open(os.path.join(REPO, WF), encoding="utf-8").read())
    sh = ((doc.get("defaults") or {}).get("run") or {}).get("shell")
    if sh is None:
        return None
    if sh.strip() == "bash":
        # Actions' documented expansion of the bare word.
        return [BASH, "--noprofile", "--norc", "-eo", "pipefail"]
    argv = [w for w in sh.split() if w != "{0}"]
    if argv and argv[0] == "bash":
        argv[0] = BASH
    return argv


def run_shell(argv, script):
    """Run `script` under `argv` and return its exit code."""
    with tempfile.NamedTemporaryFile("w", suffix=".sh", delete=False,
                                     newline="\n") as fh:
        fh.write(script)
        path = fh.name
    try:
        p = subprocess.run(argv + [bashpath(path)], capture_output=True, text=True)
        return p.returncode, (p.stdout or "") + (p.stderr or "")
    finally:
        os.unlink(path)


def behavioural():
    sys.stdout.write("\n-- behavioural: real shells, real exit codes --\n")

    argv = declared_shell()
    if argv is None:
        record("the workflow declares defaults.run.shell", False,
               "absent - CI-1 is unfixed")
        return
    record("the workflow declares defaults.run.shell", True, " ".join(argv))

    log = bashpath(os.path.join(tempfile.gettempdir(), "ci1-probe.log"))

    # A stand-in for a gate that fails. Deliberately a fixture: the real
    # artifact gate is never made to fail on purpose.
    FAILING = ("printf 'ARTIFACT INTEGRITY FAILED\\n'\n" "exit 1\n")
    PASSING = ("printf 'ARTIFACT INTEGRITY OK\\n'\n" "exit 0\n")

    def gate_script(body, piped):
        inner = os.path.join(tempfile.gettempdir(), "ci1-gate.sh")
        io.open(inner, "w", newline=chr(10)).write(body)
        inner = bashpath(inner)
        if piped:
            return 'bash %s 2>&1 | tee %s\n' % (inner, log)
        return 'bash %s\n' % inner

    # 1. the premise: the gate itself fails
    rc, _ = run_shell(argv, gate_script(FAILING, piped=False))
    record("a failing gate exits nonzero on its own", rc != 0, "exit %d" % rc)

    # 2. the premise: tee succeeds
    rc, _ = run_shell(argv, 'printf x | tee %s >/dev/null\n' % log)
    record("tee itself succeeds", rc == 0, "exit %d" % rc)

    # 3. THE assertion: a failing gate piped through tee still fails the step
    rc, out = run_shell(argv, gate_script(FAILING, piped=True))
    record("failing gate | tee STILL fails under the declared shell", rc != 0,
           "exit %d" % rc)
    record("the gate's output still reaches the log", "FAILED" in out,
           "tee is not bypassed")

    # 4. the control: a passing gate still passes
    rc, _ = run_shell(argv, gate_script(PASSING, piped=True))
    record("passing gate | tee still succeeds", rc == 0, "exit %d" % rc)

    # 5. the defect itself, reproduced. This is what the fix removes, and the
    #    case that makes the suite fail if `pipefail` is ever dropped.
    rc, _ = run_shell(UNSAFE, gate_script(FAILING, piped=True))
    record("the UNSAFE shell (bash -e) would have passed it", rc == 0,
           "exit %d - this is CI-1" % rc)


# ─────────────────────────────────────────────────────────────────────────────
# Structural
# ─────────────────────────────────────────────────────────────────────────────

def check_in(tmp):
    p = subprocess.run([sys.executable, "-I", CHECKER], cwd=tmp,
                       capture_output=True, text=True)
    return p.returncode, (p.stdout or "") + (p.stderr or "")


def seed(tmp):
    dst = os.path.join(tmp, WF)
    os.makedirs(os.path.dirname(dst), exist_ok=True)
    shutil.copyfile(os.path.join(REPO, WF), dst)
    return dst


def patch(tmp, old, new, count=1):
    dst = os.path.join(tmp, WF)
    s = io.open(dst, encoding="utf-8", newline="").read()
    assert old in s, "fixture text not found: %r" % old[:70]
    io.open(dst, "w", encoding="utf-8", newline="").write(s.replace(old, new, count))


DEFAULTS_BLOCK = (
    "defaults:\n"
    "  run:\n"
    "    shell: bash --noprofile --norc -eo pipefail {0}\n"
)


def structural():
    sys.stdout.write("\n-- structural: the validator must reject each defect --\n")

    cases = []

    def case(name, mutate, expect_pass, expect_text=None):
        cases.append((name, mutate, expect_pass, expect_text))

    case("the real workflow PASSES (positive control)", lambda t: None, True)

    case("removing defaults.run.shell is rejected",
         lambda t: patch(t, DEFAULTS_BLOCK, ""),
         False, "no workflow-level `defaults.run.shell`")

    case("a shell with -e but no pipefail is rejected",
         lambda t: patch(t, "shell: bash --noprofile --norc -eo pipefail {0}",
                         "shell: bash -e {0}"),
         False, "not fail-closed")

    case("`shell: sh` is rejected",
         lambda t: patch(t, "shell: bash --noprofile --norc -eo pipefail {0}",
                         "shell: sh"),
         False, "not fail-closed")

    case("pipefail without -e is rejected",
         lambda t: patch(t, "shell: bash --noprofile --norc -eo pipefail {0}",
                         "shell: bash --noprofile --norc -o pipefail {0}"),
         False, "not fail-closed")

    case("the bare word `shell: bash` is ACCEPTED",
         lambda t: patch(t, "shell: bash --noprofile --norc -eo pipefail {0}",
                         "shell: bash"),
         True)

    case("a job overriding with a weaker shell is rejected",
         lambda t: patch(t,
                         "  validator:\n    runs-on: ubuntu-latest\n",
                         "  validator:\n    runs-on: ubuntu-latest\n"
                         "    defaults:\n      run:\n        shell: bash -e {0}\n"),
         False, "overrides defaults.run.shell")

    # Anchored on the artifact-approval job's gate step. The previous anchor
    # named a step in the `validator` job that the section-7 restructure moved
    # - the fixture broke, the assertion did not, and that is the right way
    # round for a suite like this to fail.
    case("a step overriding with a weaker shell is rejected",
         lambda t: patch(t,
                         "      - name: artifact integrity gate (fail-closed)\n"
                         "        run: |\n",
                         "      - name: artifact integrity gate (fail-closed)\n"
                         "        shell: bash -e {0}\n"
                         "        run: |\n"),
         False, "not fail-closed"),

    case("neutering a critical gate with `|| true` is rejected",
         lambda t: patch(t,
                         "bash scripts/check-artifact.sh 2>&1 | tee "
                         "artifacts/artifact-gate.log",
                         "bash scripts/check-artifact.sh 2>&1 | tee "
                         "artifacts/artifact-gate.log || true"),
         False, "`|| true`")

    # Added 2026-12-05. The enforced CRITICAL_GATES list had fallen behind the
    # gates that exist, so `|| true` on one of the three newest would have
    # passed review. This proves the extended list is live.
    case("neutering a NEWLY LISTED gate with `|| true` is rejected",
         lambda t: patch(t,
                         "python3 scripts/decode-programdata.py artifacts/phew-programdata.json",
                         "python3 scripts/decode-programdata.py artifacts/phew-programdata.json || true"),
         False, "`|| true`")

    # `set +e` reaches CI-1's outcome by another route: it disables -e, so a
    # failing gate no longer ends the step. Allowed ONLY when the step then
    # inspects the code. The real workflow does inspect it (PIPESTATUS), so
    # this case removes that inspection and asserts the checker objects.
    case("`set +e` around a gate without inspecting the code is rejected",
         lambda t: patch(t, "          rc=${PIPESTATUS[0]}\n", "          rc=0\n"),
         False, "without inspecting an exit code")

    case("duplicate-key detection still works",
         lambda t: patch(t, "  validator:\n    runs-on: ubuntu-latest\n",
                         "  validator:\n    runs-on: ubuntu-latest\n"
                         "    runs-on: ubuntu-latest\n"),
         False, "uplicate")

    for name, mutate, expect_pass, expect_text in cases:
        tmp = tempfile.mkdtemp(prefix="phew-ci1-")
        try:
            seed(tmp)
            mutate(tmp)
            rc, out = check_in(tmp)
            got_pass = rc == 0
            why = []
            if got_pass != expect_pass:
                why.append("expected %s, got exit %d"
                           % ("PASS" if expect_pass else "FAIL", rc))
            if expect_text and expect_text not in out:
                why.append("expected output to mention %r" % expect_text)
            record(name, not why, "; ".join(why))
            if why:
                for line in out.strip().splitlines()[:8]:
                    sys.stdout.write("         %s\n" % line)
        finally:
            shutil.rmtree(tmp, ignore_errors=True)


def main():
    sys.stdout.write("== CI-1: a failed gate must fail its step ==\n")
    behavioural()
    structural()
    bad = [n for n, ok, _ in results if not ok]
    sys.stdout.write("\n%d passed, %d failed, %d checks\n"
                     % (len(results) - len(bad), len(bad), len(results)))
    annotate("CI-1 fail-closed suite",
             ["commit: %s" % (os.environ.get("GITHUB_SHA") or "<local>"),
              "shell under test: %s" % " ".join(declared_shell() or ["<none>"])]
             + ["%-4s %s" % ("PASS" if ok else "FAIL", n)
                for n, ok, _ in results]
             + ["totals: %d passed, %d failed, %d checks"
                % (len(results) - len(bad), len(bad), len(results))],
             level="error" if bad else "notice")
    if bad:
        sys.stdout.write("CI-1 REGRESSION TESTS FAILED\n")
        return 1
    sys.stdout.write("CI-1 REGRESSION TESTS PASSED\n")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
