import assert from "node:assert/strict";
import { chmod, mkdir, mkdtemp, readFile, rm, stat, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { convertGsm8k, extractGsm8kAnswer, gsm8kPrompt, normalizeMathNumber } from "./harness-qwen35-math-data.mjs";

test("normalizes exact GSM8K integers, decimals, signs, and grouped digits", () => {
  assert.equal(normalizeMathNumber("+001,203.500"), "1203.5");
  assert.equal(normalizeMathNumber("-0.00"), "0");
  assert.equal(normalizeMathNumber("-12"), "-12");
  assert.equal(normalizeMathNumber("1,23"), null);
  assert.equal(normalizeMathNumber("3.5 apples"), null);
  assert.equal(extractGsm8kAnswer("work #### 2\ncorrection #### 7,200.0"), "7200");
  assert.equal(extractGsm8kAnswer("no final marker"), null);
});

test("converts deterministic disjoint train, validation, and untouched test data privately", async (t) => {
  const root = await mkdtemp(join(tmpdir(), "nomo-gsm8k-data-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  const source = join(root, "source");
  const run = join(root, "run");
  await mkdir(source, { mode: 0o700 });
  const trainRows = Array.from({ length: 240 }, (_, index) => ({
    question: `A unique arithmetic prompt number ${index}: what is ${index} plus 2?`,
    answer: `Adding gives ${index + 2}.\n#### ${index + 2}`,
  }));
  trainRows.push({ ...trainRows[0] });
  const testRows = Array.from({ length: 3 }, (_, index) => ({
    question: `Held-out problem ${index}: calculate ${index} times 3.`,
    answer: `Multiply by three.\n#### ${index * 3}`,
  }));
  await writeFile(join(source, "train.txt"), `${trainRows.map((row) => JSON.stringify(row)).join("\n")}\n`, { mode: 0o600 });
  await writeFile(join(source, "test.txt"), `${testRows.map((row) => JSON.stringify(row)).join("\n")}\n`, { mode: 0o600 });
  await chmod(source, 0o700);

  const first = await convertGsm8k({
    sourceDir: source,
    runDir: run,
    sourceRevision: "a".repeat(40),
    excludedTestIds: ["gsm8k-test-0001"],
  });
  assert.equal(first.source, "openai/grade-school-math");
  assert.equal(first.license, "MIT");
  assert.equal(first.counts.train + first.counts.valid, trainRows.length);
  assert.ok(first.counts.train > 0 && first.counts.valid > 0);
  assert.equal(first.counts.heldOut, testRows.length - 1);
  assert.deepEqual(first.excludedTestIds, ["gsm8k-test-0001"]);

  const train = (await readFile(join(run, "data/train.jsonl"), "utf8")).trim().split("\n").map(JSON.parse);
  const valid = (await readFile(join(run, "data/valid.jsonl"), "utf8")).trim().split("\n").map(JSON.parse);
  const heldOut = (await readFile(join(run, "eval/test.jsonl"), "utf8")).trim().split("\n").map(JSON.parse);
  const trainQuestions = new Set(train.map((row) => row.messages[0].content));
  assert.ok(valid.every((row) => !trainQuestions.has(row.messages[0].content)));
  assert.ok(heldOut.every((row) => row.expectedAnswer !== null && row.id.startsWith("gsm8k-test-")));
  assert.equal(heldOut.some(({ id }) => id === "gsm8k-test-0001"), false);
  assert.equal(train[0].messages[0].role, "user");
  assert.equal(train[0].messages[1].role, "assistant");
  assert.match(train[0].messages[0].content, /four # characters/);
  assert.equal((await stat(join(run, "data/train.jsonl"))).mode & 0o777, 0o600);
  assert.equal((await stat(join(run, "data"))).mode & 0o777, 0o700);
  const manifest = JSON.parse(await readFile(join(run, "data-manifest.json"), "utf8"));
  assert.deepEqual(manifest.counts, first.counts);
  assert.equal(Object.keys(manifest.outputSha256).length, 3);
});

test("refuses train and test question overlap before creating outputs", async (t) => {
  const root = await mkdtemp(join(tmpdir(), "nomo-gsm8k-overlap-"));
  t.after(() => rm(root, { recursive: true, force: true }));
  const source = join(root, "source");
  const run = join(root, "run");
  await mkdir(source, { mode: 0o700 });
  const row = JSON.stringify({ question: "same prompt", answer: "result\n#### 1" });
  await writeFile(join(source, "train.txt"), `${row}\n`);
  await writeFile(join(source, "test.txt"), `${row}\n`);
  await assert.rejects(convertGsm8k({ sourceDir: source, runDir: run, sourceRevision: "b".repeat(40) }), /overlap/);
  await assert.rejects(stat(run));
});

test("math prompts request one explicit, verifier-compatible final marker", () => {
  const prompt = gsm8kPrompt("What is 2 + 2?");
  assert.match(prompt, /final numeric answer alone on the last line/);
  assert.match(prompt, /four # characters/);
  assert.match(prompt, /What is 2 \+ 2\?/);
});
