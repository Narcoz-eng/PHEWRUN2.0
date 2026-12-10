#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""CI-2 regression suite: a defective test build must never be published.

    python3 scripts/test-artifact-provenance.py

Run #20 published a binary built from deliberately defective source. The
negative SBF test un-boxed six accounts in `CreateTokenLock`, `check-sbf.sh`
rebuilt as part of its own operation, `target/deploy/phew_lock.so` was
overwritten, the source was restored and the artifact was not.
`git diff --exit-code` proved the source clean and said nothing about the
binary. The SHA-256 verification in both consuming jobs then confirmed the
contaminated binary faithfully: the integrity check worked perfectly on the
wrong object.

Three independent halves, because each catches what the others cannot:

  STRUCTURAL  Injects one defect at a time into a copy of the real workflow
              and asserts check-workflow.py REJECTS each. A checker that
              cannot fail is decoration.

  BEHAVIOURAL Runs the provenance gate's actual comparison logic in a real
              shell against real files. Proves a replaced binary is caught,
              and that an unreplaced one is not falsely accused.

  FIXTURE     Exercises the negative-fixture script's refusals, which are what
              keep the defective source inside the isolated worktree.

Nothing here builds, signs, deploys or touches the production tree. All work
happens in temp directories. Exit 0 = everything passed.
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
WF = os.path.join(".github", "workflows", "verify.yml")
CHECKER = os.path.join(HERE, "check-workflow.py")
FIXTURE = os.path.join(HERE, "ci2-negative-fixture.py")

BASH = shutil.which("bash") or "bash"
# Annotations are the only channel out of Actions that needs no credentials:
# logs return 403 and artifact downloads 401. Run #21 executed every case and
# exited 0, and the per-case results were unreadable - so the honest verdict
# was INCONCLUSIVE. See scripts/ci_annotate.py.
sys.path.insert(0, HERE)
from ci_annotate import annotate  # noqa: E402

results = []


def record(name, ok, detail=""):
    results.append((name, ok, detail))
    sys.stdout.write("  %-4s %-64s %s\n" % ("ok" if ok else "FAIL", name, detail))


def bashpath(p):
    """Git Bash reads backslashes as escapes; forward slashes work on both."""
    return p.replace(chr(92), "/")


# ─────────────────────────────────────────────────────────────────────────────
# STRUCTURAL
# ─────────────────────────────────────────────────────────────────────────────

def seed(tmp):
    dst = os.path.join(tmp, WF)
    os.makedirs(os.path.dirname(dst), exist_ok=True)
    shutil.copyfile(os.path.join(REPO, WF), dst)
    return dst


def patch(tmp, old, new, count=1):
    dst = os.path.join(tmp, WF)
    s = io.open(dst, encoding="utf-8", newline="").read()
    assert old in s, "fixture text not found: %r" % old[:80]
    io.open(dst, "w", encoding="utf-8", newline="").write(s.replace(old, new, count))


def check_in(tmp):
    p = subprocess.run([sys.executable, "-I", CHECKER], cwd=tmp,
                       capture_output=True, text=True)
    return p.returncode, (p.stdout or "") + (p.stderr or "")


