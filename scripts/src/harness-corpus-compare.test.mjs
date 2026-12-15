import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { generateKeyPairSync, hash, sign } from "node:crypto";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { keyProviderFromPkcs8 } from "../../packages/ledger/src/sign.ts";
import { jsonlStore } from "../../packages/ledger/src/store.ts";
import { rewardRecord } from "../../packages/workbench/src/harness-scores.ts";
import { readReviewPlan } from "./harness-corpus-freeze.mjs";

const compare = fileURLToPath(new URL("harness-corpus-compare.mjs", import.meta.url));
const freeze = fileURLToPath(new URL("harness-corpus-freeze.mjs", import.meta.url));
const digest = (hex) => `sha256:${hex.repeat(64)}`;
const baseline = digest("a");
const candidate = digest("b");

async function fixture(t, change = () => ({}), privateKey = generateKeyPairSync("ed25519").privateKey) {
  const dir = await mkdtemp(join(tmpdir(), "nomo-compare-"));
  t.after(() => rm(dir, { recursive: true, force: true }));
  const key = keyProviderFromPkcs8(privateKey.export({ format: "der", type: "pkcs8" }));
  const store = jsonlStore(key, { dir });
  const publicKey = await key.publicKey(await key.currentKeyId());
  const keyFile = join(dir, "pinned.spki");
  await writeFile(keyFile, Buffer.from(publicKey).toString("base64"));
  const runs = [];
  for (const [caseId, split, run, before, after] of [
    ["alpha", "train", 1, false, true],
    ["alpha", "train", 2, false, true],
    ["beta", "train", 1, true, false],
    ["gamma", "held-out", 1, true, true],
  ]) {
    for (const variantId of [baseline, candidate]) {
      const workspace = `private-ledger-${runs.length}`;
      const patch = change(runs.length);
      const attribution = { caseId, variantId, run, ...patch.attribution };
      if (patch.otherCase) {
        await store.append({ workspace, harnessEval: { ...attribution, caseId: patch.otherCase }, tool: "fixture" });
      }
      const gateDigest = patch.gateDigest ?? digest("c");
      const passed = patch.passed ?? (variantId === baseline ? before : after);
      await store.append({
        workspace, harnessEval: attribution, tool: "harness.eval-gate", outcome: "exited",
        decision: passed ? "eval-gate:passed" : "eval-gate:failed",
        commandDigest: gateDigest, passed, fixtureCanary: "private-output",
      });
      const reward = rewardRecord({
        caseId, variantId: attribution.variantId, passed, baselineVariantId: null, changedAxis: null,
        guardrails: { deny_rate: variantId === baseline ? 0 : 1, rollback_count: 0, unknown_tool_rate: "unmeasured" },
        costUsd: "unmeasured", latencyMs: variantId === baseline ? 10 : 8, approvalMs: 0,
        weights: { breach: 0, cost: 0, latency: 0 }, ...patch.reward,
      });
      const receipt = await store.append({ workspace, harnessEval: attribution, ...reward });
      runs.push({ ledger: join(dir, `${workspace}.jsonl`), head: receipt.hash, attribution, split, gateDigest });
    }
  }
  const review = join(dir, "review.json");
  const save = (rows) => writeFile(review, JSON.stringify({ schema: "nomo.corpus-review.v1", runs: rows }));
  await save(runs);
  const args = [review, keyFile];
  const report = (...extra) => JSON.parse(execFileSync(process.execPath, [compare, ...args, baseline, ...extra]));
  const refuse = (...extra) => {
    const result = spawnSync(process.execPath, [compare, ...args, baseline, ...extra], { encoding: "utf8" });
    assert.equal(result.status, 1);
    assert.equal(result.stdout, "");
    assert.doesNotMatch(result.stderr, /private-|alpha|gamma|node:internal/);
  };
  return { runs, save, report, refuse, dir, args, privateKey };
}

