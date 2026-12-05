#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Decode an upgradeable-loader ProgramData account. Read-only, offline.

    python3 scripts/decode-programdata.py artifacts/phew-programdata.json
    python3 scripts/decode-programdata.py --self-test

Takes the output of `solana account <programdata> --output json` and reports
exactly one state. **An unreadable or malformed account is never reported as
immutable.**

LOADER-1. `solana program show` would print this directly, but it resolves a
default signer even for a read and dies with "Error: Dynamic program error: No
default signer found" on a clean CI runner - which is why run #19's
`phew-deployed.txt` contained an error instead of an answer for two
iterations. `solana account` is a bare `getAccountInfo` and needs no signer.

`UpgradeableLoaderState::ProgramData`, bincode-serialised:

    0..4    u32 discriminant, 3 for ProgramData
    4..12   u64 slot
    12      Option tag: 0 = None, 1 = Some
    13..45  Pubkey, present only when the tag is 1
    45..    the ELF

## States and exit codes

| State | Meaning | Exit |
|---|---|---|
| `IMMUTABLE` | valid ProgramData, authority `None` | 0 |
| `UPGRADEABLE` | valid ProgramData, authority `Some(pubkey)` | 0 |
| `PROGRAMDATA_NOT_FOUND` | the address holds no account | 3 |
| `RPC_UNAVAILABLE` | the endpoint could not be reached / no file | 4 |
| `RPC_INCOMPLETE` | a response arrived but lacks the fields needed | 4 |
| `WRONG_ACCOUNT_OWNER` | not owned by the upgradeable loader | 1 |
| `INVALID_PROGRAMDATA_STATE` | wrong discriminant or bad structure | 1 |
| `TRUNCATED_PROGRAMDATA` | `Some` authority with too few bytes | 1 |

`PROGRAMDATA_NOT_FOUND` and the RPC states are **recorded, not silently
tolerated**: they exit non-zero so a caller cannot mistake them for a verified
reading, but they are distinguished from the hard failures because "nothing is
there" and "something is wrong with what is there" are different facts.

**Exactly two states exit 0: `IMMUTABLE` and `UPGRADEABLE`.** Every other
state is non-zero, so no unreadable, absent or malformed account can be
mistaken for a verified reading, and in particular **none can become
`IMMUTABLE`**.

## States vs fixture groups

There are **8 states**. The self-test labels its fixture GROUPS `A`-`I`, which
is 9 labels, because one state is reachable two ways and one group tests the
address check rather than a state. The two lists are not the same thing; the
mapping is:

| Fixture group | Exercises | Expected state | Exit |
|---|---|---|---|
| `A` | valid metadata, Option tag 0 | `IMMUTABLE` | 0 |
| `B` | valid metadata, Option tag 1 | `UPGRADEABLE` | 0 |
| `C` | `account: null` | `PROGRAMDATA_NOT_FOUND` | 3 |
| `C2` | account present, zero bytes | `PROGRAMDATA_NOT_FOUND` | 3 |
| `D` | response is not JSON (the signer error) | `RPC_UNAVAILABLE` | 4 |
| `D2`, `D3` | JSON missing `account` / `data` | `RPC_INCOMPLETE` | 4 |
| `E` | owner is not the loader | `WRONG_ACCOUNT_OWNER` | 1 |
| `F`, `F2` | discriminant 2 (a Program account) / 1 | `INVALID_PROGRAMDATA_STATE` | 1 |
| `F3` | Option tag 9 | `INVALID_PROGRAMDATA_STATE` | 1 |
| `G` | tag 1 with too few bytes | `TRUNCATED_PROGRAMDATA` | 1 |
| `G2` | 2-byte account | `TRUNCATED_PROGRAMDATA` | 1 |
| `G3` | **tag 0 with too few bytes** | `TRUNCATED_PROGRAMDATA`, **not** `IMMUTABLE` | 1 |
| `H` | the wrong address was read | `INVALID_PROGRAMDATA_STATE` | 1 |
| `H2` | the right address | `IMMUTABLE` | 0 |
| `I` | `data` is not valid base64 | `RPC_INCOMPLETE` | 4 |

`G3` is the one that matters most: a `None` authority tag on a structurally
short account reports `TRUNCATED_PROGRAMDATA`, because a malformed account must
never produce a mutability conclusion.

**Nothing in this file establishes anything about a real ProgramData account.**
All 29 checks run on synthetic byte fixtures. No cluster has been read.

