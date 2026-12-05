#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Regression tests for the program identity gate.

Required by the owner decision of 2026-12-03 section 4: *"Add regression tests
that deliberately introduce a mismatch into each relevant configuration source
and confirm that CI rejects it."*

A gate that has never failed is indistinguishable from one that cannot fail,
and a gate that can only fail is useless. So this proves both directions:

  * one POSITIVE case - a fully consistent, FINAL configuration PASSES;
  * many NEGATIVE cases - each mismatch, one at a time, FAILS.

Every case runs against an isolated copy of the relevant files in a temporary
directory. **The working tree is never modified.** The real repository is read
only to seed each copy.

    python3 scripts/test-program-identity-gate.py

Exit 0 = every case behaved as expected.
"""
import io
import json
import os
import shutil
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(HERE)
GATE = os.path.join(HERE, "check-program-identity.py")

MANIFEST = os.path.join("docs", "security", "program-identity.json")
LIB = os.path.join("programs", "phew-lock", "src", "lib.rs")
ANCHOR = "Anchor.toml"
ITEST = os.path.join("tests", "integration", "src", "lib.rs")
VENC = os.path.join("tests", "validator", "src", "enc.rs")
WF = os.path.join(".github", "workflows", "verify.yml")
ARTIFACT = os.path.join("target", "deploy", "phew_lock.so")

SEED = [MANIFEST, LIB, ANCHOR, ITEST, VENC, WF,
        os.path.join("tests", "integration", "tests", "smoke.rs"),
        os.path.join("tests", "integration", "tests", "protocol.rs"),
        os.path.join("tests", "validator", "src", "lib.rs"),
        os.path.join("tests", "validator", "src", "rpc.rs")]

# NOT duplicated: the fixtures patch whatever the real sources contain,
# which is by definition the manifest's program_id. Hardcoding it here
# would mean this suite needed editing on every identity change - and a
# suite that must be edited to keep passing is not a regression suite.
CURRENT = json.loads(io.open(os.path.join(REPO, MANIFEST),
                             encoding="utf-8").read())["program_id"]
RETIRED = "2aczuNTKm5sToz7wRLVLTGuFV8PzheH66aUheTvYc9Lb"
# A syntactically valid, on-curve address that is not ours and not a known
# foreign program. Used as a stand-in "wrong identity".
OTHER = "CoREENxT6tW1HoK8ypY1SxRMZTcVPm7R94rH4PZNhX7e"

ALPHABET = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz"
_P = 2 ** 255 - 19
_D = 37095705934669439343138083508754565189542113879843219016388785533085940283555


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


def find_off_curve():
    """An address no keypair can ever exist for - a PDA-class value."""
    for i in range(1, 10000):
        b = (b"off-curve-probe-" + b"%016d" % i)[:32]
        if not on_curve(b):
            return b58encode(b)
    raise AssertionError("no off-curve value found, which is statistically impossible")


OFF_CURVE = find_off_curve()


def seed(tmp, with_artifact=True):
    for rel in SEED:
        src = os.path.join(REPO, rel)
        if not os.path.exists(src):
            continue
        dst = os.path.join(tmp, rel)
        os.makedirs(os.path.dirname(dst), exist_ok=True)
        shutil.copyfile(src, dst)
    if with_artifact:
        src = os.path.join(REPO, ARTIFACT)
        if os.path.exists(src):
            dst = os.path.join(tmp, ARTIFACT)
            os.makedirs(os.path.dirname(dst), exist_ok=True)
            shutil.copyfile(src, dst)


def patch(tmp, rel, old, new, count=0):
    p = os.path.join(tmp, rel)
    s = io.open(p, encoding="utf-8", newline="").read()
    assert old in s, "fixture text not found in %s: %r" % (rel, old[:60])
    s = s.replace(old, new) if count == 0 else s.replace(old, new, count)
    io.open(p, "w", encoding="utf-8", newline="").write(s)


def set_manifest(tmp, **kw):
    p = os.path.join(tmp, MANIFEST)
    d = json.loads(io.open(p, encoding="utf-8").read())
    d.update(kw)
    io.open(p, "w", encoding="utf-8", newline="").write(json.dumps(d, indent=2))


def finalize(tmp):
    """The manifest as it will look once the owner's identity is accepted."""
    set_manifest(tmp, status="FINAL", approved_at="2026-12-03T00:00:00Z",
                 approved_by="test fixture")


