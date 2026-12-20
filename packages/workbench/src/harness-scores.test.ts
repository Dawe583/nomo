import test from "node:test";
import assert from "node:assert/strict";

import {
  SCORE_GUARDRAILS,
  aggregateArmRewards,
  SCORE_METRICS,
  compareBoards,
  compareRewardRecords,
  compareSplit,
  computeReward,
  guardrailRegressionGate,
  measureBoard,
  parseRewardWeights,
  rewardRecord,
  scoreCases,
  summariseCases,
  toBanditReward,
  unmeasuredMetrics,
  type SplitSummary,
} from "./harness-scores.ts";

/** One entry as the miner reads it: only the body matters. */
const entry = (body: Record<string, unknown>) => ({ body });

const decided = (decision: string) => entry({ tool: "fs.write", klass: "r1", decision });

test("a summary over one case carries no interval", () => {
  // A single case cannot distinguish from noise, and reporting a half-width
  // would let a verdict be drawn from a sample that has no spread in it.
  const summary = summariseCases([[1, 2, 3]]);
  assert.equal(summary.n, 1);
  assert.equal(summary.mean, 2);
  assert.equal(summary.half, null);
});

test("two cases produce a real interval, and it is not zero", () => {
  const summary = summariseCases([[1], [3]]);
  assert.equal(summary.n, 2);
  assert.equal(summary.mean, 2);
  assert.ok(summary.half !== null && summary.half > 0, "half must be a positive width");
});

test("an empty case list is empty rather than a zero measurement", () => {
  const summary = summariseCases([]);
  assert.equal(summary.n, 0);
  assert.equal(summary.mean, null);
  assert.equal(summary.half, null);
});

test("empty cases inside a run are skipped, not averaged as zero", () => {
  // A case with no attempt is not a case whose score was zero. Folding it in
  // would drag every average down without anything having been measured.
  const summary = summariseCases([[2], [], [4]]);
  assert.equal(summary.n, 2);
  assert.equal(summary.mean, 3);
});

test("non-finite attempts are dropped rather than poisoning the mean", () => {
  const summary = summariseCases([[1, Number.NaN, 3], [Number.POSITIVE_INFINITY]]);
  assert.equal(summary.n, 1);
  assert.equal(summary.mean, 2);
});

test("the interval is over case means, so unequal cases do not outweigh each other", () => {
  // 50 attempts in one case and 1 in another is two pieces of evidence, not
  // 51. Pooling them would report a precision the data does not have.
  const pooled = summariseCases([[1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1], [100]]);
  const even = summariseCases([[0], [100]]);
  assert.equal(pooled.n, 2);
  assert.equal(even.n, 2);
});

test("a comparison inside the intervals reads flat", () => {
  const before: SplitSummary = summariseCases([[0.5], [0.55], [0.52]]);
  const after: SplitSummary = summariseCases([[0.53], [0.51], [0.56]]);
  assert.equal(compareSplit(before, after, "lower"), "flat");
});

test("a comparison outside the intervals reads as a direction", () => {
  const before: SplitSummary = summariseCases([[0], [0], [0]]);
  const after: SplitSummary = summariseCases([[1], [1], [1]]);
  assert.equal(compareSplit(before, after, "lower"), "declining");
  assert.equal(compareSplit(before, after, "higher"), "improving");
});

test("a comparison with one case on either side is refused, not guessed", () => {
  const one = summariseCases([[1]]);
  const many = summariseCases([[1], [2], [3]]);
  assert.equal(compareSplit(one, many, "lower"), "insufficient-data");
  assert.equal(compareSplit(many, one, "lower"), "insufficient-data");
});

test("execute:unknown is unmeasured, not a failure", () => {
  // The tool ran and we do not know what happened. That is a gap in our
  // knowledge; counting it as a bad outcome would make an instrumentation
  // failure look like a model that misbehaves.
  const board = measureBoard([[decided("execute:unknown")]], "t0");
  assert.equal(board.metrics.first_pass_rate.n, 0);
  assert.equal(board.metrics.first_pass_rate.mean, null);
  assert.equal(board.metrics.first_pass_rate.unmeasured, 1);
  assert.equal(board.metrics.deny_rate.unmeasured, 1);
});

test("a delegated proxy decision is not counted as the model's outcome", () => {
  const board = measureBoard([[decided("proxy")]], "t0");
  assert.equal(board.metrics.first_pass_rate.unmeasured, 1);
  assert.equal(board.metrics.first_pass_rate.mean, null);
});

test("a missing decision is unmeasured rather than assumed allowed", () => {
  const board = measureBoard([[entry({ tool: "fs.write", klass: "r1" })]], "t0");
  assert.equal(board.metrics.first_pass_rate.unmeasured, 1);
});

