import assert from "node:assert/strict";
import {
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  utimesSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test, { type TestContext } from "node:test";

import { resolveRustBinary } from "./rust-frontend.ts";

/** A crate-shaped fixture: `<root>/target/<profile>/nomo-tui` per profile,
 * each with a controllable mtime so the freshness rule is exercised rather
 * than assumed. */
const crateTree = (
  t: TestContext,
  mtimes: Partial<Record<"debug" | "release", number>>,
) => {
  const root = mkdtempSync(join(tmpdir(), "nomo-rust-bin-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  for (const profile of ["debug", "release"] as const) {
    const mtime = mtimes[profile];
    if (mtime === undefined) continue;
    const dir = join(root, "target", profile);
    mkdirSync(dir, { recursive: true });
    const binary = join(dir, "nomo-tui");
    writeFileSync(binary, "");
    utimesSync(binary, mtime, mtime);
  }
  return root;
};

test("NOMO_TUI_RS_BIN override wins over both cargo profiles", (t) => {
  const root = crateTree(t, { debug: 1_700_000_000, release: 1_700_000_100 });
  const override = join(root, "custom-nomo-tui");
  writeFileSync(override, "");
  assert.equal(resolveRustBinary({ NOMO_TUI_RS_BIN: override }, root), override);
});

test("only a debug build resolves to debug", (t) => {
  const root = crateTree(t, { debug: 1_700_000_000 });
  assert.equal(
    resolveRustBinary({}, root),
    join(root, "target", "debug", "nomo-tui"),
  );
});

test("only a release build resolves to release", (t) => {
  const root = crateTree(t, { release: 1_700_000_000 });
  assert.equal(
    resolveRustBinary({}, root),
    join(root, "target", "release", "nomo-tui"),
  );
});

test("a newer release build wins over an older debug build", (t) => {
  const root = crateTree(t, { debug: 1_700_000_000, release: 1_700_000_100 });
  assert.equal(
    resolveRustBinary({}, root),
    join(root, "target", "release", "nomo-tui"),
  );
});

test("a newer debug build wins over an older release build", (t) => {
  const root = crateTree(t, { debug: 1_700_000_100, release: 1_700_000_000 });
  assert.equal(
    resolveRustBinary({}, root),
    join(root, "target", "debug", "nomo-tui"),
  );
});

test("equal mtimes resolve to release, the optimized artifact", (t) => {
  const root = crateTree(t, { debug: 1_700_000_000, release: 1_700_000_000 });
  assert.equal(
    resolveRustBinary({}, root),
    join(root, "target", "release", "nomo-tui"),
  );
});

test("neither profile exists resolves to undefined", (t) => {
  const root = crateTree(t, {});
  assert.equal(resolveRustBinary({}, root), undefined);
});

test("Rust Ctrl+P offers /config but not the TS-only /providers", () => {
  // Check the private wire catalog, not the broader TS command registry.
  const source = readFileSync(new URL("./rust-frontend.ts", import.meta.url), "utf8");
  const catalog = source.match(/const RUST_PALETTE\s*=\s*\[([\s\S]*?)\]\s*as const/)?.[1];
  assert.ok(catalog, "Rust wire palette not found");
  assert.match(catalog, /^\s*\[\s*["']config["']\s*,/m);
  assert.doesNotMatch(catalog, /^\s*\[\s*["']providers["']\s*,/m);
});