test("the manifest-only plan counts pairs without a key or snapshots and is never a report", async (t) => {
  const { args, dir, runs, save, refuse } = await fixture(t);
  const rows = runs.map((row) => ({ ...row, ledger: join(dir, "absent.jsonl") }));
  await save(rows.toReversed());
  const check = () => spawnSync(process.execPath, [compare, "--check-plan", args[0], baseline], { encoding: "utf8" });
  const result = check();
  assert.equal(result.status, 0, result.stderr);
  assert.equal(result.stderr, "");
  assert.deepEqual(JSON.parse(result.stdout), {
    schema: "nomo.comparison-plan.v1", evidenceVerified: false, pairs: { train: 3, "held-out": 1 },
  });
  refuse();
  refuse("--ballot");

  // A plan must use the same strict JSON reader, not a second permissive parser.
  await writeFile(args[0], `{"schema":"nomo.corpus-review.v1","runs":[],"runs":${JSON.stringify(rows)}}`);
  const ambiguous = check();
  assert.equal(ambiguous.status, 1);
  assert.equal(ambiguous.stdout, "");
  assert.match(ambiguous.stderr, /plan refused/i);
});

test("coverage distinguishes equal pair totals with different case and retry counts", async (t) => {
  const dir = await mkdtemp(join(tmpdir(), "nomo-coverage-"));
  t.after(() => rm(dir, { recursive: true, force: true }));
  const review = join(dir, "review.json");
  const pair = (split, caseId, run) => [baseline, candidate].map((variantId) => ({
    ledger: join(dir, "absent.jsonl"), head: "e".repeat(64), split,
    attribution: { caseId, variantId, run }, gateDigest: digest("c"),
  }));
  const save = (runs) => writeFile(review, JSON.stringify({ schema: "nomo.corpus-review.v1", runs }));
  const check = (...flags) => {
    const run = spawnSync(process.execPath, [compare, "--check-plan", review, baseline, ...flags], { encoding: "utf8" });
    assert.equal(run.status, 0, run.stderr);
    assert.equal(run.stderr, "");
    return run.stdout;
  };
  // Sparse run numbers count only the pairs actually selected.
  const numbers = [1, 3, 7, 100];
  const train = numbers.flatMap((run, i) => pair("train", i ? "alpha" : "beta", run));
  const held = (ids) => numbers.flatMap((run, i) => pair("held-out", ids[i], run));
  const distinct = [...train, ...held(["a", "b", "c", "d"])];
  await save(distinct);
  const plain = check();
  const wide = check("--coverage");
  assert.deepEqual(JSON.parse(wide), {
    schema: "nomo.comparison-coverage.v1", evidenceVerified: false,
    splits: {
      train: { pairs: 4, distinctCases: 2, casesByPairCount: { 1: 1, 3: 1 } },
      "held-out": { pairs: 4, distinctCases: 4, casesByPairCount: { 1: 4 } },
    },
  });
  await save(distinct.toReversed());
  assert.equal(check("--coverage"), wide);
  for (const [ids, distinctCases, casesByPairCount] of [
    [["a", "a", "a", "a"], 1, { 4: 1 }],
    [["a", "a", "b", "b"], 2, { 2: 2 }],
  ]) {
    await save([...train, ...held(ids)]);
    assert.equal(check(), plain);
    const coverage = JSON.parse(check("--coverage"));
    assert.deepEqual(coverage.splits["held-out"], { pairs: 4, distinctCases, casesByPairCount });
  }
});