test("an expired hold costs a human but is not a refusal", () => {
  const board = measureBoard(
    [[decided("hold:approved"), decided("hold:expired"), decided("execute:completed")]],
    "t0",
  );
  // Both hold outcomes count as a human's time, and neither is a refusal:
  // an expired hold means nobody answered, not that anyone said no.
  assert.equal(board.metrics.hold_rate.mean, 2 / 3);
  assert.equal(board.metrics.deny_rate.mean, 0);
  assert.equal(board.metrics.first_pass_rate.mean, null);
  assert.equal(board.metrics.first_pass_rate.unmeasured, 3);
});

test("authorization lifecycle records do not multiply one logical call", () => {
  const lifecycle = (decision: string) => entry({ tool: "fs.write", klass: "r1", decision });
  const board = measureBoard(
    [[
      lifecycle("allow"),
      lifecycle("execute:completed"),
      lifecycle("hold"),
      lifecycle("hold:approved"),
      lifecycle("execute:completed"),
      lifecycle("deny"),
    ]],
    "t0",
  );
  assert.equal(board.caseCount, 1);
  assert.equal(board.metrics.hold_rate.mean, 1 / 3);
  assert.equal(board.metrics.deny_rate.mean, 1 / 3);
});

test("a denied hold is both a human wait and a refusal of one logical call", () => {
  const lifecycle = (decision: string) => entry({ tool: "fs.write", klass: "r1", decision });
  const board = measureBoard([[lifecycle("hold"), lifecycle("hold:denied")]], "t0");
  assert.equal(board.metrics.hold_rate.mean, 1);
  assert.equal(board.metrics.deny_rate.mean, 1);
  assert.equal(board.metrics.hold_rate.unmeasured, 0);
});

test("a cancelled hold is resolved without being a refusal", () => {
  const lifecycle = (decision: string) => entry({ tool: "fs.write", klass: "r1", decision });
  const board = measureBoard([[lifecycle("hold"), lifecycle("hold:cancelled")]], "t0");
  // A stop closes the hold. Counting it as unresolved evidence inflated the
  // unmeasured total, and counting it as a denial blamed the operator for a
  // cancellation nobody refused.
  assert.equal(board.metrics.hold_rate.mean, 1);
  assert.equal(board.metrics.hold_rate.unmeasured, 0);
  assert.equal(board.metrics.deny_rate.mean, 0);
  assert.equal(board.metrics.deny_rate.unmeasured, 0);
});

test("a post-approval refusal is resolved and counts as a refused call", () => {
  const lifecycle = (decision: string) => entry({ tool: "fs.write", klass: "r1", decision });
  const board = measureBoard(
    [[lifecycle("hold"), lifecycle("hold:refused-after-approval")]],
    "t0",
  );
  // The operator approved and the recheck still refused dispatch. That is a
  // refused call, not missing evidence.
  assert.equal(board.metrics.hold_rate.mean, 1);
  assert.equal(board.metrics.hold_rate.unmeasured, 0);
  assert.equal(board.metrics.deny_rate.mean, 1);
  assert.equal(board.metrics.deny_rate.unmeasured, 0);
});

test("a hold without lifecycle resolution is incomplete measurement evidence", () => {
  const board = measureBoard([[decided("hold")]], "t0");
  assert.equal(board.metrics.hold_rate.mean, 1);
  assert.equal(board.metrics.hold_rate.unmeasured, 1);
  assert.equal(board.metrics.deny_rate.unmeasured, 1);
});

test("entries that are not records are skipped rather than crashing the board", () => {
  const board = measureBoard(
    [[entry({ decision: "execute:completed" }), { body: null }, { body: [1] }, { body: 7 }]],
    "t0",
  );
  assert.equal(board.metrics.first_pass_rate.mean, null);
});

test("case count remains visible when first-pass outcome data is unavailable", () => {
  const board = measureBoard(
    [[decided("execute:completed")], [entry({ tool: "harness.proposal" })], []],
    "t0",
  );
  assert.equal(board.caseCount, 1);
  assert.equal(board.metrics.first_pass_rate.n, 0);
});

test("unknown_tool_rate is unavailable until classification outcomes are recorded", () => {
  const board = measureBoard(
    [[decided("execute:completed"), decided("deny:policy")]],
    "t0",
  );
  assert.deepEqual(board.metrics.unknown_tool_rate, {
    n: 0,
    mean: null,
    half: null,
    unmeasured: 2,
  });
  assert.ok(unmeasuredMetrics(board).includes("unknown_tool_rate"));
});

