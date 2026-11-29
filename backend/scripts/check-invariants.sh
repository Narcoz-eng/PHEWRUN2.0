#!/usr/bin/env bash
# Structural invariants that code review alone will not reliably catch.
# See docs/architecture/01-product-domain-model.md section 4.
set -u
fail=0
note(){ printf '  %-6s %s\n' "$1" "$2"; }

# D3 — position state is DERIVED. A `state` column would need a job to flip
# rows at maturity, and a stalled job tells a user they cannot withdraw when
# they can.
if grep -rnE "^\s*state:\s*(text|stored|pg)" src/db/schema/*.ts >/dev/null 2>&1; then
  note FAIL "D3: a 'state' column exists in the schema — state must be derived"; fail=1
else
  note ok "D3: no stored 'state' column"
fi

# The derivation itself must be a pure function of (status, unlockTs, now).
# No clock, no entropy, no config lookup can leak into it.
if grep -nE "Date\.now|new Date|Math\.random|process\.env" src/domain/state.ts >/dev/null 2>&1; then
  note FAIL "state.ts reads ambient state — nowTs must always be passed in"; fail=1
else
  note ok "state.ts is pure (no clock, entropy or env)"
fi

# I10 — a redeemable amount comes from chain state only. The backend must
# never compute one.
if [ -d src/modules/tx-builder ]; then
  if grep -rnE "redeemableAmount\s*=|computeRedeem" src/modules/tx-builder >/dev/null 2>&1; then
    note FAIL "I10: tx-builder computes a redeemable amount"; fail=1
  else
    note ok "I10: tx-builder derives no redeemable amount"
  fi
else
  note skip "I10: tx-builder not implemented yet"
fi

# Gamification must never condition a reward on whether a position is locked.
if grep -rnE "storedStatus|unlockTs|positionState|isRedeemable" src/domain/xp.ts >/dev/null 2>&1; then
  note FAIL "gamification reads lock state as a reward condition"; fail=1
else
  note ok "gamification independent of lock state"
fi

[ $fail -eq 0 ] && echo "  all invariants hold" || echo "  INVARIANT CHECK FAILED"
exit $fail
