#!/usr/bin/env bash
#
# Guard for the RUSTSEC-2026-0620 exception in deny.toml.
#
# That exception is justified ONLY because the vulnerable AVX-512 backend of
# curve25519-dalek is never selected. An allowlist entry that outlives its
# justification is worse than no entry, because it reads as a decision that
# someone checked. This re-checks it on every CI run.
#
# Fails if:
#   - any build unit selects curve25519_dalek_backend="avx512" (or unstable_avx512)
#   - RUSTFLAGS/config request target-cpu=native or an avx512 target-feature
#
# See docs/security/supply-chain-audit.md

set -uo pipefail
fail=0

echo "== curve25519-dalek backend selection =="
# Force the build scripts to have run, so there is something to inspect.
cargo check -p phew-lock --quiet >/dev/null 2>&1 || true

found=0
while IFS= read -r f; do
  cfg=$(grep -oE 'cargo:rustc-cfg=curve25519_dalek_backend="[a-z0-9_]+"' "$f" 2>/dev/null | sort -u)
  [ -z "$cfg" ] && continue
  found=1
  echo "   $cfg"
  if printf '%s' "$cfg" | grep -q 'avx512'; then
    echo "   FAIL: the AVX-512 backend is selected. RUSTSEC-2026-0620 is now"
    echo "         REACHABLE and its exception in deny.toml is void."
    fail=1
  fi
done < <(find target -path '*curve25519*' -name stdout 2>/dev/null)

if [ "$found" -eq 0 ]; then
  echo "   note: no curve25519-dalek build output found (crate not built here)"
else
  [ $fail -eq 0 ] && echo "   ok: a non-AVX-512 backend is in use"
fi

echo "== no avx512 / native codegen requested =="
if grep -rnE 'target-cpu *= *"?native|target-feature=[^"]*avx512' \
     .cargo/config.toml Cargo.toml .github/workflows/ 2>/dev/null; then
  echo "   FAIL: build requests native/AVX-512 codegen"
  fail=1
else
  echo "   ok: none"
fi
if printf '%s' "${RUSTFLAGS:-}" | grep -qE 'target-cpu=native|avx512'; then
  echo "   FAIL: RUSTFLAGS requests native/AVX-512 codegen: $RUSTFLAGS"
  fail=1
else
  echo "   ok: RUSTFLAGS clean (${RUSTFLAGS:-unset})"
fi

if [ $fail -eq 0 ]; then echo "CRYPTO BACKEND GUARD PASS"; else echo "CRYPTO BACKEND GUARD FAILED"; fi
exit $fail