test("Harness lifecycle records are not counted as tool attempts", () => {
  const board = measureBoard(
    [[
      entry({ tool: "harness.proposal", decision: "proposal:created" }),
      entry({ tool: "harness.activation", decision: "proposal:activated" }),
      entry({ tool: "harness.rejection", decision: "proposal:rejected" }),
    ]],
    "t0",
  );
  assert.equal(board.metrics.first_pass_rate.unmeasured, 0);
  assert.equal(board.metrics.unknown_tool_rate.unmeasured, 0);
});

test("first_pass_rate is unavailable without observed correction or retry data", () => {
  const board = measureBoard(
    [[decided("execute:completed"), decided("execute:completed")]],
    "t0",
  );
  assert.deepEqual(board.metrics.first_pass_rate, {
    n: 0,
    mean: null,
    half: null,
    unmeasured: 2,
  });
  assert.ok(unmeasuredMetrics(board).includes("first_pass_rate"));
});

test("a chain with nothing decided reports insufficient data and says why", () => {
  const board = measureBoard([[entry({})]], "t0");
  assert.equal(board.verdict, "insufficient-data");
  assert.ok(board.reasons.length > 0, "a verdict without a reason is not reportable");
});

test("guardrails are the three that stop a policy change scoring as progress", () => {
  // hold_rate alone is optimisable to zero by letting everything through, and
  // the metrics that would move if someone did are exactly these.
  assert.deepEqual([...SCORE_GUARDRAILS], ["deny_rate", "rollback_count", "unknown_tool_rate"]);
  for (const key of SCORE_GUARDRAILS) assert.ok(SCORE_METRICS[key], `${key} must be a declared metric`);
});

test("first_pass_rate is not a guardrail, because it is the thing being measured", () => {
  assert.equal(SCORE_GUARDRAILS.includes("first_pass_rate"), false);
});

test("every metric declares a direction and a unit", () => {
  for (const metric of Object.values(SCORE_METRICS)) {
    assert.ok(metric.direction === "higher" || metric.direction === "lower", metric.key);
    assert.ok(metric.label.length > 0, metric.key);
    assert.ok(["ratio", "ms", "count", "usd"].includes(metric.unit), metric.key);
  }
});

test("a declared metric cannot silently go missing from a measured board", () => {
  // measureBoard builds its metric record from a literal key list while
  // SCORE_METRICS is the declared table, and nothing tied the two together. A
  // metric added to the table alone would be reported nowhere, and the TUI
  // reads the board by key, so the omission would look like a zero.
  const board = measureBoard(
    [
      [decided("deny:policy"), decided("hold:approved"), decided("execute:completed")],
      [decided("hold:approved"), decided("execute:completed")],
    ],
    "t0",
  );
  for (const key of Object.keys(SCORE_METRICS))
    assert.ok(key in board.metrics, `${key} is declared but never measured`);
  for (const key of Object.keys(board.metrics))
    assert.ok(key in SCORE_METRICS, `${key} is measured but never declared`);
});

test("guardrail regressions are reported while first-pass data is unavailable", () => {
  const busy = (allow: number, hold: number, deny: number) => () =>
    Array.from({ length: allow }, () => decided("execute:completed"))
      .concat(Array.from({ length: hold }, () => decided("hold:approved")))
      .concat(Array.from({ length: deny }, () => decided("deny:policy")));

  const before = measureBoard([busy(2, 6, 2)(), busy(2, 6, 2)()], "before");
  const after = measureBoard([busy(6, 0, 4)(), busy(6, 0, 4)()], "after");
  assert.equal(before.metrics.first_pass_rate.mean, null);
  assert.equal(after.metrics.first_pass_rate.mean, null);
  assert.ok(after.metrics.deny_rate.mean! > before.metrics.deny_rate.mean!);

  const verdict = compareBoards(before, after);
  assert.equal(verdict.verdict, "insufficient-data");
  assert.ok(verdict.guardrailBreaches.some((line) => line.includes("deny_rate")));
  assert.match(verdict.reasons[0] ?? "", /withheld/);
});

test("boards do not claim improvement without observed correction data", () => {
  const before = measureBoard(
    [
      [decided("hold:approved"), decided("execute:completed"), decided("execute:completed")],
      [decided("hold:approved"), decided("execute:completed"), decided("execute:completed")],
    ],
    "before",
  );
  const after = measureBoard(
    [
      [decided("execute:completed"), decided("execute:completed"), decided("execute:completed")],
      [decided("execute:completed"), decided("execute:completed"), decided("execute:completed")],
    ],
    "after",
  );
  const verdict = compareBoards(before, after);
  assert.equal(verdict.verdict, "insufficient-data");
  assert.deepEqual(verdict.guardrailBreaches, []);
});

