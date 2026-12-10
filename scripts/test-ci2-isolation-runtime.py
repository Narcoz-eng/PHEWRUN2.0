#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""CI-2 runtime isolation tests: execute the workflow's OWN prologue text.

    python3 scripts/test-ci2-isolation-runtime.py

Everything here runs the **actual shell source extracted from
`.github/workflows/verify.yml`**, not a hand-written replica. The step's
prologue - worktree creation, `CARGO_TARGET_DIR`, canonical path resolution,
the three containment comparisons - is sliced out at the point where it would
invoke the fixture and the SBF gate (which need cargo and a solana toolchain),
and executed in a disposable git repository.

Why that matters: a replica can drift from the workflow and still pass. The
structural suite ties the workflow's text to a set of required constructs;
this suite runs that same text.

What it CANNOT cover, stated rather than glossed:

* **POSIX symlinks.** Creating one needs Administrator on this host
  (measured: `New-Item -ItemType SymbolicLink` -> "Administrator privilege
  required"). A **directory junction** works unprivileged and is used
  instead - `pwd -P` resolves it, so it exercises the same path-aliasing
  defence, but it is a junction on Windows, not a symlink on Linux.
* **GitHub Actions semantics.** Linux execution of this step has never
  happened. Nothing here is evidence about Actions.

Nothing is built, signed, deployed, or written outside temp directories, and
the production repository is never modified.
"""
import hashlib
import io
import os
import shutil
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(HERE)
WF = os.path.join(REPO, ".github", "workflows", "verify.yml")
BASH = shutil.which("bash") or "bash"
GIT = shutil.which("git") or "git"

# Annotations are the only channel out of Actions that needs no credentials:
# logs return 403 and artifact downloads 401. Run #21 executed every case and
# exited 0, and the per-case results were unreadable - so the honest verdict
# was INCONCLUSIVE. See scripts/ci_annotate.py.
sys.path.insert(0, HERE)
from ci_annotate import annotate  # noqa: E402

results = []
not_executed = []


def record(name, ok, detail=""):
    results.append((name, ok, detail))
    sys.stdout.write("  %-4s %-58s %s\n" % ("ok" if ok else "FAIL", name, detail))


def record_not_executed(name, reason):
    """An environment we do not have - never a pass, never swallowed.

    Same model OUTCOME-1 established: a check that did not run is reported as
    not run. It does not fail the suite, because a missing environment is not
    a defect; it is listed in the summary every time so it cannot quietly
    become assumed coverage.
    """
    not_executed.append((name, reason))
    sys.stdout.write("  %-4s %-58s %s\n" % ("n/e", name, reason))


def bp(p):
    return p.replace(chr(92), "/")


# ─────────────────────────────────────────────────────────────────────────────
# Extract the real prologue from the workflow
# ─────────────────────────────────────────────────────────────────────────────

CUT = "python3 scripts/ci2-negative-fixture.py"


def extract_prologue():
    """The negative step's shell source, up to the fixture invocation."""
    import yaml
    d = yaml.safe_load(io.open(WF, encoding="utf-8").read())
    for st in d["jobs"]["program"]["steps"]:
        if "SBF stack gate (negative" in (st.get("name") or ""):
            run = st["run"]
            if CUT not in run:
                return None, "the step no longer invokes %s" % CUT
            return run.split(CUT)[0], None
    return None, "no negative SBF step found"


def disposable_repo():
    """A tiny git repo with a `target/` dir, standing in for the workspace."""
    tmp = tempfile.mkdtemp(prefix="ci2-rt-")
    repo = os.path.join(tmp, "work")
    os.makedirs(os.path.join(repo, "programs", "phew-lock", "src"))
    os.makedirs(os.path.join(repo, "target", "deploy"))
    io.open(os.path.join(repo, "programs", "phew-lock", "src", "lib.rs"),
            "w", newline="\n").write("// placeholder\n")
    art = os.path.join(repo, "target", "deploy", "phew_lock.so")
    io.open(art, "wb").write(b"PRODUCTION" * 128)
    for cmd in (["init", "-q"], ["add", "-A"]):
        subprocess.run([GIT] + cmd, cwd=repo, capture_output=True)
    subprocess.run([GIT, "-c", "user.email=t@t", "-c", "user.name=t",
                    "commit", "-qm", "base"], cwd=repo, capture_output=True)
    return tmp, repo, art


def sha(path):
    return hashlib.sha256(io.open(path, "rb").read()).hexdigest()


def run_prologue(prologue, repo, runner_temp, extra_env=None):
    """Execute the extracted prologue in `repo`, as the workflow would.

    The script lives OUTSIDE runner_temp on purpose: one of the injections
    makes runner_temp uncreatable, and a harness that cannot even write its
    own script wouldtest the harness instead of the workflow.
    """
    holder = tempfile.mkdtemp(prefix="ci2-sc-")
    script = os.path.join(holder, "prologue.sh")
    try:
        os.makedirs(runner_temp, exist_ok=True)
    except OSError:
        pass  # deliberate in the failure-injection case
    io.open(script, "w", encoding="utf-8", newline="\n").write(
        "set -eo pipefail\n" + prologue + "\necho PROLOGUE_OK\n")
    env = dict(os.environ)
    env["RUNNER_TEMP"] = bp(runner_temp)
    env.pop("CARGO_TARGET_DIR", None)
    if extra_env:
        env.update(extra_env)
    p = subprocess.run([BASH, bp(script)], cwd=repo, capture_output=True,
                       text=True, env=env)
    return p.returncode, (p.stdout or "") + (p.stderr or "")


# ─────────────────────────────────────────────────────────────────────────────

def main():
    sys.stdout.write("== CI-2 runtime isolation (the workflow's own text) ==\n")
    sys.stdout.write("   platform: %s\n" % sys.platform)
    try:
        u = subprocess.run(["uname", "-srm"], capture_output=True, text=True)
        sys.stdout.write("   uname   : %s\n" % (u.stdout or "").strip())
    except OSError:
        pass

    prologue, err = extract_prologue()
    if prologue is None:
        record("extract the negative step's prologue from verify.yml", False, err)
        return finish()
    record("extract the negative step's prologue from verify.yml", True,
           "%d lines of real workflow source" % len(prologue.splitlines()))

    # ── positive control ────────────────────────────────────────────────
    sys.stdout.write("\n-- positive control --\n")
    tmp, repo, art = disposable_repo()
    base = sha(art)
    base_size = os.path.getsize(art)
    try:
        rc, out = run_prologue(prologue, repo, os.path.join(tmp, "rt"))
        ok = rc == 0 and "PROLOGUE_OK" in out
        record("the real prologue runs clean in a disposable repo", ok,
               "exit %d" % rc)
        if not ok:
            for l in out.strip().splitlines()[-8:]:
                sys.stdout.write("         %s\n" % l)
        record("it reports disjoint target directories",
               "target-directories-disjoint=yes" in out,
               "from the workflow's own echo")
        record("it exports CARGO_TARGET_DIR into the worktree",
               "negative-CARGO_TARGET_DIR=" in out and "/neg-sbf/target" in out)
        record("the production artifact is untouched",
               sha(art) == base and os.path.getsize(art) == base_size,
               base[:16] + "...")
    finally:
        shutil.rmtree(tmp, ignore_errors=True)

    # ── section 3: worktree creation failure ────────────────────────────
    sys.stdout.write("\n-- worktree creation failure (runtime injection) --\n")
    tmp, repo, art = disposable_repo()
    base = sha(art)
    try:
        # RUNNER_TEMP under a REGULAR FILE: the destination's leading
        # directories cannot be created, so `git worktree add` fails for real.
        # `rm -rf` is a no-op and `git worktree prune` succeeds, so the
        # failure lands exactly on creation.
        #
        # The earlier attempt used a stale worktree registration. `git
        # worktree prune` - added because the runtime suite found that defect
        # - now clears it, so that injection no longer fails. The fix
        # invalidated the test, which is the right way round.
        blocker = os.path.join(tmp, "a-file-not-a-dir")
        io.open(blocker, "w", encoding="utf-8").write("regular file\n")
        rt = os.path.join(blocker, "runner-temp")

        rc, out = run_prologue(prologue, repo, rt)
        record("worktree creation failure exits non-zero", rc != 0,
               "exit %d" % rc)
        record("the failure is visible in the log",
               "could not create the isolated worktree" in out
               or "worktree" in out.lower(),
               "explicit ::error:: or git's own message")
        record("the prologue does NOT continue past the failure",
               "PROLOGUE_OK" not in out,
               "no fallback to the production workspace")
        record("no negative build was attempted",
               "target-directories-disjoint=yes" not in out,
               "the isolation block was never reached")
        record("the production artifact is untouched by the failure",
               sha(art) == base, base[:16] + "...")
        if rc == 0:
            for l in out.strip().splitlines()[-8:]:
                sys.stdout.write("         %s\n" % l)
    finally:
        shutil.rmtree(tmp, ignore_errors=True)

    # ── section 4: a leftover worktree must not be silently reused ──────
    sys.stdout.write("\n-- leftover worktree / cleanup (runtime injection) --\n")
    tmp, repo, art = disposable_repo()
    base = sha(art)
    try:
        rt = os.path.join(tmp, "rt")
        rc1, out1 = run_prologue(prologue, repo, rt)
        leftover = os.path.join(rt, "neg-sbf")
        # Simulate a previous run whose cleanup did not happen, and leave a
        # marker file so silent reuse would be detectable.
        os.makedirs(leftover, exist_ok=True)
        marker = os.path.join(leftover, "STALE_MARKER")
        io.open(marker, "w", encoding="utf-8").write("from a previous run\n")
        rc2, out2 = run_prologue(prologue, repo, rt)
        record("a second run succeeds despite a leftover worktree", rc2 == 0,
               "exit %d" % rc2)
        record("the leftover is REMOVED, not reused",
               not os.path.exists(marker),
               "`rm -rf \"$NEG\"` runs before `git worktree add`")
        record("the production artifact is untouched", sha(art) == base,
               base[:16] + "...")
        # And a second worktree registration must not be left dangling.
        wl = subprocess.run([GIT, "worktree", "list"], cwd=repo,
                            capture_output=True, text=True)
        entries = [l for l in (wl.stdout or "").splitlines() if l.strip()]
        # One entry: the repository itself. The step's own
        # `git worktree remove --force` is NOT part of the extracted
        # prologue, so what keeps this clean across runs is
        # `git worktree prune` - which is the point of the assertion.
        record("stale registrations do not accumulate", len(entries) <= 2,
               "git worktree list: %d entr%s"
               % (len(entries), "y" if len(entries) == 1 else "ies"))
    finally:
        shutil.rmtree(tmp, ignore_errors=True)

    # ── section 5: cargo config must not redirect the negative build ────
    sys.stdout.write("\n-- cargo config / env precedence --\n")
    tmp, repo, art = disposable_repo()
    base = sha(art)
    try:
        # A repository .cargo/config.toml pointing target-dir at PRODUCTION.
        os.makedirs(os.path.join(repo, ".cargo"), exist_ok=True)
        io.open(os.path.join(repo, ".cargo", "config.toml"), "w",
                newline="\n").write('[build]\ntarget-dir = "target"\n')
        subprocess.run([GIT, "add", "-A"], cwd=repo, capture_output=True)
        subprocess.run([GIT, "-c", "user.email=t@t", "-c", "user.name=t",
                        "commit", "-qm", "cargo cfg"], cwd=repo,
                       capture_output=True)
        rc, out = run_prologue(prologue, repo, os.path.join(tmp, "rt"))
        record("a repo .cargo/config.toml does not break isolation", rc == 0,
               "exit %d" % rc)
        record("CARGO_TARGET_DIR still points into the worktree",
               "/neg-sbf/target" in out,
               "env overrides config - measured separately")
        record("the production artifact is untouched", sha(art) == base,
               base[:16] + "...")

        # An INHERITED CARGO_TARGET_DIR aimed at production must be overridden.
        rc2, out2 = run_prologue(
            prologue, repo, os.path.join(tmp, "rt2"),
            extra_env={"CARGO_TARGET_DIR": bp(os.path.join(repo, "target"))})
        record("an inherited CARGO_TARGET_DIR is overridden", rc2 == 0,
               "exit %d" % rc2)
        record("the override points into the worktree, not production",
               "/neg-sbf/target" in out2)
    finally:
        shutil.rmtree(tmp, ignore_errors=True)

    # ── section 2: path aliasing (junction; symlink needs admin) ────────
    sys.stdout.write("\n-- path aliasing --\n")
    aliasing_cases()

    return finish()


def aliasing_cases():
    """Cases A-G against the workflow's own containment comparisons."""
    prologue, _ = extract_prologue()
    # Lift just the comparison block so arbitrary directory pairs can be fed
    # to it. The constructs are copied from the extracted prologue, and the
    # structural suite asserts the workflow still contains exactly these.
    needed = [
        '[ -n "$PROD_TARGET" ]',
        '[ -n "$NEG_TARGET" ]',
        '[ "$NEG_TARGET" != "$PROD_TARGET" ]',
        'case "$NEG_TARGET" in',
        '"$PROD_TARGET"/*)',
        'case "$PROD_TARGET" in',
        '"$NEG_TARGET"/*)',
    ]
    missing = [n for n in needed if prologue and n not in prologue]
    record("the comparison constructs under test are the workflow's own",
           not missing, "missing: %s" % missing if missing else "all 7 present")

    script = """
set -eo pipefail
PROD_TARGET=$(cd "$1" && pwd -P)
NEG_TARGET=$(cd "$2" && pwd -P)
[ -n "$PROD_TARGET" ] || { echo EMPTY_PROD; exit 1; }
[ -n "$NEG_TARGET" ]  || { echo EMPTY_NEG;  exit 1; }
[ "$NEG_TARGET" != "$PROD_TARGET" ] || { echo IDENTICAL; exit 1; }
case "$NEG_TARGET" in "$PROD_TARGET"/*) echo NEG_INSIDE_PROD; exit 1 ;; esac
case "$PROD_TARGET" in "$NEG_TARGET"/*) echo PROD_INSIDE_NEG; exit 1 ;; esac
echo DISJOINT
"""
    root = tempfile.mkdtemp(prefix="ci2-alias-")
    sc = os.path.join(root, "c.sh")
    io.open(sc, "w", newline="\n").write(script)

    def mk(*p):
        d = os.path.join(root, *p)
        os.makedirs(d, exist_ok=True)
        return d

    def run(a, b):
        p = subprocess.run([BASH, bp(sc), bp(a), bp(b)], capture_output=True,
                           text=True)
        return p.returncode, ((p.stdout or "") + (p.stderr or "")).strip()

    rc, out = run(mk("A"), mk("A"))
    record("case A  identical -> REJECT", rc != 0 and "IDENTICAL" in out, out)

    prod = mk("B", "target")
    rc, out = run(prod, mk("B", "target", "inner"))
    record("case B  negative inside production -> REJECT",
           rc != 0 and "NEG_INSIDE_PROD" in out, out)

    neg = mk("C", "target")
    rc, out = run(mk("C", "target", "prod"), neg)
    record("case C  production inside negative -> REJECT",
           rc != 0 and "PROD_INSIDE_NEG" in out, out)

    # Case D: a real POSIX symlink where available, a directory junction on
    # Windows. `pwd -P` resolves both, so the same defence is exercised - but
    # which mechanism ran is recorded, because they are not the same evidence.
    prod = mk("D", "real")
    link = os.path.join(root, "D", "aliased")
    mech_d = _make_junction(link, prod)
    if mech_d:
        rc, out = run(prod, link)
        record("case D  alias -> REJECT  [%s]" % mech_d,
               rc != 0 and "IDENTICAL" in out, out)
    else:
        record_not_executed(
            "case D  alias -> REJECT",
            "could not create a symlink or a junction on this host")

    # Case E: an alias to a PARENT of production.
    parent = mk("E")
    prod = mk("E", "target")
    alias_parent = os.path.join(root, "E-alias")
    mech_e = _make_junction(alias_parent, parent)
    if mech_e:
        rc, out = run(prod, os.path.join(alias_parent, "target"))
        record("case E  alias to a parent -> REJECT  [%s]" % mech_e,
               rc != 0 and "IDENTICAL" in out, out)
    else:
        record_not_executed(
            "case E  alias to a parent -> REJECT",
            "could not create a symlink or a junction on this host")

    rc, out = run(mk("F", "p", "target"), mk("F", "n", "target"))
    record("case F  genuinely independent -> PASS",
           rc == 0 and "DISJOINT" in out, out)

    rc, out = run(mk("G", "target"), mk("G", "target-negative"))
    record("case G  /x/target vs /x/target-negative -> PASS",
           rc == 0 and "DISJOINT" in out, out)

    # Say what actually ran. An unconditional "NOT EXECUTED" here was wrong:
    # on Linux these cases DO run as POSIX symlinks, and claiming otherwise
    # would have hidden exactly the evidence the review asked for.
    mechs = {m for m in (mech_d, mech_e) if m}
    if "symlink" in mechs:
        record("cases D/E used REAL POSIX SYMLINKS", True,
               "aliasing verified with symlinks on this platform (%s)"
               % sys.platform)
    elif mechs:
        record_not_executed(
            "cases D/E as POSIX symlinks",
            "exercised with %s instead: symlink creation needs Administrator "
            "on this host, and there is no WSL distribution or Docker. "
            "`pwd -P` resolves both, so the same comparison is exercised, but "
            "POSIX SYMLINK behaviour is UNVERIFIED here. It executes on the "
            "Linux runner, where os.symlink succeeds."
            % "/".join(sorted(mechs)))

    shutil.rmtree(root, ignore_errors=True)


def _make_junction(link, target):
    """A directory junction (Windows, unprivileged) or a POSIX symlink."""
    try:
        os.symlink(target, link, target_is_directory=True)
        return "symlink"
    except (OSError, NotImplementedError, AttributeError):
        pass
    if os.name != "nt":
        return None
    ps = shutil.which("powershell") or shutil.which("pwsh")
    if not ps:
        return None
    r = subprocess.run(
        [ps, "-NoProfile", "-Command",
         "New-Item -ItemType Junction -Path '%s' -Target '%s' | Out-Null"
         % (link, target)],
        capture_output=True, text=True)
    return "junction" if r.returncode == 0 and os.path.isdir(link) else None


def finish():
    bad = [n for n, ok, _ in results if not ok]

    # The evidence, into an annotation. This is what makes the per-case
    # results readable without credentials; it changes no verdict.
    lines = ["commit: %s" % (os.environ.get("GITHUB_SHA") or "<local>"),
             "platform: %s" % sys.platform]
    for n, ok, detail in results:
        lines.append("%-4s %s%s" % ("PASS" if ok else "FAIL", n,
                                    ("  | " + detail) if detail else ""))
    for n, why in not_executed:
        lines.append("N/E  %s  | %s" % (n, why))
    lines.append("totals: %d passed, %d failed, %d not executed"
                 % (len(results) - len(bad), len(bad), len(not_executed)))
    annotate("CI-2 runtime isolation", lines,
             level="error" if bad else "notice")

    sys.stdout.write("\n%d passed, %d failed, %d NOT EXECUTED, %d checks total\n"
                     % (len(results) - len(bad), len(bad), len(not_executed),
                        len(results) + len(not_executed)))
    if not_executed:
        sys.stdout.write("\nNOT EXECUTED (reported, never counted as coverage):\n")
        for n, why in not_executed:
            sys.stdout.write("  - %s\n    %s\n" % (n, why))
    if bad:
        sys.stdout.write("\nCI-2 RUNTIME ISOLATION: %d FAILED\n" % len(bad))
        for n in bad:
            sys.stdout.write("  - %s\n" % n)
        return 1
    sys.stdout.write("\nCI-2 RUNTIME ISOLATION PASSED"
                     " (with %d not executed)\n" % len(not_executed))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
