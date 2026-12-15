/** Read-only paired measurement. No variant selection, training or activation. */
import { createPublicKey, hash, randomInt } from "node:crypto";
import { canonicalJson } from "../../packages/ledger/src/canonical.ts";
import { verifySignature } from "../../packages/ledger/src/sign.ts";
import { SCORE_GUARDRAILS, summariseCases } from "../../packages/workbench/src/harness-scores.ts";
import {
  exact, parseReviewJson, readReviewBytes, readReviewKey, readReviewPlan,
} from "./harness-corpus-freeze.mjs";

const metrics = ["passed", "reward", "costUsd", "latencyMs", "approvalMs", ...SCORE_GUARDRAILS];

function pairedDeltas(before, after) {
  const change = (key) => {
    const a = before[key] ?? before.guardrails[key];
    const b = after[key] ?? after.guardrails[key];
    if (a === undefined || b === undefined || a === "unmeasured" || b === "unmeasured")
      return "unmeasured";
    return Number(b) - Number(a);
  };
  return Object.fromEntries(metrics.map((key) => [key, change(key)]));
}

function summarise(pairs) {
  const outcomes = { gained: 0, lost: 0, bothPassed: 0, bothFailed: 0 };
  for (const pair of pairs) outcomes[pair.outcome]++;
  const cases = Map.groupBy(pairs, (pair) => pair.caseId);
  const delta = {};
  for (const metric of metrics) {
    let unmeasured = 0;
    const attempts = Array.from(cases.values(), (rows) => {
      const values = rows.map((pair) => pair.delta[metric]).filter((v) => v !== "unmeasured");
      unmeasured += rows.length - values.length;
      return values;
    });
    const summary = summariseCases(attempts, unmeasured);
    if ([summary.mean, summary.half].some((v) => v !== null && !Number.isFinite(v)))
      throw new Error("non-finite comparison");
    delta[metric] = summary;
  }
  return { outcomes, delta, pairs };
}

class PairingError extends Error {}

// Apply the same rules to manifest selections and to verified receipt rows.
function pairRuns(runs, baseline) {
  const variants = new Set(runs.map((row) => row.variantId));
  if (variants.size !== 2 || !variants.has(baseline))
    throw new PairingError("Expected two variants including the specified baseline.");
  variants.delete(baseline);
  const [candidate] = variants;
  const gates = new Map();
  const pairs = [];
  const groups = Map.groupBy(runs, (row) => JSON.stringify([row.caseId, row.run]));
  for (const rows of groups.values()) {
    const a = rows.find((row) => row.variantId === baseline);
    const b = rows.find((row) => row.variantId === candidate);
    if (!a || !b) throw new PairingError("Missing partner for a case and run.");
    if (a.gateDigest !== b.gateDigest || (gates.has(a.caseId) && gates.get(a.caseId) !== a.gateDigest))
      throw new PairingError("Use one gate digest per case across both variants and all retries.");
    gates.set(a.caseId, a.gateDigest);
    pairs.push([a, b]);
  }
  return { candidate, pairs };
}

// Count selected pairs, not the highest run number. Case IDs are grouping
// keys only: neither they nor individual run numbers belong in the plan.
function planCoverage(pairs) {
  const summary = (split) => {
    const rows = pairs.filter(([a]) => a.split === split);
    const cases = Map.groupBy(rows, ([a]) => a.caseId);
    const casesByPairCount = {};
    for (const { length } of cases.values())
      casesByPairCount[length] = (casesByPairCount[length] ?? 0) + 1;
    return { pairs: rows.length, distinctCases: cases.size, casesByPairCount };
  };
  return {
    schema: "nomo.comparison-coverage.v1", evidenceVerified: false,
    splits: { train: summary("train"), "held-out": summary("held-out") },
  };
}