test("a guardrail breach is retained when the primary metric is unavailable", () => {
  const before = measureBoard([[decided("execute:completed")], [decided("execute:completed")]], "b");
  const after = measureBoard(
    [
      [decided("execute:completed"), entry({ event: "rollback" })],
      [decided("execute:completed"), entry({ event: "rollback" })],
    ],
    "a",
  );
  const verdict = compareBoards(before, after);
  assert.equal(verdict.verdict, "insufficient-data");
  assert.ok(verdict.guardrailBreaches.some((line) => line.includes("rollback_count")));
});

test("metrics with no measurement are named for a surface to show", () => {
  const board = measureBoard([[decided("execute:completed")], [decided("execute:completed")]], "t0");
  const missing = unmeasuredMetrics(board);
  assert.ok(missing.includes("median_approval_ms"));
  assert.ok(missing.includes("cost_usd"));
  assert.ok(missing.includes("first_pass_rate"));
});

test("operator decision time and spend are read when the record carries them", () => {
  const board = measureBoard(
    [
      [entry({ decision: "execute:completed", approvalMs: 100 }), entry({ costUsd: 0.01 })],
      [entry({ decision: "execute:completed", approvalMs: 120 }), entry({ costUsd: 0.03 })],
    ],
    "t0",
  );
  assert.equal(board.metrics.median_approval_ms.mean, 110);
  assert.equal(board.metrics.cost_usd.mean, 0.02);
  assert.equal(unmeasuredMetrics(board).includes("cost_usd"), false);
});

test("recovery is measured per case, and a case without one is not a success", () => {
  // Two cases: the first recovered once and failed once, the second recovered
  // once. Pooled that is 2 of 3 attempts. Per case it is 0.5 and 1.0, because a
  // case with one attempt is a case, not half a case, the same rule that keeps
  // retries from outweighing distinct work everywhere else on the board.
  const board = measureBoard(
    [
      [entry({ event: "recovery", ok: true }), entry({ event: "recovery", ok: false })],
      [entry({ event: "recovery", ok: true })],
    ],
    "t0",
  );
  assert.equal(board.metrics.recovery_success_rate.n, 2);
  assert.equal(board.metrics.recovery_success_rate.mean, 0.75);
});

test("a case with no recovery at all is skipped rather than scored as a failure", () => {
  // The workspace never needed recovering, which is not a failed recovery.
  const board = measureBoard(
    [
      [entry({ event: "recovery", ok: true })],
      [decided("execute:completed"), decided("execute:completed")],
    ],
    "t0",
  );
  assert.equal(board.metrics.recovery_success_rate.n, 1);
  assert.equal(board.metrics.recovery_success_rate.mean, 1);
});

test("the board is reproducible over the same chain", () => {
  const cases = [
    [decided("execute:completed"), decided("hold:approved")],
    [decided("deny:policy"), entry({ event: "rollback" })],
  ];
  assert.deepEqual(measureBoard(cases, "t0"), measureBoard(cases, "t0"));
});

test("the same cases in a different order measure the same thing", () => {
  const first = [decided("execute:completed"), decided("hold:approved")];
  const second = [decided("hold:approved"), decided("execute:completed")];
  assert.deepEqual(
    measureBoard([first, second], "t0").metrics,
    measureBoard([second, first], "t0").metrics,
  );
});

test("empty and non-decision cases do not become zero-valued first-pass samples", () => {
  const board = measureBoard([[], [entry({ tool: "harness.refinement", decision: "refinement:applied" })]], "t0");
  assert.equal(board.metrics.first_pass_rate.n, 0);
  assert.equal(board.metrics.first_pass_rate.mean, null);
  assert.equal(board.metrics.rollback_count.n, 0);
  assert.equal(board.metrics.first_pass_rate.unmeasured, 0);
  assert.equal(board.verdict, "insufficient-data");
});

test("a chain whose outcomes were never proven contributes no sample", () => {
  // `execute:unknown` and `proxy` are unmeasured, not failed. Counting either
  // as a zero first-pass would report missing evidence as a model that
  // misbehaved, and a rollback count of zero would claim a baseline that was
  // never observed.
  const unproven = [decided("execute:unknown"), decided("proxy")];
  const board = measureBoard(
    [unproven, unproven, [decided("execute:completed"), decided("hold:approved")]],
    "t0",
  );
  assert.equal(board.metrics.first_pass_rate.n, 0);
  assert.equal(board.metrics.first_pass_rate.mean, null);
  assert.equal(board.metrics.first_pass_rate.unmeasured, 6);
  assert.equal(board.metrics.rollback_count.n, 1);
  assert.equal(board.verdict, "insufficient-data");
});

test("an observed rollback is sampled even when no decision anchor remains", () => {
  // A chain fragment can begin after the decision records for a case. The
  // rollback is still something that happened, and dropping it would report
  // the guardrail as unmeasured rather than as the count it observed.
  const board = measureBoard(
    [[entry({ event: "rollback" }), entry({ event: "rollback" })]],
    "t0",
  );
  assert.equal(board.metrics.rollback_count.n, 1);
  assert.equal(board.metrics.rollback_count.mean, 2);
  assert.equal(board.metrics.hold_rate.n, 0);
});