def run(tmp, keypair=None, expect=None):
    cmd = [sys.executable, "-I", GATE, "--root", tmp]
    if keypair:
        cmd += ["--keypair", keypair]
    if expect:
        cmd += ["--expect", expect]
    p = subprocess.run(cmd, capture_output=True, text=True)
    return p.returncode, (p.stdout or "") + (p.stderr or "")


CASES = []


def case(name, expect_pass, expect_text=None):
    def deco(fn):
        CASES.append((name, expect_pass, expect_text, fn))
        return fn
    return deco


# ── the positive control ──────────────────────────────────────────────────
@case("a consistent FINAL configuration PASSES", True)
def _(tmp):
    seed(tmp); finalize(tmp)


# ── the decision gate ─────────────────────────────────────────────────────
@case("status PROVISIONAL fails (F-10 before 2026-12-05)", False,
      "F-10 is unresolved")
def _(tmp):
    # Set explicitly. Until the 2026-12-05 migration the real manifest WAS
    # PROVISIONAL, so `seed()` alone produced this state; now it does not, and
    # relying on that would have turned this case into a no-op.
    seed(tmp)
    set_manifest(tmp, status="PROVISIONAL", approved_at=None, approved_by=None)


@case("status FINAL without approved_at/by fails", False,
      "approval fields are empty")
def _(tmp):
    seed(tmp); set_manifest(tmp, status="FINAL", approved_at=None, approved_by=None)


# ── one mismatch per configuration source ─────────────────────────────────
@case("declare_id! disagreeing with the manifest fails", False, "declare_id!")
def _(tmp):
    seed(tmp); finalize(tmp)
    patch(tmp, LIB, 'declare_id!("%s")' % CURRENT, 'declare_id!("%s")' % OTHER)


@case("Anchor.toml disagreeing fails", False, "phew_lock")
def _(tmp):
    seed(tmp); finalize(tmp)
    patch(tmp, ANCHOR, 'phew_lock = "%s"' % CURRENT, 'phew_lock = "%s"' % OTHER)


@case("tests/integration LOCK_ID disagreeing fails", False, "LOCK_ID")
def _(tmp):
    seed(tmp); finalize(tmp)
    patch(tmp, ITEST, CURRENT, OTHER)


@case("tests/validator LOCK_ID disagreeing fails", False, "LOCK_ID")
def _(tmp):
    seed(tmp); finalize(tmp)
    patch(tmp, VENC, CURRENT, OTHER)


@case("the CI workflow disagreeing fails", False, "verify.yml")
def _(tmp):
    seed(tmp); finalize(tmp)
    patch(tmp, WF, CURRENT, OTHER, count=1)


# ── a source that goes silent ─────────────────────────────────────────────
@case("declare_id! removed entirely fails", False, "no identity found")
def _(tmp):
    seed(tmp); finalize(tmp)
    patch(tmp, LIB, 'declare_id!("%s");' % CURRENT, "// declare_id removed")


# ── stale identity left behind ────────────────────────────────────────────
@case("a RETIRED identity reappearing in CI config fails", False,
      "RETIRED identity")
def _(tmp):
    seed(tmp); finalize(tmp)
    # The workflow names the identity once, in the validator job's `env`.
    patch(tmp, WF, "LOCK_ID: %s" % CURRENT, "LOCK_ID: %s" % RETIRED, count=1)


@case("an unrecognised address in a scanned source fails", False,
      "unrecognised address")
def _(tmp):
    seed(tmp); finalize(tmp)
    patch(tmp, ITEST, 'pub const LOCK_ID', 'pub const STRAY: &str = "%s";\npub const LOCK_ID' % OTHER)