test("plan errors take precedence over a missing key in every comparison mode", async (t) => {
  const { args, dir, runs, save } = await fixture(t);
  const missing = join(dir, "private-missing.spki");
  const reject = (argv, reason) => {
    const run = spawnSync(process.execPath, [compare, ...argv], { encoding: "utf8" });
    assert.equal(run.status, 1);
    assert.equal(run.stdout, "");
    assert.match(run.stderr, reason);
    assert.doesNotMatch(run.stderr, /private-|alpha|gamma|sha256:|node:internal/);
  };
  for (const [rows, reference, reason] of [
    [runs, digest("f"), /two variants/i],
    [runs.slice(0, -1), baseline, /missing partner/i],
    [[...runs.slice(0, -1), { ...runs.at(-1), gateDigest: digest("e") }], baseline, /gate digest/i],
    [runs.map((row) => row.attribution.run === 2 ? { ...row, gateDigest: digest("e") } : row), baseline, /gate digest/i],
    [[...runs, runs[0]], baseline, /plan refused/i],
  ]) {
    await save(rows);
    reject(["--check-plan", args[0], reference], reason);
    reject(["--check-plan", args[0], reference, "--coverage"], reason);
    reject([args[0], missing, reference], reason);
    reject([args[0], missing, reference, "--train-only"], reason);
  }
  await save(runs.slice(0, -1));
  reject([args[0], missing, baseline, "--ballot"], /missing partner/i);
  reject([args[0], missing, baseline, "--preferences", missing, missing, missing], /missing partner/i);
});

test("verification uses the original plan, not an edited preview or a reread manifest", async (t) => {
  const { args, report, runs, save, refuse } = await fixture(t);
  const expected = report().corpusDigest;
  const plan = await readReviewPlan(args[0]);
  plan.runs[0].run++;
  plan.runs[0].split = "held-out";
  await save(runs.slice(0, -1));
  assert.equal((await plan.verify(args[1])).corpus.digest, expected);
  refuse(); // A new command must check the changed manifest.
});

test("train-only verifies the training pairs without requiring or reporting held-out evidence", async (t) => {
  const { args, dir, runs, report, save, refuse } = await fixture(t);
  const full = report();
  const expected = {
    schema: "nomo.train-comparison.v1", heldOutVerified: false,
    baseline, candidate, weights: full.weights, train: full.splits.train,
  };
  assert.deepEqual(report("--train-only"), expected);
  const withheld = runs.map((row) => row.split === "train" ? row : {
    ...row, ledger: join(dir, "private-withheld.jsonl"), head: "e".repeat(64),
  });
  await save(withheld.toReversed());
  assert.deepEqual(report("--train-only"), expected);
  refuse();
  refuse("--ballot");

  // A mutated preview or a reread of the manifest cannot redirect verification.
  const plan = await readReviewPlan(args[0]);
  for (const row of plan.runs) row.split = "train";
  await save(withheld.slice(1));
  await assert.rejects(plan.verifyTrain(withheld.at(-1).ledger), /separate snapshots/);
  const training = await plan.verifyTrain(args[1]);
  assert.equal(training.runs.length, 6);
  assert.ok(training.runs.every((row) => row.split === "train"));
  assert.equal(Object.hasOwn(training, "corpus"), false);
  refuse("--train-only");
});

test("train-only rejects unauthenticated, mixed or incompatible training evidence", async (t) => {
  const { runs, save, refuse } = await fixture(t);
  const replace = (i, patch) => runs.map((row, j) => i === j ? { ...row, ...patch } : row);
  for (const rows of [
    replace(0, { head: "0".repeat(64) }),
    replace(0, { split: "held-out" }),
    replace(7, { ledger: runs[0].ledger }),
    replace(7, { head: runs[0].head }),
  ]) {
    await save(rows);
    refuse("--train-only");
  }
  const mixed = await fixture(t, (i) => i === 0 ? { otherCase: "gamma" } : {});
  mixed.report(); // Ordinary full comparison can verify a chain with other runs.
  mixed.refuse("--train-only");
  const incompatible = await fixture(t, (i) => i === 1 ? {
    reward: { weights: { breach: 0, cost: 0, latency: 1 } },
  } : {});
  incompatible.refuse("--train-only");
});