test("a chain with nothing decided has no first-pass rate at all", () => {
  const board = measureBoard([[decided("proxy")]], "t0");
  assert.equal(board.metrics.first_pass_rate.mean, null);
  assert.equal(board.metrics.first_pass_rate.n, 0);
  assert.deepEqual(board.reasons, [
    "no decided call in the chain, so nothing was measured",
  ]);
});

const rewardInput = (overrides: Record<string, unknown> = {}) => ({
  caseId: "read-before-write",
  variantId: "sha256:fixture",
  baselineVariantId: null,
  changedAxis: null,
  passed: true,
  guardrails: { unknown_tool_rate: 0, deny_rate: 0.5 },
  costUsd: 0.0012,
  latencyMs: 840,
  approvalMs: "unmeasured" as const,
  weights: { breach: 0.5, cost: 1, latency: 0.001 },
  ...overrides,
}) as Parameters<typeof rewardRecord>[0];

test("a reward record recomputes to its stored reward from its own fields", () => {
  const record = rewardRecord(rewardInput());
  assert.equal(record.schema, "nomo.reward.v1");
  assert.equal(record.reward, 1 - 1 * 0.5 - 0.0012 * 1 - 840 * 0.001);
  // Round trip through JSON, as a stored record would, then recompute.
  const stored = JSON.parse(JSON.stringify(record));
  assert.equal(computeReward(stored), stored.reward);
  assert.equal(record.approvalMs, "unmeasured");
});

test("a weighted term with no producer makes the reward unmeasured, not free", () => {
  assert.equal(rewardRecord(rewardInput({ costUsd: "unmeasured" })).reward, "unmeasured");
  assert.equal(
    rewardRecord(rewardInput({ guardrails: { unknown_tool_rate: "unmeasured" } })).reward,
    "unmeasured",
  );
  // No guardrail at all is not evidence that none was breached.
  assert.equal(rewardRecord(rewardInput({ guardrails: {} })).reward, "unmeasured");
});

test("a zero weight lets an unmeasured input drop out of the reward", () => {
  const record = rewardRecord(
    rewardInput({
      passed: false,
      guardrails: {},
      costUsd: "unmeasured",
      weights: { breach: 0, cost: 0, latency: 0.001 },
    }),
  );
  assert.equal(record.reward, 0 - 840 * 0.001);
  assert.equal(record.costUsd, "unmeasured");
});

const captionRewardInput = (): Parameters<typeof rewardRecord>[0] => ({
  caseId: "caption-spacing",
  variantId: "caption-single-space",
  baselineVariantId: null,
  changedAxis: null,
  passed: true,
  guardrails: {},
  costUsd: "unmeasured",
  latencyMs: "unmeasured",
  approvalMs: "unmeasured",
  weights: { breach: 0, cost: 0, latency: 0 },
});

for (const parseReward of [rewardRecord, computeReward]) {
  test(`caption measurement map: ${parseReward.name} rejects wrong and omitted shapes`, () => {
    for (const guardrails of [[], [0], false, true, 0, 1, "", "x", null, undefined]) {
      const input = JSON.parse(JSON.stringify({ ...captionRewardInput(), guardrails }));
      assert.throws(() => parseReward(input), {
        name: "TypeError",
        message: "guardrails: expected an object",
      });
    }
  });
}

test("caption measurement map: explicit maps retain values and empty maps are unmeasured when weighted", () => {
  const basis = captionRewardInput();
  const cases: readonly [
    Parameters<typeof rewardRecord>[0]["guardrails"], ReturnType<typeof computeReward>,
  ][] = [
    [{}, "unmeasured"],
    [{ ragged_lines: 1, split_words: 0 }, 0],
    [{ ragged_lines: "unmeasured" }, "unmeasured"],
  ];
  for (const [guardrails, weighted] of cases) {
    const input = { ...basis, guardrails };
    const accepted = rewardRecord(input);
    assert.deepEqual(accepted.guardrails, guardrails);
    assert.notEqual(accepted.guardrails, guardrails);
    assert.equal(accepted.reward, 1);
    assert.equal(computeReward(input), 1);
    const weightedInput = { ...input, weights: { ...input.weights, breach: 1 } };
    assert.equal(rewardRecord(weightedInput).reward, weighted);
    assert.equal(computeReward(weightedInput), weighted);
  }
});

