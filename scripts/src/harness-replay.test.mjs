import test, { describe } from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

import { replayRewards } from "./harness-replay.mjs";
import { rewardRecord } from "../../packages/workbench/src/harness-scores.ts";

const script = fileURLToPath(new URL("./harness-replay.mjs", import.meta.url));

const record = (overrides = {}) =>
  rewardRecord({
    caseId: "read-before-write",
    variantId: "sha256:fixture",
    baselineVariantId: null,
    changedAxis: null,
    passed: true,
    guardrails: { deny_rate: 0 },
    costUsd: 0.001,
    latencyMs: 400,
    approvalMs: "unmeasured",
    weights: { breach: 0.5, cost: 1, latency: 0.001 },
    ...overrides,
  });

const entry = (seq, body) => ({
  workspace: "replay-ws",
  seq,
  body,
  prev_hash: "0".repeat(64),
  hash: "1".repeat(64),
  key_id: "fixture",
  alg: "ed25519",
  signature: "fixture",
});

/** One good record, one tampered record, one unrelated tool entry. */
function fixtureChain() {
  const good = record();
  const tampered = { ...record({ caseId: "approval-hold" }), passed: false };
  return [
    entry(1, { tool: "read", klass: "r0", decision: "execute:completed" }),
    entry(2, good),
    entry(3, tampered),
  ]
    .map((line) => JSON.stringify(line))
    .join("\n");
}

