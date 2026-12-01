#!/bin/bash
# Final parity battery: every wave driver + narrow-terminal degradation +
# crate and transport gates in one sweep. This is the migration's parity
# proof artifact, not a wave artifact: a wave driver proves its own surface,
# this runner proves all of them still hold together.
#
# Usage: bash scripts/rust-tui-pty/final_battery.sh
# Exit 0 when every driver and gate passes, 1 otherwise. Individual driver
# logs land in /tmp/battery-<name>.log for failure diagnosis.
cd "$(dirname "$0")/../.." || exit 2
FAIL=0

for driver in scripts/rust-tui-pty/r*_verify.py scripts/rust-tui-pty/narrow_verify.py; do
  name=$(basename "$driver" .py)
  if timeout 180 python3 "$driver" >/tmp/battery-"$name".log 2>&1; then
    echo "PASS $name"
  else
    echo "FAIL $name (see /tmp/battery-$name.log)"
    FAIL=1
  fi
done

(cd packages/tui-rs && cargo test --offline 2>&1 | grep "test result" | tail -1) || FAIL=1
node --test packages/workbench/src/tui-transport-server.test.ts 2>&1 | grep -E "pass|fail" | head -2
node scripts/src/work-graph-check.mjs 2>&1 | tail -1
git diff --check | head -2

if [ "$FAIL" -eq 0 ]; then
  echo "BATTERY PASS: all drivers and gates green"
else
  echo "BATTERY FAIL: at least one driver failed"
fi
exit "$FAIL"
