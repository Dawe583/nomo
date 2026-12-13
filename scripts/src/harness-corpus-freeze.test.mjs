import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { generateKeyPairSync } from "node:crypto";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { keyProviderFromPkcs8 } from "../../packages/ledger/src/sign.ts";
import { jsonlStore } from "../../packages/ledger/src/store.ts";
import { rewardRecord } from "../../packages/workbench/src/harness-scores.ts";
import { freezeCorpus } from "./harness-corpus-freeze.mjs";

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
});

test("freeze distinguishes offline help, usage and refused evidence", async (t) => {
  const cwd = await mkdtemp(join(tmpdir(), "nomo-freeze-cli-"));
  t.after(() => rm(cwd, { recursive: true, force: true }));
  const cli = fileURLToPath(new URL("harness-corpus-freeze.mjs", import.meta.url));
  const run = (...args) => spawnSync(process.execPath, [cli, ...args], { cwd, encoding: "utf8" });
  for (const flag of ["-h", "--help"]) {
    const { status, stdout, stderr } = run(flag);
    assert.equal(status, 0);
    assert.equal(stderr, "");
    assert.match(stdout, /^usage: /);
    assert.match(stdout, /--variant.*sha256:.*64 lowercase hex/);
    assert.match(stdout, /harness-corpus-compare\.mjs/);
  }
  for (const args of [
    [], ["private-review"], ["private-review", "pin", "extra"],
    ["--help", "pin"], ["private-review", "--unknown"], ["", "pin"],
  ]) {
    const { status, stdout, stderr } = run(...args);
    assert.equal(status, 2);
    assert.equal(stdout, "");
    assert.match(stderr, /^usage: /);
    assert.match(stderr, /--help/);
    assert.doesNotMatch(stderr, /private-review|Corpus refused/);
  }
  await writeFile(join(cwd, "-private-review"), "private-malformed-input");
  const refused = run("./-private-review", "private-pin");
  assert.equal(refused.status, 1);
  assert.equal(refused.stdout, "");
  assert.match(refused.stderr, /^Corpus refused\./);
  assert.doesNotMatch(refused.stderr, /private-|usage:|node:internal/);
});
