#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Apply the SBF negative-test fixture inside an ISOLATED worktree.

    python3 scripts/ci2-negative-fixture.py <worktree-dir>
    python3 scripts/ci2-negative-fixture.py --self-test

CI-2. The SBF stack gate's negative test must prove the gate REJECTS a
reachable stack overflow, which means actually building one. Run #20 showed
what happens when that build shares a workspace with the production one:
`check-sbf.sh` runs `cargo build-sbf`, `target/deploy/phew_lock.so` was
overwritten with the defective binary, the source was restored, and the
publish step shipped it. `git diff --exit-code` proved the source clean and
said nothing about the artifact.

So this refuses to touch anything outside the directory it is given:

* the target path must be INSIDE the given worktree;
* the worktree must not be the current working directory;
* the worktree must not be the repository root.

It un-boxes six accounts in `CreateTokenLock`, reintroducing the overflow that
boxing fixed. If any substitution does not apply it exits non-zero rather than
producing a half-applied fixture, because a fixture that silently stops
matching would make the negative test pass for the wrong reason - it would
"correctly reject" a defect it never introduced.

Writes only to <worktree>/programs/phew-lock/src/lib.rs. Never to the
production tree, never to target/, and it builds nothing.
"""
import io
import os
import sys

REL = os.path.join("programs", "phew-lock", "src", "lib.rs")

# Each pair reintroduces one heap-boxed account into the stack frame.
SUBSTITUTIONS = [
    ("pub config: Box<Account<'info, GlobalConfig>>,",
     "pub config: Account<'info, GlobalConfig>,"),
    ("pub position: Box<Account<'info, LockPosition>>,",
     "pub position: Account<'info, LockPosition>,"),
    ("pub mint: Box<InterfaceAccount<'info, Mint>>,",
     "pub mint: InterfaceAccount<'info, Mint>,"),
    ("pub depositor_ata: Box<InterfaceAccount<'info, TokenAccount>>,",
     "pub depositor_ata: InterfaceAccount<'info, TokenAccount>,"),
    ("pub vault: Box<InterfaceAccount<'info, TokenAccount>>,",
     "pub vault: InterfaceAccount<'info, TokenAccount>,"),
    ("pub mint_allow: Option<Box<Account<'info, MintAllow>>>,",
     "pub mint_allow: Option<Account<'info, MintAllow>>,"),
]


def apply_fixture(text):
    """Return (new_text, applied). Pure, so the refusals are testable."""
    applied = 0
    for a, b in SUBSTITUTIONS:
        if a in text:
            text = text.replace(a, b)
            applied += 1
    return text, applied


def guard(worktree):
    """Refuse to write anywhere that could be the production tree."""
    wt = os.path.realpath(worktree)
    here = os.path.realpath(os.getcwd())
    repo = os.path.realpath(os.path.dirname(os.path.dirname(
        os.path.abspath(__file__))))

    if not os.path.isdir(wt):
        return "not a directory: %s" % wt
    if wt == here:
        return ("refusing to run in the current working directory (%s): the "
                "whole point is isolation from the production workspace" % wt)
    if wt == repo:
        return ("refusing to run in the repository root (%s): that is the "
                "production tree" % repo)
    target = os.path.join(wt, REL)
    if not os.path.isfile(target):
        return "no %s under %s" % (REL, wt)
    if not os.path.realpath(target).startswith(wt + os.sep):
        return "resolved target escapes the worktree: %s" % target
    return None


def main(argv):
    if len(argv) < 2:
        sys.stderr.write(__doc__)
        return 2
    worktree = argv[1]

    problem = guard(worktree)
    if problem:
        sys.stderr.write("CI-2 fixture refused: %s\n" % problem)
        return 1

    target = os.path.join(worktree, REL)
    text = io.open(target, encoding="utf-8", newline="").read()
    new, applied = apply_fixture(text)

    if applied != len(SUBSTITUTIONS):
        sys.stderr.write(
            "CI-2 fixture refused: expected %d substitutions, matched %d. The "
            "fixture no longer matches the source, so the negative test would "
            "pass for the wrong reason - it would reject a defect it never "
            "introduced. Update SUBSTITUTIONS deliberately.\n"
            % (len(SUBSTITUTIONS), applied))
        return 1

    io.open(target, "w", encoding="utf-8", newline="").write(new)
    print("CI-2 negative fixture applied: %d substitutions in %s"
          % (applied, target))
    return 0


def _self_test():
    import shutil
    import tempfile

    fails = []

    def check(name, got, want):
        if got != want:
            fails.append("%s: got %r want %r" % (name, got, want))

    src = "\n".join(a for a, _ in SUBSTITUTIONS)
    new, n = apply_fixture(src)
    check("applies all six", n, len(SUBSTITUTIONS))
    check("no Box left", "Box<" in new, False)

    # A source that has already been un-boxed matches nothing.
    _, n2 = apply_fixture(new)
    check("idempotent source matches nothing", n2, 0)

    # Partial source is detected by the caller via the count.
    _, n3 = apply_fixture(SUBSTITUTIONS[0][0])
    check("partial match counted", n3, 1)

    # Guards.
    tmp = tempfile.mkdtemp(prefix="ci2-")
    try:
        check("missing lib.rs refused",
              guard(tmp) is not None and "no programs" in guard(tmp), True)
        os.makedirs(os.path.join(tmp, "programs", "phew-lock", "src"))
        io.open(os.path.join(tmp, REL), "w", encoding="utf-8").write("x")
        check("valid worktree accepted", guard(tmp), None)
        check("cwd refused", guard(os.getcwd()) is not None, True)

        # The repo-root branch must be tested from a DIFFERENT cwd, otherwise
        # the cwd guard fires first and this asserts nothing. Both refusals are
        # correct; only one of them is the branch under test.
        repo = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
        prev = os.getcwd()
        try:
            os.chdir(tmp)
            g = guard(repo)
            check("repo root refused", g is not None, True)
            check("repo root refused AS the production tree",
                  "production tree" in (g or ""), True)
        finally:
            os.chdir(prev)
        check("nonexistent refused",
              guard(os.path.join(tmp, "nope")) is not None, True)
    finally:
        shutil.rmtree(tmp, ignore_errors=True)

    if fails:
        for f in fails:
            print("FAIL " + f)
        print("\n%d failure(s)" % len(fails))
        return 1
    print("ci2-negative-fixture self-test: 10 checks passed")
    return 0


if __name__ == "__main__":
    if len(sys.argv) > 1 and sys.argv[1] == "--self-test":
        sys.exit(_self_test())
    sys.exit(main(sys.argv))