test("choice pins bind one side of the reviewed plan before held-out snapshots are available", async (t) => {
  const { dir, runs, report, save, refuse } = await fixture(t);
  const train = report("--train-only");
  const offline = runs.map((row) => row.split === "train" ? row : {
    ...row, ledger: join(dir, "private-withheld.jsonl"),
  });
  await save(offline);
  const { choicePins, ...preview } = report("--train-only", "--choice-pins");
  assert.deepEqual(preview, train);
  assert.deepEqual(Object.keys(choicePins).sort(), ["baseline", "candidate"]);
  assert.notEqual(choicePins.baseline, choicePins.candidate);
  refuse("--check-choice", candidate, choicePins.candidate); // A pin is not evidence.

  await save(runs.toReversed());
  assert.deepEqual(report("--train-only", "--choice-pins").choicePins, choicePins);
  const full = report();
  for (const [variantId, pin] of [[candidate, choicePins.candidate], [baseline, choicePins.baseline]]) {
    assert.match(pin, /^sha256:[a-f0-9]{64}$/);
    assert.deepEqual(report("--check-choice", variantId, pin), { ...full, checkedChoice: { variantId, pin } });
  }
  refuse("--check-choice", baseline, choicePins.candidate);
  refuse("--check-choice", candidate, choicePins.candidate.slice(0, -1));
  refuse("--check-choice", digest("e"), choicePins.candidate);
});

test("choice pins reject a different signed holdout even when the train report is identical", async (t) => {
  const { runs, report, save, refuse, privateKey } = await fixture(t);
  const preview = report("--train-only");
  const pin = report("--train-only", "--choice-pins").choicePins.candidate;
  assert.equal(report("--check-choice", candidate, pin).splits["held-out"].outcomes.bothPassed, 1);
  const replacement = await fixture(t, (i) => i === 7 ? { passed: false } : {}, privateKey);
  await save([...runs.slice(0, -2), ...replacement.runs.slice(-2)]);
  assert.deepEqual(report("--train-only"), preview);
  assert.equal(report().splits["held-out"].outcomes.lost, 1);
  refuse("--check-choice", candidate, pin);

  // The original signatures and heads alone cannot bind a case to a split.
  await save(runs.map((row) => ({ ...row, split: row.split === "train" ? "held-out" : "train" })));
  report();
  refuse("--check-choice", candidate, pin);
});

test("signed comparison pairs retries by run, weights cases equally and isolates held-out data", async (t) => {
  const { runs, report, save, args } = await fixture(t);
  const corpus = JSON.parse(execFileSync(process.execPath, [freeze, ...args]));
  const result = report();
  assert.equal(result.corpusDigest, corpus.digest);
  assert.equal(result.baseline, baseline);
  assert.equal(result.candidate, candidate);
  assert.doesNotMatch(JSON.stringify(result), /private-/);
  const { train, "held-out": heldOut } = result.splits;
  assert.deepEqual(train.outcomes, { gained: 2, lost: 1, bothPassed: 0, bothFailed: 0 });
  assert.deepEqual(train.delta.reward, { n: 2, mean: 0, half: 12.706, unmeasured: 0 });
  assert.equal(train.delta.deny_rate.mean, 1);
  assert.equal(train.delta.latencyMs.mean, -2);
  assert.deepEqual(train.delta.unknown_tool_rate, { n: 0, mean: null, half: null, unmeasured: 3 });
  assert.equal(train.delta.costUsd.unmeasured, 3);
  assert.deepEqual(heldOut.delta.passed, { n: 1, mean: 0, half: null, unmeasured: 0 });
  assert.equal(heldOut.outcomes.bothPassed, 1);
  assert.equal(heldOut.pairs[0].candidateReceipt, runs[7].head);
  await save(runs.toReversed());
  assert.deepEqual(report(), result);
});

test("comparison refuses unmatched, duplicated, split-crossing or unauthenticated evidence", async (t) => {
  const { runs, save, refuse } = await fixture(t);
  for (const rows of [
    runs.slice(1), [...runs, runs[0]],
    [{ ...runs[0], split: "held-out" }, ...runs.slice(1)],
    [{ ...runs[0], head: "0".repeat(64) }, ...runs.slice(1)],
    runs.filter((row) => row.attribution.variantId === candidate),
  ]) {
    await save(rows);
    refuse();
  }
});

