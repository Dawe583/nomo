import test from "node:test";
import assert from "node:assert/strict";
import { readdirSync, readFileSync, existsSync } from "node:fs";
import { join, relative, resolve } from "node:path";
import { spawnSync } from "node:child_process";

/**
 * Every shell script in scripts/ parses under the interpreter its
 * shebang names. The scripts include the user-facing install path
 * (install-nomo.sh) and the PTY battery runners, so a syntax error
 * landing here is user-visible breakage that no test suite would catch:
 * node --test never reads these files. The check keys on the shebang
 * rather than the extension because the repo mixes bash, sh and zsh
 * (prime-poll.sh uses zsh nullglob qualifiers that bash cannot parse).
 */

const root = resolve(import.meta.dirname, "../..");
const scriptsDir = join(root, "scripts");

function* walk(dir) {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    if (entry.name === "node_modules" || entry.name === "__pycache__") {
      continue;
    }
    const full = join(dir, entry.name);
    if (entry.isDirectory()) {
      yield* walk(full);
    } else if (entry.name.endsWith(".sh")) {
      yield full;
    }
  }
}

function interpreterFor(file) {
  const first = readFileSync(file, "utf8").split("\n", 1)[0] ?? "";
  if (!first.startsWith("#!")) return { error: "no shebang line" };
  if (/\bzsh\b/.test(first)) return { bin: "zsh" };
  if (/\bbash\b/.test(first)) return { bin: "bash" };
  if (/(?:^|\/)sh\b|\bsh$/.test(first.replace(/^#!\s*\S*env\s+/, "#"))) {
    return { bin: "sh" };
  }
  return { error: `unrecognized interpreter in shebang: ${first}` };
}

test("every shell script parses under its shebang interpreter", () => {
  const failures = [];
  const checked = [];
  for (const file of walk(scriptsDir)) {
    const rel = relative(root, file);
    const interp = interpreterFor(file);
    if (interp.error) {
      failures.push(`${rel}: ${interp.error}`);
      continue;
    }
    if (spawnSync("command", ["-v", interp.bin], { shell: true }).status !== 0) {
      continue; // interpreter absent on this runner: absence is not breakage
    }
    const run = spawnSync(interp.bin, ["-n", file], { encoding: "utf8" });
    if (run.status !== 0) {
      failures.push(
        `${rel}: ${(run.stderr ?? "").trim().split("\n")[0] ?? "parse failure"}`,
      );
      continue;
    }
    checked.push(rel);
  }
  assert.ok(checked.length >= 10, `expected at least 10 shell scripts, found ${checked.length}`);
  assert.deepEqual(
    failures,
    [],
    "shell scripts that fail to parse:\n" + failures.join("\n"),
  );
});