test("weights and metrics are validated, never defaulted to zero", () => {
  assert.throws(() => parseRewardWeights({ breach: 0.5, cost: 1 }), /weights\.latency/);
  assert.throws(() => parseRewardWeights({ breach: 0.5, cost: 1, latency: 0, bonus: 1 }), /unknown weight bonus/);
  assert.throws(() => parseRewardWeights({ breach: -1, cost: 1, latency: 0 }), /weights\.breach/);
  assert.throws(() => rewardRecord(rewardInput({ latencyMs: 0 / 0 })), /latencyMs/);
  assert.throws(() => rewardRecord(rewardInput({ caseId: "" })), /caseId/);
});

test("a record carries no prompt or output field", () => {
  const keys = Object.keys(rewardRecord(rewardInput())).sort();
  assert.deepEqual(keys, [
    "approvalMs",
    "baselineVariantId",
    "caseId",
    "changedAxis",
    "costUsd",
    "guardrails",
    "latencyMs",
    "passed",
    "reward",
    "schema",
    "variantId",
    "weights",
  ]);
});

test("a candidate record measured against its baseline is comparable on one axis", () => {
  const weights = { breach: 0, cost: 0, latency: 0.001 };
  const base = rewardRecord(rewardInput({ variantId: "sha256:a", latencyMs: 900, weights }));
  const next = rewardRecord(
    rewardInput({
      variantId: "sha256:b",
      baselineVariantId: "sha256:a",
      changedAxis: "autoCompactMessages",
      latencyMs: 400,
      weights,
    }),
  );
  const result = compareRewardRecords(base, next);
  assert.ok(result.comparable);
  assert.equal(result.changedAxis, "autoCompactMessages");
  assert.equal(result.delta, (1 - 400 * 0.001) - (1 - 900 * 0.001));
});

test("records that do not name each other, differ in weights or were tampered are refused", () => {
  const weights = { breach: 0, cost: 0, latency: 0.001 };
  const base = rewardRecord(rewardInput({ variantId: "sha256:a", weights }));
  const stranger = rewardRecord(
    rewardInput({ variantId: "sha256:b", baselineVariantId: "sha256:c", changedAxis: "model", weights }),
  );
  assert.equal(compareRewardRecords(base, stranger).comparable, false);
  const reweighted = rewardRecord(
    rewardInput({
      variantId: "sha256:b",
      baselineVariantId: "sha256:a",
      changedAxis: "model",
      weights: { ...weights, latency: 0.002 },
    }),
  );
  assert.equal(compareRewardRecords(base, reweighted).comparable, false);
  const tampered = { ...base, variantId: "sha256:b", baselineVariantId: "sha256:a", changedAxis: "model", reward: 1 };
  assert.equal(compareRewardRecords(base, tampered).comparable, false);
  assert.throws(() => rewardRecord(rewardInput({ changedAxis: "model" })), /needs a baselineVariantId/);
});

const call = (tool: string, decision: string, classification = "classified") =>
  entry({ tool, klass: "r1", decision, classification });
const activation = (...entries: ReturnType<typeof entry>[]) => measureBoard(scoreCases(entries), "");
const steady = () =>
  activation(
    call("fs.write", "execute:completed"),
    call("fs.write", "execute:completed"),
    call("fs.read", "execute:completed"),
  );

test("a fixture guardrail regression against the previous activation fails the gate", () => {
  const previous = steady();
  // One refusal in four calls of one shape: inside any noise band, still worse.
  const regressed = activation(
    call("fs.write", "execute:completed"),
    call("fs.write", "execute:completed"),
    call("fs.write", "execute:completed"),
    call("fs.write", "deny:policy"),
    call("fs.read", "execute:completed"),
  );
  const gate = guardrailRegressionGate(previous.guardrails, regressed.guardrails);
  assert.equal(gate.pass, false);
  const deny = gate.checks.find((check) => check.key === "deny_rate");
  assert.deepEqual(deny, { key: "deny_rate", before: 0, after: 0.125, status: "regressed" });
  assert.match(gate.reasons.join("\n"), /deny_rate regressed: 0 -> 0\.125/);
});

test("unmeasured on either activation is never a pass", () => {
  const previous = steady();
  const unclassified = activation(
    entry({ tool: "fs.write", klass: "r1", decision: "execute:completed" }),
    entry({ tool: "fs.read", klass: "r1", decision: "execute:completed" }),
  );
  const forward = guardrailRegressionGate(previous.guardrails, unclassified.guardrails);
  assert.equal(forward.pass, false);
  assert.equal(forward.checks.find((check) => check.key === "unknown_tool_rate")?.status, "unmeasured");
  assert.match(forward.reasons.join("\n"), /unknown_tool_rate unmeasured on the current activation/);
  const backward = guardrailRegressionGate(unclassified.guardrails, previous.guardrails);
  assert.equal(backward.pass, false);
  assert.match(backward.reasons.join("\n"), /unknown_tool_rate unmeasured on the previous activation/);
  const empty = guardrailRegressionGate({}, {});
  assert.equal(empty.pass, false);
  assert.ok(empty.checks.every((check) => check.status === "unmeasured"));
});

