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
# Same build prologue as the parallel runner: the drivers exec the debug
# binary, and `cargo test` below does not link it. Serial stays the
# authority on real defects, so it must not depend on a stale target/.
if ! command -v cargo >/dev/null 2>&1; then
  echo "UNRUN: no cargo toolchain on this runner" >&2
  exit 2
fi
if ! (cd packages/tui-rs && cargo build --offline > /tmp/battery-build.log 2>&1); then
  echo "FAIL cargo build (see /tmp/battery-build.log)"
  exit 1
fi


for driver in scripts/rust-tui-pty/r*_verify.py scripts/rust-tui-pty/narrow_verify.py; do
  name=$(basename "$driver" .py)
  if timeout 180 python3 "$driver" >/tmp/battery-"$name".log 2>&1; then
    echo "PASS $name"
  else
    echo "FAIL $name (see /tmp/battery-$name.log)"
    FAIL=1
  fi
done

# Gate semantics: every gate must flip FAIL on failure. cargo test itself
# exits nonzero on failure, so the exit code is the truth; grep display is
# cosmetic only. Piped display output never decides the verdict.
if (cd packages/tui-rs && cargo test --offline > /tmp/battery-cargo.log 2>&1); then
  grep "test result" /tmp/battery-cargo.log | tail -1
else
  echo "FAIL cargo test (see /tmp/battery-cargo.log)"
  grep -E "test result|error" /tmp/battery-cargo.log | tail -3
  FAIL=1
fi
if node --test packages/workbench/src/tui-transport-server.test.ts > /tmp/battery-transport.log 2>&1; then
  grep -E "pass|fail" /tmp/battery-transport.log | head -2
else
  echo "FAIL transport tests (see /tmp/battery-transport.log)"
  FAIL=1
fi
if node scripts/src/work-graph-check.mjs > /tmp/battery-graph.log 2>&1; then
  tail -1 /tmp/battery-graph.log
else
  echo "FAIL graph-check (see /tmp/battery-graph.log)"
  FAIL=1
fi
if ! git diff --check > /tmp/battery-diffcheck.log 2>&1; then
  echo "FAIL git diff --check (see /tmp/battery-diffcheck.log)"
  head -2 /tmp/battery-diffcheck.log
  FAIL=1
fi

if [ "$FAIL" -eq 0 ]; then
  echo "BATTERY PASS: all drivers and gates green"
else
  echo "BATTERY FAIL: at least one driver failed"
fi
exit "$FAIL"
