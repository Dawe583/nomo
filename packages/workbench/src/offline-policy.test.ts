import test from "node:test";
import assert from "node:assert/strict";
import { evaluateOfflinePolicy, OFFLINE_POLICY_SCHEMA } from "./offline-policy.ts";

test("importance weighting scores a candidate without deploying it", () => {
  const report = evaluateOfflinePolicy(
    [
      { armId: "candidate", reward: 1, propensity: 0.5 },
      { armId: "incumbent", reward: 0, propensity: 0.5 },
      { armId: "candidate", reward: 0, propensity: 0.25 },
      { armId: "incumbent", reward: 1, propensity: 0.5 },
    ],
    ["candidate", "incumbent"],
  );
  assert.equal(report.schema, OFFLINE_POLICY_SCHEMA);
  assert.equal(report.rounds, 4);
  assert.equal(report.arms[0]?.armId, "candidate");
  assert.equal(report.arms[0]?.estimate, 0.5);
  assert.equal(report.arms[0]?.matchedRounds, 2);
  assert.equal(report.arms[0]?.coverage, 0.5);
  assert.equal(report.arms[0]?.effectiveSamples, 1.8);
  assert.equal(report.arms[1]?.estimate, 0.5);
  assert.deepEqual(report.unmeasured, []);
});

test("a candidate outside the logging policy support is unmeasured, never zero", () => {
  const report = evaluateOfflinePolicy(
    [{ armId: "incumbent", reward: 1, propensity: 1 }],
    ["new-arm"],
  );
  assert.equal(report.arms[0]?.estimate, null);
  assert.equal(report.arms[0]?.matchedRounds, 0);
  assert.deepEqual(report.unmeasured, ["new-arm"]);
});

test("a certain choice of another arm rules out a full estimate even with many matches", () => {
  // Synthetic tasks: A always ran on the first, B on the second. The unseen
  // rewards could favour either arm. Repetition fills neither missing cell.
  const tasks = [
    { armId: "A", reward: 0.75, propensity: 1 },
    { armId: "B", reward: 0.25, propensity: 1 },
  ];
  for (const copies of [1, 100]) {
    const rounds = Array.from({ length: copies }, () => tasks).flat();
    const report = evaluateOfflinePolicy(rounds, ["A", "B"]);
    assert.deepEqual(report.unmeasured, ["A", "B"]);
    assert.deepEqual(report.arms, ["A", "B"].map((armId) => ({
      armId, matchedRounds: copies, coverage: 0.5, estimate: null, effectiveSamples: copies,
    })));
  }
  for (const task of tasks)
    assert.equal(evaluateOfflinePolicy([task], [task.armId]).arms[0]?.estimate, task.reward);
});

test("a certain choice excludes only competitors; a near-certain choice does not prove exclusion", () => {
  const a = { armId: "A", reward: 0.75, propensity: 1 };
  const b = { armId: "B", reward: 0.25, propensity: 0.5 };
  const report = evaluateOfflinePolicy([a, b], ["A", "B"]);
  assert.equal(report.arms[0]?.estimate, 0.375);
  assert.deepEqual(report.unmeasured, ["B"]);
  // The competing arm need not be among the requested candidates.
  assert.equal(evaluateOfflinePolicy([b, a], ["B"]).arms[0]?.estimate, null);
  const near = evaluateOfflinePolicy([{ ...a, propensity: 1 - Number.EPSILON }, b], ["B", "unseen"]);
  assert.equal(near.arms[0]?.estimate, 0.25);
  assert.deepEqual(near.unmeasured, ["unseen"]);
});

test("invalid rewards and propensities are refused", () => {
  assert.throws(
    () => evaluateOfflinePolicy([{ armId: "a", reward: 1.1, propensity: 0.5 }], ["a"]),
    /reward/,
  );
  assert.throws(
    () => evaluateOfflinePolicy([{ armId: "a", reward: 1, propensity: 0 }], ["a"]),
    /propensity/,
  );
});
