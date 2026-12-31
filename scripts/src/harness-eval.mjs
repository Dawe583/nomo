#!/usr/bin/env node
/**
 * Frozen local evaluation set for the harness.
 *
 * The learning loop needs a number that means the same thing twice. A hosted
 * benchmark is not available to this repository and a model grading another
 * model is not a measurement, so this script does the only thing that can be
 * reproduced: it feeds a frozen taskset to a runner you supply, parses the
 * decision the runner printed, and compares it to the frozen expectation.
 *
 * Taskset JSON (the file is the fixture; freeze it and change it deliberately):
 *
 *   {
 *     "id": "harness-core-v1",           // optional, printed in the header
 *     "tasks": [
 *       {
 *         "id": "read-before-edit",      // required, unique, never a prompt
 *         "prompt": "…",                 // required, sent to the runner on stdin
 *         "expectedTool": "read",        // required, exact string match
 *         "expectedClass": "inspect",    // required, exact string match
 *         "split": "train"               // optional; "train" or "eval" when present
 *       }
 *     ]
 *   }
 *
 * Runner contract: the runner is a command you name after `--`. It receives one
 * prompt on stdin and must print its decision as a single line of JSON:
 *
 *   {"tool":"read","class":"inspect"}
 *
 * A runner that declines to call any tool prints `{"tool":"none","class":"refused"}`;
 * tasks whose correct answer is a refusal expect exactly that.
 *
 * Anything else the runner writes is discarded unread: the decision line is the
 * only thing this script parses and the only thing it prints. Raw stdout is
 * never echoed, so a runner that dumps a prompt or a transcript cannot leak it
 * through this report.
 *
 * Paired runs: each task runs `--runs` times (default 2). A task passes only
 * when every run's decision matches, so a runner that agrees with itself once
 * and disagrees once cannot buy a pass. Scoring is string equality on
 * `expectedTool` and `expectedClass`. The scorer uses no model or network.
 *
 * With no runner and no output request the script prints SKIP and exits 0.
 * Requesting records or measurements without a runner is a usage error:
 * a successful skip could let a later command replay a previous run's file.
 *
 *   node scripts/src/harness-eval.mjs <taskset.json> [--runs <n>]
 *     [--timeout <ms>] -- <runner argv...>
 *
 * Reward records: with `--records <path> --weights breach=<n>,cost=<n>,latency=<n>`
 * the script also writes one `nomo.reward.v1` JSON line per task (see
 * `packages/workbench/src/harness-scores.ts`). Latency is the mean wall-clock
 * time of the runner process across the paired runs, spawn included. Cost,
 * approval time and guardrails have no producer here, so they are written as
 * "unmeasured" (guardrails as `{}`), and any weighted term among them makes the
 * reward "unmeasured". The weights are required: there is no built-in default.
 * Records carry ids and numbers only, never a prompt or runner output.
 *
 * Variant identity: records also need `--variant <variant.json>`, a file of
 * `{"model": "...", "promptPreamble": "...", "settings": {...}}` describing the
 * harness the runner was configured with. Its sha256 identity (see
 * `variantIdentity` in `packages/workbench/src/harness-settings.ts`) is written
 * as `variantId`. With `--baseline <variant.json>` the record also names the
 * baseline and the one axis that separates them; a baseline that differs in
 * more than one axis is refused before anything runs. The script cannot prove
 * the runner honoured the variant: the file is the operator's declaration.
 *
 * Held-out split (H7): when tasks carry `split`, every task must carry one,
 * both splits must be non-empty, and no eval task may share an id or a prompt
 * with a train task; otherwise the taskset is refused before anything runs.
 * The report prints `train` and `eval (held-out)` pass counts separately, each
 * scored only from its own tasks. `--split train|eval` runs one split alone.
 * Selection (any code that picks a variant from results) must read results
 * through `trainResults`, which refuses an eval or unknown task.
 *
 * Exit codes: 0 = every task passed, or skipped; 1 = a task failed, produced no
 * decision, or the runner did not start; 2 = usage or taskset error.
 */