describe("harness-replay", () => {
  test("an untouched record matches and a tampered one is named", () => {
    const report = replayRewards(fixtureChain());
    assert.equal(report.records, 2);
    assert.equal(report.matched, 1);
    assert.equal(report.skipped, 1);
    assert.deepEqual(
      report.results.map((result) => [result.where, result.caseId, result.status]),
      [
        ["seq 2", "read-before-write", "match"],
        ["seq 3", "approval-hold", "mismatch"],
      ],
    );
    assert.equal(report.results[1].stored, 1 - 0.001 - 400 * 0.001);
    assert.equal(report.results[1].recomputed, 0 - 0.5 * 0 - 0.001 - 400 * 0.001);
  });

  test("bare eval record lines replay like chain entries", () => {
    const report = replayRewards(`${JSON.stringify(record())}\n${JSON.stringify({ ...record(), reward: 1 })}\n`);
    assert.deepEqual(report.results.map((result) => [result.where, result.status]), [
      ["line 1", "match"],
      ["line 2", "mismatch"],
    ]);
  });

  test("an unmeasured reward must stay unmeasured, and an invented number is a mismatch", () => {
    const unmeasured = record({ costUsd: "unmeasured" });
    assert.equal(unmeasured.reward, "unmeasured");
    const report = replayRewards(
      [unmeasured, { ...unmeasured, reward: 1 }].map((line) => JSON.stringify(line)).join("\n"),
    );
    assert.deepEqual(report.results.map((result) => result.status), ["match", "mismatch"]);
  });

  test("replay needs an explicit boolean passed, even for an unmeasured reward", () => {
    const good = Object.freeze(record());
    const failed = Object.freeze(record({ passed: false }));
    const { passed, ...missing } = failed;
    assert.equal(passed, false);
    const unmeasured = Object.freeze(record({ passed: false, costUsd: "unmeasured" }));
    const rows = [
      good, failed, unmeasured, missing,
      entry(9, { ...good, passed: "false" }),
      { ...failed, passed: null },
      { ...good, passed: 1 },
      { ...unmeasured, passed: "false" },
    ];
    const report = replayRewards(rows.map((line) => JSON.stringify(line)).join("\n"));
    assert.equal(report.matched, 3);
    assert.equal(report.invalid, 5);
    assert.deepEqual(report.results.slice(3), ["line 4", "seq 9", "line 6", "line 7", "line 8"].map((where) => ({
      where, status: "invalid", reason: "invalid-passed",
    })));
  });

  test("the CLI refuses a non-boolean pass flag without printing the malformed record", () => {
    const dir = mkdtempSync(join(tmpdir(), "harness-replay-"));
    try {
      const file = join(dir, "flags.jsonl");
      const bad = { ...record(), caseId: "hidden-case", variantId: "hidden-variant", passed: { value: "hidden-flag" } };
      const rows = [record({ passed: false }), entry(7, bad)];
      writeFileSync(file, rows.map((line) => JSON.stringify(line)).join("\n"));
      const result = spawnSync(process.execPath, [script, file], { encoding: "utf8" });
      assert.equal(result.status, 1);
      assert.match(result.stdout, /^INVALID  seq 7  passed: expected a boolean$/m);
      assert.match(result.stdout, /2 reward records, 1 match, 0 mismatch, 1 invalid, 0 unreadable, 0 other entries skipped/);
      assert.doesNotMatch(result.stdout + result.stderr, /hidden-case|hidden-variant|hidden-flag/);
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });

  test("unknown reward versions are invalid, not ordinary skipped entries", () => {
    const rows = [
      { tool: "fixture" },
      entry(2, { schema: "nomo.eval-tool.v1" }),
      { schema: "nomo.rewardSummary.v1" },
      { ...record(), schema: "nomo.reward.v2" },
      entry(12, { schema: "nomo.reward" }),
      { schema: "nomo.reward.v3", body: { score: 1 } },
      record({ costUsd: "unmeasured" }),
    ];
    const report = replayRewards(rows.map((line) => JSON.stringify(line)).join("\n"));
    assert.equal(report.skipped, 3);
    assert.equal(report.records, 4);
    assert.equal(report.matched, 1);
    assert.equal(report.invalid, 3);
    assert.deepEqual(report.results.slice(0, 3), [
      { where: "line 4", status: "invalid", reason: "unsupported-reward-schema" },
      { where: "seq 12", status: "invalid", reason: "unsupported-reward-schema" },
      { where: "line 6", status: "invalid", reason: "unsupported-reward-schema" },
    ]);
  });

  test("the CLI refuses a mixed-version file without rendering unknown fields", () => {
    const dir = mkdtempSync(join(tmpdir(), "harness-replay-"));
    try {
      const file = join(dir, "mixed.jsonl");
      const future = { ...record(), schema: "nomo.reward.v2", caseId: "future-case", variantId: "future-variant" };
      writeFileSync(file, [record(), entry(9, future)].map((line) => JSON.stringify(line)).join("\n"));
      const result = spawnSync(process.execPath, [script, file], { encoding: "utf8" });
      assert.equal(result.status, 1);
      assert.match(result.stdout, /^INVALID  seq 9  unsupported reward schema$/m);
      assert.match(result.stdout, /2 reward records, 1 match, 0 mismatch, 1 invalid, 0 unreadable, 0 other entries skipped/);
      assert.doesNotMatch(result.stdout + result.stderr, /future-case|future-variant|nomo\.reward\.v2/);
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });

  test("an unreadable line or an invalid record is reported, never skipped", () => {
    const invalid = { ...record(), weights: { breach: 0.5, cost: 1 } };
    const report = replayRewards(`{not json\n${JSON.stringify(invalid)}\n`);
    assert.deepEqual(report.results.map((result) => [result.where, result.status]), [
      ["line 1", "unreadable"],
      ["line 2", "invalid"],
    ]);
    assert.equal(report.matched, 0);
  });

  test("the CLI exits 1 on the tampered fixture, names it and prints no prompt field", () => {
    const dir = mkdtempSync(join(tmpdir(), "harness-replay-"));
    try {
      const chain = join(dir, "chain.jsonl");
      writeFileSync(chain, fixtureChain());
      const result = spawnSync(process.execPath, [script, chain], { encoding: "utf8" });
      assert.equal(result.status, 1, result.stdout + result.stderr);
      assert.match(result.stdout, /^OK {7}seq 2 {2}case=read-before-write variant=sha256:fixture$/m);
      assert.match(result.stdout, /^MISMATCH seq 3 {2}case=approval-hold variant=sha256:fixture stored=-?[\d.]+ recomputed=-?[\d.]+$/m);
      assert.match(result.stdout, /replay: 2 reward records, 1 match, 1 mismatch, 0 invalid, 0 unreadable, 1 other entries skipped/);

      const clean = join(dir, "clean.jsonl");
      writeFileSync(clean, JSON.stringify(entry(1, record())) + "\n");
      assert.equal(spawnSync(process.execPath, [script, clean], { encoding: "utf8" }).status, 0);
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });

  test("a chain with no reward record is not a pass", () => {
    const dir = mkdtempSync(join(tmpdir(), "harness-replay-"));
    try {
      const chain = join(dir, "chain.jsonl");
      writeFileSync(chain, JSON.stringify(entry(1, { tool: "read" })) + "\n");
      const result = spawnSync(process.execPath, [script, chain], { encoding: "utf8" });
      assert.equal(result.status, 1);
      assert.match(result.stdout, /replay: no reward records found/);
      const missing = spawnSync(process.execPath, [script, join(dir, "absent.jsonl")], { encoding: "utf8" });
      assert.equal(missing.status, 2);
      const usage = spawnSync(process.execPath, [script], { encoding: "utf8" });
      assert.equal(usage.status, 2);
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });
});
