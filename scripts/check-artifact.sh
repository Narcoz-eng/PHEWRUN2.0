#!/usr/bin/env bash
#
# Deployable-artifact integrity gate.
#
# WHY THIS EXISTS (R26): adding `litesvm` as a *dev-dependency* of phew-lock
# changed the deployable SBF binary from f660f54c… to 03224582…. Cargo unifies
# semver-compatible versions across a whole workspace and dev-dependencies
# participate in that resolution, so test-only tooling silently altered the
# bytes of the program that custodies user funds. `cargo build-sbf` reported
# nothing.
#
# This gate makes a recurrence fail loudly. It also enforces the structural fix
# (integration tests in a separate workspace with their own lockfile).
#
# A legitimate program change WILL trip this. That is intended: the new hash
# must be reviewed and re-baselined deliberately via --approve, never silently.
#
# Usage:
#   scripts/check-artifact.sh            verify against the approved baseline
#   scripts/check-artifact.sh --approve  record a new baseline (requires REASON)
#
set -uo pipefail
export PATH="/c/solana/active_release/bin:$PATH"

BASELINE="docs/security/artifact-baseline.json"
APPROVE="${1:-}"
fail=0
note(){ printf '  %-7s %s\n' "$1" "$2"; }

# ── 1. workspace isolation must hold ──────────────────────────────────────
echo "== 1. workspace isolation =="
if grep -qE '^\[dev-dependencies\]' programs/phew-lock/Cargo.toml 2>/dev/null; then
  note FAIL "phew-lock declares [dev-dependencies] — these alter the artifact (R26)"
  fail=1
else
  note ok "phew-lock has no dev-dependencies"
fi

if [ ! -f tests/integration/Cargo.lock ]; then
  note FAIL "tests/integration/Cargo.lock missing — cannot prove separate resolution"
  fail=1
elif [ "$(sha256sum Cargo.lock | cut -d' ' -f1)" = "$(sha256sum tests/integration/Cargo.lock | cut -d' ' -f1)" ]; then
  note FAIL "root and integration lockfiles are identical — workspaces are NOT separate"
  fail=1
else
  note ok "root and integration lockfiles are distinct"
fi

if ! grep -qE '^\[workspace\]' tests/integration/Cargo.toml 2>/dev/null; then
  note FAIL "tests/integration is not its own workspace"
  fail=1
else
  note ok "tests/integration declares its own [workspace]"
fi

# ── 2. two clean builds, compared ─────────────────────────────────────────
echo "== 2. reproducibility (two clean builds) =="
rm -f target/deploy/phew_lock.so
cargo build-sbf >/dev/null 2>&1 || { note FAIL "build-sbf failed"; exit 1; }
A=$(sha256sum target/deploy/phew_lock.so | cut -d' ' -f1)
rm -f target/deploy/phew_lock.so
cargo build-sbf >/dev/null 2>&1 || { note FAIL "second build-sbf failed"; exit 1; }
B=$(sha256sum target/deploy/phew_lock.so | cut -d' ' -f1)
if [ "$A" != "$B" ]; then
  note FAIL "build is NOT reproducible: $A vs $B"
  fail=1
else
  note ok "reproducible: $A"
fi

# ── 3. full provenance of this build ──────────────────────────────────────
HOST_RUSTC=$(rustc --version 2>/dev/null)
SBF_RUSTC=$("$HOME/.cache/solana/v1.52/platform-tools/rust/bin/rustc" --version 2>/dev/null)
SOLANA=$(solana --version 2>/dev/null)
ANCHOR=$(anchor --version 2>/dev/null)
LOCK_SHA=$(sha256sum Cargo.lock | cut -d' ' -f1)
COMMIT=$(git rev-parse HEAD 2>/dev/null || echo "not-a-git-repo")
DIRTY=$([ -n "$(git status --porcelain 2>/dev/null)" ] && echo true || echo false)

# ── 4. compare or approve ─────────────────────────────────────────────────
echo "== 3. baseline =="
if [ "$APPROVE" = "--approve" ]; then
  : "${REASON:?set REASON='why this artifact legitimately changed' to approve}"
  mkdir -p "$(dirname "$BASELINE")"
  cat > "$BASELINE" <<JSON
{
  "artifact_sha256": "$A",
  "approved_at": "$(date -u +%Y-%m-%dT%H:%M:%SZ)",
  "reason": "$REASON",
  "source_commit": "$COMMIT",
  "working_tree_dirty": $DIRTY,
  "cargo_lock_sha256": "$LOCK_SHA",
  "build_command": "cargo build-sbf",
  "toolchain": {
    "deployment_sbf_rustc": "$SBF_RUSTC",
    "platform_tools": "v1.52",
    "solana_cli": "$SOLANA",
    "anchor_cli": "$ANCHOR",
    "host_rustc_informational_only": "$HOST_RUSTC"
  }
}
JSON
  note ok "baseline recorded -> $BASELINE"
  [ "$DIRTY" = "true" ] && note WARN "approved from a DIRTY working tree — commit first"
  cat "$BASELINE"
  exit 0
fi

if [ ! -f "$BASELINE" ]; then
  note FAIL "no approved baseline at $BASELINE. Review the build, then:"
  echo "         REASON='initial baseline' scripts/check-artifact.sh --approve"
  exit 1
fi

EXPECTED=$(python -c "import json;print(json.load(open('$BASELINE'))['artifact_sha256'])" 2>/dev/null)
note "" "expected $EXPECTED"
note "" "actual   $A"
if [ "$A" != "$EXPECTED" ]; then
  note FAIL "deployable artifact changed and is NOT approved."
  echo "         If this is a legitimate code change, review the diff and run:"
  echo "         REASON='<what changed and why>' scripts/check-artifact.sh --approve"
  fail=1
else
  note ok "artifact matches the approved baseline"
fi

[ $fail -eq 0 ] && echo "ARTIFACT INTEGRITY OK" || echo "ARTIFACT INTEGRITY FAILED"
exit $fail
