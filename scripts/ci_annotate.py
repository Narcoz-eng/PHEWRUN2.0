#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Emit GitHub Actions annotations, so evidence survives outside the log.

    from ci_annotate import annotate
    annotate("CI-2 isolation", ["case D  PASS  [symlink]", ...])

## Why this exists

Run #21 executed every CI-2 isolation case on Linux and exited 0, and the
per-case results were **unreadable**: the Actions logs API returns 403 and
artifact downloads 401 without credentials. So the strongest claim available
was "the step exited 0", which is not the per-case evidence the review asked
for, and the honest classification was INCONCLUSIVE.

Check-run **annotations are publicly readable**. Run #20's decisive evidence -
`expected >=108 passing tests, got 2` and the eight test binaries that never
ran - came from `GET /check-runs/{id}/annotations` with no credentials at all.

So evidence that matters goes into an annotation as well as the log. This does
not change any verdict, any exit code, or any control: it only makes a result
that already happened possible to read.

## Limits that shaped the design

GitHub caps annotations at 10 notice, 10 warning and 10 error **per step**, so
each caller emits ONE consolidated annotation rather than one per case.
Newlines must be percent-encoded as `%0A`, and `%`, `\\r` and `\\n` all need
escaping or the message is silently truncated at the first newline.

## What it deliberately does not do

It never changes an exit code and never emits `error` for a passing run. A
caller that wants a failure annotation asks for one explicitly - evidence
reporting must not be able to turn a pass into a fail or the reverse.
"""
import io
import os
import sys

MAX_LINES = 60          # keep a single annotation readable
LEVELS = ("notice", "warning", "error")


def in_actions():
    """Are we running inside GitHub Actions?"""
    return os.environ.get("GITHUB_ACTIONS", "").lower() == "true"


def _escape(text):
    """Percent-encode for an Actions workflow command.

    Order matters: `%` first, or the escapes introduced below get re-escaped.
    """
    return (text.replace("%", "%25")
                .replace("\r", "%0D")
                .replace("\n", "%0A"))


def annotate(title, lines, level="notice", stream=None):
    """Emit one consolidated annotation carrying `lines`.

    Outside Actions it prints a plain block instead, so local runs show the
    same content and the function is never a no-op that hides something.
    Returns the message body, for tests.
    """
    if level not in LEVELS:
        raise ValueError("level must be one of %r, got %r" % (LEVELS, level))
    out = stream or sys.stdout

    body = list(lines)
    if len(body) > MAX_LINES:
        kept = body[:MAX_LINES]
        kept.append("... %d more line(s) omitted from the annotation; the "
                    "full output is in the step log" % (len(body) - MAX_LINES))
        body = kept
    message = "\n".join(body)

    if in_actions():
        out.write("::%s title=%s::%s\n" % (level, title, _escape(message)))
    else:
        out.write("\n-- annotation (%s): %s --\n" % (level, title))
        for l in body:
            out.write("   %s\n" % l)
    out.flush()
    return message


def _self_test():
    import io as _io

    fails = []

    def check(name, got, want):
        if got != want:
            fails.append("%s:\n  got  %r\n  want %r" % (name, got, want))

    # Escaping, in the order that matters.
    check("percent first", _escape("100% done"), "100%25 done")
    check("newline", _escape("a\nb"), "a%0Ab")
    check("carriage return", _escape("a\r\nb"), "a%0D%0Ab")
    check("combined", _escape("50%\nnext"), "50%25%0Anext")
    check("no double escape", _escape("%0A"), "%250A")

    # In Actions: one line, workflow-command form, newlines encoded.
    os.environ["GITHUB_ACTIONS"] = "true"
    buf = _io.StringIO()
    annotate("T", ["a", "b"], stream=buf)
    emitted = buf.getvalue()
    check("single line in Actions", emitted.count("\n"), 1)
    check("command form", emitted.startswith("::notice title=T::"), True)
    check("newline encoded", "a%0Ab" in emitted, True)

    buf = _io.StringIO()
    annotate("T", ["x"], level="error", stream=buf)
    check("error level", buf.getvalue().startswith("::error title=T::"), True)

    # Outside Actions: a readable block, never silence.
    os.environ["GITHUB_ACTIONS"] = "false"
    buf = _io.StringIO()
    annotate("T", ["only"], stream=buf)
    check("plain block locally", "only" in buf.getvalue(), True)
    check("not a workflow command locally",
          "::notice" in buf.getvalue(), False)

    # Truncation is reported, never silent.
    buf = _io.StringIO()
    annotate("T", ["l%d" % i for i in range(MAX_LINES + 5)], stream=buf)
    check("truncation disclosed", "more line(s) omitted" in buf.getvalue(), True)

    # A bad level is rejected rather than silently downgraded.
    try:
        annotate("T", ["x"], level="critical", stream=_io.StringIO())
        fails.append("bad level was accepted")
    except ValueError:
        pass

    os.environ.pop("GITHUB_ACTIONS", None)

    if fails:
        for f in fails:
            print("FAIL " + f)
        print("\n%d failure(s)" % len(fails))
        return 1
    print("ci_annotate self-test: 13 checks passed")
    return 0


def _cli(argv):
    """Annotate from a file, for workflow steps.

        python3 scripts/ci_annotate.py --title T [--level L] [--tail N] FILE

    Reads FILE and emits its last `tail` lines as one annotation. Exits 0 even
    when the file is missing: this reports evidence and must never be the
    reason a step fails. The step's own exit code is the step's business.
    """
    title = "evidence"
    level = "notice"
    tail = 40
    path = None
    i = 0
    while i < len(argv):
        if argv[i] == "--title":
            title = argv[i + 1]; i += 2
        elif argv[i] == "--level":
            level = argv[i + 1]; i += 2
        elif argv[i] == "--tail":
            tail = int(argv[i + 1]); i += 2
        else:
            path = argv[i]; i += 1

    if path is None:
        sys.stderr.write("usage: ci_annotate.py --title T [--level L] "
                         "[--tail N] FILE\n")
        return 0
    try:
        text = io.open(path, encoding="utf-8", errors="replace").read()
    except OSError as e:
        annotate(title, ["could not read %s: %s" % (path, type(e).__name__)],
                 level="warning")
        return 0

    lines = [l.rstrip() for l in text.splitlines() if l.strip()]
    if not lines:
        annotate(title, ["%s is empty" % path], level="warning")
        return 0
    if len(lines) > tail:
        lines = (["... %d earlier line(s) omitted; full output in the step log"
                  % (len(lines) - tail)] + lines[-tail:])
    try:
        annotate(title, lines, level=level)
    except ValueError:
        annotate(title, lines, level="notice")
    return 0


if __name__ == "__main__":
    if len(sys.argv) > 1 and sys.argv[1] != "--self-test":
        raise SystemExit(_cli(sys.argv[1:]))
    raise SystemExit(_self_test())
