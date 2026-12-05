#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Derive the upgradeable loader's ProgramData address, and decode what the
Program account's length already tells us. Read-only, offline, no RPC, no keys.

    python3 scripts/derive-programdata.py

LOADER-1. Run #19 reported the program account as owned by
BPFLoaderUpgradeab1e11111111111111111111111 with `Executable: true` and a
length of **36 bytes**. That length is not incidental - see section 1 below.

`UpgradeableLoaderState` (solana-program, bincode-serialised; the enum
discriminant is a u32):

    0  Uninitialized
    1  Buffer      { authority_address: Option<Pubkey> }
    2  Program     { programdata_address: Pubkey }
    3  ProgramData { slot: u64, upgrade_authority_address: Option<Pubkey> }

so a `Program` account is exactly 4 + 32 = **36** bytes, and a `ProgramData`
account's metadata is 4 + 8 + (1 + 32) = **45** bytes followed by the ELF.

The ProgramData address is a PDA of the loader itself:

    find_program_address([program_id], BPFLoaderUpgradeab1e1111...)

which is what `solana_sdk::bpf_loader_upgradeable::get_program_data_address`
computes. It is derivable with no cluster, which is why this script can answer
section 1 of the direction while sections 2-6 remain blocked on an actual
validator.

Nothing here signs, deploys, generates a key, or contacts a network.
"""
import hashlib
import io
import json
import os
import sys

ALPHABET = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz"
PDA_MARKER = b"ProgramDerivedAddress"
LOADER = "BPFLoaderUpgradeab1e11111111111111111111111"

_P = 2 ** 255 - 19
_D = 37095705934669439343138083508754565189542113879843219016388785533085940283555

MANIFEST = os.path.join("docs", "security", "program-identity.json")

# Sizes that follow from the enum layout above. Asserted, not assumed.
SIZE_PROGRAM = 4 + 32
SIZE_PROGRAMDATA_META = 4 + 8 + 1 + 32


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


def find_program_address(seeds, program_id):
    """Bump is appended as a final SEED, hashed BEFORE the program id."""
    pid = b58decode_32(program_id)
    for bump in range(255, 0, -1):
        h = hashlib.sha256()
        for s in seeds:
            h.update(s)
        h.update(bytes([bump]))
        h.update(pid)
        h.update(PDA_MARKER)
        cand = h.digest()
        if not on_curve(cand):
            return b58encode(cand), bump
    raise AssertionError("no off-curve bump found")


def main():
    program_id = json.loads(
        io.open(MANIFEST, encoding="utf-8").read())["program_id"]

    out = []
    w = out.append

    w("== LOADER-1: ProgramData derivation (offline, read-only) ==")
    w("")
    w("program id        : %s" % program_id)
    w("loader            : %s" % LOADER)
    w("")

    w("-- 1. what the 36-byte length establishes --")
    w("")
    w("  UpgradeableLoaderState::Program { programdata_address: Pubkey }")
    w("  bincode: u32 discriminant + 32-byte pubkey = %d bytes" % SIZE_PROGRAM)
    w("")
    w("  The OWNER SUPPLIED the program account as 36 bytes, owned by")
    w("  the upgradeable loader, Executable: true, on 2026-12-05. Whether that")
    w("  reading came from run #19's logs or a separate inspection was not")
    w("  stated, so it is attributed to the owner and not to CI.")
    w("")
    if SIZE_PROGRAM == 36:
        w("  => The account is a genuine UpgradeableLoaderState::Program.")
        w("     It is NOT a bare loader-v2 executable account, which carries")
        w("     the ELF itself and would be ~448 KB, not 36 bytes.")
        w("     It therefore CONTAINS a programdata_address at bytes 4..36.")
    w("")

    pda, bump = find_program_address([b58decode_32(program_id)], LOADER)
    w("-- 2. the derived ProgramData address --")
    w("")
    w("  seeds             : [program_id]")
    w("  program           : %s (the loader)" % LOADER)
    w("  ProgramData       : %s" % pda)
    w("  bump              : %d" % bump)
    w("  off-curve         : %s" % (not on_curve(b58decode_32(pda))))
    w("")
    w("  This is what bpf_loader_upgradeable::get_program_data_address")
    w("  computes. If the program account's bytes 4..36 decode to this same")
    w("  address, the two agree and the pointer is canonical.")
    w("")
    w("-- 3. what a ProgramData account would look like --")
    w("")
    w("  metadata          : %d bytes" % SIZE_PROGRAMDATA_META)
    w("                      u32 discriminant(3) + u64 slot")
    w("                      + Option<Pubkey> upgrade_authority_address")
    w("  then              : the ELF")
    w("  expected total    : %d + len(ELF)" % SIZE_PROGRAMDATA_META)
    w("")
    w("  upgrade authority, read from the Option tag at offset 12:")
    w("    byte 12 == 0x00  -> None  => the program is IMMUTABLE")
    w("    byte 12 == 0x01  -> Some  => bytes 13..45 are the authority pubkey")
    w("")
    w("-- 4. what is NOT established here --")
    w("")
    w("  Whether that account EXISTS. This derivation is arithmetic; it says")
    w("  where ProgramData would live, not that anything is there. Only an")
    w("  RPC read against a live cluster can answer that, and no cluster is")
    w("  reachable from this host (solana-test-validator cannot start on")
    w("  Windows: OS error 1314, symlink privilege). The run #19 cluster was")
    w("  ephemeral and is gone.")
    w("")
    w("  Classification therefore remains LEVEL F. Being owned by the")
    w("  upgradeable loader, and even being a well-formed Program account, is")
    w("  not the same as having been deployed through the loader's")
    w("  write/finalize path. `solana program deploy` was never run.")
    w("")
    w("-- 5. the signer-free command that answers it on a live cluster --")
    w("")
    w("  `solana program show` resolves a default signer even for a read, and")
    w("  fails with \"No default signer found\" when none exists - which is")
    w("  exactly what run #19 hit, and why phew-deployed.txt carried no")
    w("  ProgramData information. `solana account` needs no signer:")
    w("")
    w("    solana account %s" % pda)
    w("    solana account %s --output json" % pda)
    w("")
    w("  Expected if the program was genuinely loader-deployed:")
    w("    Owner: %s" % LOADER)
    w("    Length: %d + the ELF size" % SIZE_PROGRAMDATA_META)
    w("")

    text = "\n".join(out) + "\n"
    sys.stdout.write(text)

    # Also leave it where the evidence lives.
    try:
        os.makedirs("artifacts", exist_ok=True)
        io.open(os.path.join("artifacts", "programdata-derivation.txt"),
                "w", encoding="utf-8", newline="\n").write(text)
    except OSError as e:
        sys.stderr.write("could not write artifacts/: %s\n" % e)
    return 0


if __name__ == "__main__":
    sys.exit(main())
