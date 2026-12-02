#!/bin/bash
# Parallel variant of final_battery.sh with bounded concurrency: wave
# drivers fork their own PTY chains against ephemeral fixture ports and
# per-driver isolated data directories, so nothing in the harness
# serializes them except wall time. Verified isolation facts before
# parallelizing (2026-12-02): every driver spawns its own node fixture
# listening on listen(0), every driver case uses its own mkdtemp for
# NOMO_DATA_DIR/HOME, and base.py's SCRATCH directory is created per
# driver process rather than shared.
#
# Parallelism is bounded because each driver runs two to three busy
# processes (node fixture, rust client, PTY plumbing) and unbounded
# fan-out saturated the 8-core development machine: the r27 undo-
# selection assertion failed under full parallelism and passed serially,
# a timing flake rather than a product bug. The cap keeps the wall-time
# win without the flakiness.
#
# Usage: bash scripts/rust-tui-pty/parallel_battery.sh
# Exit 0 when every driver and gate passes, 1 otherwise. Individual driver
# logs land in /tmp/battery-<name>.log exactly like the serial runner.
cd "$(dirname "$0")/../.." || exit 2
FAIL=0
PIDS=""
CONCURRENCY=4

spawn_driver() {
  driver="$1"
  name=$(basename "$driver" .py)
  (
    # One retry per driver: the failure mode under parallel load is the
    # PTY master dying mid-write (EIO) when the machine saturates, a
    # harness-level flake rather than an assertion failure - measured
    # 2026-12-02 with the r38 driver, which passed serially three times
    # in a row while flaking once in four parallel runs. A failed first
    # attempt reruns once; a driver that fails BOTH attempts reports
    # FAIL honestly. Serial execution stays the authority on real
    # defects; this only keeps load flakes from drowning the signal.
    if timeout 180 python3 "$driver" >/tmp/battery-"$name".log 2>&1; then
      echo "PASS $name" > /tmp/battery-"$name".verdict
    elif timeout 180 python3 "$driver" >/tmp/battery-"$name"-retry.log 2>&1; then
      echo "PASS $name (second attempt)" > /tmp/battery-"$name".verdict
    else
      echo "FAIL $name (see /tmp/battery-$name.log and -retry.log)" > /tmp/battery-"$name".verdict
    fi
  ) &
  PIDS="$PIDS $!"
}


ACTIVE=0
for driver in scripts/rust-tui-pty/r*_verify.py scripts/rust-tui-pty/narrow_verify.py; do
  spawn_driver "$driver"
  ACTIVE=$((ACTIVE + 1))
  if [ "$ACTIVE" -ge "$CONCURRENCY" ]; then
    # Reap any one finished child before spawning the next; on shells
    # without wait -n the whole batch drains, which is still correct.
    wait -n 2>/dev/null || wait
    ACTIVE=$((ACTIVE - 1))
  fi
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
