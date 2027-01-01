#!/usr/bin/env python3
"""Shared Rust client binary resolution for the PTY harness.

The frontend contract lives in packages/cli/src/tui/rust-frontend.ts: an
explicit NOMO_TUI_RS_BIN wins, otherwise the crate target directory is
searched in debug then release order. The harness must resolve the same
binary it later exports to the child process; otherwise preflight can bless
one binary while the spawned frontend silently executes another.
"""
import os
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]


def rust_binary_candidates():
    override = os.environ.get("NOMO_TUI_RS_BIN")
    if override:
        return [Path(override)]
    return [
        ROOT / "packages/tui-rs/target/debug/nomo-tui",
        ROOT / "packages/tui-rs/target/release/nomo-tui",
    ]


def resolve_rust_binary():
    for candidate in rust_binary_candidates():
        if candidate.exists():
            if candidate.is_absolute():
                return str(candidate)
            return str(candidate.resolve())
    return None


def require_rust_binary():
    binary = resolve_rust_binary()
    if binary:
        return binary
    override = os.environ.get("NOMO_TUI_RS_BIN")
    if override:
        raise SystemExit(
            "PTY driver preflight: NOMO_TUI_RS_BIN points at "
            f"{override}, which does not exist."
        )
    raise SystemExit(
        "PTY driver preflight: no rust client binary. Build it with "
        "`cd packages/tui-rs && cargo build --offline` in this checkout "
        "(a fresh worktree never has one), or point NOMO_TUI_RS_BIN at one."
    )