function compareRuns({ runs, measurements }, baseline) {
  const { candidate, pairs } = pairRuns(runs, baseline);
  const weights = measurements.get(runs[0].rewardReceipt).weights;
  const splits = { train: [], "held-out": [] };
  for (const [a, b] of pairs) {
    const before = measurements.get(a.rewardReceipt);
    const after = measurements.get(b.rewardReceipt);
    if (after.baselineVariantId !== null && after.baselineVariantId !== baseline)
      throw new Error("conflicting baseline");
    for (const record of [before, after]) {
      if (canonicalJson(record.weights) !== canonicalJson(weights))
        throw new Error("inconsistent reward weights");
      if (Object.keys(record.guardrails).some((key) => !SCORE_GUARDRAILS.includes(key)) ||
          (weights.breach > 0 && !exact(record.guardrails, SCORE_GUARDRAILS)))
        throw new Error("unsupported or incomplete weighted guardrails");
    }
    const outcome = a.passed ? (b.passed ? "bothPassed" : "lost") : (b.passed ? "gained" : "bothFailed");
    splits[a.split].push({
      caseId: a.caseId, run: a.run, gateDigest: a.gateDigest,
      baselineReceipt: a.rewardReceipt, candidateReceipt: b.rewardReceipt,
      outcome, delta: pairedDeltas(before, after),
    });
  }
  return {
    baseline, candidate, weights,
    splits: { train: summarise(splits.train), "held-out": summarise(splits["held-out"]) },
  };
}

const ballotSchema = "nomo.preference-ballot.v1";

function blankBallot(report) {
  const pairs = [];
  for (const split of Object.values(report.splits)) {
    for (const { baselineReceipt, candidateReceipt } of split.pairs) {
      const [left, right] = randomInt(2) ? [baselineReceipt, candidateReceipt] : [candidateReceipt, baselineReceipt];
      const position = randomInt(pairs.length + 1);
      pairs.splice(position, 0, { left, right, choice: null });
    }
  }
  return { schema: ballotSchema, corpusDigest: report.corpusDigest, pairs };
}

function agreement(report, ballot) {
  if (!exact(ballot, ["schema", "corpusDigest", "pairs"]) || ballot.schema !== ballotSchema ||
      ballot.corpusDigest !== report.corpusDigest || !Array.isArray(ballot.pairs))
    throw new Error("invalid preference ballot");
  const remaining = new Map();
  const counts = {};
  const rated = {};
  for (const [split, { pairs }] of Object.entries(report.splits)) {
    counts[split] = { agree: 0, disagree: 0, abstain: 0 };
    rated[split] = new Set();
    for (const pair of pairs) {
      remaining.set(pair.baselineReceipt, { pair, split });
      remaining.set(pair.candidateReceipt, { pair, split });
    }
  }
  for (const row of ballot.pairs) {
    if (!exact(row, ["left", "right", "choice"]) || !["left", "right", "tie", "abstain"].includes(row.choice))
      throw new Error("invalid choice");
    const match = remaining.get(row.left);
    if (!match || row.left === row.right || remaining.get(row.right)?.pair !== match.pair)
      throw new Error("unmatched receipts");
    remaining.delete(row.left);
    remaining.delete(row.right);
    const { pair, split } = match;
    if (row.choice === "abstain") {
      counts[split].abstain++;
      continue;
    }
    rated[split].add(pair.caseId);
    const preference = row.choice === "tie" ? 0 : row[row.choice] === pair.candidateReceipt ? 1 : -1;
    counts[split][preference === Math.sign(pair.delta.reward) ? "agree" : "disagree"]++;
  }
  if (remaining.size) throw new Error("incomplete ballot");
  const caseCoverage = {};
  for (const [split, { pairs }] of Object.entries(report.splits)) {
    caseCoverage[split] = {
      distinctCases: new Set(pairs.map((pair) => pair.caseId)).size,
      ratedCases: rated[split].size,
    };
  }
  return { ...counts, caseCoverage };
}

async function preferences(report, ledgerKey, [path, signaturePath, reviewerPath]) {
  const reviewer = await readReviewKey(reviewerPath);
  const key = (der) => createPublicKey({ key: der, type: "spki", format: "der" });
  const bytes = await readReviewBytes(path);
  const signature = await readReviewBytes(signaturePath, 64);
  if (key(ledgerKey).equals(key(reviewer)) || !verifySignature("ed25519", bytes, signature, reviewer))
    throw new Error("independent signature required");
  return {
    digest: `sha256:${hash("sha256", bytes)}`,
    ...agreement(report, parseReviewJson(bytes)),
  };
}