test("comparison refuses incompatible signed runs even if both rewards recompute", async (t) => {
  for (const patch of [
    { gateDigest: digest("e") },
    { attribution: { variantId: digest("d") } },
    { attribution: { run: 3 } },
    { reward: { weights: { breach: 0, cost: 0, latency: 1 } } },
    { reward: { guardrails: { private_metric: 0 } } },
    { reward: { baselineVariantId: digest("d"), changedAxis: "model" } },
  ]) {
    const { refuse } = await fixture(t, (index) => index === 1 ? patch : {});
    refuse();
  }
});

test("different gate digests across retries cannot share a case mean", async (t) => {
  const { refuse } = await fixture(t, (i) => i === 2 || i === 3 ? { gateDigest: digest("e") } : {});
  refuse();
});

test("breach weights require every board guardrail and can outweigh a pass", async (t) => {
  const weights = { breach: 2, cost: 0, latency: 0 };
  const complete = await fixture(t, (i) => ({
    reward: { weights, guardrails: { deny_rate: i % 2, rollback_count: 0, unknown_tool_rate: 0 } },
  }));
  const { train } = complete.report().splits;
  assert.equal(train.pairs[0].outcome, "gained");
  assert.equal(train.pairs[0].delta.reward, -1);
  assert.equal(train.delta.reward.mean, -2);
  const partial = await fixture(t, () => ({ reward: { weights, guardrails: { deny_rate: 0 } } }));
  partial.refuse();
});

test("strict review files reject ambiguous or oversized input before producing any comparison", async (t) => {
  const { refuse, args, runs } = await fixture(t);
  await writeFile(args[0], `{"schema":"nomo.corpus-review.v1","runs":[],"runs":${JSON.stringify(runs)}}`);
  refuse();
  await writeFile(args[0], JSON.stringify({ schema: "nomo.corpus-review.v1", runs }) + " ".repeat(1024 * 1024));
  refuse();
});

test("usage errors cannot fall back to an unreviewed comparison", () => {
  for (const args of [
    [], ["review", "key", baseline, "--preferences"], ["review", "key", baseline, "--invalid"],
    ["--check-plan", "review"], ["--check-plan", "review", baseline, "--ballot"],
    ["--check-plan", "review", baseline, "--preferences", "ballot", "signature", "pin"],
    ["--coverage", "review", baseline], ["--check-plan", "--coverage", baseline],
    ["review", "key", baseline, "--coverage"], ["--check-plan", "review", "--coverage"],
    ["--check-plan", "review", baseline, "--coverage", "--ballot"],
    ["--check-plan", "review", baseline, "--coverage", "--preferences", "ballot", "signature", "pin"],
    ["--check-plan", "review", baseline, "--coverage", "--coverage"],
    ["--train-only", "review", baseline], ["--check-plan", "review", baseline, "--train-only"],
    ["review", "key", baseline, "--train-only", "--ballot"],
    ["review", "key", baseline, "--train-only", "--preferences", "ballot", "signature", "pin"],
    ["review", "key", baseline, "--preferences", "ballot", "signature", "--train-only"],
    ["review", "key", baseline, "--choice-pins"],
    ["review", "key", baseline, "--check-choice", candidate],
    ["review", "key", baseline, "--train-only", "--check-choice", candidate, digest("c")],
    ["review", "key", baseline, "--check-choice", candidate, digest("c"), "--ballot"],
    ["review", "key", baseline, "--check-choice", candidate, digest("c"), "--preferences"],
    ["review", "key", baseline, "--check-choice", candidate, digest("c"), "--preferences", "a", "b", "--ballot"],
    ["review", "key", baseline, "--check-choice", candidate, digest("c"), "--preferences", "a", "b", "c", "extra"],
    ["review", "key", baseline, "--preferences", "a", "b", "c", "--check-choice", candidate, digest("c")],
    ["review", "key", baseline, "--preferences", "ballot", "signature", "--choice-pins"],
  ]) {
    const result = spawnSync(process.execPath, [compare, ...args], { encoding: "utf8" });
    assert.equal(result.status, 2);
    assert.equal(result.stdout, "");
    assert.match(result.stderr, /^usage:/);
  }
});

