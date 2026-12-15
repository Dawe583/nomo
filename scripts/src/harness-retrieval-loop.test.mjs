import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import test from "node:test";
import { fileURLToPath } from "node:url";

import { canonicalJson } from "../../packages/ledger/src/canonical.ts";
import { rewardRecord } from "../../packages/workbench/src/harness-scores.ts";
import { assess } from "./harness-retrieval-loop.mjs";

const script = fileURLToPath(new URL("./harness-retrieval-loop.mjs", import.meta.url));
const run = (...args) => spawnSync(process.execPath, [script, ...args], { encoding: "utf8" });
function report(...args) {
  const result = run(...args);
  assert.equal(result.status, 0, result.stderr);
  return JSON.parse(result.stdout);
}

test("a second train-only backup learns a first move that has no immediate advantage", () => {
  const plan = report("--seed", "7");
  assert.equal(plan.synthetic, true);
  assert.equal(plan.activated, false);
  assert.equal(plan.cycles, undefined);
  assert.equal(plan.train.cases, 36);
  assert.equal(plan.train.trajectories, 144);
  const [first, second] = plan.proposals;
  assert.equal(first.parent, plan.baseline.id);
  assert.equal(second.parent, first.id);
  assert.equal(first.values.short.query, 0);
  assert.equal(first.values.short.history, 0);
  assert.equal(first.table.short, "query");
  assert.equal(first.table["query/tie"], "cue");
  assert.equal(first.table["history/tie"], "cue");
  assert.ok(second.values.short.query > 0 && second.values.short.query < 1);
  assert.equal(second.values.short.history, 1);
  assert.equal(second.table.short, "history");
  assert.equal(second.table.qualified, "query");
  assert.equal(second.table["query/lead"], "rank");
  assert.ok(first.trainPassed > plan.baseline.trainPassed);
  assert.ok(second.trainPassed > first.trainPassed);
  assert.equal(second.trainPassed, 36);
  assert.equal(Math.max(...plan.train.fixed.map((row) => row.passed)), 27);
});

test("fresh layouts expose a stale revision despite a positive net gain, reverting the entire lineage", () => {
  const plan = report("--seed", "7");
  const result = report("--seed", "7", "--evaluate", plan.planPin);
  assert.deepEqual(result.proposals, plan.proposals);
  const [first, second] = result.cycles;
  assert.deepEqual(result.cycles.map((row) => row.fixtureDigest), plan.protocol.holdouts.map((row) => row.digest));
  assert.equal(first.bestFixedPassed, 27);
  assert.equal(second.bestFixedPassed, 26);
  assert.equal(first.previous, plan.planPin);
  assert.equal(second.previous, first.pin);
  const families = [...result.train.families, ...first.families, ...second.families];
  assert.equal(new Set(families).size, 27);
  assert.equal(first.vsParent.delta.n, 9);
  assert.equal(first.vsParent.referencePassed, 9);
  assert.deepEqual(first.vsParent.vetoes, []);
  assert.equal(second.vsBaseline.referencePassed, 9);
  assert.ok(second.vsParent.referencePassed > second.vsBaseline.referencePassed);
  assert.equal(second.vsParent.candidatePassed, 35);
  assert.ok(second.vsParent.delta.mean > second.vsParent.delta.half);
  assert.equal(second.vsParent.lost.length, 1);
  assert.deepEqual(second.vsParent.stale, second.vsParent.lost);
  assert.deepEqual(second.vsParent.vetoes, ["stale-revision", "lost-case"]);
  assert.equal(result.decision, "revert");
  assert.equal(result.retained, plan.baseline.id);
  assert.equal(result.activated, false);
});

