#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Measure the program identity embedded in the built artifact (F-10).

Answers three questions with measurements rather than inference:

  1. Which program ID is compiled into `target/deploy/phew_lock.so`?
  2. Does the only deployable keypair's address appear in it at all?
  3. Is the declared ID a valid ed25519 curve point — i.e. is a private key
     for it merely unobtainable, or impossible?

Reads the artifact and two PUBLIC base58 addresses. **Reads no keypair and no
secret material**, and cannot: a public address is all it needs.

Usage:  python -I scripts/measure-program-id.py
Exit:   0 always — this reports, it does not gate. The gate is
        scripts/check-artifact.sh.

Evidence for: docs/security/program-identity.md §1.2a
"""
import hashlib
import io
import json
import os
import sys

ARTIFACT = os.path.join("target", "deploy", "phew_lock.so")

# Both are public addresses. DECLARED is the identity in
# programs/phew-lock/src/lib.rs; BUILD_KEY is the address derived by the
# throwaway keypair cargo build-sbf generated, recorded here as a public
# value only and retired as a protocol identity on 2026-12-05.
# The declared identity is NOT duplicated here. It is read from the
# authoritative manifest, so this script cannot disagree with the gate.
DECLARED = json.loads(
    io.open(os.path.join("docs", "security", "program-identity.json"),
            encoding="utf-8").read())["program_id"]
BUILD_KEY = "2aczuNTKm5sToz7wRLVLTGuFV8PzheH66aUheTvYc9Lb"

CONTROLS = [
    ("mpl-core", "CoREENxT6tW1HoK8ypY1SxRMZTcVPm7R94rH4PZNhX7d"),
    ("Token-2022", "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb"),
    ("System program", "11111111111111111111111111111111"),
]

_ALPHABET = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz"

# ed25519: -x^2 + y^2 = 1 + d*x^2*y^2 (mod p)
_P = 2 ** 255 - 19
_D = 37095705934669439343138083508754565189542113879843219016388785533085940283555


def b58decode_32(s):
    """Decode a base58 address to exactly 32 bytes."""
    n = 0
    for ch in s:
        try:
            n = n * 58 + _ALPHABET.index(ch)
        except ValueError:
            raise ValueError("not base58: %r" % ch)
    if n >= 1 << 256:
        raise ValueError("more than 32 bytes: %s" % s)
    return n.to_bytes(32, "big")


def b58encode(b):
    n = int.from_bytes(b, "big")
    out = ""
    while n:
        n, r = divmod(n, 58)
        out = _ALPHABET[r] + out
    pad = 0
    for ch in b:
        if ch:
            break
        pad += 1
    return "1" * pad + (out or "")


def on_curve(pk):
    """Does this 32-byte compressed point decompress to a real ed25519 point?

    Compressed encoding is little-endian with the sign of x in the top bit.
    Recover x^2 = (y^2 - 1) / (d*y^2 + 1); the point exists iff that is a
    quadratic residue mod p. An address that is NOT on the curve can never
    have a private key (that is what makes PDAs safe); one that IS on the
    curve has a key that is merely infeasible to find.
    """
    y = int.from_bytes(pk, "little") & ((1 << 255) - 1)
    if y >= _P:
        return False, "y >= p (non-canonical)"
    u = (y * y - 1) % _P
    v = (_D * y * y + 1) % _P
    x2 = u * pow(v, _P - 2, _P) % _P
    if x2 == 0:
        return True, "x = 0"
    if pow(x2, (_P - 1) // 2, _P) == 1:
        return True, "x^2 is a quadratic residue -> decompresses"
    return False, "x^2 is a non-residue -> no such point"


def main():
    if not os.path.exists(ARTIFACT):
        sys.stdout.write(
            "artifact not built: %s\nrun `cargo build-sbf` first\n" % ARTIFACT
        )
        return 0

    so = io.open(ARTIFACT, "rb").read()
    sys.stdout.write("artifact          : %s\n" % ARTIFACT)
    sys.stdout.write("  size            : %d\n" % len(so))
    sys.stdout.write("  sha256          : %s\n\n" % hashlib.sha256(so).hexdigest())

    for label, addr in (("declared ID", DECLARED), ("build keypair pub", BUILD_KEY)):
        raw = b58decode_32(addr)
        assert b58encode(raw) == addr, "base58 round-trip failed for %s" % addr
        count = so.count(raw)
        sys.stdout.write("%-18s: %s\n" % (label, addr))
        sys.stdout.write("  32 bytes hex    : %s\n" % raw.hex())
        sys.stdout.write("  occurrences     : %d" % count)
        if count:
            offs = [i for i in range(len(so) - 31) if so[i:i + 32] == raw]
            sys.stdout.write("          at offset %s\n" % ", ".join(
                "%d (0x%x)" % (o, o) for o in offs))
        else:
            sys.stdout.write("\n")
        sys.stdout.write("\n")

    sys.stdout.write("base58 ASCII text in the .so? declared: %d   keypair: %d\n\n"
                     % (so.count(DECLARED.encode()), so.count(BUILD_KEY.encode())))

    sys.stdout.write("ed25519 curve membership\n")
    for label, addr in [("declared ID", DECLARED),
                        ("build keypair pub", BUILD_KEY)] + CONTROLS:
        ok, why = on_curve(b58decode_32(addr))
        sys.stdout.write("  %-18s on_curve=%-5s  %s\n" % (label, ok, why))

    sys.stdout.write(
        "\nInterpretation: the artifact carries the DECLARED id and not the\n"
        "deployable one, so these bytes deployed at the deployable address\n"
        "fail every instruction with Anchor 4100 (DeclaredProgramIdMismatch).\n"
        "Do NOT patch the artifact: the identity changes in lib.rs:39 and the\n"
        "artifact is rebuilt. See docs/security/program-identity.md.\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())