# ── the manifest's own identity must be well formed ───────────────────────
@case("an off-curve manifest identity fails", False, "off-curve")
def _(tmp):
    seed(tmp); finalize(tmp)
    set_manifest(tmp, program_id=OFF_CURVE)
    for rel in (LIB, ANCHOR, ITEST, VENC, WF):
        patch(tmp, rel, CURRENT, OFF_CURVE)


# ── the artifact ──────────────────────────────────────────────────────────
@case("an artifact built from a DIFFERENT declare_id! fails", False,
      "NOT PRESENT")
def _(tmp):
    seed(tmp); finalize(tmp)
    set_manifest(tmp, program_id=OTHER)
    for rel in (LIB, ANCHOR, ITEST, VENC, WF):
        patch(tmp, rel, CURRENT, OTHER)


@case("a retired identity embedded in the artifact fails", False,
      "retired")
def _(tmp):
    seed(tmp); finalize(tmp)
    # Make the CURRENT id "retired" while leaving it approved nowhere: the
    # artifact still embeds it, which is exactly the post-migration mistake
    # of shipping a stale binary.
    set_manifest(tmp, program_id=OTHER, retired_identities=[
        {"program_id": CURRENT, "reason": "test fixture", "retired_at": None}])
    for rel in (LIB, ANCHOR, ITEST, VENC, WF):
        patch(tmp, rel, CURRENT, OTHER)


@case("a missing artifact is NOT VERIFIED, not a silent pass", True,
      "NOT VERIFIED")
def _(tmp):
    seed(tmp, with_artifact=False); finalize(tmp)


# ── the opt-in keypair check ──────────────────────────────────────────────
@case("a keypair whose public address matches PASSES", True,
      "build keypair public address")
def _(tmp):
    seed(tmp); finalize(tmp)
    kp = os.path.join(tmp, "match.json")
    # 32 zero bytes where a secret would be, followed by the approved PUBLIC
    # key. The gate reads bytes 32..64 only, which is what lets this fixture
    # exist at all: no real key material is involved, and none is needed.
    n = 0
    for ch in CURRENT:
        n = n * 58 + ALPHABET.index(ch)
    io.open(kp, "w", encoding="utf-8").write(
        json.dumps([0] * 32 + list(n.to_bytes(32, "big"))))
    return {"keypair": kp}


@case("a keypair whose public address differs fails", False,
      "approved identity is")
def _(tmp):
    seed(tmp); finalize(tmp)
    kp = os.path.join(tmp, "mismatch.json")
    n = 0
    for ch in RETIRED:
        n = n * 58 + ALPHABET.index(ch)
    io.open(kp, "w", encoding="utf-8").write(
        json.dumps([0] * 32 + list(n.to_bytes(32, "big"))))
    return {"keypair": kp}


@case("a malformed keypair file fails rather than being skipped", False,
      "could not read a public key")
def _(tmp):
    seed(tmp); finalize(tmp)
    kp = os.path.join(tmp, "bad.json")
    io.open(kp, "w", encoding="utf-8").write("[1,2,3]")
    return {"keypair": kp}


# -- the owner ceremony: --expect retargets check 7 and nothing else -------
#
# Added 2026-12-05, when the owner supplied the fresh public address. Before
# any source change the manifest still records the RETIRED identity, so the
# default comparison in check 7 fails for a reason that tells the owner
# nothing about the key they hold. --expect exists for that one moment.
#
# OWNER is the owner-controlled identity, which since the 2026-12-05
# migration IS the manifest's program_id - so it is read from there rather
# than written out a second time. No private material is involved in any
# fixture here: the gate reads bytes 32..64, and these files hold 32 zero
# bytes where a secret would be.
OWNER = CURRENT


def pubkey_only_keypair(path, address):
    """A keypair-shaped file whose PUBLIC half is `address` and whose secret
    half is 32 zero bytes. Not a usable key, and not meant to be."""
    n = 0
    for ch in address:
        n = n * 58 + ALPHABET.index(ch)
    io.open(path, "w", encoding="utf-8").write(
        json.dumps([0] * 32 + list(n.to_bytes(32, "big"))))
    return path


@case("--expect lets the owner verify a key the manifest does not yet record",
      False, "matches %s (the expected address)" % OWNER)
