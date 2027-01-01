import { constants } from "node:fs";
import { open } from "node:fs/promises";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { assertJsonEvidenceLexemes, canonicalJson, utf8Evidence } from "../../packages/ledger/src/canonical.ts";
import { canonicalDigest, sha256Hex } from "../../packages/ledger/src/sign.ts";
import { readLedgerEntries, verifyChain } from "../../packages/ledger/src/verify.ts";
import { publicKeyFromSpkiBase64 } from "../../packages/ledger/src/verify-key.ts";
import { evalCaseAttribution } from "../../packages/workbench/src/harness-eval-tools.ts";
import { REWARD_SCHEMA, rewardRecord } from "../../packages/workbench/src/harness-scores.ts";

const hash = /^[a-f0-9]{64}$/;
const digest = /^sha256:[a-f0-9]{64}$/;
const identity = ({ caseId, variantId, run }) => JSON.stringify([caseId, variantId, run]);
export const exact = (value, keys) =>
  value !== null && typeof value === "object" && !Array.isArray(value) &&
  Object.keys(value).length === keys.length && keys.every((key) => Object.hasOwn(value, key));

export async function freezeCorpus(manifest, readEntries, publicKey) {
  if (!(publicKey instanceof Uint8Array)) throw new Error("trusted public key required");
  return (await verifyPlan(reviewPlan(manifest), readEntries, publicKey)).corpus;
}

// Finish validation and detach every selection before the first ledger read.
// An invalid final row must not cause earlier snapshots to be opened.
function reviewPlan(manifest) {
  if (!exact(manifest, ["schema", "runs"]) || manifest.schema !== "nomo.corpus-review.v1" ||
      !Array.isArray(manifest.runs) || manifest.runs.length < 2 || manifest.runs.length > 100) {
    throw new Error("invalid corpus review manifest");
  }
  const splits = new Map();
  const runs = new Set();
  const plan = [];
  for (const selection of manifest.runs) {
    if (!exact(selection, ["ledger", "head", "attribution", "split", "gateDigest"]))
      throw new Error("invalid reviewed run");
    const { ledger, head, attribution, split, gateDigest } = selection;
    if (typeof ledger !== "string" || ledger.length === 0 ||
        typeof head !== "string" || !hash.test(head) ||
        typeof gateDigest !== "string" || !digest.test(gateDigest) ||
        !["train", "held-out"].includes(split)) throw new Error("invalid reviewed run");
    const selected = evalCaseAttribution(attribution);
    const key = identity(selected);
    if (!digest.test(selected.variantId) || runs.has(key)) throw new Error("invalid or duplicate run identity");
    if (splits.has(selected.caseId) && splits.get(selected.caseId) !== split)
      throw new Error("case crosses dataset splits");
    runs.add(key);
    splits.set(selected.caseId, split);
    plan.push({ ledger, head, split, gateDigest, selected, key });
  }
  if (new Set(splits.values()).size !== 2) throw new Error("train and held-out cases required");
  return plan;
}

// Keep the original measurements available for comparison without changing
// the frozen v1 projection or reading a ledger again after verification.
async function verifyRuns(plan, readEntries, publicKey, excludedCases) {
  const pin = new Uint8Array(publicKey);
  const rows = [];
  const measurements = new Map();
  for (const { ledger, head, split, gateDigest, selected, key } of plan) {
    const entries = await readEntries(ledger);
    const proof = await verifyChain(entries, { publicKey: pin });
    if (!proof.ok || proof.head !== head) throw new Error("reviewed signed ledger head mismatch");
    if (excludedCases && entries.some(({ body }) =>
      excludedCases.has(body?.harnessEval?.caseId) || excludedCases.has(body?.caseId)))
      throw new Error("training snapshot also contains a held-out case");
    const attributed = entries.filter(({ body }) =>
      body?.harnessEval !== undefined && identity(evalCaseAttribution(body.harnessEval)) === key);
    const gates = attributed.filter(({ body }) => body.tool === "harness.eval-gate" && body.outcome === "exited");
    const rewards = attributed.filter(({ body }) => body.schema === REWARD_SCHEMA);
    if (gates.length !== 1 || rewards.length !== 1) throw new Error("ambiguous or missing evaluation evidence");
    const [gate] = gates;
    const [record] = rewards;
    const reward = rewardRecord(record.body);
    if (gate.seq >= record.seq || gate.workspace !== record.workspace ||
        gate.body.commandDigest !== gateDigest ||
        gate.body.passed !== reward.passed ||
        gate.body.decision !== (reward.passed ? "eval-gate:passed" : "eval-gate:failed") ||
        reward.caseId !== selected.caseId || reward.variantId !== selected.variantId ||
        record.body.rewardIngestion !== undefined ||
        !Number.isFinite(reward.reward) || reward.reward !== record.body.reward) {
      throw new Error("inconsistent evaluation evidence");
    }
    measurements.set(record.hash, reward);
    rows.push({
      ...selected,
      split,
      passed: reward.passed,
      reward: reward.reward,
      ledgerHead: proof.head,
      gateDigest,
      gateReceipt: gate.hash,
      rewardReceipt: record.hash,
    });
  }
  rows.sort((a, b) => identity(a) < identity(b) ? -1 : 1);
  return { runs: rows, measurements };
}

