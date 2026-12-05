#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Program identity gate (F-10).

Asserts that every place the program ID appears agrees with the approved
identity in `docs/security/program-identity.json`, AND that the 32-byte
identity actually compiled into the artifact is that same value.

Required by the owner decision of 2026-12-03 §4. The binary check decodes
base58 to 32 raw bytes and searches the ELF for that byte sequence; it does
NOT rely on finding a base58 string in the binary, because the compiler does
not emit one (measured: 0 occurrences of either address as ASCII).

    python3 scripts/check-program-identity.py [--root DIR] [--keypair PATH]
                                              [--expect ADDRESS]

Exit 0 = every check passed. Exit 1 = a mismatch, a stale identity, or an
unresolved identity decision. Exit 2 = the gate could not run.

On --keypair: verifies that a program keypair's PUBLIC address equals the
approved identity. Reads only bytes 32..64 of the file - the public half, the
same bytes `solana-keygen pubkey` prints. The secret half is never read into a
comparison, never printed and never written anywhere. This check is OPT-IN and
is skipped when no path is given, because `cargo build-sbf` generates a
throwaway keypair in CI that can never match an owner-held address; making it
unconditional would make CI permanently red for a non-defect. See
docs/security/program-identity-gate.md §4.

On --expect: compares the keypair's public address against an address given
on the command line INSTEAD of the manifest's program_id. This exists for
exactly one situation: the owner has generated the fresh identity and needs
to confirm, before any source change, that the public address they sent
matches the key they hold. At that moment the manifest still records the
retired identity, so the default comparison would fail for an uninteresting
reason and tell the owner nothing. --expect retargets check 7 and nothing
else: the configuration and artifact checks still compare against the
manifest. It is not used in CI.
"""
import io
import json
import os
import re
import sys

ALPHABET = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz"
B58_RE = re.compile(r"[1-9A-HJ-NP-Za-km-z]{32,44}")

MANIFEST = os.path.join("docs", "security", "program-identity.json")
ARTIFACT = os.path.join("target", "deploy", "phew_lock.so")

# Files scanned for program-ID literals. Every base58 string in these that is
# neither the approved identity nor a known foreign program is a failure, which
# is what catches a stale identity left behind after a migration.
SCANNED = [
    os.path.join("programs", "phew-lock", "src", "lib.rs"),
    "Anchor.toml",
    os.path.join("tests", "integration", "src", "lib.rs"),
    os.path.join("tests", "integration", "tests", "smoke.rs"),
    os.path.join("tests", "integration", "tests", "protocol.rs"),
    os.path.join("tests", "validator", "src", "enc.rs"),
    os.path.join("tests", "validator", "src", "lib.rs"),
    os.path.join("tests", "validator", "src", "rpc.rs"),
    os.path.join(".github", "workflows", "verify.yml"),
]

# Sources that must each state the identity explicitly. A source that stops
# mentioning it at all is a failure too: silence is how a half-finished
# migration passes.
REQUIRED = {
    os.path.join("programs", "phew-lock", "src", "lib.rs"): (
        re.compile(r'declare_id!\(\s*"([1-9A-HJ-NP-Za-km-z]+)"\s*\)'),
        "declare_id!",
    ),
    "Anchor.toml": (
        re.compile(r'^\s*phew_lock\s*=\s*"([1-9A-HJ-NP-Za-km-z]+)"', re.M),
        "[programs.*] phew_lock",
    ),
    os.path.join("tests", "integration", "src", "lib.rs"): (
        re.compile(r'LOCK_ID\s*:\s*&str\s*=\s*"([1-9A-HJ-NP-Za-km-z]+)"'),
        "LOCK_ID",
    ),
    os.path.join("tests", "validator", "src", "enc.rs"): (
        re.compile(r'LOCK_ID\s*:\s*&str\s*=\s*"([1-9A-HJ-NP-Za-km-z]+)"'),
        "LOCK_ID",
    ),
}

_P = 2 ** 255 - 19
_D = 37095705934669439343138083508754565189542113879843219016388785533085940283555


class Report:
    def __init__(self):
        self.failed = False
        self.unverified = []

    def ok(self, what, detail=""):
        sys.stdout.write("  ok       %-46s %s\n" % (what, detail))

    def skip(self, what, detail=""):
        self.unverified.append(what)
        sys.stdout.write("  SKIP     %-46s %s\n" % (what, detail))

    def fail(self, what, detail=""):
        self.failed = True
        sys.stdout.write("  FAIL     %-46s %s\n" % (what, detail))


def b58decode_32(s):
    n = 0
    for ch in s:
        i = ALPHABET.find(ch)
        if i < 0:
            raise ValueError("not base58: %r" % ch)
        n = n * 58 + i
    if n >= 1 << 256:
        raise ValueError("decodes to more than 32 bytes")
    return n.to_bytes(32, "big")


def b58encode(b):
    n = int.from_bytes(b, "big")
    out = ""
    while n:
        n, r = divmod(n, 58)
        out = ALPHABET[r] + out
    pad = 0
    for ch in b:
        if ch:
            break
        pad += 1
    return "1" * pad + (out or "")


def on_curve(pk):
    y = int.from_bytes(pk, "little") & ((1 << 255) - 1)
    if y >= _P:
        return False
    u = (y * y - 1) % _P
    v = (_D * y * y + 1) % _P
    x2 = u * pow(v, _P - 2, _P) % _P
    return x2 == 0 or pow(x2, (_P - 1) // 2, _P) == 1


def read(root, rel):
    path = os.path.join(root, rel)
    if not os.path.exists(path):
        return None
    return io.open(path, encoding="utf-8", newline="").read()


def main(argv):
    root = "."
    keypair = os.environ.get("PHEW_PROGRAM_KEYPAIR") or None
    expect = None
    i = 1
    while i < len(argv):
        if argv[i] == "--root":
            root = argv[i + 1]; i += 2
        elif argv[i] == "--keypair":
            keypair = argv[i + 1]; i += 2
        elif argv[i] == "--expect":
            expect = argv[i + 1]; i += 2
        else:
            sys.stderr.write("unknown argument: %s\n" % argv[i])
            return 2

    if expect is not None:
        # Validated exactly as the manifest's own identity is, so that a
        # mistyped ceremony argument cannot be mistaken for a key mismatch.
        try:
            if b58encode(b58decode_32(expect)) != expect:
                raise ValueError('non-canonical base58 encoding')
        except ValueError as e:
            sys.stderr.write('FAIL: --expect is not a valid program address: %s' % e)
            sys.stderr.write(chr(10))
            return 2

    sys.stdout.write("== program identity gate ==\n")

    raw = read(root, MANIFEST)
    if raw is None:
        sys.stderr.write("FAIL: manifest not found: %s\n" % MANIFEST)
        return 2
    try:
        m = json.loads(raw)
    except ValueError as e:
        sys.stderr.write("FAIL: manifest is not valid JSON: %s\n" % e)
        return 2

    r = Report()

    # ── 1. the approved identity itself ───────────────────────────────────
    approved = m.get("program_id")
    if not isinstance(approved, str) or not approved:
        r.fail("manifest program_id", "missing or not a string")
        return 1

    try:
        approved_bytes = b58decode_32(approved)
    except ValueError as e:
        r.fail("program_id is valid base58", str(e))
        return 1

    if b58encode(approved_bytes) != approved:
        r.fail("program_id round-trips", "non-canonical base58 encoding")
    else:
        r.ok("program_id is canonical base58, 32 bytes", approved)

    if not on_curve(approved_bytes):
        r.fail("program_id is on the ed25519 curve",
               "off-curve: no keypair can ever exist for it")
    else:
        r.ok("program_id is on the ed25519 curve")

    # ── 2. the decision must be settled ───────────────────────────────────
    status = m.get("status")
    if status == "FINAL":
        if not m.get("approved_at") or not m.get("approved_by"):
            r.fail("status FINAL requires approved_at and approved_by",
                   "status is FINAL but the approval fields are empty")
        else:
            r.ok("identity decision is FINAL",
                 "%s by %s" % (m["approved_at"], m["approved_by"]))
    else:
        r.fail("identity decision is FINAL",
               "status=%s - F-10 is unresolved, so no identity is approved yet"
               % status)

    # ── 3. retired identities must not be the approved one ────────────────
    retired = {d["program_id"]: d.get("reason", "")
               for d in m.get("retired_identities", [])
               if d.get("program_id") != approved}
    foreign = m.get("foreign_program_ids", {})

    # ── 4. every required source states the identity ──────────────────────
    for rel, (rx, label) in sorted(REQUIRED.items()):
        text = read(root, rel)
        if text is None:
            r.fail("%s: %s" % (rel, label), "file not found")
            continue
        hits = rx.findall(text)
        if not hits:
            r.fail("%s: %s" % (rel, label), "no identity found - a source that "
                   "stops declaring it is how a half-migration passes")
        elif any(h != approved for h in hits):
            bad = sorted(set(h for h in hits if h != approved))
            r.fail("%s: %s" % (rel, label),
                   "states %s, approved is %s" % (", ".join(bad), approved))
        else:
            r.ok("%s: %s" % (rel, label), "matches")

    # ── 5. no stale or unknown identity anywhere in the scanned set ───────
    for rel in SCANNED:
        text = read(root, rel)
        if text is None:
            r.fail("scan %s" % rel, "file not found")
            continue
        problems = []
        for cand in set(B58_RE.findall(text)):
            if cand == approved or cand in foreign:
                continue
            try:
                b58decode_32(cand)
            except ValueError:
                continue  # not a 32-byte address; incidental base58-ish text
            if cand in retired:
                problems.append("RETIRED identity %s present" % cand)
            else:
                problems.append("unrecognised address %s" % cand)
        if problems:
            for p in problems:
                r.fail("scan %s" % rel, p)
        else:
            r.ok("scan %s" % rel, "no stale or unknown identity")

    # ── 6. the artifact's embedded 32 bytes ───────────────────────────────
    apath = os.path.join(root, ARTIFACT)
    if not os.path.exists(apath):
        r.skip("artifact embeds the approved identity",
               "not built: %s" % ARTIFACT)
    else:
        so = io.open(apath, "rb").read()
        n = so.count(approved_bytes)
        if n == 1:
            off = so.find(approved_bytes)
            r.ok("artifact embeds the approved identity",
                 "1 occurrence at 0x%x" % off)
        elif n == 0:
            r.fail("artifact embeds the approved identity",
                   "NOT PRESENT - the artifact was built from a different "
                   "declare_id! than the one now in source. Rebuild.")
        else:
            r.fail("artifact embeds the approved identity",
                   "%d occurrences, expected exactly 1" % n)

        for rid in sorted(retired):
            try:
                rb = b58decode_32(rid)
            except ValueError:
                continue
            if so.count(rb):
                r.fail("artifact is free of retired identities",
                       "retired %s is embedded in the artifact" % rid)
                break
        else:
            r.ok("artifact is free of retired identities")

    # ── 7. optional: the keypair's PUBLIC address ─────────────────────────
    if keypair is None:
        r.skip("build keypair public address",
               "no --keypair given (expected in CI; see the gate doc, section 4)")
    elif not os.path.exists(keypair):
        r.fail("build keypair public address", "file not found: %s" % keypair)
    else:
        try:
            arr = json.loads(io.open(keypair, encoding="utf-8").read())
            if not isinstance(arr, list) or len(arr) != 64:
                raise ValueError("expected a 64-byte array, got %r elements"
                                 % (len(arr) if isinstance(arr, list) else "?"))
            # Bytes 32..64 ONLY. The secret half is never touched.
            pub = b58encode(bytes(arr[32:64]))
        except Exception as e:  # noqa: BLE001 - report, never echo file content
            r.fail("build keypair public address",
                   "could not read a public key from the file: %s" % type(e).__name__)
            pub = None
        if pub is not None:
            target = expect if expect is not None else approved
            label = ("the expected address" if expect is not None
                     else "the approved identity")
            if pub == target:
                r.ok("build keypair public address",
                     "matches %s (%s)" % (pub, label))
            else:
                r.fail("build keypair public address",
                       "keypair is %s, %s is %s" % (pub, label, target))

    # ── summary ───────────────────────────────────────────────────────────
    sys.stdout.write("\n")
    if r.unverified:
        sys.stdout.write("NOT VERIFIED (%d): %s\n"
                         % (len(r.unverified), "; ".join(r.unverified)))
    if r.failed:
        sys.stdout.write("PROGRAM IDENTITY GATE FAILED\n")
        return 1
    sys.stdout.write("PROGRAM IDENTITY GATE PASSED\n")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