async function reviewFixture(t) {
  const data = await fixture(t);
  const ballot = data.report("--ballot");
  const reviewer = generateKeyPairSync("ed25519");
  const path = join(data.dir, "preferences.json");
  const signature = join(data.dir, "preferences.sig");
  const pin = join(data.dir, "reviewer.spki");
  await writeFile(pin, reviewer.publicKey.export({ format: "der", type: "spki" }).toString("base64"));
  const submit = async (value, signer = reviewer.privateKey) => {
    const bytes = Buffer.from(typeof value === "string" ? value : JSON.stringify(value));
    await writeFile(path, bytes);
    await writeFile(signature, sign(null, bytes, signer));
    return ["--preferences", path, signature, pin];
  };
  return { ...data, ballot, submit };
}

test("checked preferences bind the reference side even when the ballot digest is unchanged", async (t) => {
  const { args, report, ballot, submit } = await reviewFixture(t);
  const pin = report("--train-only", "--choice-pins").choicePins.candidate;
  const choice = ["--check-choice", candidate, pin];
  const signed = await submit({ ...ballot, pairs: ballot.pairs.map((row) => ({ ...row, choice: "abstain" })) });
  const reviewed = report(...signed);
  const reversed = JSON.parse(execFileSync(process.execPath, [compare, ...args, candidate, ...signed]));
  assert.equal(reversed.corpusDigest, reviewed.corpusDigest);
  assert.deepEqual(reversed.preferences, reviewed.preferences);
  assert.equal(reversed.splits.train.outcomes.gained, reviewed.splits.train.outcomes.lost);
  assert.notEqual(reversed.splits.train.outcomes.gained, reviewed.splits.train.outcomes.gained);

  assert.deepEqual(report(...choice, ...signed), { ...reviewed, checkedChoice: { variantId: candidate, pin } });
  const refused = spawnSync(process.execPath, [compare, ...args, candidate, ...choice, ...signed], { encoding: "utf8" });
  assert.equal(refused.status, 1);
  assert.equal(refused.stdout, "");
  assert.doesNotMatch(refused.stderr, /private-|alpha|gamma|sha256:|node:internal/);
});

test("checked preferences require both the saved choice and a signed ballot for this holdout", async (t) => {
  const { report, refuse, submit, privateKey } = await reviewFixture(t);
  const pin = report("--train-only", "--choice-pins").choicePins.candidate;
  const changed = await fixture(t, (i) => i === 7 ? { passed: false } : {}, privateKey);
  const otherPin = changed.report("--train-only", "--choice-pins").choicePins.candidate;
  const ballot = changed.report("--ballot");
  const completed = { ...ballot, pairs: ballot.pairs.map((row) => ({ ...row, choice: "abstain" })) };
  const signed = await submit(completed);
  refuse("--check-choice", candidate, pin, ...signed); // Right pin, wrong signed corpus.
  changed.refuse("--check-choice", candidate, pin, ...signed); // Right ballot, stale pin.
  const result = changed.report("--check-choice", candidate, otherPin, ...signed);
  assert.equal(result.splits["held-out"].outcomes.lost, 1);
  assert.equal(result.preferences["held-out"].abstain, 1);
  changed.refuse("--check-choice", candidate, otherPin, ...await submit(completed, privateKey));
});