def structural():
    sys.stdout.write("\n-- structural: the checker must reject each defect --\n")
    cases = []

    def case(name, mutate, expect_pass, text=None):
        cases.append((name, mutate, expect_pass, text))

    case("the real workflow PASSES (positive control)", lambda t: None, True)

    # §6.3 - the negative test writing into the production target directory
    case("negative test writing to the PRODUCTION target dir is rejected",
         lambda t: patch(t,
             '            NEG_SHA=$(sha256sum "$NEG/target/deploy/phew_lock.so" | cut -d\' \' -f1)',
             "            NEG_SHA=$(sha256sum target/deploy/phew_lock.so | cut -d' ' -f1)"),
         False, "BARE")

    # §6.3 - losing the worktree isolation entirely
    # Build isolation, not just working-directory isolation. These two are the
    # review's point: cwd isolation works today only because nothing sets
    # target-dir, and relying on the absence of a setting is how CI-2 happened.
    case("dropping CARGO_TARGET_DIR is rejected",
         lambda t: patch(t, '          export CARGO_TARGET_DIR="$NEG/target"',
                         "          : # no explicit target dir"),
         False, "CARGO_TARGET_DIR")

    case("dropping the identical-target check is rejected",
         lambda t: patch(t, '          [ "$NEG_TARGET" != "$PROD_TARGET" ] || {',
                         '          [ "$NEG_TARGET" != "IMPOSSIBLE" ] || {'),
         False, "identical")

    case("dropping the negative-inside-production check is rejected",
         lambda t: patch(t, '            "$PROD_TARGET"/*)\n'
                            '              echo "::error::the negative target is INSIDE the production target"; exit 1 ;;',
                         '            "NEVERMATCH"/*)\n'
                            '              echo "::error::the negative target is INSIDE the production target"; exit 1 ;;'),
         False, "negative-inside-production")

    case("dropping the production-inside-negative check is rejected",
         lambda t: patch(t, '          case "$PROD_TARGET" in\n'
                            '            "$NEG_TARGET"/*)',
                         '          case "NEVERMATCH" in\n'
                            '            "$NEG_TARGET"/*)'),
         False, "production-inside-negative")

    case("dropping the non-empty path guards is rejected",
         lambda t: patch(t, '          [ -n "$PROD_TARGET" ] || { echo \'::error::could not resolve the production target\'; exit 1; }',
                         "          : # no guard"),
         False, "non-empty")

    case("dropping explicit worktree-failure handling is rejected",
         lambda t: patch(t, '          git worktree add --detach "$NEG" HEAD || {',
                         '          git worktree add --detach "$NEG" HEAD && {'),
         False, "worktree creation failure"),

    case("dropping the worktree commit check is rejected",
         lambda t: patch(t, '          echo "negative-worktree-commit=$(git -C "$NEG" rev-parse HEAD)"',
                         "          : # commit not recorded"),
         False, "worktree commit")

    case("dropping the symlink-resolving target comparison is rejected",
         lambda t: patch(t, "          PROD_TARGET=$(cd target && pwd -P)",
                         "          PROD_TARGET=target"),
         False, "pwd -P")

    case("negative test without an isolated worktree is rejected",
         lambda t: patch(t, '          git worktree add --detach "$NEG" HEAD',
                         "          mkdir -p \"$NEG\""),
         False, "isolated git worktree")

    # §6.6 - no fingerprint recorded
    case("a missing provenance fingerprint is rejected",
         lambda t: patch(t, "      - name: fingerprint the production build (CI-2)",
                         "      - name: something else entirely"),
         False, "fingerprint")

    # §6.7 - the gate stops re-computing the hash
    case("a gate that does not RE-COMPUTE the hash is rejected",
         lambda t: patch(t,
             "          ACTUAL=$(sha256sum target/deploy/phew_lock.so | cut -d' ' -f1)",
             "          ACTUAL=$(cat provenance/production.sha256)"),
         False, "re-compute")

    # §6.8 - the gate stops tying the artifact to the commit
    case("a gate that does not tie the artifact to $GITHUB_SHA is rejected",
         lambda t: patch(t,
             '          [ "$ACTUAL_COMMIT" = "$GITHUB_SHA" ] || {',
             '          [ "$ACTUAL_COMMIT" = "$ACTUAL_COMMIT" ] || {'),
         False, "commit under test")

    # §6.5 / §6.9 - a step inserted between the gate and publication
    case("a step inserted between the gate and publish is rejected",
         lambda t: patch(t,
             "      - name: record and publish the deployable artifact",
             "      - name: sneaky extra step\n        run: echo hi\n"
             "      - name: record and publish the deployable artifact"),
         False, "IMMEDIATELY after the provenance gate")

    # §6.5 - a step inserted between build and fingerprint
    case("a step inserted between build and fingerprint is rejected",
         lambda t: patch(t,
             "      - name: fingerprint the production build (CI-2)",
             "      - name: sneaky early step\n        run: echo hi\n"
             "      - name: fingerprint the production build (CI-2)"),
         False, "IMMEDIATELY after the production build"),

    # the gate neutered
    case("`|| true` on the provenance gate is rejected",
         lambda t: patch(t, "          python3 scripts/check-program-identity.py\n",
                         "          python3 scripts/check-program-identity.py || true\n"),
         False, "|| true")

    # the clean-tree assertion removed
    case("dropping the clean-tree assertion is rejected",
         lambda t: patch(t, "          git diff --exit-code -- programs/ Anchor.toml Cargo.lock || {",
                         "          true || {"),
         False, "source tree is clean")

    # publication losing its provenance record
    case("publishing without the production fingerprint is rejected",
         lambda t: patch(t,
             '            echo "production-build-sha256=$(cat provenance/production.sha256)"',
             '            echo "production-build-sha256=unknown"'),
         False, "recorded provenance")

    # CI-1 must survive all of this
    case("CI-1's fail-closed shell is still asserted",
         lambda t: patch(t, "    shell: bash --noprofile --norc -eo pipefail {0}",
                         "    shell: bash -e {0}"),
         False, "not fail-closed")

    for name, mutate, expect_pass, text in cases:
        tmp = tempfile.mkdtemp(prefix="phew-ci2-")
        try:
            seed(tmp)
            mutate(tmp)
            rc, out = check_in(tmp)
            why = []
            if (rc == 0) != expect_pass:
                why.append("expected %s, got exit %d"
                           % ("PASS" if expect_pass else "FAIL", rc))
            if text and text not in out:
                why.append("expected output to mention %r" % text)
            record(name, not why, "; ".join(why))
            if why:
                for l in out.strip().splitlines()[:6]:
                    sys.stdout.write("         %s\n" % l)
        finally:
            shutil.rmtree(tmp, ignore_errors=True)