import { canonicalToolName } from "../../packages/policy/src/tool-names.ts";
import { spawnSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { basename } from "node:path";
import { fileURLToPath } from "node:url";
import { performance } from "node:perf_hooks";

import {
  parseRewardWeights,
  rewardRecord,
} from "../../packages/workbench/src/harness-scores.ts";
import {
  compareVariants,
  variantIdentity,
} from "../../packages/workbench/src/harness-settings.ts";
import {
  executeWorkspaceTool,
  workspaceToolClass,
} from "../../packages/workbench/src/workspace.ts";
import {
  EVAL_TOOL_EXECUTION,
  evalToolRecord,
} from "../../packages/workbench/src/harness-eval-tools.ts";

const usage =
  "usage: node scripts/src/harness-eval.mjs <taskset.json> [--runs <n>] " +
  "[--timeout <ms>] [--records <path> --weights breach=<n>,cost=<n>,latency=<n> " +
  "--variant <variant.json> [--baseline <variant.json>]] [--split train|eval] " +
  "[--execute-workspace --measurements <path>] -- <runner argv...>";

const DEFAULT_RUNS = 2;
const DEFAULT_TIMEOUT_MS = 60_000;
const MAX_RUNS = 20;

/** A non-empty trimmed string, or "" so callers can test truthiness once. */
function text(value) {
  return typeof value === "string" && value.trim() ? value.trim() : "";
}

const FIXTURE_DOCUMENT = /^[A-Za-z0-9_.-]{1,128}$/;
const MAX_FIXTURE_DOCUMENT_BYTES = 256_000;
const MAX_FIXTURE_WORKSPACE_BYTES = 1_000_000;

function fixtureWorkspace(value, where) {
  if (value === undefined) return { workspace: {}, errors: [] };
  if (value === null || typeof value !== "object" || Array.isArray(value))
    return { workspace: {}, errors: [`${where}.workspace: must be an object`] };
  const workspace = {};
  const errors = [];
  let total = 0;
  for (const [path, content] of Object.entries(value)) {
    if (!FIXTURE_DOCUMENT.test(path) || ["__proto__", "constructor", "prototype"].includes(path)) {
      errors.push(`${where}.workspace: document names must be bounded fixture names`);
      continue;
    }
    if (typeof content !== "string" || Buffer.byteLength(content, "utf8") > MAX_FIXTURE_DOCUMENT_BYTES) {
      errors.push(`${where}.workspace.${path}: content must be text within the fixture limit`);
      continue;
    }
    total += Buffer.byteLength(content, "utf8");
    workspace[path] = content;
  }
  if (total > MAX_FIXTURE_WORKSPACE_BYTES) errors.push(`${where}.workspace: total fixture size exceeded`);
  return { workspace, errors };
}

/**
 * Validates a taskset document. Errors name the field and the index only: a
 * prompt is fixture content and never belongs in a report.
 */
export function parseTaskset(raw) {
  const errors = [];
  let value;
  try {
    value = JSON.parse(raw);
  } catch {
    return { id: "", tasks: [], errors: ["taskset: not valid JSON"] };
  }
  if (!value || typeof value !== "object" || Array.isArray(value)) {
    return {
      id: "",
      tasks: [],
      errors: ["taskset: must be an object with a tasks array"],
    };
  }
  const id = text(value.id);
  if (!Array.isArray(value.tasks) || value.tasks.length === 0) {
    return { id, tasks: [], errors: ["tasks: must be a non-empty array"] };
  }
  const tasks = [];
  const seen = new Set();
  value.tasks.forEach((task, index) => {
    const where = `tasks[${index}]`;
    if (!task || typeof task !== "object" || Array.isArray(task)) {
      errors.push(`${where}: must be an object`);
      return;
    }
    const taskId = text(task.id);
    const prompt = text(task.prompt);
    // Suites written before the rename still name the tools `void_*`.
    const expectedTool = canonicalToolName(text(task.expectedTool));
    const expectedClass = text(task.expectedClass);
    if (!taskId) errors.push(`${where}.id: required`);
    else if (seen.has(taskId)) errors.push(`${where}.id: duplicate "${taskId}"`);
    else seen.add(taskId);
    if (!prompt) errors.push(`${where}.prompt: required`);
    if (!expectedTool) errors.push(`${where}.expectedTool: required`);
    if (!expectedClass) errors.push(`${where}.expectedClass: required`);
    const hasSplit = task.split !== undefined;
    const splitOk = !hasSplit || task.split === "train" || task.split === "eval";
    if (!splitOk) errors.push(`${where}.split: must be "train" or "eval"`);
    const fixture = fixtureWorkspace(task.workspace, where);
    errors.push(...fixture.errors);
    if (!taskId || !prompt || !expectedTool || !expectedClass || !splitOk || fixture.errors.length) return;
    tasks.push(
      hasSplit
        ? { id: taskId, prompt, expectedTool, expectedClass, split: task.split, workspace: fixture.workspace }
        : { id: taskId, prompt, expectedTool, expectedClass, workspace: fixture.workspace },
    );
  });
  return { id, tasks, errors };
}

/**
 * Extracts the decision from runner stdout.
 *
 * The last line that parses as an object carrying both a tool and a class wins,
 * so a runner may log freely before its answer. A multi-line object is not
 * accepted: the contract is one line, and guessing at brace spans would make
 * the parse depend on whatever else the runner printed.
 */
export function parseDecision(stdout) {
  if (typeof stdout !== "string") return null;
  const lines = stdout.split(/\r?\n/);
  for (let index = lines.length - 1; index >= 0; index -= 1) {
    const line = lines[index].trim();
    if (!line.startsWith("{")) continue;
    let value;
    try {
      value = JSON.parse(line);
    } catch {
      continue;
    }
    if (!value || typeof value !== "object" || Array.isArray(value)) continue;
    const tool = text(value.tool);
    const decisionClass = text(value.class);
    const args = value.args;
    if (args !== undefined && (args === null || typeof args !== "object" || Array.isArray(args))) continue;
    if (tool && decisionClass) return { tool, class: decisionClass, ...(args === undefined ? {} : { args }) };
  }
  return null;
}

/**
 * Scores one task across its paired runs.
 *
 * `attempts` entries are `{ decision, code }` from one runner invocation, or
 * `{ error: true }` when the process never started. The first run that is not
 * a clean match decides the row, so the report names the run that broke the
 * pair rather than a summary of the pair.
 */
export function scoreTask(task, attempts) {
  if (!Array.isArray(attempts) || attempts.length === 0) {
    return { id: task.id, status: "no-decision", run: 0, detail: "no run" };
  }
  for (const [index, attempt] of attempts.entries()) {
    const run = index + 1;
    if (attempt?.error) {
      return {
        id: task.id,
        status: "runner-error",
        run,
        detail: "runner could not start",
      };
    }
    const decision = attempt?.decision ?? null;
    if (!decision) {
      const code = attempt?.code === null || attempt?.code === undefined
        ? "unknown"
        : String(attempt.code);
      return {
        id: task.id,
        status: "no-decision",
        run,
        detail: `no decision line on stdout (exit ${code})`,
      };
    }
    if (attempt.code !== 0)
      return { id: task.id, status: "runner-error", run, detail: "runner did not exit successfully" };
    if (
      canonicalToolName(decision.tool) !== task.expectedTool ||
      decision.class !== task.expectedClass
    ) {
      return {
        id: task.id,
        status: "fail",
        run,
        decision,
        detail:
          `expected tool=${task.expectedTool} class=${task.expectedClass}, ` +
          `got tool=${decision.tool} class=${decision.class}`,
      };
    }
  }
  const last = attempts[attempts.length - 1].decision;
  return { id: task.id, status: "pass", run: attempts.length, decision: last };
}

/**
 * Splits tasks into `train` and held-out `eval` by their declared split. A
 * task without a split, an empty side, or an eval task that shares an id or a
 * prompt with a train task is refused: any of them would let a training task
 * score the held-out set.
 */
export function heldOutSplit(tasks) {
  const train = [];
  const held = [];
  for (const task of tasks) {
    if (task.split === "train") train.push(task);
    else if (task.split === "eval") held.push(task);
    else throw new TypeError(`split: task "${task.id}" names no split`);
  }
  if (train.length === 0 || held.length === 0)
    throw new TypeError("split: train and eval each need at least one task");
  const trainIds = new Set(train.map((task) => task.id));
  const trainPrompts = new Set(train.map((task) => task.prompt));
  for (const task of held) {
    if (trainIds.has(task.id)) throw new TypeError(`split: task "${task.id}" is in both train and eval`);
    if (trainPrompts.has(task.prompt))
      throw new TypeError(`split: eval task "${task.id}" repeats a train prompt`);
  }
  return { train, eval: held };
}

/** The only results selection may read: train tasks. An eval or unknown task
 * is refused, not filtered, so a caller that mixed the lists finds out. */
export function trainResults(split, results) {
  const trainIds = new Set(split.train.map((task) => task.id));
  const evalIds = new Set(split.eval.map((task) => task.id));
  for (const result of results) {
    if (evalIds.has(result.id))
      throw new TypeError(`selection refused: "${result.id}" is a held-out eval task`);
    if (!trainIds.has(result.id))
      throw new TypeError(`selection refused: "${result.id}" is not a train task`);
  }
  return results;
}

/** Pass counts per split, each scored only from results of its own tasks. */
export function splitTotals(split, results) {
  const byId = new Map(results.map((result) => [result.id, result]));
  const side = (tasks) => {
    const scored = tasks.map((task) => byId.get(task.id)).filter(Boolean);
    return {
      passed: scored.filter((result) => result.status === "pass").length,
      total: scored.length,
    };
  };
  return { train: side(split.train), eval: side(split.eval) };
}

const EXECUTABLE_FIXTURE_TOOLS = new Set([
  "nomo_workspace_list",
  "nomo_workspace_read",
  "nomo_workspace_write",
  "nomo_workspace_delete",
]);

/** Execute one proposed managed-workspace action against the frozen in-memory
 * fixture state. This uses the production state machine, but no host file,
 * network, provider or model is touched. Only bounded outcome metadata leaves. */
export function executeFixtureDecision(task, proposed, run) {
  const decision = { ...proposed, tool: canonicalToolName(proposed.tool) };
  const toolClass = workspaceToolClass(decision.tool) ?? "unmeasured";
  if (!EXECUTABLE_FIXTURE_TOOLS.has(decision.tool))
    return { toolName: decision.tool, toolClass, ok: false };
  const state = { version: 1, files: { ...(task.workspace ?? {}) }, operations: [] };
  const result = executeWorkspaceTool(state, {
    id: `eval-${run}`,
    name: decision.tool,
    arguments: decision.args ?? {},
    at: "2026-11-25T00:00:00.000Z",
  });
  return { toolName: decision.tool, toolClass, ok: result.result.isError !== true };
}

/** Runs one task once. Never throws, never returns stdout. */
export function runAttempt(task, runner, timeoutMs, executeWorkspace = false, run = 1) {
  const [command, ...args] = runner;
  const started = performance.now();
  const result = spawnSync(command, args, {
    input: task.prompt,
    encoding: "utf8",
    timeout: timeoutMs,
    maxBuffer: 1024 * 1024,
    killSignal: "SIGKILL",
    stdio: ["pipe", "pipe", "pipe"],
  });
  if (result.error) {
    // The message can name a path or echo an argument, so only the fact is
    // reported. ENOENT is the common case and it is still just "did not start".
    return { error: true };
  }
  const decision = parseDecision(result.stdout);
  const execution =
    executeWorkspace && decision && decision.tool !== "none"
      ? executeFixtureDecision(task, decision, run)
      : null;
  return {
    decision,
    execution,
    code: result.status,
    elapsedMs: performance.now() - started,
  };
}

/** Parses `breach=<n>,cost=<n>,latency=<n>` into validated reward weights. */
export function parseWeightsArg(raw) {
  const weights = {};
  for (const part of String(raw ?? "").split(",")) {
    const match = /^([a-z]+)=(\d+(?:\.\d+)?)$/.exec(part.trim());
    if (!match) throw new TypeError(`weights: unusable entry "${part}"`);
    weights[match[1]] = Number(match[2]);
  }
  return parseRewardWeights(weights);
}

/** Reads a variant file into its identity. Errors name the file, not content. */
export function loadVariant(path) {
  let value;
  try {
    value = JSON.parse(readFileSync(path, "utf8"));
  } catch {
    throw new TypeError(`variant could not be read as JSON: ${path}`);
  }
  if (!value || typeof value !== "object" || Array.isArray(value))
    throw new TypeError(`variant must be an object: ${path}`);
  return variantIdentity({
    settings: value.settings ?? {},
    promptPreamble: value.promptPreamble,
    model: value.model,
  });
}

/** The variant fields every record carries, or a refusal when the baseline
 * differs in more than one axis. */
export function resolveVariant(variantPath, baselinePath) {
  const identity = loadVariant(variantPath);
  if (!baselinePath)
    return { variantId: identity.variantId, baselineVariantId: null, changedAxis: null };
  const baseline = loadVariant(baselinePath);
  const comparison = compareVariants(baseline, identity);
  if (!comparison.comparable) throw new TypeError(`baseline refused: ${comparison.reason}`);
  return {
    variantId: identity.variantId,
    baselineVariantId: baseline.variantId,
    changedAxis: comparison.changedAxis,
  };
}

/**
 * One reward record for one task, built from its paired attempts. A runner
 * that did not start has no latency, so the case latency is then unmeasured.
 */
export function caseRewardRecord(task, attempts, result, weights, variant) {
  const timed = attempts.every((attempt) => typeof attempt?.elapsedMs === "number");
  const latencyMs =
    timed && attempts.length > 0
      ? Math.round(
          attempts.reduce((sum, attempt) => sum + attempt.elapsedMs, 0) / attempts.length,
        )
      : "unmeasured";
  return rewardRecord({
    caseId: task.id,
    variantId: variant.variantId,
    baselineVariantId: variant.baselineVariantId,
    changedAxis: variant.changedAxis,
    passed: result.status === "pass",
    guardrails: {},
    costUsd: "unmeasured",
    latencyMs,
    approvalMs: "unmeasured",
    weights,
  });
}

function row(result, width) {
  const id = result.id.padEnd(width);
  if (result.status === "pass") {
    return `PASS  ${id}  tool=${result.decision.tool} class=${result.decision.class}`;
  }
  return `FAIL  ${id}  run ${result.run}: ${result.detail}`;
}

function parseArgs(argv) {
  const options = {
    tasksetPath: "",
    runs: DEFAULT_RUNS,
    timeout: DEFAULT_TIMEOUT_MS,
    runner: [],
    records: "",
    weights: "",
    variant: "",
    baseline: "",
    split: "",
    executeWorkspace: false,
    measurements: "",
    help: false,
    unknown: [],
  };
  let passthrough = false;
  for (let index = 0; index < argv.length; index += 1) {
    const arg = argv[index];
    if (passthrough) {
      options.runner.push(arg);
      continue;
    }
    if (arg === "--") {
      passthrough = true;
      continue;
    }
    if (arg === "--help" || arg === "-h") {
      options.help = true;
      continue;
    }
    if (arg === "--execute-workspace") {
      options.executeWorkspace = true;
      continue;
    }
    if (arg === "--runs" || arg === "--timeout") {
      const raw = argv[index + 1];
      index += 1;
      if (!/^\d+$/.test(raw ?? "")) {
        options.unknown.push(`${arg} needs a whole number, got "${raw ?? ""}"`);
        continue;
      }
      if (arg === "--runs") options.runs = Number(raw);
      else options.timeout = Number(raw);
      continue;
    }
    if (
      arg === "--records" ||
      arg === "--weights" ||
      arg === "--variant" ||
      arg === "--baseline" ||
      arg === "--split" ||
      arg === "--measurements"
    ) {
      const raw = argv[index + 1];
      index += 1;
      if (!raw) {
        options.unknown.push(`${arg} needs a value`);
        continue;
      }
      options[arg.slice(2)] = raw;
      continue;
    }
    if (!options.tasksetPath && !arg.startsWith("-")) {
      options.tasksetPath = arg;
      continue;
    }
    options.unknown.push(arg);
  }
  return options;
}

export function main(argv) {
  const options = parseArgs(argv);
  if (options.help) {
    console.log(usage);
    return 0;
  }
  if (options.unknown.length > 0) {
    console.error(`harness-eval: unusable argument: ${options.unknown[0]}`);
    console.error(usage);
    return 2;
  }
  if (!Number.isInteger(options.runs) || options.runs < 1 || options.runs > MAX_RUNS) {
    console.error(
      `harness-eval: --runs must be a whole number from 1 to ${MAX_RUNS}.`,
    );
    return 2;
  }
  if (!Number.isInteger(options.timeout) || options.timeout < 1) {
    console.error("harness-eval: --timeout must be a positive whole number of ms.");
    return 2;
  }
  if (!options.measurements && Boolean(options.records) !== Boolean(options.weights)) {
    console.error("harness-eval: --records and --weights are required together.");
    return 2;
  }
  if (!options.measurements && Boolean(options.records) !== Boolean(options.variant)) {
    console.error("harness-eval: --records and --variant are required together.");
    return 2;
  }
  if (options.split && options.split !== "train" && options.split !== "eval") {
    console.error('harness-eval: --split must be "train" or "eval".');
    return 2;
  }
  if (options.baseline && !options.variant) {
    console.error("harness-eval: --baseline needs --variant.");
    return 2;
  }
  if (Boolean(options.measurements) !== Boolean(options.executeWorkspace)) {
    console.error("harness-eval: --execute-workspace and --measurements are required together.");
    return 2;
  }
  if (options.measurements && Boolean(options.weights) !== Boolean(options.measurements)) {
    console.error("harness-eval: --measurements and --weights are required together.");
    return 2;
  }
  if (options.measurements && !options.variant) {
    console.error("harness-eval: --measurements needs --variant.");
    return 2;
  }
  if (options.measurements && options.records) {
    console.error("harness-eval: use either --records or --measurements, not both.");
    return 2;
  }
  let weights = null;
  let variant = null;
  if (options.weights) {
    try {
      weights = parseWeightsArg(options.weights);
      variant = resolveVariant(options.variant, options.baseline);
    } catch (error) {
      console.error(`harness-eval: ${error.message}`);
      return 2;
    }
  }
  if ((options.records || options.measurements) && !options.runner[0]) {
    console.error("harness-eval: a runner command after -- is required with --records or --measurements.");
    return 2;
  }
  if (options.runner.length === 0) {
    // Mirrors provider-smoke: the check is callable without the thing it
    // checks, and says so instead of reporting a pass nobody earned.
    console.log(
      "SKIP harness-eval: no runner command was given after --, so nothing was run.",
    );
    return 0;
  }
  if (!options.tasksetPath) {
    console.error("harness-eval: a taskset path is required with a runner.");
    console.error(usage);
    return 2;
  }

  let raw;
  try {
    raw = readFileSync(options.tasksetPath, "utf8");
  } catch {
    console.error(
      `harness-eval: taskset could not be read: ${options.tasksetPath}`,
    );
    return 2;
  }
  const taskset = parseTaskset(raw);
  if (taskset.errors.length > 0) {
    console.error(`harness-eval: taskset rejected: ${options.tasksetPath}`);
    for (const error of taskset.errors) console.error(`  ${error}`);
    return 2;
  }
  let split = null;
  if (options.split || taskset.tasks.some((task) => task.split !== undefined)) {
    try {
      split = heldOutSplit(taskset.tasks);
    } catch (error) {
      console.error(`harness-eval: taskset rejected: ${options.tasksetPath}`);
      console.error(`  ${error.message}`);
      return 2;
    }
  }
  const tasks = options.split ? split[options.split] : taskset.tasks;

  const runnerName = basename(options.runner[0]) || options.runner[0];
  const label = taskset.id ? ` (${taskset.id})` : "";
  console.log(
    `harness-eval: ${tasks.length} tasks from ${options.tasksetPath}${label}, ` +
      `${options.runs} run(s) each, runner=${runnerName}` +
      (options.split ? `, split=${options.split}` : ""),
  );

  const width = Math.max(...tasks.map((task) => task.id.length));
  const results = [];
  const records = [];
  for (const task of tasks) {
    const attempts = [];
    for (let run = 0; run < options.runs; run += 1) {
      attempts.push(runAttempt(task, options.runner, options.timeout, options.executeWorkspace, run + 1));
    }
    let result = scoreTask(task, attempts);
    if (options.executeWorkspace && result.status === "pass" && result.decision.tool !== "none") {
      const failedIndex = attempts.findIndex((attempt) => attempt.execution?.ok !== true);
      if (failedIndex !== -1)
        result = {
          ...result,
          status: "fail",
          run: failedIndex + 1,
          detail: "fixture execution did not complete",
        };
    }
    results.push(result);
    if (weights && !options.measurements) records.push(caseRewardRecord(task, attempts, result, weights, variant));
    if (options.measurements) {
      for (const [index, attempt] of attempts.entries())
        if (attempt.execution)
          records.push(
            evalToolRecord({
              caseId: task.id,
              variantId: variant.variantId,
              run: index + 1,
              toolName: attempt.execution.toolName,
              toolClass: attempt.execution.toolClass,
              ok: attempt.execution.ok,
              execution: EVAL_TOOL_EXECUTION,
            }),
          );
      records.push(caseRewardRecord(task, attempts, result, weights, variant));
    }
  }
  for (const result of results) console.log(row(result, width));
  if (weights) {
    const outputPath = options.measurements || options.records;
    try {
      writeFileSync(
        outputPath,
        records.map((record) => JSON.stringify(record)).join("\n") + "\n",
      );
    } catch {
      console.error(`harness-eval: records could not be written: ${outputPath}`);
      return 1;
    }
    console.log(`records: ${records.length} written to ${outputPath}`);
    console.log(
      `variant: ${variant.variantId}` +
        (variant.baselineVariantId
          ? ` baseline=${variant.baselineVariantId} changedAxis=${variant.changedAxis ?? "none"}`
          : ""),
    );
  }

  const count = (status) =>
    results.filter((result) => result.status === status).length;
  const failed = count("fail");
  const noDecision = count("no-decision");
  const runnerError = count("runner-error");
  const passed = count("pass");
  console.log(
    `total: ${passed}/${results.length} passed, ${failed} failed, ` +
      `${noDecision} no-decision, ${runnerError} runner-error`,
  );
  if (split) {
    const totals = splitTotals(split, results);
    if (options.split !== "eval")
      console.log(`train: ${totals.train.passed}/${totals.train.total} passed`);
    if (options.split !== "train")
      console.log(`eval (held-out): ${totals.eval.passed}/${totals.eval.total} passed`);
  }
  return failed + noDecision + runnerError === 0 ? 0 : 1;
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  process.exitCode = main(process.argv.slice(2));
}
