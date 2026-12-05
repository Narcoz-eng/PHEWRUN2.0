#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Decode an upgradeable-loader ProgramData account. Read-only, offline.

    python3 scripts/decode-programdata.py artifacts/phew-programdata.json

Takes the output of `solana account <programdata> --output json` and reports
the upgrade authority, or states that the program is immutable, or that the
account is absent.

LOADER-1. `solana program show` would print this directly, but it resolves a
default signer even for a read and fails with "No default signer found" on a
clean CI runner - which is why run #19's phew-deployed.txt contained an error
instead of an answer. `solana account` needs no signer, and this decodes what
it returns.

`UpgradeableLoaderState::ProgramData`, bincode-serialised:

    0..4    u32 discriminant, 3 for ProgramData
    4..12   u64 slot
    12      Option tag: 0 = None, 1 = Some
    13..45  Pubkey, present only when the tag is 1
    45..    the ELF

Nothing here signs, deploys, or contacts a network.
"""
import base64
import io
import json
import sys

ALPHABET = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz"
LOADER = "BPFLoaderUpgradeab1e11111111111111111111111"
DISCRIMINANT_PROGRAMDATA = 3
META_LEN = 45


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


def decode(raw, owner=None):
    """Decode ProgramData metadata. Returns a list of `key=value` lines.

    Pure, so it can be tested without a cluster or a file.
    """
    out = []
    if owner is not None:
        out.append("programdata-owner=%s" % owner)
        if owner != LOADER:
            out.append(
                "programdata-owner-UNEXPECTED=not the upgradeable loader; "
                "this is not a ProgramData account")
    out.append("programdata-length=%d" % len(raw))

    if len(raw) < 13:
        out.append("programdata-decode=TOO_SHORT (need >= 13 bytes for the "
                   "Option tag)")
        return out

    disc = int.from_bytes(raw[0:4], "little")
    out.append("programdata-discriminant=%d" % disc)
    if disc != DISCRIMINANT_PROGRAMDATA:
        out.append(
            "programdata-decode=NOT_PROGRAMDATA (expected %d; 2 would mean a "
            "Program account was read by mistake)" % DISCRIMINANT_PROGRAMDATA)
        return out

    out.append("programdata-slot=%d" % int.from_bytes(raw[4:12], "little"))

    tag = raw[12]
    if tag == 0:
        out.append("programdata-upgrade-authority=NONE")
        out.append("programdata-mutability=IMMUTABLE on this cluster")
    elif tag == 1:
        if len(raw) < META_LEN:
            out.append("programdata-upgrade-authority=TRUNCATED "
                       "(tag says Some, but the account is %d bytes)" % len(raw))
        else:
            out.append("programdata-upgrade-authority=%s"
                       % b58encode(raw[13:META_LEN]))
            out.append("programdata-mutability=UPGRADEABLE by the key above")
    else:
        out.append("programdata-upgrade-authority=UNDECODABLE (Option tag "
                   "is %d, expected 0 or 1)" % tag)

    if len(raw) > META_LEN:
        out.append("programdata-elf-bytes=%d" % (len(raw) - META_LEN))
    return out


def main(argv):
    if len(argv) < 2:
        sys.stderr.write(__doc__)
        return 2
    path = argv[1]
    try:
        d = json.loads(io.open(path, encoding="utf-8").read())
    except Exception as e:  # noqa: BLE001 - report, never guess
        print("programdata-decode=UNAVAILABLE (%s: %s)"
              % (type(e).__name__, e))
        print("programdata-decode-note=this is NOT evidence of absence; the "
              "file could not be read")
        return 0

    acc = (d or {}).get("account") or {}
    owner = acc.get("owner")
    data = acc.get("data") or []
    blob = data[0] if isinstance(data, list) and data else None

    if not blob:
        print("programdata-decode=ACCOUNT_NOT_FOUND")
        print("programdata-note=the derived ProgramData address holds no "
              "account. Combined with a 36-byte Program account this would be "
              "a genuine inconsistency and must be investigated, not ignored.")
        return 0

    for line in decode(base64.b64decode(blob), owner):
        print(line)
    return 0


# ── self-test, so the decoder is not first exercised on real evidence ─────
def _self_test():
    import hashlib  # noqa: F401 - kept out of the module import path

    failures = []

    def check(name, got, want):
        if got != want:
            failures.append("%s:\n  got  %r\n  want %r" % (name, got, want))

    # immutable: tag 0
    raw = (3).to_bytes(4, "little") + (99).to_bytes(8, "little") + b"\x00"
    lines = decode(raw, LOADER)
    check("immutable", "programdata-mutability=IMMUTABLE on this cluster" in lines, True)
    check("immutable-authority", "programdata-upgrade-authority=NONE" in lines, True)

    # upgradeable: tag 1 + a known pubkey (32 bytes of 0x01)
    key = bytes([1] * 32)
    raw = (3).to_bytes(4, "little") + (7).to_bytes(8, "little") + b"\x01" + key
    lines = decode(raw, LOADER)
    check("upgradeable-slot", "programdata-slot=7" in lines, True)
    check("upgradeable-authority",
          "programdata-upgrade-authority=%s" % b58encode(key) in lines, True)

    # a Program account read by mistake: discriminant 2
    raw = (2).to_bytes(4, "little") + bytes(32)
    lines = decode(raw, LOADER)
    check("wrong-discriminant",
          any("NOT_PROGRAMDATA" in l for l in lines), True)

    # wrong owner is flagged
    lines = decode((3).to_bytes(4, "little") + bytes(8) + b"\x00", "SomeOtherOwner")
    check("wrong-owner", any("UNEXPECTED" in l for l in lines), True)

    # too short
    check("too-short", any("TOO_SHORT" in l for l in decode(b"\x03\x00")), True)

    # truncated Some
    raw = (3).to_bytes(4, "little") + bytes(8) + b"\x01" + bytes(10)
    check("truncated", any("TRUNCATED" in l for l in decode(raw)), True)

    if failures:
        for f in failures:
            print("FAIL " + f)
        print("\n%d self-test failure(s)" % len(failures))
        return 1
    print("decode-programdata self-test: 8 checks passed")
    return 0


if __name__ == "__main__":
    if len(sys.argv) > 1 and sys.argv[1] == "--self-test":
        sys.exit(_self_test())
    sys.exit(main(sys.argv))