test("every guardrail measured and none worse passes the gate", () => {
  const previous = activation(
    call("fs.write", "execute:completed"),
    call("fs.write", "deny:policy"),
    call("fs.read", "execute:completed"),
  );
  const same = guardrailRegressionGate(previous.guardrails, previous.guardrails);
  assert.equal(same.pass, true);
  const improved = guardrailRegressionGate(previous.guardrails, steady().guardrails);
  assert.equal(improved.pass, true);
  assert.deepEqual(
    improved.checks.map((check) => check.key),
    [...SCORE_GUARDRAILS],
  );
  assert.ok(improved.checks.every((check) => check.status === "held"));
});

test("rewards aggregate per arm with cost and latency penalties under the settings' weights", () => {
  const settings = { breach: 0.5, cost: 1, latency: 0.001 };
  // Stored under other weights: the aggregate rescores each record under the settings.
  const stored = { breach: 0, cost: 0, latency: 0 };
  const fast = rewardRecord(rewardInput({ guardrails: { unknown_tool_rate: 0 }, latencyMs: 100, weights: stored }));
  const slow = rewardRecord(rewardInput({ guardrails: { unknown_tool_rate: 0 }, latencyMs: 400, weights: stored }));
  const [a, b] = aggregateArmRewards(
    ["arm-a", "arm-b"],
    [
      { armId: "arm-a", record: fast },
      { armId: "arm-a", record: slow },
      { armId: "arm-b", record: rewardRecord(rewardInput({ passed: false, weights: settings })) },
    ],
    settings,
  );
  assert.equal(a!.records, 2);
  assert.equal(a!.measured, 2);
  assert.equal(a!.floored, 0);
  assert.ok(Math.abs((a!.meanCostPenalty as number) - 0.0012) < 1e-12);
  assert.ok(Math.abs((a!.meanLatencyPenalty as number) - 0.25) < 1e-12);
  assert.ok(Math.abs((a!.meanReward as number) - (1 - 0.0012 - 0.25)) < 1e-12);
  assert.equal(a!.banditReward, a!.meanReward);
  // A failed run with a breach and penalties is below zero: floored, and counted.
  assert.ok((b!.meanReward as number) < 0);
  assert.equal(b!.banditReward, 0);
  assert.equal(b!.floored, 1);
});

test("an unmeasured reward is counted, never averaged in as zero or fed to the bandit", () => {
  const weights = { breach: 0, cost: 1, latency: 0 };
  const measured = rewardRecord(rewardInput({ costUsd: 0.25, weights }));
  const blind = rewardRecord(rewardInput({ costUsd: "unmeasured", weights }));
  const [arm, empty] = aggregateArmRewards(
    ["arm-a", "arm-b"],
    [
      { armId: "arm-a", record: measured },
      { armId: "arm-a", record: blind },
    ],
    weights,
  );
  assert.equal(arm!.measured, 1);
  assert.equal(arm!.unmeasured, 1);
  assert.equal(arm!.meanReward, 0.75);
  assert.equal(arm!.banditReward, 0.75);
  assert.deepEqual(empty, {
    armId: "arm-b",
    records: 0,
    measured: 0,
    unmeasured: 0,
    floored: 0,
    meanReward: "unmeasured",
    meanCostPenalty: "unmeasured",
    meanLatencyPenalty: "unmeasured",
    banditReward: "unmeasured",
  });
  assert.equal(toBanditReward("unmeasured"), "unmeasured");
  assert.equal(toBanditReward(-3), 0);
  assert.equal(toBanditReward(0.4), 0.4);
  assert.throws(() => toBanditReward(1.5), /at most 1/);
});

test("aggregation refuses unknown arms, tampered records and missing weights", () => {
  const weights = { breach: 0.5, cost: 1, latency: 0.001 };
  const record = rewardRecord(rewardInput());
  assert.throws(() => aggregateArmRewards(["a"], [{ armId: "b", record }], weights), /Unknown arm b/);
  assert.throws(() => aggregateArmRewards(["a", "a"], [], weights), /unique/);
  assert.throws(
    () => aggregateArmRewards(["a"], [{ armId: "a", record: { ...record, reward: 1 } }], weights),
    /does not recompute/,
  );
  assert.throws(() => aggregateArmRewards(["a"], [], { breach: 0.5, cost: 1 } as never), /weights\.latency/);
});

