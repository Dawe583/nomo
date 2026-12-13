/** Read-only paired measurement. No variant selection, training or activation. */
import { createPublicKey, hash, randomInt } from "node:crypto";
import { canonicalJson } from "../../packages/ledger/src/canonical.ts";
import { verifySignature } from "../../packages/ledger/src/sign.ts";
import { SCORE_GUARDRAILS, summariseCases } from "../../packages/workbench/src/harness-scores.ts";
import {
  exact, parseReviewJson, readReviewBytes, readReviewKey, readReviewedCorpus,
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

function compare({ corpus, measurements }, baseline) {
  const variants = new Set(corpus.runs.map((row) => row.variantId));
  if (variants.size !== 2 || !variants.has(baseline)) throw new Error("expected two variants");
  variants.delete(baseline);
  const [candidate] = variants;
  const weights = measurements.get(corpus.runs[0].rewardReceipt).weights;
  const splits = { train: [], "held-out": [] };
  const gates = new Map();
  const groups = Map.groupBy(corpus.runs, (row) => JSON.stringify([row.caseId, row.run]));
  for (const rows of groups.values()) {
    const a = rows.find((row) => row.variantId === baseline);
    const b = rows.find((row) => row.variantId === candidate);
    if (!a || !b || a.gateDigest !== b.gateDigest) throw new Error("unmatched evaluation");
    if (gates.has(a.caseId) && gates.get(a.caseId) !== a.gateDigest)
      throw new Error("inconsistent gate across retries");
    gates.set(a.caseId, a.gateDigest);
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
    schema: "nomo.corpus-comparison.v1", corpusDigest: corpus.digest, baseline, candidate, weights,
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
  for (const [split, { pairs }] of Object.entries(report.splits)) {
    counts[split] = { agree: 0, disagree: 0, abstain: 0 };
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
    const preference = row.choice === "tie" ? 0 : row[row.choice] === pair.candidateReceipt ? 1 : -1;
    counts[split][preference === Math.sign(pair.delta.reward) ? "agree" : "disagree"]++;
  }
  if (remaining.size) throw new Error("incomplete ballot");
  return counts;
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

const [manifest, key, baseline, mode, ...files] = process.argv.slice(2);
if (!baseline || ![undefined, "--ballot", "--preferences"].includes(mode) ||
    files.length !== (mode === "--preferences" ? 3 : 0)) {
  console.error("usage: node scripts/src/harness-corpus-compare.mjs <review.json> <trusted-spki-base64-file> <baseline-sha256> [--ballot | --preferences <ballot.json> <signature> <reviewer-spki-base64-file>]");
  process.exitCode = 2;
} else {
  try {
    const reviewed = await readReviewedCorpus(manifest, key);
    const report = compare(reviewed, baseline);
    if (mode === "--preferences")
      report.preferences = await preferences(report, reviewed.publicKey, files);
    console.log(JSON.stringify(mode === "--ballot" ? blankBallot(report) : report));
  } catch {
    console.error("Comparison refused. Check signatures, matching runs, gates, weights and ballot.");
    process.exitCode = 1;
  }
}