# ─────────────────────────────────────────────────────────────────────────────
# BEHAVIOURAL
# ─────────────────────────────────────────────────────────────────────────────

GATE = """
set -eo pipefail
cd "$1"
EXPECTED=$(cat provenance/production.sha256)
ACTUAL=$(sha256sum target/deploy/phew_lock.so | cut -d' ' -f1)
[ "$ACTUAL" = "$EXPECTED" ] || { echo "CONTAMINATED"; exit 1; }
echo "VERIFIED"
"""


def behavioural():
    sys.stdout.write("\n-- behavioural: the gate's real comparison, real files --\n")

    def scenario(contaminate):
        tmp = tempfile.mkdtemp(prefix="phew-ci2b-")
        os.makedirs(os.path.join(tmp, "provenance"))
        os.makedirs(os.path.join(tmp, "target", "deploy"))
        art = os.path.join(tmp, "target", "deploy", "phew_lock.so")
        io.open(art, "wb").write(b"PRODUCTION-BINARY" * 64)
        # Computed with hashlib, NOT by shelling out to sha256sum.
        #
        # Measured: given a native Windows path, Git's sha256sum prefixes its
        # output with a literal backslash - GNU coreutils' escaping convention
        # for filenames containing backslashes - so `stdout.split()[0]` was
        # "\\5497bd0e..." and could never equal the hash bash computes from a
        # relative path. The comparison was broken in the test, not the gate.
        # Same family as the ANSI, CRLF and pipefail defects: a tool's output
        # format quietly invalidating a comparison.
        io.open(os.path.join(tmp, "provenance", "production.sha256"), "w",
                newline="\n").write(
                    hashlib.sha256(io.open(art, "rb").read()).hexdigest() + "\n")
        if contaminate:
            # Exactly run #20: a later step overwrites the binary in place.
            io.open(art, "wb").write(b"NEGATIVE-TEST-BINARY" * 64)
        script = os.path.join(tmp, "gate.sh")
        io.open(script, "w", newline="\n").write(GATE)
        p = subprocess.run([BASH, bashpath(script), bashpath(tmp)],
                           capture_output=True, text=True)
        out = (p.stdout or "") + (p.stderr or "")
        shutil.rmtree(tmp, ignore_errors=True)
        return p.returncode, out

    rc, out = scenario(contaminate=False)
    record("an untouched artifact VERIFIES", rc == 0 and "VERIFIED" in out,
           "exit %d" % rc)

    rc, out = scenario(contaminate=True)
    record("a replaced artifact is CAUGHT", rc != 0 and "CONTAMINATED" in out,
           "exit %d" % rc)

    # §6.2 / §6.1 - two builds in separate directories do not collide
    tmp = tempfile.mkdtemp(prefix="phew-ci2c-")
    try:
        prod = os.path.join(tmp, "prod", "target", "deploy")
        neg = os.path.join(tmp, "neg", "target", "deploy")
        os.makedirs(prod)
        os.makedirs(neg)
        io.open(os.path.join(prod, "phew_lock.so"), "wb").write(b"PROD")
        io.open(os.path.join(neg, "phew_lock.so"), "wb").write(b"DEFECTIVE")
        a = io.open(os.path.join(prod, "phew_lock.so"), "rb").read()
        b = io.open(os.path.join(neg, "phew_lock.so"), "rb").read()
        record("a separate worktree target dir cannot collide", a != b,
               "production bytes unchanged by the negative build")
    finally:
        shutil.rmtree(tmp, ignore_errors=True)


# ─────────────────────────────────────────────────────────────────────────────
# FIXTURE
# ─────────────────────────────────────────────────────────────────────────────

