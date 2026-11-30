import { readFile } from "node:fs/promises";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { canonicalJson } from "../../packages/ledger/src/canonical.ts";
import { sha256Hex } from "../../packages/ledger/src/sign.ts";
import { readLedgerEntries, verifyChain } from "../../packages/ledger/src/verify.ts";
import { publicKeyFromSpkiBase64 } from "../../packages/ledger/src/verify-key.ts";
import { evalCaseAttribution } from "../../packages/workbench/src/harness-eval-tools.ts";
import { REWARD_SCHEMA, rewardRecord } from "../../packages/workbench/src/harness-scores.ts";

const hash = /^[a-f0-9]{64}$/;
const digest = /^sha256:[a-f0-9]{64}$/;
const identity = ({ caseId, variantId, run }) => JSON.stringify([caseId, variantId, run]);
const exact = (value, keys) =>
  value !== null && typeof value === "object" && !Array.isArray(value) &&
  Object.keys(value).length === keys.length && keys.every((key) => Object.hasOwn(value, key));

export async function freezeCorpus(manifest, readEntries, publicKey) {
  if (!(publicKey instanceof Uint8Array)) throw new Error("trusted public key required");
  if (!exact(manifest, ["schema", "runs"]) || manifest.schema !== "nomo.corpus-review.v1" ||
      !Array.isArray(manifest.runs) || manifest.runs.length < 2 || manifest.runs.length > 100) {
    throw new Error("invalid corpus review manifest");
  }
  const splits = new Map();
  const runs = new Set();
  const rows = [];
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
  return { ...corpus, digest: `sha256:${await sha256Hex(canonicalJson(corpus))}` };
}

async function main([manifestPath, publicKeyPath, ...extra]) {
  if (!manifestPath || !publicKeyPath || extra.length)
    throw new Error("usage: node scripts/src/harness-corpus-freeze.mjs <review.json> <trusted-spki-base64-file>");
  const manifest = JSON.parse(await readFile(manifestPath, "utf8"));
  const publicKey = publicKeyFromSpkiBase64((await readFile(publicKeyPath, "utf8")).trim());
  const corpus = await freezeCorpus(manifest, readLedgerEntries, publicKey);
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
