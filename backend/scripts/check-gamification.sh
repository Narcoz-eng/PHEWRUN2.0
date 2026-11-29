#!/usr/bin/env bash
# Rewards must never be conditioned on whether a position is still locked.
# See docs/architecture/04a-gamification-social-multichain.md §1.
set -u
if grep -rn --include='*.ts' -E 'storedStatus|unlockTs|positionState|isRedeemable' src/domain/xp.ts src/modules/gamification 2>/dev/null; then
  echo "FAIL: gamification must not read lock state as a reward condition."
  exit 1
fi
echo "OK: gamification does not condition rewards on lock state."
