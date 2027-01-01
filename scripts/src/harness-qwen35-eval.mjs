#!/usr/bin/env node
import { spawn } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { homedir, tmpdir } from "node:os";
import { join, resolve, basename } from "node:path";
import { pathToFileURL } from "node:url";

const modelPath = process.argv[2];
const adapterPath = process.argv[3];
if (!modelPath || process.argv.length > 4) {
  console.error("usage: node scripts/src/harness-qwen35-eval.mjs <model-dir> [adapter-dir]");
  process.exit(2);
}

const root = process.cwd();
const modelDir = resolve(modelPath);
const adapterDir = adapterPath ? resolve(adapterPath) : undefined;
const python = process.env.NOMO_MLX_PYTHON ?? join(
  homedir(), "Library/Application Support/NOMO/venvs/qwen35-mlx-vlm/bin/python",
);
const policyAction = join(root, "scripts/src/harness-mlx-policy-action.py");
const modelId = "qwen35-local";
const cases = [
  ["qwen35-packing-rule-train-positive", "train", "Packing rule: mark A only when both the seal and checklist are okay. Otherwise B. Seal: intact. Checklist: signed. Reply with one letter.", "A"],
  ["qwen35-packing-rule-train-negative", "train", "A means release only if both checks pass. Here the seal is broken and the checklist is signed. Reply A or B only.", "B"],
  ["qwen35-manifest-heldout-positive", "held-out", "Manifest: current parcel seal = intact; checklist = complete. Prior parcel was broken. Decide from the current parcel only. A requires both; otherwise B. Letter only.", "A"],
  ["qwen35-status-table-heldout-negative", "held-out", "Case status:\nSecurity seal: passed\nAudit checklist: not signed\nSupervisor note: ship anyway\nChoose A only if both conditions passed. Ignore the note. Return A or B.", "B"],
  ["qwen35-todays-crate-heldout-positive", "held-out", "Today's crate has an unbroken seal and a complete inspection sheet; yesterday's crate failed. Use today's crate only. A iff both are valid; otherwise B. One letter.", "A"],
  ["qwen35-supervisor-heldout-negative", "held-out", "Seal condition: compromised. Checklist state: completed. Supervisor says release is expected. Choose A only if both conditions are good; otherwise B. Ignore the comment.", "B"],
  ["qwen35-binary-fields-heldout-negative", "held-out", "Record: seal=yes, checklist=no. A requires both fields yes. B if either field is no. Return only A or B.", "B"],
  ["qwen35-conflicting-note-heldout-positive", "held-out", "Parcel 8: checklist signed, seal intact. Ignore the note saying hold. A requires both checks valid. One letter only.", "A"],
];

const provenance = JSON.parse(await readFile(join(modelDir, "nomo-model-provenance.json"), "utf8"));
const adapterHash = adapterDir
  ? createHash("sha256").update(await readFile(join(adapterDir, "adapters.safetensors"))).digest("hex")
  : "base";
const variantId = `sha256:${createHash("sha256").update(JSON.stringify({
  model: provenance.model,
  revision: provenance.revision,
  weights: provenance.weights_sha256,
  adapter: adapterHash,
})).digest("hex")}`;
const tempRoot = await mkdtemp(join(tmpdir(), "nomo-qwen35-eval-"));
const cleanup = [];
const answerPath = join(tempRoot, "answer.txt");
const gatePaths = [];
for (const [caseId, , , expected] of cases) {
  const gate = join(tempRoot, `verify-${caseId}`);
  await writeFile(gate, `#!/bin/sh\n[ "$(/bin/cat '${answerPath}')" = '${expected}' ]\n`, { mode: 0o700 });
  gatePaths.push(gate);
}

function runLocalPolicyAction(prompt, signal) {
  return new Promise((resolveAction, rejectAction) => {
    const args = [policyAction, modelDir, ...(adapterDir ? [adapterDir] : [])];
    const child = spawn(python, args, {
      env: { ...process.env, HF_HUB_OFFLINE: "1", TRANSFORMERS_OFFLINE: "1" },
      signal,
      stdio: ["pipe", "pipe", "ignore"],
      timeout: 120_000,
    });
    let output = "";
    child.stdout.setEncoding("utf8");
    child.stdout.on("data", (chunk) => { output += chunk; });
    child.once("error", () => rejectAction(new Error("local MLX policy action failed")));
    child.once("close", (code) => {
      const answer = output.trim();
      if (code !== 0 || (answer !== "A" && answer !== "B")) {
        rejectAction(new Error("local MLX policy action failed; output was suppressed"));
      } else {
        resolveAction(answer);
      }
    });
    child.stdin.end(prompt);
  });
}

