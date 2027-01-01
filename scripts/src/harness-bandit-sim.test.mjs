import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import test from "node:test";
import { fileURLToPath } from "node:url";

import { simulate } from "./harness-bandit-sim.mjs";

const script = fileURLToPath(new URL("./harness-bandit-sim.mjs", import.meta.url));

test("the simulation prefers the better arm and reports samples, regret and the stop reason", () => {
  const report = simulate({ budgetTokens: 200000, seed: 7 });
  assert.equal(report.state.stopReason, "separated");
  assert.ok(report.state.arms[0].samples > report.state.arms[1].samples);
  assert.ok(report.regret > 0);

  const run = spawnSync(process.execPath, [script], { encoding: "utf8" });
  assert.equal(run.status, 0, run.stderr);
  assert.match(run.stdout, /arm\s+samples\s+rate\s+simple-regret/);
  assert.match(run.stdout, /compaction-75\s+\d+\s+0\.80\s+0\.00/);
  assert.match(run.stdout, /regret=\d+\.\d+ spentTokens=\d+ budgetTokens=200000 stop=separated/);
});

test("usage errors are nonzero and no simulation output is printed", () => {
  const run = spawnSync(process.execPath, [script, "--bogus"], { encoding: "utf8" });
  assert.equal(run.status, 2);
  assert.match(run.stderr, /usage: node scripts\/src\/harness-bandit-sim\.mjs/);
});

test("interleaved seeds replay every budget prefix through both stop conditions", () => {
  // Each call starts a fresh history. Compare the full posterior at each
  // prefix, not just the winning arm or the rounded regret in the report.
  const replay = (seed) => Array.from({ length: 8 }, (_, index) => {
    const { state, regret } = simulate({ seed, budgetTokens: (index + 1) * 1000 });
    return { state, regret };
  });
  const seven = replay(7);
  const fortyTwo = replay(42);
  assert.deepEqual(replay(7), seven);
  assert.deepEqual(replay(42), fortyTwo);
  assert.equal(seven.at(-1).state.stopReason, "budget");
  assert.equal(fortyTwo.at(-1).state.stopReason, "separated");
});

test("the CLI honors --seed and reproduces the same report in fresh processes", () => {
  const report = (seed) => {
    const run = spawnSync(process.execPath, [script, "--seed", String(seed), "--budget", "1000"], {
      encoding: "utf8",
    });
    assert.equal(run.status, 0, run.stderr);
    return run.stdout;
  };
  const seven = report(7);
  const fortyTwo = report(42);
  assert.equal(report(7), seven);
  assert.equal(report(42), fortyTwo);

  // The first draws differ. Ignoring --seed would also be repeatable.
  assert.match(seven, /compaction-75\s+1\s/);
  assert.match(seven, /compaction-150\s+0\s/);
  assert.match(fortyTwo, /compaction-150\s+1\s/);
  assert.match(fortyTwo, /compaction-75\s+0\s/);
  assert.match(seven, /regret=0\.00 spentTokens=1000 budgetTokens=1000 stop=budget/);
  assert.match(fortyTwo, /regret=0\.50 spentTokens=1000 budgetTokens=1000 stop=budget/);
});
