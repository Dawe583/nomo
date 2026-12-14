import assert from "node:assert/strict";
import { generateKeyPairSync, hash } from "node:crypto";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { keyProviderFromPkcs8 } from "../../packages/ledger/src/sign.ts";
import { jsonlStore } from "../../packages/ledger/src/store.ts";
import { rewardIngestionProvenance, rewardRecord } from "../../packages/workbench/src/harness-scores.ts";
import { freezeCorpus } from "./harness-corpus-freeze.mjs";
import { replayRewards } from "./harness-replay.mjs";

const signer = () => keyProviderFromPkcs8(
  generateKeyPairSync("ed25519").privateKey.export({ format: "der", type: "pkcs8" }),
);

test("freeze authenticates reviewed measurements, keeps splits disjoint and exports only metadata", async (t) => {
  const dir = await mkdtemp(join(tmpdir(), "nomo-corpus-test-"));
  t.after(() => rm(dir, { recursive: true, force: true }));
  const key = signer();
  const publicKey = await key.publicKey(await key.currentKeyId());
  const other = signer();
  const wrongKey = await other.publicKey(await other.currentKeyId());
  const store = jsonlStore(key, { dir });
  const runs = [];
  for (const [caseId, split] of [["alpha", "train"], ["beta", "held-out"], ["tampered", "train"]]) {
    const attribution = { caseId, variantId: `sha256:${"a".repeat(64)}`, run: 1 };
    const gateDigest = `sha256:${"b".repeat(64)}`;
    await store.append({
      workspace: caseId, harnessEval: attribution, tool: "harness.eval-gate",
      outcome: "exited", decision: "eval-gate:passed", passed: true, commandDigest: gateDigest,
      fixtureCanary: "never export this field",
    });
    const reward = rewardRecord({
      caseId, variantId: attribution.variantId, passed: true,
      baselineVariantId: null, changedAxis: null, guardrails: {},
      costUsd: "unmeasured", latencyMs: "unmeasured", approvalMs: "unmeasured",
      weights: { breach: 0, cost: 0, latency: 0 },
    });
    const receipt = await store.append({
      workspace: caseId, harnessEval: attribution, ...reward,
      ...(caseId === "tampered" ? { reward: 99 } : {}),
    });
    runs.push({ ledger: caseId, head: receipt.hash, attribution, split, gateDigest });
  }
  const entries = async (id) => Array.fromAsync(store.read(id));
  const manifest = { schema: "nomo.corpus-review.v1", runs: runs.slice(0, 2) };
  const corpus = await freezeCorpus(manifest, entries, publicKey);
  assert.deepEqual(corpus.runs.map(({ reward }) => reward), [1, 1]);
  assert.ok(!JSON.stringify(corpus).includes("fixtureCanary"));
  assert.equal((await freezeCorpus({ ...manifest, runs: [runs[1], runs[0]] }, entries, publicKey)).digest, corpus.digest);
  await assert.rejects(freezeCorpus(manifest, entries, wrongKey), /signed ledger head mismatch/);
  await assert.rejects(freezeCorpus({ ...manifest, runs: [runs[0], { ...runs[1], head: "f".repeat(64) }] }, entries, publicKey), /head mismatch/);
  await assert.rejects(freezeCorpus({ ...manifest, runs: [runs[1], runs[2]] }, entries, publicKey), /inconsistent evaluation/);
  const leaked = { ...runs[1], attribution: { ...runs[0].attribution, run: 2 } };
  await assert.rejects(freezeCorpus({ ...manifest, runs: [runs[0], leaked] }, entries, publicKey), /crosses dataset splits/);

  // A caller changing the input while the first read is pending must not
  // redirect the second read, change a split or alter the frozen identity.
  const changing = structuredClone(manifest);
  const seen = [];
  const pending = freezeCorpus(changing, async (id) => {
    seen.push(id);
    assert.notEqual(id, "unreviewed");
    return entries(id);
  }, publicKey);
  changing.runs[0].split = "held-out";
  changing.runs[1].ledger = "unreviewed";
  changing.runs[1].attribution.run++;
  assert.deepEqual(await pending, corpus);
  assert.deepEqual(seen, ["alpha", "beta"]);

  const supplied = Buffer.from(publicKey);
  const samePin = freezeCorpus(manifest, entries, supplied);
  supplied.fill(0);
  assert.deepEqual(await samePin, corpus);

  await t.test("a signed file import can replay but cannot replace the original held-out reward", async () => {
    // Keep the key, gate, attribution and score identical. Sign a separate
    // snapshot whose only new evidence is the reward's file provenance.
    const [train, held] = manifest.runs;
    const [gate, original] = await entries(held.ledger);
    const imported = jsonlStore(key, { dir: join(dir, "imported") });
    await imported.append(gate.body);
    const rewardIngestion = rewardIngestionProvenance({
      fileDigest: hash("sha256", JSON.stringify(rewardRecord(original.body)) + "\n"),
      index: 0, count: 1,
    });
    const receipt = await imported.append({ ...original.body, rewardIngestion });
    const snapshot = await Array.fromAsync(imported.read(held.ledger));
    assert.equal(snapshot[0].hash, gate.hash);
    const replay = replayRewards(snapshot.map((row) => JSON.stringify(row)).join("\n"));
    assert.equal(replay.matched, 1);

    const review = { ...manifest, runs: [train, { ...held, head: receipt.hash }] };
    const read = (id) => id === held.ledger ? snapshot : entries(id);
    await assert.rejects(freezeCorpus(review, read, publicKey), /inconsistent evaluation evidence/);
  });
});

test("refuse an invalid review in full before opening any selected ledger", async () => {
  const key = signer();
  const pin = await key.publicKey(await key.currentKeyId());
  const row = (caseId, split) => ({
    ledger: caseId, head: "a".repeat(64), split, gateDigest: `sha256:${"b".repeat(64)}`,
    attribution: { caseId, variantId: `sha256:${"c".repeat(64)}`, run: 1 },
  });
  const a = row("alpha", "train");
  const b = row("beta", "held-out");
  let reads = 0;
  const read = async () => { reads++; return []; };
  for (const runs of [
    [a, { ...b, ledger: "" }],
    [a, { ...b, head: "not-a-head" }],
    [a, { ...b, gateDigest: "not-a-digest" }],
    [a, { ...b, split: "unknown" }],
    [a, { ...b, attribution: { ...b.attribution, run: 0 } }],
    [a, { ...b, attribution: { ...b.attribution, variantId: "unknown" } }],
    [a, { ...b, split: "train" }],
    [{ ...a, split: "held-out" }, b],
    [a, b, a],
    [a, b, { ...a, split: "held-out", attribution: { ...a.attribution, run: 2 } }],
    [a, b, { ...row("gamma", "train"), extra: true }],
  ]) {
    await assert.rejects(freezeCorpus({ schema: "nomo.corpus-review.v1", runs }, read, pin));
  }
  assert.equal(reads, 0);
});