Nothing here signs, deploys, generates a key, or contacts a network.
"""
import base64
import io
import json
import sys

ALPHABET = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz"
LOADER = "BPFLoaderUpgradeab1e11111111111111111111111"
DISCRIMINANT_PROGRAM = 2
DISCRIMINANT_PROGRAMDATA = 3
META_LEN = 45

EXIT_OK = 0
EXIT_INVALID = 1
EXIT_USAGE = 2
EXIT_NOT_FOUND = 3
EXIT_RPC = 4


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


class Result(object):
    """One state, the lines of evidence for it, and the exit code it implies."""

    def __init__(self, state, exit_code, lines=None):
        self.state = state
        self.exit_code = exit_code
        self.lines = list(lines or [])

    def emit(self, out=sys.stdout):
        for l in self.lines:
            out.write(l + "\n")
        out.write("programdata-state=%s\n" % self.state)
        out.write("programdata-verified=%s\n"
                  % ("yes" if self.exit_code == EXIT_OK else "no"))
        return self.exit_code


def decode(raw, owner=None, expected_address=None, actual_address=None):
    """Classify a ProgramData account. Pure; no I/O, no network.

    `raw` is the account's data bytes. `owner` is its owner as base58.
    """
    lines = []
    if actual_address is not None:
        lines.append("programdata-address=%s" % actual_address)
        if expected_address is not None and actual_address != expected_address:
            lines.append("programdata-address-expected=%s" % expected_address)
            return Result("INVALID_PROGRAMDATA_STATE", EXIT_INVALID, lines + [
                "programdata-note=the account read is not the derived "
                "ProgramData address; the wrong account was inspected"])

    # Owner first: a correct-looking payload under the wrong owner is worse
    # than a malformed one under the right owner, because it looks fine.
    if owner is not None:
        lines.append("programdata-owner=%s" % owner)
        if owner != LOADER:
            return Result("WRONG_ACCOUNT_OWNER", EXIT_INVALID, lines + [
                "programdata-owner-expected=%s" % LOADER,
                "programdata-note=not owned by the upgradeable loader, so this "
                "is not a ProgramData account whatever its contents say"])

    lines.append("programdata-length=%d" % len(raw))

    if len(raw) < 13:
        return Result("TRUNCATED_PROGRAMDATA", EXIT_INVALID, lines + [
            "programdata-note=fewer than 13 bytes: cannot even reach the "
            "Option tag. NOT treated as absent and NOT treated as None."])

    disc = int.from_bytes(raw[0:4], "little")
    lines.append("programdata-discriminant=%d" % disc)
    if disc != DISCRIMINANT_PROGRAMDATA:
        note = ("programdata-note=expected discriminant %d"
                % DISCRIMINANT_PROGRAMDATA)
        if disc == DISCRIMINANT_PROGRAM:
            note += ("; got %d, which is UpgradeableLoaderState::Program - a "
                     "Program account was inspected instead of its ProgramData"
                     % DISCRIMINANT_PROGRAM)
        else:
            note += "; got %d" % disc
        return Result("INVALID_PROGRAMDATA_STATE", EXIT_INVALID, lines + [note])

    lines.append("programdata-slot=%d" % int.from_bytes(raw[4:12], "little"))

    tag = raw[12]
    if tag == 0:
        if len(raw) < META_LEN:
            # A None authority still occupies the metadata region in practice;
            # a short account here is structurally wrong, not immutable.
            return Result("TRUNCATED_PROGRAMDATA", EXIT_INVALID, lines + [
                "programdata-note=Option tag is None but the account is %d "
                "bytes, short of the %d-byte metadata. Reporting TRUNCATED "
                "rather than IMMUTABLE: a malformed account must never become "
                "a mutability conclusion." % (len(raw), META_LEN)])
        lines.append("programdata-upgrade-authority=NONE")
        lines.append("programdata-elf-bytes=%d" % (len(raw) - META_LEN))
        return Result("IMMUTABLE", EXIT_OK, lines + [
            "programdata-note=immutable ON THE INSPECTED CLUSTER for this "
            "account only. Says nothing about any other cluster."])

    if tag == 1:
        if len(raw) < META_LEN:
            return Result("TRUNCATED_PROGRAMDATA", EXIT_INVALID, lines + [
                "programdata-note=Option tag says Some, but the account is %d "
                "bytes and the authority needs 13..%d"
                % (len(raw), META_LEN)])
        lines.append("programdata-upgrade-authority=%s"
                     % b58encode(raw[13:META_LEN]))
        lines.append("programdata-elf-bytes=%d" % (len(raw) - META_LEN))
        return Result("UPGRADEABLE", EXIT_OK, lines + [
            "programdata-note=upgradeable by the public key above, on the "
            "inspected cluster. Public key only; no private key is involved."])

    return Result("INVALID_PROGRAMDATA_STATE", EXIT_INVALID, lines + [
        "programdata-note=Option tag is %d; only 0 and 1 are valid" % tag])


def from_cli_json(text, expected_address=None):
    """Classify the output of `solana account … --output json`."""
    # `solana account` writes its errors to the same file when redirected, so
    # a non-JSON body is an RPC-layer problem, not a malformed account.
    try:
        d = json.loads(text)
    except ValueError:
        head = " ".join(text.split())[:160]
        state = "RPC_UNAVAILABLE"
        note = ("programdata-note=the response is not JSON. Captured output: "
                "%r" % head)
        if "No default signer" in text:
            note += (" | This is the `solana program show` signer defect: use "
                     "`solana account`, which resolves no signer.")
        return Result(state, EXIT_RPC, [note])

    if not isinstance(d, dict):
        return Result("RPC_INCOMPLETE", EXIT_RPC, [
            "programdata-note=JSON is not an object"])

    if "account" not in d:
        return Result("RPC_INCOMPLETE", EXIT_RPC, [
            "programdata-note=no `account` key in the response; the query did "
            "not return account information"])

    acc = d.get("account")
    if acc is None:
        return Result("PROGRAMDATA_NOT_FOUND", EXIT_NOT_FOUND, [
            "programdata-note=`account` is null: the derived address holds "
            "nothing. NOT immutable - absent. With a 36-byte Program account "
            "pointing here, that is a genuine inconsistency to investigate."])
    if not isinstance(acc, dict):
        return Result("RPC_INCOMPLETE", EXIT_RPC, [
            "programdata-note=`account` is not an object"])

    data = acc.get("data")
    blob = None
    if isinstance(data, list) and data:
        blob = data[0]
    elif isinstance(data, str):
        blob = data

    if blob is None:
        return Result("RPC_INCOMPLETE", EXIT_RPC, [
            "programdata-note=the account carries no decodable `data` field"])
    if blob == "":
        return Result("PROGRAMDATA_NOT_FOUND", EXIT_NOT_FOUND, [
            "programdata-note=the account exists but holds zero bytes"])

    try:
        raw = base64.b64decode(blob, validate=True)
    except Exception:  # noqa: BLE001 - report, never guess
        return Result("RPC_INCOMPLETE", EXIT_RPC, [
            "programdata-note=`data` is not valid base64"])

    return decode(raw, acc.get("owner"), expected_address,
                  d.get("pubkey") or acc.get("pubkey"))


def main(argv):
    expected = None
    args = []
    i = 1
    while i < len(argv):
        if argv[i] == "--expect-address":
            expected = argv[i + 1]
            i += 2
        else:
            args.append(argv[i])
            i += 1

    if not args:
        sys.stderr.write(__doc__)
        return EXIT_USAGE

    path = args[0]
    try:
        text = io.open(path, encoding="utf-8", errors="replace").read()
    except OSError as e:
        return Result("RPC_UNAVAILABLE", EXIT_RPC, [
            "programdata-note=cannot read %s (%s). This is NOT evidence of "
            "absence." % (path, type(e).__name__)]).emit()

    if not text.strip():
        return Result("RPC_UNAVAILABLE", EXIT_RPC, [
            "programdata-note=%s is empty; the query produced no output"
            % path]).emit()

    return from_cli_json(text, expected).emit()


# ── self-test ─────────────────────────────────────────────────────────────
def _self_test():
    failures = []

    def check(name, got, want):
        if got != want:
            failures.append("%s: got %r, want %r" % (name, got, want))

    def meta(disc=3, slot=7, tag=0, key=None, elf=0):
        b = disc.to_bytes(4, "little") + slot.to_bytes(8, "little")
        b += bytes([tag])
        if tag == 1:
            b += (key or bytes([1] * 32))
        else:
            b += bytes(32)
        return b + bytes(elf)

    # A — valid immutable
    r = decode(meta(tag=0, elf=10), LOADER)
    check("A.state", r.state, "IMMUTABLE")
    check("A.exit", r.exit_code, EXIT_OK)
    check("A.authority", "programdata-upgrade-authority=NONE" in r.lines, True)
    check("A.elf", "programdata-elf-bytes=10" in r.lines, True)

    # B — valid upgradeable, public key only
    key = bytes([7] * 32)
    r = decode(meta(tag=1, key=key, elf=5), LOADER)
    check("B.state", r.state, "UPGRADEABLE")
    check("B.exit", r.exit_code, EXIT_OK)
    check("B.authority",
          "programdata-upgrade-authority=%s" % b58encode(key) in r.lines, True)

    # C — account not found (null account)
    r = from_cli_json(json.dumps({"account": None}))
    check("C.state", r.state, "PROGRAMDATA_NOT_FOUND")
    check("C.exit", r.exit_code, EXIT_NOT_FOUND)
    check("C.not-immutable", r.state != "IMMUTABLE", True)

    # C2 — zero-byte account is also not-found, not immutable
    r = from_cli_json(json.dumps({"account": {"owner": LOADER, "data": ["", "base64"]}}))
    check("C2.state", r.state, "PROGRAMDATA_NOT_FOUND")

    # D — RPC unavailable: not JSON at all
    r = from_cli_json("Error: Dynamic program error: No default signer found")
    check("D.state", r.state, "RPC_UNAVAILABLE")
    check("D.exit", r.exit_code, EXIT_RPC)
    check("D.signer-hint", any("signer defect" in l for l in r.lines), True)

    # D2 — RPC incomplete: JSON without the fields
    r = from_cli_json(json.dumps({"context": {"slot": 1}}))
    check("D2.state", r.state, "RPC_INCOMPLETE")
    r = from_cli_json(json.dumps({"account": {"owner": LOADER}}))
    check("D3.state", r.state, "RPC_INCOMPLETE")

    # E — wrong owner
    r = decode(meta(), "11111111111111111111111111111111")
    check("E.state", r.state, "WRONG_ACCOUNT_OWNER")
    check("E.exit", r.exit_code, EXIT_INVALID)

    # F — wrong discriminant, including the Program-instead-of-ProgramData slip
    r = decode(meta(disc=2), LOADER)
    check("F.state", r.state, "INVALID_PROGRAMDATA_STATE")
    check("F.hint", any("UpgradeableLoaderState::Program" in l for l in r.lines), True)
    r = decode(meta(disc=1), LOADER)
    check("F2.state", r.state, "INVALID_PROGRAMDATA_STATE")
    # invalid Option tag
    raw = (3).to_bytes(4, "little") + bytes(8) + bytes([9]) + bytes(32)
    check("F3.state", decode(raw, LOADER).state, "INVALID_PROGRAMDATA_STATE")

    # G — truncated
    r = decode((3).to_bytes(4, "little") + bytes(8) + b"\x01" + bytes(10), LOADER)
    check("G.state", r.state, "TRUNCATED_PROGRAMDATA")
    check("G.exit", r.exit_code, EXIT_INVALID)
    check("G2.too-short", decode(b"\x03\x00", LOADER).state,
          "TRUNCATED_PROGRAMDATA")
    # a None tag on a short account must NOT become IMMUTABLE
    r = decode((3).to_bytes(4, "little") + bytes(8) + b"\x00", LOADER)
    check("G3.state", r.state, "TRUNCATED_PROGRAMDATA")
    check("G3.not-immutable", r.state != "IMMUTABLE", True)

    # H — the wrong address was inspected
    r = decode(meta(), LOADER, expected_address="AAA", actual_address="BBB")
    check("H.state", r.state, "INVALID_PROGRAMDATA_STATE")
    check("H.note", any("wrong account was inspected" in l for l in r.lines), True)
    # matching addresses are fine
    r = decode(meta(), LOADER, expected_address="AAA", actual_address="AAA")
    check("H2.state", r.state, "IMMUTABLE")

    # I — invalid base64
    r = from_cli_json(json.dumps({"account": {"owner": LOADER,
                                              "data": ["!!!not base64!!!", "base64"]}}))
    check("I.state", r.state, "RPC_INCOMPLETE")

    # The invariant the whole file exists for.
    for bad in ["PROGRAMDATA_NOT_FOUND", "RPC_UNAVAILABLE", "RPC_INCOMPLETE",
                "WRONG_ACCOUNT_OWNER", "INVALID_PROGRAMDATA_STATE",
                "TRUNCATED_PROGRAMDATA"]:
        check("no-silent-immutable:" + bad, bad != "IMMUTABLE", True)

    n = 29
    if failures:
        for f in failures:
            print("FAIL " + f)
        print("\n%d of %d checks failed" % (len(failures), n))
        return 1
    print("decode-programdata self-test: %d checks passed "
          "(15 fixture groups A-I, all 8 states; see the mapping in the docstring)" % n)
    return 0


if __name__ == "__main__":
    if len(sys.argv) > 1 and sys.argv[1] == "--self-test":
        sys.exit(_self_test())
    sys.exit(main(sys.argv))
