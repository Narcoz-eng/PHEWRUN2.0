#!/usr/bin/env bash
# Deployable-artifact hash guard.
#
# A test-only dev-dependency once changed this binary (f660f54c -> 03224582)
# because Cargo unifies versions across a workspace. Test crates now live in
# their own workspace under tests/, and this pins the result so any recurrence
# fails the build rather than shipping different bytes than were reviewed.
set -uo pipefail
export PATH="/c/solana/active_release/bin:$PATH"
EXPECTED="f660f54c720448969af81bae529eace6ae438372486747360dde62def58a6b22"
rm -f target/deploy/phew_lock.so
cargo build-sbf >/dev/null 2>&1 || { echo "FAIL: build-sbf failed"; exit 1; }
ACTUAL=$(sha256sum target/deploy/phew_lock.so | cut -d' ' -f1)
echo "expected: $EXPECTED"
echo "actual:   $ACTUAL"
if [ "$ACTUAL" != "$EXPECTED" ]; then
  echo "FAIL: deployable artifact changed. If intentional, update EXPECTED in this script"
  echo "      AND state why in docs/security/remaining-risks.md."
  exit 1
fi
echo "ARTIFACT HASH OK"