async function main(argv) {
  const checkOnly = argv[0] === "--check-plan";
  const coverage = checkOnly && argv.at(-1) === "--coverage";
  const issuePins = argv.at(-1) === "--choice-pins";
  const args = coverage || issuePins ? argv.slice(0, -1) : argv;
  const [manifest, key, baseline, mode, ...files] = checkOnly ? [args[1], null, args[2]] : args;
  const checkChoice = mode === "--check-choice";
  const checkedPreferences = checkChoice && files[2] === "--preferences";
  const expectedFiles = checkedPreferences ? 6 : checkChoice ? 2 : mode === "--preferences" ? 3 : 0;
  if (!baseline || args.includes("--coverage") || args.includes("--choice-pins") ||
      (issuePins && mode !== "--train-only") ||
      (checkOnly && (args.length !== 3 || baseline.startsWith("-"))) ||
      [manifest, key, baseline, ...files].some((arg) => arg === "--train-only" || arg === "--check-choice") ||
      ![undefined, "--train-only", "--check-choice", "--ballot", "--preferences"].includes(mode) ||
      files.length !== expectedFiles ||
      (checkChoice && files.some((arg, i) => arg.startsWith("-") && !(checkedPreferences && i === 2)))) {
    console.error("usage: node scripts/src/harness-corpus-compare.mjs <review.json> <trusted-spki-base64-file> <baseline-sha256> [--train-only [--choice-pins] | --check-choice <variant-sha256> <pin-sha256> | --ballot | --preferences <ballot.json> <signature> <reviewer-spki-base64-file>]");
    console.error("   or: node scripts/src/harness-corpus-compare.mjs --check-plan <review.json> <baseline-sha256> [--coverage]");
    if (checkedPreferences)
      console.error("   or: node scripts/src/harness-corpus-compare.mjs <review.json> <trusted-spki-base64-file> <baseline-sha256> --check-choice <variant-sha256> <pin-sha256> --preferences <ballot.json> <signature> <reviewer-spki-base64-file>");
    return 2;
  }
  const choice = checkChoice ? { variantId: files[0], pin: files[1] } : undefined;
  let plan, sides;
  try {
    plan = await readReviewPlan(manifest);
    const { pairs, candidate } = pairRuns(plan.runs, baseline);
    if (issuePins) sides = { baseline, candidate };
    if (choice && ![baseline, candidate].includes(choice.variantId))
      throw new PairingError("Choose one of the two exact variant IDs.");
    if (coverage) {
      console.log(JSON.stringify(planCoverage(pairs)));
      return 0;
    }
    if (checkOnly) {
      const counts = { train: 0, "held-out": 0 };
      for (const [a] of pairs) counts[a.split]++;
      console.log(JSON.stringify({ schema: "nomo.comparison-plan.v1", evidenceVerified: false, pairs: counts }));
      return 0;
    }
  } catch (error) {
    const detail = error instanceof PairingError ? error.message : "Check the review manifest, run identities and splits.";
    console.error(`Comparison plan refused. ${detail}`);
    return 1;
  }
  try {
    if (mode === "--train-only") {
      const training = await plan.verifyTrain(key, sides);
      const { candidate, weights, splits } = compareRuns(training, baseline);
      console.log(JSON.stringify({
        schema: "nomo.train-comparison.v1", heldOutVerified: false,
        baseline, candidate, weights, train: splits.train, choicePins: training.choicePins,
      }));
      return 0;
    }
    const reviewed = await plan.verify(key, choice && { baseline, ...choice });
    const report = {
      schema: "nomo.corpus-comparison.v1", corpusDigest: reviewed.corpus.digest,
      ...compareRuns({ runs: reviewed.corpus.runs, measurements: reviewed.measurements }, baseline),
    };
    if (checkChoice) report.checkedChoice = choice;
    if (mode === "--preferences" || checkedPreferences)
      report.preferences = await preferences(report, reviewed.publicKey, checkedPreferences ? files.slice(3) : files);
    console.log(JSON.stringify(mode === "--ballot" ? blankBallot(report) : report));
    return 0;
  } catch {
    if (checkedPreferences)
      console.error("Checked review refused. Check the saved choice, pinned keys, signed snapshots and ballot.");
    else if (checkChoice)
      console.error("Choice replay refused. Check the saved variant, pin, ledger key and signed snapshots.");
    else if (mode === "--train-only")
      console.error("Training comparison refused. Use separate snapshots and check train signatures, gates and weights.");
    else console.error("Comparison refused. Check signatures, matching runs, gates, weights and ballot.");
    return 1;
  }
}

process.exitCode = await main(process.argv.slice(2));