// Only a full, two-split verification can produce a frozen corpus.
async function verifyPlan(plan, readEntries, publicKey) {
  const { runs, measurements } = await verifyRuns(plan, readEntries, publicKey);
  const corpus = { schema: "nomo.corpus.v1", runs };
  const frozen = { ...corpus, digest: `sha256:${await sha256Hex(canonicalJson(corpus))}` };
  return { corpus: frozen, measurements };
}

export async function readReviewBytes(path, limit = 1024 * 1024) {
  const file = await open(path, constants.O_RDONLY | constants.O_NONBLOCK);
  try {
    const info = await file.stat();
    if (!info.isFile() || info.size > limit) throw new Error("invalid review input");
    const bytes = Buffer.alloc(info.size + 1);
    const { bytesRead } = await file.read(bytes);
    if (bytesRead !== info.size) throw new Error("incomplete review input");
    return bytes.subarray(0, bytesRead);
  } finally {
    await file.close();
  }
}

export function parseReviewJson(bytes) {
  const text = utf8Evidence(bytes);
  assertJsonEvidenceLexemes(text);
  return JSON.parse(text);
}

export async function readReviewKey(path) {
  return publicKeyFromSpkiBase64(utf8Evidence(await readReviewBytes(path, 4096)).trim());
}

// Bind the reviewed identities, not their storage paths or the order in
// which they were listed. A declared head is not evidence until verified.
function choicePin(plan, publicKey, baseline, variantId) {
  const runs = plan.toSorted((a, b) => a.key < b.key ? -1 : 1)
    .map(({ selected, head, gateDigest, split }) => ({ ...selected, head, gateDigest, split }));
  const binding = {
    schema: "nomo.comparison-choice.v1", baseline, variantId,
    ledgerSpki: Buffer.from(publicKey).toString("base64"), runs,
  };
  return `sha256:${canonicalDigest(binding)}`;
}

// Comparison can check pair coverage without touching a key or ledger.
// Only detached metadata leaves this function. Verification uses the same
// private plan, never a second read of a possibly changed manifest.
export async function readReviewPlan(manifestPath) {
  const plan = reviewPlan(parseReviewJson(await readReviewBytes(manifestPath)));
  return {
    runs: plan.map(({ selected, split, gateDigest }) => ({ ...selected, split, gateDigest })),
    async verifyTrain(publicKeyPath, { baseline, candidate } = {}) {
      const train = plan.filter((row) => row.split === "train");
      const held = plan.filter((row) => row.split === "held-out");
      // Reject declared overlap without opening either snapshot. Do not
      // resolve real paths or otherwise probe held-out files.
      const heldPaths = new Set(held.map((row) => resolve(row.ledger)));
      const heldHeads = new Set(held.map((row) => row.head));
      if (heldPaths.has(resolve(publicKeyPath)) ||
          train.some(({ ledger, head }) => heldPaths.has(resolve(ledger)) || heldHeads.has(head)))
        throw new Error("use separate snapshots for train and held-out evidence");
      const excludedCases = new Set(held.map((row) => row.selected.caseId));
      const publicKey = await readReviewKey(publicKeyPath);
      const result = await verifyRuns(train, readLedgerEntries, publicKey, excludedCases);
      if (baseline !== undefined) {
        result.choicePins = {
          baseline: choicePin(plan, publicKey, baseline, baseline),
          candidate: choicePin(plan, publicKey, baseline, candidate),
        };
      }
      return result;
    },
    async verify(publicKeyPath, expected) {
      const { baseline, variantId, pin } = expected ?? {};
      const publicKey = await readReviewKey(publicKeyPath);
      if (expected !== undefined && pin !== choicePin(plan, publicKey, baseline, variantId))
        throw new Error("review choice does not match");
      return { ...await verifyPlan(plan, readLedgerEntries, publicKey), publicKey };
    },
  };
}

export async function readReviewedCorpus(manifestPath, publicKeyPath) {
  return (await readReviewPlan(manifestPath)).verify(publicKeyPath);
}

async function main([manifestPath, publicKeyPath, ...extra]) {
  if (!manifestPath || !publicKeyPath || extra.length)
    throw new Error("usage: node scripts/src/harness-corpus-freeze.mjs <review.json> <trusted-spki-base64-file>");
  const { corpus } = await readReviewedCorpus(manifestPath, publicKeyPath);
  console.log(JSON.stringify(corpus));
}

if (process.argv[1] && pathToFileURL(resolve(process.argv[1])).href === import.meta.url) {
  try {
    await main(process.argv.slice(2));
  } catch {
    console.error("Corpus refused. Check the reviewed manifest, pinned public key, ledger heads and evaluation evidence.");
    process.exitCode = 1;
  }
}
