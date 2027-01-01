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
# Exit 0 when every driver and gate passes, 1 otherwise. On failure the
# state directory is kept and the FAIL lines name it; on success it is
# removed, since a green battery has nothing to diagnose.
cd "$(dirname "$0")/../.." || exit 2
# Verdicts and logs live in a per-run directory: the fixed /tmp/battery-*
# paths meant two concurrent batteries (the gate plus a manual run) read
# each other's verdict files and could inherit a pass. mktemp makes the
# state unique per invocation; logs keep their diagnostic names inside it.
STATE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/nomo-battery-XXXXXX")"

FAIL=0
PIDS=""
CONCURRENCY="${BATTERY_CONCURRENCY:-4}"

# BATTERY_SHARD="2/4" runs every fourth driver starting at the second, so a
# hosted runner can split the battery across jobs. The gates run in shard 1.
SHARD="${BATTERY_SHARD:-1/1}"
SHARD_INDEX="${SHARD%/*}"
SHARD_COUNT="${SHARD#*/}"

# The drivers must exec the binary built from this checkout, never a stale
# artifact in the repository target directory. Cargo therefore uses an
# external shared target cache and the drivers receive the exact binary path
# through NOMO_TUI_RS_BIN. --locked keeps dependency resolution immutable.
if ! command -v cargo >/dev/null 2>&1; then
  echo "UNRUN: no cargo toolchain on this runner" >&2
  exit 2
fi
CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-${TMPDIR:-/tmp}/nomo-tui-cargo-target}"
case "$CARGO_TARGET_DIR" in
  /*) ;;
  *) CARGO_TARGET_DIR="$PWD/$CARGO_TARGET_DIR" ;;
esac
export CARGO_TARGET_DIR
mkdir -p "$CARGO_TARGET_DIR" || exit 2
if ! (cd packages/tui-rs && cargo build --offline --locked > "$STATE_DIR"/build.log 2>&1); then
  echo "FAIL cargo build (see $STATE_DIR/build.log)"
  exit 1
fi
export NOMO_TUI_RS_BIN="$CARGO_TARGET_DIR/debug/nomo-tui"

spawn_driver() {
  driver="$1"
  name=$(basename "$driver" .py)
  (
    started=$(date +%s)
    # One retry per driver: the failure mode under parallel load is the
    # PTY master dying mid-write (EIO) when the machine saturates, a
    # harness-level flake rather than an assertion failure - measured
    # 2026-12-02 with the r38 driver, which passed serially three times
    # in a row while flaking once in four parallel runs. A failed first
    # attempt reruns once; a driver that fails BOTH attempts reports
    # FAIL honestly. Serial execution stays the authority on real
    # defects; this only keeps load flakes from drowning the signal.
    if timeout 180 python3 "$driver" >"$STATE_DIR"/"$name".log 2>&1; then
      echo "PASS $name" > "$STATE_DIR"/"$name".verdict
    elif timeout 180 python3 "$driver" >"$STATE_DIR"/"$name"-retry.log 2>&1; then
      echo "PASS $name (second attempt)" > "$STATE_DIR"/"$name".verdict
    else
      echo "FAIL $name (see $STATE_DIR/$name.log and -retry.log)" > "$STATE_DIR"/"$name".verdict
    fi
    # Printed as each driver ends, so a job that is cut off still says where
    # the time went.
    echo "done in $(($(date +%s) - started))s: $(cat "$STATE_DIR"/"$name".verdict)"
  ) &
  PIDS="$PIDS $!"
}


ACTIVE=0
NUMBER=0
for driver in scripts/rust-tui-pty/r*_verify.py scripts/rust-tui-pty/narrow_verify.py; do
  NUMBER=$((NUMBER + 1))
  if [ $(((NUMBER - 1) % SHARD_COUNT)) -ne $((SHARD_INDEX - 1)) ]; then
    continue
  fi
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
if [ "$SHARD_INDEX" -eq 1 ]; then
(
  if (cd packages/tui-rs && cargo test --offline --locked > "$STATE_DIR"/cargo.log 2>&1); then
    echo "PASS cargo" > "$STATE_DIR"/gate-cargo.verdict
  else
    echo "FAIL cargo test (see "$STATE_DIR"/cargo.log)" > "$STATE_DIR"/gate-cargo.verdict
  fi
) &
PIDS="$PIDS $!"
(
  if node --test packages/workbench/src/tui-transport-server.test.ts > "$STATE_DIR"/transport.log 2>&1; then
    echo "PASS transport" > "$STATE_DIR"/gate-transport.verdict
  else
    echo "FAIL transport tests (see $STATE_DIR/transport.log)" > "$STATE_DIR"/gate-transport.verdict
  fi
) &
PIDS="$PIDS $!"
fi

if node scripts/src/work-graph-check.mjs > "$STATE_DIR"/graph.log 2>&1; then
  tail -1 "$STATE_DIR"/graph.log
else
  echo "FAIL graph-check (see $STATE_DIR/graph.log)"
  FAIL=1
fi

# Every pid in PIDS that `wait -n` already reaped now reports "not a child
# of this shell" - expected noise, since the verdict files are the truth and
# wait only needs to block until the last child exits. The exit status of
# this wait is never consulted.
wait $PIDS 2>/dev/null

PASSES=0
for verdict in "$STATE_DIR"/*.verdict; do
  [ -f "$verdict" ] || continue
  line=$(cat "$verdict")
  echo "$line"
  case "$line" in
    FAIL*) FAIL=1 ;;
    PASS*) PASSES=$((PASSES + 1)) ;;
  esac
  rm -f "$verdict"
done

# Detail lines the serial battery prints for the gates, kept identical so
# the battery log format does not drift between the two runners.
grep "test result" "$STATE_DIR"/cargo.log 2>/dev/null | tail -1
grep -E "^[INFO] (pass|fail)" "$STATE_DIR"/transport.log 2>/dev/null | head -2

if [ "$FAIL" -eq 0 ]; then
  rm -rf "$STATE_DIR"
  echo "BATTERY PASS: $PASSES drivers and gates green"
else
  echo "BATTERY FAIL: at least one driver failed (logs in $STATE_DIR)"
fi
exit "$FAIL"