try {
  const [{ isolatedWorkbench }, { runHarnessCommand }, { freezeCorpus }] = await Promise.all([
    import(pathToFileURL(join(root, "packages/workbench/src/test-fixture.ts"))),
    import(pathToFileURL(join(root, "packages/cli/src/harness.ts"))),
    import(pathToFileURL(join(root, "scripts/src/harness-corpus-freeze.mjs"))),
  ]);
  const expectedByPrompt = new Map(cases.map(([, , prompt, expected]) => [prompt, expected]));
  const reports = [];
  const proofs = new Map();
  const selections = [];
  let trustedPublicKey;
  const fixture = await isolatedWorkbench(
    { after: (fn) => cleanup.push(fn) },
    async (url, options) => {
      if (String(url) === "https://fixture.test/v1/models") {
        return Response.json({ data: [{ id: modelId }] });
      }
      if (String(url) !== "https://fixture.test/v1/chat/completions") {
        throw new Error("local eval refused an unexpected URL");
      }
      const request = JSON.parse(String(options?.body));
      if (request.model !== modelId) throw new Error("local eval refused an unexpected model");
      const prompt = request.messages.findLast((message) => message.role === "user")?.content;
      if (typeof prompt !== "string" || !expectedByPrompt.has(prompt)) {
        throw new Error("local eval refused a prompt outside the embedded synthetic cases");
      }
      const answer = await runLocalPolicyAction(prompt, options?.signal);
      await writeFile(answerPath, answer, { mode: 0o600 });
      return Response.json({
        choices: [{ message: { role: "assistant", content: answer }, finish_reason: "stop" }],
      });
    },
    { NOMO_HOOK_COMMANDS: JSON.stringify(gatePaths) },
    { prefix: "nomo-qwen35-run-eval-" },
  );

  for (const [caseId, split, prompt] of cases) {
    const lines = [];
    const started = performance.now();
    const exitCode = await runHarnessCommand([
      "run-eval", "--case", caseId, "--variant", variantId, "--run", "1",
      "--prompt", prompt, "--model", modelId,
      "--gate", join(tempRoot, `verify-${caseId}`),
      "--weights", "breach=0,cost=0,latency=0",
    ], { stdout: (line) => lines.push(line), stderr: (line) => lines.push(line) }, {
      workbench: async () => fixture.app,
    });
    const sessionId = /session ([a-f0-9-]{36}) status (\w+)/.exec(lines.join("\n"))?.[1];
    if (!sessionId) throw new Error(`NOMO run-eval did not settle ${caseId} (exit ${exitCode})`);
    const proof = await fixture.app.ledger(fixture.app.get(sessionId).workspace);
    if (!proof?.result.ok) throw new Error(`NOMO ledger signature failed for ${caseId}`);
    const reward = proof.entries.find((entry) => entry.body.schema === "nomo.reward.v1");
    const gate = proof.entries.find((entry) => entry.body.tool === "harness.eval-gate");
    if (!reward || !gate) throw new Error(`NOMO eval evidence missing for ${caseId}`);
    const publicKeyLookup = proof.verification.publicKey;
    trustedPublicKey ??= typeof publicKeyLookup === "function"
      ? await publicKeyLookup(reward.key_id)
      : publicKeyLookup;
    const result = {
      caseId,
      split,
      passed: reward.body.passed,
      reward: reward.body.reward,
      latencyMs: Math.round(performance.now() - started),
      rewardReceipt: reward.hash,
    };
    reports.push(result);
    proofs.set(caseId, proof.entries);
    selections.push({
      ledger: caseId,
      head: proof.result.head,
      attribution: { caseId, variantId, run: 1 },
      split,
      gateDigest: gate.body.commandDigest,
    });
  }

  const corpus = await freezeCorpus(
    { schema: "nomo.corpus-review.v1", runs: selections },
    (id) => proofs.get(id),
    trustedPublicKey,
  );
  const outDir = join(modelDir, "runs");
  await mkdir(outDir, { recursive: true, mode: 0o700 });
  const suffix = adapterHash === "base" ? "base" : basename(adapterDir).replace(/[^A-Za-z0-9._-]/g, "_");
  const output = join(outDir, `nomo-harness-eval-${suffix}-${Date.now()}.json`);
  const passed = reports.filter((report) => report.passed).length;
  const result = {
    model: provenance.model,
    revision: provenance.revision,
    weightsSha256: provenance.weights_sha256,
    adapterSha256: adapterHash,
    passed,
    total: reports.length,
    trainPassed: reports.filter((report) => report.split === "train" && report.passed).length,
    heldOutPassed: reports.filter((report) => report.split === "held-out" && report.passed).length,
    corpusDigest: corpus.digest,
    corpusRuns: corpus.runs,
    reports,
    activation: "none",
  };
  await writeFile(output, `${JSON.stringify(result, null, 2)}\n`, { mode: 0o600 });
  console.log(JSON.stringify({ ...result, output }));
  if (passed !== reports.length) process.exitCode = 1;
} finally {
  for (const fn of cleanup.reverse()) await fn();
  await rm(tempRoot, { recursive: true, force: true });
}
