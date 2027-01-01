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

import { resolveRustBinary, rustBinaryPaths } from "./rust-frontend.ts";

/** A crate-shaped fixture: `<root>/target/<profile>/nomo-tui` per profile,
 * each with a controllable mtime so the freshness rule is exercised rather
 * than assumed. */
const hostBinary = process.platform === "win32" ? "nomo-tui.exe" : "nomo-tui";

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
    const binary = join(dir, hostBinary);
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
    join(root, "target", "debug", hostBinary),
  );
});

test("only a release build resolves to release", (t) => {
  const root = crateTree(t, { release: 1_700_000_000 });
  assert.equal(
    resolveRustBinary({}, root),
    join(root, "target", "release", hostBinary),
  );
});

test("a newer release build wins over an older debug build", (t) => {
  const root = crateTree(t, { debug: 1_700_000_000, release: 1_700_000_100 });
  assert.equal(
    resolveRustBinary({}, root),
    join(root, "target", "release", hostBinary),
  );
});

test("a newer debug build wins over an older release build", (t) => {
  const root = crateTree(t, { debug: 1_700_000_100, release: 1_700_000_000 });
  assert.equal(
    resolveRustBinary({}, root),
    join(root, "target", "debug", hostBinary),
  );
});

test("equal mtimes resolve to release, the optimized artifact", (t) => {
  const root = crateTree(t, { debug: 1_700_000_000, release: 1_700_000_000 });
  assert.equal(
    resolveRustBinary({}, root),
    join(root, "target", "release", hostBinary),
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

for (const [platform, suffix] of [
  ["Windows", ".exe"],
  ["Unix", ""],
] as const) {
  test(`${platform} resolves both build profiles with suffix "${suffix}"`, (t) => {
    const root = crateTree(t, {});
    const paths = rustBinaryPaths(root, suffix);
    assert.deepEqual(paths, {
      debug: join(root, "target", "debug", `nomo-tui${suffix}`),
      release: join(root, "target", "release", `nomo-tui${suffix}`),
    });

    const other = rustBinaryPaths(root, suffix === "" ? ".exe" : "");
    for (const profile of ["debug", "release"] as const) {
      mkdirSync(join(root, "target", profile), { recursive: true });
      writeFileSync(other[profile], "");
      utimesSync(other[profile], 1_700_000_200, 1_700_000_200);
    }
    // A binary for the other platform is not a substitute.
    assert.equal(resolveRustBinary({}, root, suffix), undefined);

    writeFileSync(paths.debug, "");
    utimesSync(paths.debug, 1_700_000_100, 1_700_000_100);
    assert.equal(resolveRustBinary({}, root, suffix), paths.debug);

    writeFileSync(paths.release, "");
    utimesSync(paths.release, 1_700_000_100, 1_700_000_100);
    assert.equal(resolveRustBinary({}, root, suffix), paths.release);

    utimesSync(paths.debug, 1_700_000_300, 1_700_000_300);
    assert.equal(resolveRustBinary({}, root, suffix), paths.debug);
  });

  test(`${platform} uses an explicit NOMO_TUI_RS_BIN path unchanged`, (t) => {
    const root = crateTree(t, { release: 1_700_000_000 });
    for (const name of ["custom-client", "custom-client.exe"]) {
      const override = join(root, name);
      writeFileSync(override, "");
      assert.equal(
        resolveRustBinary({ NOMO_TUI_RS_BIN: override }, root, suffix),
        override,
      );
    }
    const missing = join(root, "missing-client");
    writeFileSync(`${missing}.exe`, "");
    assert.equal(
      resolveRustBinary({ NOMO_TUI_RS_BIN: missing }, root, suffix),
      undefined,
    );
  });
}
