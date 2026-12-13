import { constants } from "node:fs";
import { open } from "node:fs/promises";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { assertJsonEvidenceLexemes, canonicalJson, utf8Evidence } from "../../packages/ledger/src/canonical.ts";
import { sha256Hex } from "../../packages/ledger/src/sign.ts";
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
  return (await verifyCorpus(manifest, readEntries, publicKey)).corpus;
}

// Keep the original measurements available for comparison without changing
// the frozen v1 projection or reading a ledger again after verification.
async function verifyCorpus(manifest, readEntries, publicKey) {
  if (!(publicKey instanceof Uint8Array)) throw new Error("trusted public key required");
  if (!exact(manifest, ["schema", "runs"]) || manifest.schema !== "nomo.corpus-review.v1" ||
      !Array.isArray(manifest.runs) || manifest.runs.length < 2 || manifest.runs.length > 100) {
    throw new Error("invalid corpus review manifest");
  }
  const splits = new Map();
  const runs = new Set();
  const rows = [];
  const measurements = new Map();
  for (const selection of manifest.runs) {
    if (!exact(selection, ["ledger", "head", "attribution", "split", "gateDigest"]) ||
        typeof selection.ledger !== "string" || selection.ledger.length === 0 ||
        typeof selection.head !== "string" || !hash.test(selection.head) ||
        typeof selection.gateDigest !== "string" || !digest.test(selection.gateDigest) ||
        !["train", "held-out"].includes(selection.split)) throw new Error("invalid reviewed run");
    const selected = evalCaseAttribution(selection.attribution);
    const key = identity(selected);
    if (!digest.test(selected.variantId) || runs.has(key)) throw new Error("invalid or duplicate run identity");
    if (splits.has(selected.caseId) && splits.get(selected.caseId) !== selection.split)
      throw new Error("case crosses dataset splits");
    runs.add(key);
    splits.set(selected.caseId, selection.split);
    const entries = await readEntries(selection.ledger);
    const proof = await verifyChain(entries, { publicKey });
    if (!proof.ok || proof.head !== selection.head) throw new Error("reviewed signed ledger head mismatch");
    const attributed = entries.filter(({ body }) =>
      body?.harnessEval !== undefined && identity(evalCaseAttribution(body.harnessEval)) === key);
    const gates = attributed.filter(({ body }) => body.tool === "harness.eval-gate" && body.outcome === "exited");
    const rewards = attributed.filter(({ body }) => body.schema === REWARD_SCHEMA);
    if (gates.length !== 1 || rewards.length !== 1) throw new Error("ambiguous or missing evaluation evidence");
    const [gate] = gates;
    const [record] = rewards;
    const reward = rewardRecord(record.body);
    if (gate.seq >= record.seq || gate.workspace !== record.workspace ||
        gate.body.commandDigest !== selection.gateDigest ||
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
      split: selection.split,
      passed: reward.passed,
      reward: reward.reward,
      ledgerHead: proof.head,
      gateDigest: selection.gateDigest,
      gateReceipt: gate.hash,
      rewardReceipt: record.hash,
    });
  }
  if (new Set(splits.values()).size !== 2) throw new Error("train and held-out cases required");
  rows.sort((a, b) => identity(a) < identity(b) ? -1 : 1);
  const corpus = { schema: "nomo.corpus.v1", runs: rows };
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

export async function readReviewedCorpus(manifestPath, publicKeyPath) {
  const manifest = parseReviewJson(await readReviewBytes(manifestPath));
  const publicKey = await readReviewKey(publicKeyPath);
  return { ...await verifyCorpus(manifest, readLedgerEntries, publicKey), publicKey };
}

async function main(args) {
  const usage = "usage: node scripts/src/harness-corpus-freeze.mjs <review.json> <pinned.spki>";
  if (args.length === 1 && ["-h", "--help"].includes(args[0])) {
    console.log([
      usage,
      "",
      "Verify approved ledger snapshots offline. Keep the output private.",
      "Use an independently pinned base64 Ed25519 public key (SPKI).",
      "Include both train and held-out cases in the review.",
      "For run-eval, use --variant sha256: followed by 64 lowercase hex digits.",
      "Short labels cannot be frozen. Pair an allowlisted --gate with --weights.",
      "For two variants, give scripts/src/harness-corpus-compare.mjs the original",
      "review, key and baseline digest, not the frozen JSON.",
      "For names starting with a dash, use a path such as ./-review.json.",
    ].join("\n"));
    return;
  }
  if (args.length !== 2 || args.some((arg) => !arg || arg.startsWith("-"))) {
    console.error(usage + "\nUse --help for the review requirements.");
    process.exitCode = 2;
    return;
  }
  const { corpus } = await readReviewedCorpus(args[0], args[1]);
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
