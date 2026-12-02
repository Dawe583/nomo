#!/bin/bash
# Parallel variant of final_battery.sh: wave drivers fork their own PTY
# chains against ephemeral fixture ports and per-driver isolated data
# directories, so nothing in the harness serializes them except wall
# time. Verified isolation facts before parallelizing (2026-12-02):
# every driver spawns its own node fixture listening on listen(0), every
# driver case uses its own mkdtemp for NOMO_DATA_DIR/HOME, and base.py's
# SCRATCH directory is created per driver process rather than shared.
#
# Usage: bash scripts/rust-tui-pty/parallel_battery.sh
# Exit 0 when every driver and gate passes, 1 otherwise. Individual driver
# logs land in /tmp/battery-<name>.log exactly like the serial runner, and
# the PASS/FAIL line order is sorted for diff-stable output.
cd "$(dirname "$0")/../.." || exit 2
FAIL=0
PIDS=""

for driver in scripts/rust-tui-pty/r*_verify.py scripts/rust-tui-pty/narrow_verify.py; do
  name=$(basename "$driver" .py)
  (
    if timeout 180 python3 "$driver" >/tmp/battery-"$name".log 2>&1; then
      echo "PASS $name" > /tmp/battery-"$name".verdict
    else
      echo "FAIL $name (see /tmp/battery-$name.log)" > /tmp/battery-"$name".verdict
    fi
  ) &
  PIDS="$PIDS $!"
done

# Gates run concurrently with the drivers: cargo test and the transport
# test are independent of the PTY chains.
(
  if (cd packages/tui-rs && cargo test --offline > /tmp/battery-cargo.log 2>&1); then
    echo "PASS cargo" > /tmp/battery-gate-cargo.verdict
  else
    echo "FAIL cargo test (see /tmp/battery-cargo.log)" > /tmp/battery-gate-cargo.verdict
  fi
) &
PIDS="$PIDS $!"
(
  if node --test packages/workbench/src/tui-transport-server.test.ts > /tmp/battery-transport.log 2>&1; then
    echo "PASS transport" > /tmp/battery-gate-transport.verdict
  else
    echo "FAIL transport tests (see /tmp/battery-transport.log)" > /tmp/battery-gate-transport.verdict
  fi
) &
PIDS="$PIDS $!"

if node scripts/src/work-graph-check.mjs > /tmp/battery-graph.log 2>&1; then
  tail -1 /tmp/battery-graph.log
else
  echo "FAIL graph-check (see /tmp/battery-graph.log)"
  FAIL=1
fi

wait $PIDS

for verdict in /tmp/battery-*.verdict; do
  [ -f "$verdict" ] || continue
  line=$(cat "$verdict")
  echo "$line"
  case "$line" in FAIL*) FAIL=1 ;; esac
  rm -f "$verdict"
done

# Detail lines the serial battery prints for the gates, kept identical so
# the battery log format does not drift between the two runners.
grep "test result" /tmp/battery-cargo.log 2>/dev/null | tail -1
grep -E "^[INFO] (pass|fail)" /tmp/battery-transport.log 2>/dev/null | head -2

if [ "$FAIL" -eq 0 ]; then
  echo "BATTERY PASS: all drivers and gates green"
else
  echo "BATTERY FAIL: at least one driver failed"
fi
exit "$FAIL"
