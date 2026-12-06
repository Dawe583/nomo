import test from "node:test";
import assert from "node:assert/strict";
import { statSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { createBrowserProfileDir } from "./cdp.mjs";

test("browser profile directories are unpredictable, unique and private", () => {
  // The profile holds the QA browser's session state, which can carry
  // signed-in cookies. The previous fixed `nomo-qa-chrome-<pid>` name let any
  // local process pre-create or watch for the directory on a shared /tmp, so
  // the regression pins the three properties mkdtemp is there for.
  const first = createBrowserProfileDir();
  const second = createBrowserProfileDir();
  try {
    assert.notEqual(first, second);
    const prefix = join(tmpdir(), "nomo-qa-chrome-");
    assert.ok(first.startsWith(prefix), `${first} escapes the tmpdir prefix`);
    const suffix = first.slice(prefix.length);
    assert.match(suffix, /^[A-Za-z0-9_-]{6,}$/u);
    assert.notEqual(suffix, String(process.pid));
    const mode = statSync(first).mode & 0o777;
    assert.equal(
      mode,
      0o700,
      `profile directory mode is ${mode.toString(8)}, readable by others`,
    );
  } finally {
    rmSync(first, { recursive: true, force: true });
    rmSync(second, { recursive: true, force: true });
  }
});
