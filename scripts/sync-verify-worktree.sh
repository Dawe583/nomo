#!/bin/bash
# Mirror the wave file set from the main tree into the /tmp/nomo-verify
# worktree. The verification base must stay clean origin/main except for
# exactly the files a wave owns; this script encodes that file set so no
# wave improvises its own mirror list. Usage:
#   bash scripts/sync-verify-worktree.sh           - mirror the standard set
#   bash scripts/sync-verify-worktree.sh extra.rs  - plus one extra file
# Idempotent; safe to run repeatedly mid-wave.
set -e
cd "$(git rev-parse --show-toplevel)"
WT=/tmp/nomo-verify

if [ ! -d "$WT/packages/tui-rs/src" ]; then
  echo "verify worktree missing at $WT - create it per AGENTS.local.md" >&2
  exit 1
fi

# The wave-owned rust crate files.
for f in protocol.rs state.rs slash.rs render.rs main.rs tests.rs clipboard.rs search.rs markdown.rs; do
  src="packages/tui-rs/src/$f"
  [ -f "$src" ] && cp "$src" "$WT/packages/tui-rs/src/$f"
done

# The wave-owned wire files.
for f in tui-transport-server.ts tui-transport-server.test.ts tui-protocol.ts; do
  src="packages/workbench/src/$f"
  [ -f "$src" ] && cp "$src" "$WT/packages/workbench/src/$f"
done

# Frontend wiring (parent-owned, harmless to mirror).
cp packages/cli/src/tui/rust-frontend.ts "$WT/packages/cli/src/tui/rust-frontend.ts" 2>/dev/null || true

# Every PTY driver and the fixture harness.
mkdir -p "$WT/scripts/rust-tui-pty"
cp scripts/rust-tui-pty/*.py "$WT/scripts/rust-tui-pty/" 2>/dev/null || true

# Extra files passed as arguments, mirrored at the same relative path.
for extra in "$@"; do
  if [ -f "$extra" ]; then
    mkdir -p "$WT/$(dirname "$extra")"
    cp "$extra" "$WT/$extra"
    echo "mirrored extra: $extra"
  fi
done

echo "mirror synced: $(date +%H:%M:%S)"