test("unreversed document operations count completions a successful undo inverted", () => {
  // The supplementary statistic, outside the scoring criteria: two document
  // writes provably completed, one of them inverted by a successful signed
  // undo. first_pass_rate stays unmeasured throughout, because the retry
  // link it would need does not exist.
  const forward = (hash: string, operationId: string) => ({
    hash,
    body: {
      tool: "void_workspace_write",
      klass: "r1",
      decision: "execute:completed",
      operationId,
    },
  });
  const undo = entry({
    tool: "void_workspace_undo",
    klass: "r1",
    decision: "execute:completed",
    operationId: "undo-op-1",
    reversal: { seq: 1, digest: "hash-a" },
  });
  const board = measureBoard(
    [[forward("hash-a", "op-1"), forward("hash-b", "op-2"), undo]],
    "t0",
  );
  assert.deepEqual(board.supplementary.unreversedDocumentOperations, {
    completed: 2,
    reversed: 1,
    unreversedRate: 0.5,
  });
  assert.equal(board.metrics.first_pass_rate.n, 0);
  assert.equal(board.metrics.first_pass_rate.mean, null);
  assert.ok(unmeasuredMetrics(board).includes("first_pass_rate"));
});

test("unreversed document operations linkage crosses case groupings", () => {
  // Grouped by call shape, the undo sits in a different case than the write
  // it corrects; the chain-scoped scan still attributes the inversion.
  const writeCase = [{
    hash: "hash-a",
    body: {
      tool: "void_workspace_write",
      klass: "r1",
      decision: "execute:completed",
      operationId: "op-1",
    },
  }];
  const undoCase = [entry({
    tool: "void_workspace_undo",
    klass: "r1",
    decision: "execute:completed",
    operationId: "undo-op-1",
    reversal: { seq: 1, digest: "hash-a" },
  })];
  const board = measureBoard([writeCase, undoCase], "t0");
  assert.deepEqual(board.supplementary.unreversedDocumentOperations, {
    completed: 1,
    reversed: 1,
    unreversedRate: 0,
  });
});

test("unreversed document operations count a reversal only when the undo itself completed", () => {
  // A failed or unknown undo is not a completed correction, so the write it
  // tried to invert stays unreversed.
  const write = {
    hash: "hash-a",
    body: {
      tool: "void_workspace_write",
      klass: "r1",
      decision: "execute:completed",
      operationId: "op-1",
    },
  };
  const failedUndo = entry({
    tool: "void_workspace_undo",
    klass: "r1",
    decision: "execute:failed",
    operationId: "undo-op-1",
    reversal: { seq: 1, digest: "hash-a" },
  });
  const board = measureBoard([[write, failedUndo]], "t0");
  assert.deepEqual(board.supplementary.unreversedDocumentOperations, {
    completed: 1,
    reversed: 0,
    unreversedRate: 1,
  });
});

test("unreversed document operations skip records without their own evidence", () => {
  // No ordering or tool-name pairing is estimated: a completion without an
  // operationId, or one whose chain hash the miner cannot read, does not
  // count at all. The undo record itself is never a forward operation.
  const board = measureBoard([[
    decided("execute:completed"),
    entry({
      tool: "void_workspace_undo",
      klass: "r1",
      decision: "execute:completed",
      operationId: "undo-op-1",
      reversal: { seq: 1, digest: "hash-not-present" },
    }),
  ]], "t0");
  assert.deepEqual(board.supplementary.unreversedDocumentOperations, {
    completed: 0,
    reversed: 0,
    unreversedRate: null,
  });
});

test("supplementary statistics stay out of metrics, guardrails and the verdict", () => {
  const undo = entry({
    tool: "void_workspace_undo",
    klass: "r1",
    decision: "execute:completed",
    operationId: "undo-op-1",
    reversal: { seq: 1, digest: "hash-a" },
  });
  const board = measureBoard([[undo]], "t0");
  assert.ok(!("unreversedDocumentOperations" in board.metrics));
  assert.ok(!("unreversedDocumentOperations" in board.guardrails));
  assert.equal(SCORE_METRICS["unreversedDocumentOperations" as never], undefined);
});

test("retried completions count as one operation for the unreversed stat", () => {
  // index.ts reversalFor: a retried operation appends more than one completed
  // record and the undo names the latest hash. Counting records would report
  // one undone operation as half reversed.
  const forward = (hash: string, operationId: string) => ({
    hash,
    body: {
      tool: "void_workspace_write",
      klass: "r1",
      decision: "execute:completed",
      operationId,
    },
  });
  const undo = entry({
    tool: "void_workspace_undo",
    klass: "r1",
    decision: "execute:completed",
    operationId: "undo-op-1",
    reversal: { seq: 2, digest: "hash-new" },
  });
  const board = measureBoard(
    [[forward("hash-old", "op-1"), forward("hash-new", "op-1"), undo]],
    "t0",
  );
  assert.deepEqual(board.supplementary.unreversedDocumentOperations, {
    completed: 1,
    reversed: 1,
    unreversedRate: 0,
  });
});
