#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Derive every protocol PDA under the old and new program identities.

    python3 scripts/derive-pdas.py

Why this exists
---------------

The old-to-new PDA mapping in `program-identity-decision.md` §2.5 was produced
by an ad-hoc `@solana/kit` one-liner whose fixture inputs were never recorded.
That made the central claim of F-10 — *every derived address moves* —
unreproducible by a reviewer, which for a claim this load-bearing is not good
enough. This script is self-contained: no node_modules, no network, nothing but
hashlib. It re-derives the previously published addresses as a correctness
check on itself, then derives the same set under the owner-controlled identity.

Seeds, from `programs/phew-lock/src/state.rs`:

    CONFIG_SEED      = b"config"
    POSITION_SEED    = b"position"
    MINT_ALLOW_SEED  = b"mint_allow"

`config` is `[CONFIG_SEED]`; `position` is `[POSITION_SEED, asset]`;
`mint_allow` is `[MINT_ALLOW_SEED, mint]`. The vault is NOT a program PDA of
`phew_lock`: it is an associated token account, derived by the ATA program from
`[position, token_program, mint]`. It still moves, because its first seed is
the position PDA. That indirection is the reason the vault is easy to overlook
in an identity migration, so it is derived here explicitly.

Fixture inputs are arbitrary but FIXED, so old and new are compared like for
like. They are the same values the original §2.5 derivation used, recovered so
that its published numbers can be reproduced exactly:

    asset = So11111111111111111111111111111111111111112
    mint  = EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v
    token = TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA   (SPL Token)
    ata   = ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL

A real position uses the depositor's actual asset and mint, so the `position`,
`mint_allow` and vault rows are worked examples, not fixed protocol addresses.
`config` takes no variable seed and IS a fixed protocol address.
"""
import hashlib
import io
import json
import os
import sys

ALPHABET = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz"
PDA_MARKER = b"ProgramDerivedAddress"

_P = 2 ** 255 - 19
_D = 37095705934669439343138083508754565189542113879843219016388785533085940283555

MANIFEST = os.path.join("docs", "security", "program-identity.json")

OLD_DECLARED = "PhewLock11111111111111111111111111111111111"
OLD_BUILD_KEY = "2aczuNTKm5sToz7wRLVLTGuFV8PzheH66aUheTvYc9Lb"

ASSET = "So11111111111111111111111111111111111111112"
MINT = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v"
TOKEN_PROG = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA"
ATA_PROG = "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL"

# Published in program-identity-decision.md §2.5. Re-derived here as a
# self-check: if these do not come out, the implementation below is wrong and
# every new address it prints is worthless.
PUBLISHED = {
    OLD_DECLARED: {
        "config": "EcJg91o79QacTH7PJJdS43NH1qBsJPJx33fkm9buWqqp",
        "position": "GGVW6XpAE2oGqm6p72oGJwBxaLNbVhsureM2ZKYD8z1g",
        "vault": "39hCpWGLsz73Rco22fcb54UXezgtLnWPtFvjyfy4jhsK",
    },
    OLD_BUILD_KEY: {
        "config": "EKkFfnCb9gBUhcRWXWG3hSq5BoNPJbaLyVVKSXJHegV8",
        "position": "AAD1r6dXrstfc5Q6wcrTJp3HudpNgNiTbzQ3Uv9iPMnX",
        "vault": "Cb29GWPsYHkJhj8zmPKycQ88owmcZq84JquEa1uXiw1a",
    },
}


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
    """Is this 32-byte value a decompressible ed25519 point?

    A PDA must NOT be: that is what guarantees no private key exists for it.
    `find_program_address` rejects any candidate that is.
    """
    y = int.from_bytes(pk, "little") & ((1 << 255) - 1)
    if y >= _P:
        return False
    u = (y * y - 1) % _P
    v = (_D * y * y + 1) % _P
    x2 = u * pow(v, _P - 2, _P) % _P
    return x2 == 0 or pow(x2, (_P - 1) // 2, _P) == 1


def find_program_address(seeds, program_id):
    """The off-chain half of Solana's PDA derivation.

    Walks the bump from 255 downwards and returns the first candidate that is
    off the curve. Identical to `Pubkey::find_program_address`.
    """
    pid = b58decode_32(program_id)
    # Order matters and is easy to get wrong: the bump is appended as a final
    # SEED, so it is hashed BEFORE the program id, not after it.
    # create_program_address hashes seeds.. || program_id || marker, and
    # find_program_address passes [seeds.., [bump]] as the seed list. Getting
    # this backwards produced six plausible-looking addresses that were all
    # wrong - which is what the self-check below exists to catch.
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
    raise AssertionError("no off-curve bump found (probability ~2^-256)")


def derive_all(program_id):
    asset = b58decode_32(ASSET)
    mint = b58decode_32(MINT)
    cfg, cfg_b = find_program_address([b"config"], program_id)
    pos, pos_b = find_program_address([b"position", asset], program_id)
    allow, allow_b = find_program_address([b"mint_allow", mint], program_id)
    # The vault belongs to the ATA program, seeded by the position PDA.
    vault, vault_b = find_program_address(
        [b58decode_32(pos), b58decode_32(TOKEN_PROG), mint], ATA_PROG)
    return {
        "config": (cfg, cfg_b, '["config"]'),
        "position": (pos, pos_b, '["position", asset]'),
        "mint_allow": (allow, allow_b, '["mint_allow", mint]'),
        "vault": (vault, vault_b, "[position, token_program, mint] @ ATA"),
    }


def main():
    new = json.loads(io.open(MANIFEST, encoding="utf-8").read())["program_id"]

    sys.stdout.write("== PDA derivation: old identities vs the new one ==\n\n")
    sys.stdout.write("fixture  asset = %s\n         mint  = %s\n"
                     "         token = %s\n\n" % (ASSET, MINT, TOKEN_PROG))

    # ── self-check against the published values ──────────────────────────
    bad = 0
    sys.stdout.write("-- self-check: reproduce the published section-2.5 addresses --\n")
    for pid, expect in PUBLISHED.items():
        got = derive_all(pid)
        for name, want in expect.items():
            have = got[name][0]
            ok = have == want
            if not ok:
                bad += 1
            sys.stdout.write("  %-4s %-11s %-44s %s\n"
                             % ("ok" if ok else "FAIL", name, have,
                                "" if ok else "expected " + want))
    if bad:
        sys.stdout.write("\nDERIVATION IS WRONG: %d mismatch(es). "
                         "Nothing below can be trusted.\n" % bad)
        return 1
    sys.stdout.write("  all published addresses reproduced exactly\n\n")

    # ── the mapping ──────────────────────────────────────────────────────
    old = derive_all(OLD_DECLARED)
    cur = derive_all(new)

    sys.stdout.write("-- old (%s) -> new (%s) --\n\n" % (OLD_DECLARED, new))
    for name in ("config", "position", "mint_allow", "vault"):
        o, ob, seeds = old[name]
        n, nb, _ = cur[name]
        sys.stdout.write("%s   seeds %s\n" % (name, seeds))
        sys.stdout.write("  old  %-44s bump %d\n" % (o, ob))
        sys.stdout.write("  new  %-44s bump %d\n" % (n, nb))
        sys.stdout.write("  %s\n\n"
                         % ("MOVED" if o != n else "!! UNCHANGED - investigate"))

    moved = sum(1 for k in cur if cur[k][0] != old[k][0])
    sys.stdout.write("%d of %d addresses moved.\n" % (moved, len(cur)))

    # Every PDA must be off-curve, or a private key could exist for it.
    offc = all(not on_curve(b58decode_32(cur[k][0])) for k in cur)
    sys.stdout.write("every new address is off-curve (no key can exist): %s\n"
                     % ("yes" if offc else "NO - THIS IS A DEFECT"))
    if moved != len(cur) or not offc:
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