def _(tmp):
    # The state the ceremony actually ran in: the manifest still PROVISIONAL
    # and still recording a DIFFERENT identity, because the whole point is to
    # verify the key before the source change that adopts it.
    #
    # Constructed explicitly rather than inherited from the repository. Before
    # the 2026-12-05 migration `seed()` alone produced this state; afterwards it
    # does not, and the case would have kept passing for an unrelated reason
    # (the stale artifact failing a different check). A test that passes for a
    # reason it does not assert is not evidence.
    seed(tmp)
    set_manifest(tmp, status="PROVISIONAL", program_id=RETIRED,
                 approved_at=None, approved_by=None)
    kp = pubkey_only_keypair(os.path.join(tmp, "owner.json"), OWNER)
    return {"keypair": kp, "expect": OWNER}


@case("--expect disagreeing with the keypair fails", False,
      "the expected address is")
def _(tmp):
    seed(tmp); finalize(tmp)
    kp = pubkey_only_keypair(os.path.join(tmp, "other.json"), OTHER)
    return {"keypair": kp, "expect": OWNER}


@case("a malformed --expect is rejected, not ignored", False,
      "not a valid program address")
def _(tmp):
    # The dangerous failure mode: a typo in the ceremony silently skipping the
    # comparison, so the owner reads "no failures" as "my key matches".
    seed(tmp); finalize(tmp)
    kp = pubkey_only_keypair(os.path.join(tmp, "owner.json"), OWNER)
    return {"keypair": kp, "expect": "not!base58!at!all"}


@case("--expect does NOT loosen the artifact check", False,
      "artifact")
def _(tmp):
    # --expect must not become a general bypass. Everything else is still
    # compared against the manifest: here the manifest is FINAL and internally
    # consistent, check 7 matches, and the gate must still fail because the
    # artifact embeds a different identity.
    seed(tmp); finalize(tmp)
    patch(tmp, LIB, CURRENT, OTHER)
    patch(tmp, ANCHOR, CURRENT, OTHER)
    patch(tmp, ITEST, CURRENT, OTHER)
    patch(tmp, VENC, CURRENT, OTHER)
    patch(tmp, WF, CURRENT, OTHER)
    set_manifest(tmp, program_id=OTHER)
    kp = pubkey_only_keypair(os.path.join(tmp, "owner.json"), OTHER)
    return {"keypair": kp, "expect": OTHER}


def main():
    sys.stdout.write("== program identity gate: regression tests ==\n")
    sys.stdout.write("off-curve fixture: %s\n\n" % OFF_CURVE)
    passed = failed = 0
    for name, expect_pass, expect_text, fn in CASES:
        tmp = tempfile.mkdtemp(prefix="phew-idgate-")
        try:
            extra = fn(tmp) or {}
            code, out = run(tmp, keypair=extra.get("keypair"),
                            expect=extra.get("expect"))
            got_pass = code == 0
            why = []
            if got_pass != expect_pass:
                why.append("expected %s, gate %s (exit %d)"
                           % ("PASS" if expect_pass else "FAIL",
                              "passed" if got_pass else "failed", code))
            if expect_text and expect_text not in out:
                why.append("expected output to mention %r" % expect_text)
            if why:
                failed += 1
                sys.stdout.write("  FAIL  %s\n" % name)
                for w in why:
                    sys.stdout.write("          %s\n" % w)
                sys.stdout.write("        ---- gate output ----\n")
                for line in out.strip().splitlines():
                    sys.stdout.write("        %s\n" % line)
            else:
                passed += 1
                sys.stdout.write("  ok    %s\n" % name)
        finally:
            shutil.rmtree(tmp, ignore_errors=True)

    sys.stdout.write("\n%d passed, %d failed, %d cases\n"
                     % (passed, failed, len(CASES)))
    if failed:
        sys.stdout.write("IDENTITY GATE REGRESSION TESTS FAILED\n")
        return 1
    # The working tree must be untouched - every case ran in a temp dir.
    sys.stdout.write("IDENTITY GATE REGRESSION TESTS PASSED\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())