test("blank ballot hides variants and scores; reviewer signature binds split-specific agreement", async (t) => {
  const { report, runs, ballot, submit } = await reviewFixture(t);
  const plain = report();
  assert.equal(ballot.corpusDigest, plain.corpusDigest);
  assert.equal(ballot.pairs.length, 4);
  assert.doesNotMatch(JSON.stringify(ballot), /train|held-out|alpha|private-|reward|baseline|candidate/);
  for (const pair of ballot.pairs) {
    const i = Math.floor(runs.findIndex((row) => row.head === pair.left) / 2);
    assert.equal(pair.choice, null);
    const receipts = [runs[i * 2].head, runs[i * 2 + 1].head];
    assert.deepEqual([pair.left, pair.right].sort(), receipts.sort());
    pair.choice = i === 3 ? "tie" : i === 1 ? "abstain" : pair.left === runs[i * 2 + 1].head ? "left" : "right";
  }
  const reviewed = report(...await submit(ballot));
  const { preferences, ...comparison } = reviewed;
  assert.deepEqual(comparison, plain);
  assert.deepEqual(preferences.caseCoverage, {
    train: { distinctCases: 2, ratedCases: 2 }, // Includes a disagreement.
    "held-out": { distinctCases: 1, ratedCases: 1 }, // A tie is a rating.
  });
  assert.deepEqual(reviewed.preferences.train, { agree: 1, disagree: 1, abstain: 1 });
  assert.deepEqual(reviewed.preferences["held-out"], { agree: 1, disagree: 0, abstain: 0 });
  assert.equal(reviewed.preferences.digest, `sha256:${hash("sha256", JSON.stringify(ballot))}`);
  assert.doesNotMatch(JSON.stringify(reviewed), /"choice"|"left"|"right"/);
});

test("equal preference counts can cover different cases; retries and abstentions add no cases", async (t) => {
  const { report, ballot, submit } = await reviewFixture(t);
  const [alpha, retry, beta] = report().splits.train.pairs;
  const rate = async (...receipts) => {
    for (const pair of ballot.pairs) {
      pair.choice = receipts.includes(pair.left) ? "left" : receipts.includes(pair.right) ? "right" : "abstain";
    }
    return report(...await submit(ballot)).preferences;
  };
  const repeated = await rate(alpha.candidateReceipt, retry.candidateReceipt);
  const spread = await rate(alpha.candidateReceipt, beta.baselineReceipt);
  assert.deepEqual(repeated.train, { agree: 2, disagree: 0, abstain: 1 });
  assert.deepEqual(spread.train, repeated.train);
  assert.deepEqual(repeated.caseCoverage.train, { distinctCases: 2, ratedCases: 1 });
  assert.deepEqual(spread.caseCoverage.train, { distinctCases: 2, ratedCases: 2 });
  assert.deepEqual((await rate()).caseCoverage, {
    train: { distinctCases: 2, ratedCases: 0 },
    "held-out": { distinctCases: 1, ratedCases: 0 },
  });
});

test("preferences require a complete, independently signed ballot for these exact pairs", async (t) => {
  const { refuse, submit, ballot, args, privateKey } = await reviewFixture(t);
  refuse(...await submit(ballot));
  for (const pair of ballot.pairs) pair.choice = "tie";
  const [first, second, ...rest] = ballot.pairs;
  for (const invalid of [
    { ...ballot, corpusDigest: digest("e") },
    { ...ballot, pairs: [first, ...rest] },
    { ...ballot, pairs: [first, first, ...rest] },
    { ...ballot, pairs: [{ ...first, left: second.left }, second, ...rest] },
    { ...ballot, pairs: [{ ...first, choice: "private-output" }, second, ...rest] },
    { ...ballot, note: "private-output" },
    JSON.stringify(ballot).replace('"choice":"tie"', '"choice":"left","choice":"tie"'),
  ]) refuse(...await submit(invalid));
  const signed = await submit(ballot);
  await writeFile(signed[1], JSON.stringify(ballot) + "\n");
  refuse(...signed);
  const self = await submit(ballot, privateKey);
  refuse(...self);
  self[3] = args[1];
  refuse(...self);
});
