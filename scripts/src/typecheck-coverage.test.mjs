import test from "node:test";
import assert from "node:assert/strict";
import { readdirSync, readFileSync, existsSync } from "node:fs";
import { join, resolve } from "node:path";

/**
 * Every TypeScript-bearing workspace package must carry a typecheck
 * script, because the gate's typecheck orchestration discovers them with
 * pnpm's `--if-present`: a package whose manifest lacks the script is
 * silently skipped, and its type errors would pass the gate green. The
 * verifier package is JavaScript-only by design (Node built-ins, zero
 * dependencies) and is the proof of the rule's shape: the test keys on
 * the presence of .ts sources, not on the package list, so a new package
 * is covered or caught the day it gains its first TypeScript file.
 */

const root = resolve(import.meta.dirname, "../..");
const packagesDir = join(root, "packages");

function packageHasTypeScript(dir) {
  const stack = [join(dir, "src")];
  if (!existsSync(stack[0])) return false;
  while (stack.length) {
    const current = stack.pop();
    let entries;
    try {
      entries = readdirSync(current, { withFileTypes: true });
    } catch {
      continue;
    }
    for (const entry of entries) {
      if (entry.name === "node_modules" || entry.name === "dist") continue;
      const full = join(current, entry.name);
      if (entry.isDirectory()) {
        stack.push(full);
      } else if (entry.name.endsWith(".ts") && !entry.name.endsWith(".d.ts")) {
        return true;
      }
    }
  }
  return false;
}

test("every TypeScript-bearing package carries a typecheck script", () => {
  const missing = [];
  for (const entry of readdirSync(packagesDir, { withFileTypes: true })) {
    if (!entry.isDirectory()) continue;
    const dir = join(packagesDir, entry.name);
    const manifestPath = join(dir, "package.json");
    if (!existsSync(manifestPath)) continue;
    if (!packageHasTypeScript(dir)) continue;
    const manifest = JSON.parse(readFileSync(manifestPath, "utf8"));
    const script = manifest.scripts?.typecheck;
    if (typeof script !== "string" || !/tsc\b/.test(script)) {
      missing.push(
        `${entry.name}: has .ts sources but no tsc typecheck script`,
      );
    }
  }
  assert.deepEqual(
    missing,
    [],
    "TypeScript packages invisible to the typecheck gate:\n" +
      missing.join("\n"),
  );
});

test("the gate orchestration still discovers packages by filter", () => {
  // If the root typecheck script ever drops the packages filter or the
  // --if-present flag, the discovery this test defends stops meaning
  // anything. Pin the shape so a refactor of the orchestration updates
  // both sides deliberately.
  const manifest = JSON.parse(
    readFileSync(join(root, "package.json"), "utf8"),
  );
  const typecheck = manifest.scripts?.typecheck ?? "";
  assert.match(typecheck, /--filter "\.\/packages\/\*\*"/);
  assert.match(typecheck, /--if-present/);
});
