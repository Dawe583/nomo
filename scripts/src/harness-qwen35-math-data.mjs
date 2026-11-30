import { createHash } from "node:crypto";
import { chmod, mkdir, readFile, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const VALIDATION_MODULUS = 20;
const NUMBER = /^[+-]?(?:\d{1,3}(?:,\d{3})+|\d+)(?:\.\d+)?$/;

export function normalizeMathNumber(value) {
  if (typeof value !== "string") return null;
  const candidate = value.trim();
  if (!NUMBER.test(candidate)) return null;
  const unsigned = candidate.replace(/^[+-]/, "").replaceAll(",", "");
  const negative = candidate.startsWith("-");
  const [whole, fraction = ""] = unsigned.split(".");
  const normalizedWhole = whole.replace(/^0+(?=\d)/, "");
  const normalizedFraction = fraction.replace(/0+$/, "");
  const zero = /^0+$/.test(normalizedWhole) && normalizedFraction.length === 0;
  const sign = negative && !zero ? "-" : "";
  return `${sign}${normalizedWhole}${normalizedFraction ? `.${normalizedFraction}` : ""}`;
}

export function extractGsm8kAnswer(answer) {
  if (typeof answer !== "string") return null;
  const matches = [...answer.matchAll(/####[\t ]*([^\r\n]+)/g)];
  return matches.length ? normalizeMathNumber(matches.at(-1)[1]) : null;
}

export function gsm8kPrompt(question) {
  return `Solve this grade-school math problem step by step. Put the final numeric answer alone on the last line, prefixed by four # characters.\n\n${question}`;
}

function readRows(text, split) {
  const rows = [];
  for (const [index, line] of text.split(/\r?\n/).entries()) {
    if (!line.trim()) continue;
    let row;
    try {
      row = JSON.parse(line);
    } catch {
      throw new Error(`${split} contains invalid JSON on line ${index + 1}`);
    }
    if (!row || typeof row.question !== "string" || !row.question.trim() ||
        typeof row.answer !== "string" || extractGsm8kAnswer(row.answer) === null) {
      throw new Error(`${split} contains an invalid GSM8K record on line ${index + 1}`);
    }
    rows.push(row);
  }
  if (!rows.length) throw new Error(`${split} dataset is empty`);
  return rows;
}

function jsonl(rows) {
  return `${rows.map((row) => JSON.stringify(row)).join("\n")}\n`;
}

async function writePrivate(path, content) {
  await writeFile(path, content, { mode: 0o600, flag: "wx" });
  await chmod(path, 0o600);
}

export async function convertGsm8k({ sourceDir, runDir, sourceRevision, excludedTestIds = [] }) {
  if (!/^[a-f0-9]{40}$/.test(sourceRevision ?? "")) {
    throw new Error("pinned GSM8K source revision required");
  }
  if (!Array.isArray(excludedTestIds) ||
      excludedTestIds.some((id) => typeof id !== "string" || !/^gsm8k-test-\d{4}$/.test(id)) ||
      new Set(excludedTestIds).size !== excludedTestIds.length) {
    throw new Error("invalid held-out exclusion list");
  }
  const trainBytes = await readFile(join(sourceDir, "train.txt"));
  const testBytes = await readFile(join(sourceDir, "test.txt"));
  const officialTrain = readRows(trainBytes.toString("utf8"), "train");
  const officialTest = readRows(testBytes.toString("utf8"), "test");
  const train = [];
  const valid = [];
  const heldOut = [];
  const splitByQuestion = new Map();

  officialTrain.forEach((row, index) => {
    const digest = createHash("sha256").update(row.question).digest();
    const split = digest.readUInt32BE(0) % VALIDATION_MODULUS === 0 ? "valid" : "train";
    const previous = splitByQuestion.get(row.question);
    if (previous && previous !== split) throw new Error("duplicate training prompt crossed validation split");
    splitByQuestion.set(row.question, split);
    const sample = {
      id: `gsm8k-train-${String(index + 1).padStart(4, "0")}`,
      messages: [
        { role: "user", content: gsm8kPrompt(row.question) },
        { role: "assistant", content: row.answer },
      ],
    };
    (split === "valid" ? valid : train).push(sample);
  });

  officialTest.forEach((row, index) => {
    const id = `gsm8k-test-${String(index + 1).padStart(4, "0")}`;
    if (excludedTestIds.includes(id)) return;
    heldOut.push({
      id,
      question: row.question,
      prompt: gsm8kPrompt(row.question),
      expectedAnswer: extractGsm8kAnswer(row.answer),
    });
  });
  const trainQuestions = new Set(officialTrain.map(({ question }) => question));
  if (heldOut.some(({ question }) => trainQuestions.has(question))) {
    throw new Error("official train/test prompt overlap detected");
  }
  if (excludedTestIds.some((id) => {
    const index = Number(id.slice("gsm8k-test-".length));
    return index < 1 || index > officialTest.length;
  })) {
    throw new Error("held-out exclusion id does not exist in the official test file");
  }
  if (!train.length || !valid.length || !heldOut.length) throw new Error("GSM8K splits must be non-empty");

  const dataDir = join(runDir, "data");
  const evalDir = join(runDir, "eval");
  await mkdir(dataDir, { recursive: true, mode: 0o700 });
  await mkdir(evalDir, { recursive: true, mode: 0o700 });
  await chmod(dataDir, 0o700);
  await chmod(evalDir, 0o700);
  const outputs = [
    [join(dataDir, "train.jsonl"), train],
    [join(dataDir, "valid.jsonl"), valid],
    [join(evalDir, "test.jsonl"), heldOut],
  ];
  const outputHashes = {};
  for (const [path, rows] of outputs) {
    const body = jsonl(rows);
    await writePrivate(path, body);
    outputHashes[path.slice(runDir.length + 1)] = createHash("sha256").update(body).digest("hex");
  }

  const manifest = {
    schema: "nomo.gsm8k-data.v1",
    source: "openai/grade-school-math",
    sourceRevision,
    license: "MIT",
    trainSha256: createHash("sha256").update(trainBytes).digest("hex"),
    officialTestSha256: createHash("sha256").update(testBytes).digest("hex"),
    validation: { method: "sha256(question) first uint32 modulo 20 equals zero", modulus: VALIDATION_MODULUS },
    excludedTestIds: [...excludedTestIds].sort(),
    counts: { train: train.length, valid: valid.length, heldOut: heldOut.length },
    outputSha256: outputHashes,
  };
  await writePrivate(join(runDir, "data-manifest.json"), `${JSON.stringify(manifest, null, 2)}\n`);
  return manifest;
}

if (process.argv[1] && fileURLToPath(import.meta.url) === resolve(process.argv[1])) {
  const [sourceDir, runDir, sourceRevision, excluded, ...extra] = process.argv.slice(2);
  if (!sourceDir || !runDir || !sourceRevision || extra.length) {
    console.error("usage: node scripts/src/harness-qwen35-math-data.mjs <private-source-dir> <private-run-dir> <40-char-source-commit> [comma-separated-excluded-test-ids]");
    process.exitCode = 2;
  } else {
    try {
      console.log(JSON.stringify(await convertGsm8k({
        sourceDir,
        runDir,
        sourceRevision,
        excludedTestIds: excluded ? excluded.split(",") : [],
      })));
    } catch {
      console.error("GSM8K dataset conversion refused; check source files, split integrity, and fresh output paths.");
      process.exitCode = 1;
    }
  }
}