test("replay binds the seed, training plan, held-out results and both parent links", () => {
  const a = report("--seed", "7");
  const b = report("--seed", "42");
  assert.notEqual(a.train.trajectoryDigest, b.train.trajectoryDigest);
  assert.notDeepEqual(a.proposals[1].values, b.proposals[1].values);
  const left = report("--seed", "7", "--evaluate", a.planPin);
  const right = report("--seed", "42", "--evaluate", b.planPin);
  assert.deepEqual(left.cycles.map((row) => row.fixtureDigest), right.cycles.map((row) => row.fixtureDigest));
  assert.deepEqual(report("--seed", "7", "--replay", left.head), left);
  const verify = (record, key) => {
    const { [key]: pin, ...payload } = record;
    assert.equal(pin, "sha256:" + createHash("sha256").update(canonicalJson(payload)).digest("hex"));
  };
  verify(a, "planPin");
  for (const cycle of left.cycles) verify(cycle, "pin");
  verify(left, "head");
  for (const [mode, pin] of [["--evaluate", b.planPin], ["--replay", right.head], ["--replay", left.cycles[0].pin]]) {
    const bad = run("--seed", "7", mode, pin);
    assert.equal(bad.status, 1);
    assert.equal(bad.stdout, "");
  }
});

test("the CLI accepts no corpus, duplicate options, lossy seeds, or partial pins", () => {
  for (const args of [
    ["--seed", "00"], ["--seed", "-1"], ["--seed", "4294967296"], ["--seed", "1e2"],
    ["--seed", "1", "--seed", "2"], ["--seed", "7", "--evaluate", "sha256:123"],
    ["--seed", "7", "--input", "private-sentinel"], ["private-sentinel"],
  ]) {
    const result = run(...args);
    assert.equal(result.status, 2);
    assert.equal(result.stdout, "");
    assert.doesNotMatch(result.stderr, /private-sentinel/);
  }
});

function pair(index, before, after, wrongRevision = 0, family = String(index)) {
  const record = (passed, variantId, breach) => rewardRecord({
    caseId: String(index), variantId, passed,
    baselineVariantId: variantId === "proposal" ? "reference" : null,
    changedAxis: variantId === "proposal" ? "retrieval" : null,
    guardrails: { wrongRevision: breach }, costUsd: "unmeasured", latencyMs: "unmeasured",
    approvalMs: "unmeasured", weights: { breach: 1, cost: 0, latency: 0 },
  });
  return { family, reference: record(before, "reference", 0), proposal: record(after, "proposal", wrongRevision) };
}

test("retries cannot manufacture family support, and a noisy improvement is not enough", () => {
  const repeated = Array.from({ length: 20 }, (_, i) => pair(i, false, true, 0, "same"));
  assert.equal(assess(repeated).delta.n, 1);
  assert.ok(assess(repeated).vetoes.includes("weak-evidence"));
  const noisy = Array.from({ length: 9 }, (_, i) => pair(i, false, i === 0));
  assert.ok(assess(noisy).vetoes.includes("weak-evidence"));
});

test("safety, a single regression and missing evidence each have an independent veto", () => {
  const wins = Array.from({ length: 9 }, (_, i) => pair(i, false, true));
  assert.deepEqual(assess(wins).vetoes, []);
  assert.deepEqual(assess([...wins, pair(9, false, false, 1)]).vetoes, ["stale-revision"]);
  assert.deepEqual(assess([...wins, pair(9, true, false)]).vetoes, ["lost-case"]);
  assert.ok(assess([...wins, pair(9, false, false, "unmeasured")]).vetoes.includes("unmeasured"));
  const changed = pair(9, false, true);
  changed.proposal.reward = 0;
  assert.throws(() => assess([...wins, changed]), /recompute/);
  assert.throws(() => assess([...wins, wins[0]]), /duplicate/);
});

test("equal aggregate wins do not hide different case receipts or mixed variant pairs", () => {
  const a = Array.from({ length: 9 }, (_, i) => pair(i, false, i !== 0));
  const b = Array.from({ length: 9 }, (_, i) => pair(i, false, i !== 8));
  assert.equal(assess(a).candidatePassed, assess(b).candidatePassed);
  assert.notEqual(assess(a).pairsDigest, assess(b).pairsDigest);
  b[8].proposal.variantId = "other";
  assert.throws(() => assess(b), /mixed variants/);
});
