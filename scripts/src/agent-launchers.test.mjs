import test from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import {
  copyFileSync,
  mkdirSync,
  mkdtempSync,
  realpathSync,
  rmSync,
  symlinkSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

for (const agent of ["omp", "prime-agent"]) {
  test(`${agent} preserves the prompt and task arguments`, (t) => {
    if (process.platform === "win32") return t.skip("POSIX Bash launcher");

    const home = realpathSync(mkdtempSync(join(tmpdir(), "nomo-launch-")));
    t.after(() => rmSync(home, { recursive: true, force: true }));
    const root = join(home, "fixture project");
    const bin = join(home, "bin");
    assert.ok(!bin.includes(":"), "PATH must contain only the fixture bin");
    mkdirSync(bin);
    symlinkSync("/bin/cat", join(bin, "cat"));
    symlinkSync("/usr/bin/dirname", join(bin, "dirname"));

    // Exercise the real wrapper, but never load the developer's instructions.
    const name = `nomo-${agent}.sh`;
    const script = join(root, "scripts", name);
    mkdirSync(join(root, "scripts"), { recursive: true });
    copyFileSync(join(import.meta.dirname, "..", name), script);
    mkdirSync(join(root, ".opencode", "prompts"), { recursive: true });
    mkdirSync(join(root, "docs"));
    writeFileSync(join(root, "AGENTS.local.md"), "local rules\n");
    writeFileSync(
      join(root, ".opencode/prompts/nomo-system.md"),
      "shared\nprompt\n",
    );
    writeFileSync(join(root, "docs/agent-work-system.md"), "work guide\n");

    const task = ["review this fixture", "two\nlines", ""];
    const launch = () =>
      spawnSync("/bin/bash", [script, ...task], {
        cwd: home,
        env: { HOME: home, PATH: bin },
        encoding: "utf8",
        timeout: 5_000,
      });

    // No inherited PATH, shell startup hooks, or installed agent fallback.
    const absent = launch();
    assert.equal(absent.status, 127, absent.stderr);
    assert.match(absent.stderr, /not installed or not on PATH/);

    // NUL records preserve empty arguments and distinguish embedded newlines.
    writeFileSync(join(bin, agent), `#!/bin/sh\nprintf '%s\\0' "$@"\n`, {
      mode: 0o700,
    });
    const run = launch();
    assert.equal(run.status, 0, run.stderr);
    assert.deepEqual(run.stdout.split("\0"), [
      "--cwd",
      root,
      "--append-system-prompt",
      "local rules\n\nshared\nprompt\n\nwork guide",
      ...(agent === "prime-agent" ? ["--autonomous"] : []),
      ...task,
      "", // Trailing NUL from printf.
    ]);
  });
}
