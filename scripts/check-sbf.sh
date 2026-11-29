#!/usr/bin/env bash
#
# SBF safety gate.
#
# `cargo build-sbf` prints "Error: ... Stack offset ..." and STILL exits 0 with
# a usable .so. Stack-frame overflow on SBF is silent memory corruption, not a
# crash, so this diagnostic must be treated as a build failure.
#
# An overflow is tolerable ONLY if the offending function is dead-stripped from
# the linked binary. Rather than allow-listing known dependency symbols, this
# derives each overflowing symbol from the build log and checks whether it
# actually linked in:
#
#     present in binary  -> FAIL (reachable overflow)
#     absent from binary -> warn (compiled, then stripped)
#
# See docs/security/mpl-core-stack-analysis.md (R25).

set -uo pipefail
export PATH="/c/solana/active_release/bin:$PATH"

LOG="$(pwd)/.tmp-sbf.log"
# Resolve llvm-nm across platforms. The host triple differs (…-pc-windows-msvc
# vs …-unknown-linux-gnu) and a hardcoded path made this gate FAIL on Linux CI
# — correctly, since it refuses to pass when it cannot verify reachability,
# but for the wrong reason.
NM=$(find "$HOME/.cache/solana" -name 'llvm-nm*' -type f 2>/dev/null | head -1)
[ -z "$NM" ] && NM=$(command -v llvm-nm 2>/dev/null)
UNSTRIPPED="target/sbpf-solana-solana/release/phew_lock.so"
fail=0

echo "== 1. forbid plugin-aware Core types on-chain =="
if grep -rnE "mpl_core::(Asset|Collection)\b|hooked::advanced_types" programs/*/src/ 2>/dev/null; then
  echo "   FAIL: advanced Core types overflow the SBF stack (R25)"
  fail=1
else
  echo "   ok: only BaseAssetV1 / CpiBuilders referenced"
fi

echo "== 2. build =="
cargo build-sbf >"$LOG" 2>&1
echo "   built"

echo "== 3. stack diagnostics, cross-checked against the linked binary =="

# tr -d '\r' is load-bearing: the toolchain emits CRLF on Windows, so without
# it every symbol carries a trailing CR, every lookup misses, and the gate
# reports reachable overflows as "dead-stripped" and passes. That false
# negative was caught by the negative test and must not regress.
SYMS=$(grep -ohE "Function _ZN[A-Za-z0-9_$.]+" "$LOG" \
       | sed 's/^Function //' | tr -d '\r' | sort -u)

if [ -z "$SYMS" ]; then
  echo "   ok: no stack-offset diagnostics at all"
elif [ ! -x "$NM" ] || [ ! -f "$UNSTRIPPED" ]; then
  echo "   FAIL: overflow(s) reported and reachability cannot be verified"
  fail=1
else
  TOTAL=$("$NM" "$UNSTRIPPED" 2>/dev/null | wc -l)
  if [ "$TOTAL" -lt 100 ]; then
    echo "   FAIL: artifact looks stripped ($TOTAL syms); cannot prove unreachability"
    fail=1
  else
    "$NM" "$UNSTRIPPED" 2>/dev/null | tr -d '\r' > "$LOG.syms"
    N=0
    while IFS= read -r s; do
      [ -z "$s" ] && continue
      N=$((N + 1))
      if grep -qF -- "$s" "$LOG.syms"; then
        echo "   FAIL (reachable): ${s:0:88}"
        fail=1
      else
        echo "   warn (stripped):  ${s:0:88}"
      fi
    done <<< "$SYMS"
    echo "   checked $N symbol(s) against $TOTAL-symbol binary"
    rm -f "$LOG.syms"
  fi
fi

rm -f "$LOG"
if [ $fail -eq 0 ]; then echo "SBF CHECKS PASS"; else echo "SBF CHECKS FAILED"; fi
exit $fail