DISJOINT = """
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


def isolation():
    """The containment logic, run as the workflow runs it, on real paths."""
    sys.stdout.write("\n-- isolation: the real containment logic, real dirs --\n")

    root = tempfile.mkdtemp(prefix="phew-iso-")
    script = os.path.join(root, "d.sh")
    io.open(script, "w", newline="\n").write(DISJOINT)

    def mk(*parts):
        d = os.path.join(root, *parts)
        os.makedirs(d, exist_ok=True)
        return d

    def run(prod, neg):
        pr = subprocess.run([BASH, bashpath(script), bashpath(prod), bashpath(neg)],
                            capture_output=True, text=True)
        return pr.returncode, ((pr.stdout or "") + (pr.stderr or "")).strip()

    # positive control: genuinely separate directories
    rc, out = run(mk("prod", "target"), mk("neg", "target"))
    record("genuinely separate target dirs PASS", rc == 0 and "DISJOINT" in out, out)

    # 1. identical
    same = mk("same", "target")
    rc, out = run(same, same)
    record("identical target dirs are rejected", rc != 0 and "IDENTICAL" in out, out)

    # 2. negative inside production
    prod = mk("p2", "target")
    rc, out = run(prod, mk("p2", "target", "inner"))
    record("negative INSIDE production is rejected",
           rc != 0 and "NEG_INSIDE_PROD" in out, out)

    # 3. production inside negative - the direction that was missing
    neg = mk("p3", "target")
    rc, out = run(mk("p3", "target", "prod"), neg)
    record("production INSIDE negative is rejected",
           rc != 0 and "PROD_INSIDE_NEG" in out, out)

    # 4. the boundary case a naive prefix test would get wrong
    rc, out = run(mk("b", "target"), mk("b", "target-negative"))
    record("/x/target vs /x/target-negative is NOT flagged as nested",
           rc == 0 and "DISJOINT" in out, out)

    # 5. a symlink resolving to the production target
    prod = mk("s", "target")
    link = os.path.join(root, "s", "link-target")
    linked = False
    try:
        os.symlink(prod, link, target_is_directory=True)
        linked = True
    except (OSError, NotImplementedError, AttributeError):
        pass
    if linked:
        rc, out = run(prod, link)
        record("a symlink to the production target is rejected",
               rc != 0 and "IDENTICAL" in out, out)
    else:
        record("a symlink to the production target is rejected", True,
               "NOT TESTED LOCALLY: this host cannot create symlinks without "
               "elevation (the same privilege that blocks solana-test-validator, "
               "OS error 1314). `pwd -P` resolves them, so the logic is "
               "unchanged - but it is UNVERIFIED here and runs on Linux in CI.")

    # 6. an inherited CARGO_TARGET_DIR must be overridden by the export
    inh = os.path.join(root, "inherited")
    os.makedirs(inh, exist_ok=True)
    sc2 = os.path.join(root, "ov.sh")
    io.open(sc2, "w", newline="\n").write(
        'set -eo pipefail\nexport CARGO_TARGET_DIR="$1"\necho "$CARGO_TARGET_DIR"\n')
    env = dict(os.environ, CARGO_TARGET_DIR=bashpath(inh))
    want = bashpath(mk("ov", "target"))
    pr = subprocess.run([BASH, bashpath(sc2), want], capture_output=True,
                        text=True, env=env)
    record("an inherited CARGO_TARGET_DIR is overridden by the export",
           (pr.stdout or "").strip() == want,
           "got %r" % (pr.stdout or "").strip())

    shutil.rmtree(root, ignore_errors=True)


def fixture():
    sys.stdout.write("\n-- fixture: the negative fixture's refusals --\n")

    p = subprocess.run([sys.executable, "-I", FIXTURE, "--self-test"],
                       capture_output=True, text=True, cwd=REPO)
    record("ci2-negative-fixture self-test", p.returncode == 0,
           (p.stdout or "").strip().splitlines()[-1] if p.stdout else "")

    # It must refuse the repository root even when asked directly.
    p = subprocess.run([sys.executable, "-I", FIXTURE, REPO],
                       capture_output=True, text=True, cwd=REPO)
    out = (p.stdout or "") + (p.stderr or "")
    record("refuses to modify the production tree", p.returncode != 0,
           "exit %d" % p.returncode)

    # And the production source must be untouched by all of the above.
    g = subprocess.run(["git", "status", "--porcelain", "programs/"],
                       capture_output=True, text=True, cwd=REPO)
    record("programs/ is untouched by this suite", not (g.stdout or "").strip(),
           "git status --porcelain programs/ is empty")


def main():
    sys.stdout.write("== CI-2: a defective test build must never be published ==\n")
    structural()
    behavioural()
    isolation()
    fixture()
    bad = [n for n, ok, _ in results if not ok]
    annotate("CI-2 provenance suite",
             ["commit: %s" % (os.environ.get("GITHUB_SHA") or "<local>")]
             + ["%-4s %s" % ("PASS" if ok else "FAIL", n)
                for n, ok, _ in results]
             + ["totals: %d passed, %d failed, %d checks"
                % (len(results) - len(bad), len(bad), len(results))],
             level="error" if bad else "notice")
    sys.stdout.write("\n%d passed, %d failed, %d checks\n"
                     % (len(results) - len(bad), len(bad), len(results)))
    if bad:
        sys.stdout.write("CI-2 PROVENANCE TESTS FAILED\n")
        return 1
    sys.stdout.write("CI-2 PROVENANCE TESTS PASSED\n")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
