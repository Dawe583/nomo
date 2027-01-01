#!/usr/bin/env node
/**
 * Dependency-free ScaleDown compression and classification client.
 *
 * Library:
 *   import { compressContext, classifyText } from "./scaledown.mjs";
 *
 * CLI:
 *   node scripts/scaledown.mjs compress --prompt 'question' < context.txt
 *   node scripts/scaledown.mjs classify --labels labels.json < text.txt
 *   node scripts/scaledown.mjs smoke
 *
 * The credential is read from SCALEDOWN_API_KEY unless apiKey is passed by a
 * library caller. It is never printed; even HTTP error excerpts redact it.
 */

import { readFile } from "node:fs/promises";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";

const BASE_URL = "https://api.scaledown.ai";
const DEFAULT_TIMEOUT_MS = 30_000;
const RETRY_STATUSES = new Set([429, 502, 503]);
const ERROR_BODY_LIMIT = 500;

export class ScaleDownError extends Error {
  constructor(message, options = {}) {
    super(message, options.cause === undefined ? undefined : { cause: options.cause });
    this.name = "ScaleDownError";
    if (options.status !== undefined) this.status = options.status;
    if (options.path !== undefined) this.path = options.path;
    if (options.bodyExcerpt !== undefined) this.bodyExcerpt = options.bodyExcerpt;
  }
}

export const PTY_TRIAGE_LABELS = Object.freeze([
  {
    name: "broken-layout",
    rubric:
      "Does this terminal screen show structural layout damage such as overlapping panels, torn rows, duplicated fragments, or missing sections?",
  },
  {
    name: "misaligned-border",
    rubric:
      "Does this terminal screen show border or frame characters whose corners or vertical edges do not line up cleanly?",
  },
  {
    name: "overflow",
    rubric:
      "Does this terminal screen show text or interface elements spilling beyond the terminal width or being clipped because a row is too wide?",
  },
  {
    name: "ok",
    rubric:
      "Does this terminal screen show a coherent interface with aligned borders and no visible layout defects?",
  },
]);

export const LEDGER_TRIAGE_LABELS = Object.freeze([
  {
    name: "verified",
    rubric:
      "Does this ledger or work-log entry contain concrete verification evidence such as an executed check, command output, artifact, hash, or independent confirmation supporting its claim?",
  },
  {
    name: "unverified-claim",
    rubric:
      "Does this ledger or work-log entry assert completion, correctness, or impact without providing concrete supporting evidence?",
  },
  {
    name: "needs-evidence",
    rubric:
      "Does this ledger or work-log entry identify missing, incomplete, or still-needed evidence before its claim can be accepted?",
  },
]);

const DEFAULT_LEDGER_COMPRESS_PROMPT =
  "Compress this ledger segment for engineering review while preserving verification status, evidence references, failures, timestamps, and unresolved claims.";

function resolveApiKey(apiKey) {
  const key = apiKey ?? process.env.SCALEDOWN_API_KEY;
  if (typeof key !== "string" || key.trim() === "") {
    throw new ScaleDownError(
      "SCALEDOWN_API_KEY is not set; pass apiKey or export SCALEDOWN_API_KEY before calling ScaleDown.",
    );
  }
  return key;
}

function assertNonEmptyString(value, name) {
  if (typeof value !== "string" || value.trim() === "")
    throw new TypeError(`${name} must be a non-empty string.`);
}

function assertTimeout(timeoutMs) {
  if (!Number.isFinite(timeoutMs) || timeoutMs <= 0)
    throw new TypeError(`timeoutMs must be a positive number, got ${timeoutMs}.`);
}

function firstNumber(...values) {
  return values.find((value) => typeof value === "number" && Number.isFinite(value));
}

function redactedExcerpt(text, apiKey) {
  const redacted = text.split(apiKey).join("[redacted]");
  return redacted.length <= ERROR_BODY_LIMIT
    ? redacted
    : `${redacted.slice(0, ERROR_BODY_LIMIT)}…[truncated]`;
}

function sleep(ms) {
  return new Promise((resolveSleep) => setTimeout(resolveSleep, ms));
}

function retryDelayMs(retryNumber) {
  // retryNumber starts at 1. Only one retry is currently configured, but the
  // exponential shape is explicit if that ceiling is ever raised.
  return 2 ** (retryNumber - 1) * 500 + Math.floor(Math.random() * 250);
}

async function postScaleDown(path, payload, { apiKey, timeoutMs }) {
  const key = resolveApiKey(apiKey);
  assertTimeout(timeoutMs);
  const started = performance.now();

  for (let attempt = 0; attempt < 2; attempt += 1) {
    if (attempt > 0) await sleep(retryDelayMs(attempt));

    let response;
    let responseText;
    try {
      response = await fetch(`${BASE_URL}${path}`, {
        method: "POST",
        headers: {
          "content-type": "application/json",
          "x-api-key": key,
        },
        body: JSON.stringify(payload),
        signal: AbortSignal.timeout(timeoutMs),
      });
      responseText = await response.text();
    } catch (error) {
      throw new ScaleDownError(
        `ScaleDown ${path} request failed: ${error instanceof Error ? error.message : String(error)}`,
        { path, cause: error },
      );
    }

    if (RETRY_STATUSES.has(response.status) && attempt === 0) continue;

    if (!response.ok) {
      const excerpt = redactedExcerpt(responseText, key);
      throw new ScaleDownError(
        `ScaleDown ${path} failed with HTTP ${response.status}: ${excerpt}`,
        { status: response.status, path, bodyExcerpt: excerpt },
      );
    }

    try {
      return {
        body: JSON.parse(responseText),
        latencyMs: Math.round(performance.now() - started),
      };
    } catch (error) {
      const excerpt = redactedExcerpt(responseText, key);
      throw new ScaleDownError(
        `ScaleDown ${path} returned HTTP ${response.status} with malformed JSON: ${excerpt}`,
        { status: response.status, path, bodyExcerpt: excerpt, cause: error },
      );
    }
  }

  // The loop always returns or throws; this is only a type-level backstop.
  throw new ScaleDownError(`ScaleDown ${path} failed before a response was read.`, { path });
}

function malformed(path, detail) {
  throw new ScaleDownError(`ScaleDown ${path} returned a malformed success response: ${detail}`, { path });
}

/**
 * Compress `context` while leaving `prompt` intact for the downstream LLM.
 *
 * Returns an object with:
 *   success, fallback, compressedContext, originalChars, compressedChars,
 *   originalTokens, compressedTokens, compressionRatio, tokenReductionRatio,
 *   modelUsed, inputTokens, providerLatencyMs, latencyMs.
 * compressionRatio is the provider-reported compressed/original token ratio.
 */
export async function compressContext({
  context,
  prompt,
  apiKey,
  timeoutMs = DEFAULT_TIMEOUT_MS,
  rate = "auto",
} = {}) {
  assertNonEmptyString(context, "context");
  assertNonEmptyString(prompt, "prompt");
  if (!(rate === "auto" || (typeof rate === "number" && rate > 0 && rate < 1)))
    throw new TypeError('rate must be "auto" or a number between 0 and 1.');

  const { body, latencyMs } = await postScaleDown(
    "/compress/raw/",
    { context, prompt, scaledown: { rate } },
    { apiKey, timeoutMs },
  );
  const results = body?.results;
  if (!results || typeof results !== "object" || Array.isArray(results))
    malformed("/compress/raw/", "missing object at results");
  if (typeof results.success !== "boolean")
    malformed("/compress/raw/", "results.success is not boolean");

  let compressedContext = context;
  let fallback = true;
  if (results.success) {
    if (typeof results.compressed_prompt !== "string" || results.compressed_prompt.length === 0)
      malformed("/compress/raw/", "successful result has no compressed_prompt");
    compressedContext = results.compressed_prompt;
    fallback = false;
  }

  const originalTokens = firstNumber(
    body?.total_original_tokens,
    results.original_prompt_tokens,
    body?.input_tokens,
  );
  const compressedTokens = firstNumber(
    body?.total_compressed_tokens,
    results.compressed_prompt_tokens,
  );
  const derivedRatio =
    originalTokens > 0 && compressedTokens !== undefined
      ? compressedTokens / originalTokens
      : undefined;
  const compressionRatio = firstNumber(
    results.compression_ratio,
    body?.request_metadata?.average_compression_ratio,
    derivedRatio,
  );

  return {
    success: results.success,
    fallback,
    compressedContext,
    originalChars: context.length,
    compressedChars: compressedContext.length,
    originalTokens,
    compressedTokens,
    compressionRatio,
    tokenReductionRatio:
      compressionRatio === undefined ? undefined : Math.max(0, 1 - compressionRatio),
    modelUsed: typeof body?.model_used === "string" ? body.model_used : undefined,
    inputTokens: firstNumber(body?.input_tokens),
    providerLatencyMs: firstNumber(
      body?.request_metadata?.compression_time_ms,
      body?.latency_ms,
    ),
    latencyMs,
  };
}

function validateLabels(labels) {
  if (!Array.isArray(labels) || labels.length === 0 || labels.length > 20)
    throw new TypeError("labels must be an array of 1 to 20 label objects.");
  const seen = new Set();
  return labels.map((label, index) => {
    if (!label || typeof label !== "object" || Array.isArray(label))
      throw new TypeError(`labels[${index}] must be an object.`);
    assertNonEmptyString(label.name, `labels[${index}].name`);
    assertNonEmptyString(label.rubric, `labels[${index}].rubric`);
    if (seen.has(label.name)) throw new TypeError(`duplicate label name: ${label.name}`);
    seen.add(label.name);
    return { name: label.name, rubric: label.rubric };
  });
}

function normalizeScores(value) {
  if (!value || typeof value !== "object" || Array.isArray(value)) return {};
  return Object.fromEntries(
    Object.entries(value).filter(([, score]) => typeof score === "number" && Number.isFinite(score)),
  );
}

/**
 * Classify one to fifty texts against one label set.
 *
 * `labels` is an array of {name, rubric}; each rubric should be a positive
 * yes/no question. Returns:
 *   results: [{id, index, topLabel, scores, matchedLabels, reasoning}],
 *   topLabel, scores, inputTokens, chunkCount, latencyMs.
 */
export async function classifyText({
  texts,
  labels,
  reasoning = false,
  apiKey,
  timeoutMs = DEFAULT_TIMEOUT_MS,
} = {}) {
  if (!Array.isArray(texts) || texts.length === 0 || texts.length > 50)
    throw new TypeError("texts must be an array of 1 to 50 strings.");
  for (const [index, text] of texts.entries()) assertNonEmptyString(text, `texts[${index}]`);
  if (typeof reasoning !== "boolean") throw new TypeError("reasoning must be boolean.");
  const cleanLabels = validateLabels(labels);

  const chunks = texts.map((text, index) => ({ id: String(index), text }));
  const { body, latencyMs } = await postScaleDown(
    "/classify",
    { chunks, labels: cleanLabels, reasoning },
    { apiKey, timeoutMs },
  );

  let rawResults = Array.isArray(body?.results) ? body.results : [];
  if (
    rawResults.length === 0 &&
    texts.length === 1 &&
    typeof body?.top_label === "string"
  ) {
    rawResults = [{ id: "0", ...body }];
  }
  if (rawResults.length !== texts.length)
    malformed("/classify", `expected ${texts.length} results, got ${rawResults.length}`);

  const labelNames = new Set(cleanLabels.map((label) => label.name));
  const results = rawResults.map((item, index) => {
    if (!item || typeof item !== "object" || Array.isArray(item))
      malformed("/classify", `results[${index}] is not an object`);
    if (typeof item.top_label !== "string" || !labelNames.has(item.top_label))
      malformed("/classify", `results[${index}].top_label is missing or unknown`);
    return {
      id: typeof item.id === "string" ? item.id : String(index),
      index,
      topLabel: item.top_label,
      scores: normalizeScores(item.scores),
      matchedLabels: Array.isArray(item.matched_labels) ? item.matched_labels : null,
      reasoning: typeof item.reasoning === "string" && item.reasoning !== "" ? item.reasoning : undefined,
    };
  });

  return {
    results,
    topLabel: results[0]?.topLabel,
    scores: results[0]?.scores ?? {},
    inputTokens: firstNumber(body?.input_tokens),
    chunkCount: firstNumber(body?.chunk_count, texts.length),
    latencyMs,
  };
}

/** Classify one reconstructed terminal screen with the PTY triage label set. */
export async function triagePtyScreen({ screen, apiKey, timeoutMs = DEFAULT_TIMEOUT_MS } = {}) {
  assertNonEmptyString(screen, "screen");
  const classification = await classifyText({
    texts: [screen],
    labels: PTY_TRIAGE_LABELS,
    reasoning: false,
    apiKey,
    timeoutMs,
  });
  return { ...classification, label: classification.results[0]?.topLabel };
}

function ledgerEntryText(entry, index) {
  if (typeof entry === "string") {
    assertNonEmptyString(entry, `entries[${index}]`);
    return entry;
  }
  if (!entry || typeof entry !== "object" || Array.isArray(entry))
    throw new TypeError(`entries[${index}] must be a string or object.`);
  const text = JSON.stringify(entry.body ?? entry);
  assertNonEmptyString(text, `entries[${index}]`);
  return text;
}

/**
 * Classify ledger/work-log entries as verified, unverified-claim, or
 * needs-evidence. Entries may be markdown/prose strings or signed-entry-like
 * objects; object bodies are serialized for classification.
 */
export async function triageLedgerEntries({
  entries,
  apiKey,
  timeoutMs = DEFAULT_TIMEOUT_MS,
} = {}) {
  if (!Array.isArray(entries) || entries.length === 0)
    throw new TypeError("entries must be a non-empty array.");
  const texts = entries.map((entry, index) => ledgerEntryText(entry, index));
  return classifyText({
    texts,
    labels: LEDGER_TRIAGE_LABELS,
    reasoning: false,
    apiKey,
    timeoutMs,
  });
}

/** Compress a long ledger segment before human or LLM review. */
export async function compressLedgerSegment({
  segment,
  prompt = DEFAULT_LEDGER_COMPRESS_PROMPT,
  apiKey,
  timeoutMs = DEFAULT_TIMEOUT_MS,
  rate = "auto",
} = {}) {
  return compressContext({ context: segment, prompt, apiKey, timeoutMs, rate });
}

function ledgerEvidenceSample() {
  const paragraphs = [
    "Ledger entry evidence: the verifier compared the signed chain head with the workspace snapshot, replayed twelve tool receipts, and found the same digest in the immutable transcript. The operator then checked terminal frames at eighty and one hundred twenty columns, confirmed that the composer stayed inside the border, and attached the exact command output to the session record.",
    "A separate work-log entry described the recovery path. The journal held every workspace mutation in order, the attestation matched the entry count and tree digest, and the retained signer public key verified each signature. No claim was accepted from prose alone because the evidence linked each completion statement to a reproducible check.",
    "The review also recorded a negative result. One terminal rendering row crossed the right edge in the forty-column rehearsal, so the release candidate remained blocked until the frame-bounds regression was fixed and rerun. That failure was preserved with the screen text, terminal dimensions, commit identifier, and the precise assertion that stopped the suite.",
    "After the fix, the same ledger segment documented the rerun rather than replacing the failure history. The new entries showed bounded terminal rows, intact hash links, verified attestation data, and the remaining limitation that visual judgment still required an operator screenshot review for complex Unicode layouts.",
  ];
  return Array.from(
    { length: 28 },
    (_, index) => `Segment ${index + 1}. ${paragraphs[index % paragraphs.length]}`,
  ).join("\n\n");
}

function answerSummary(result) {
  return result.results.map((item) => ({
    id: item.id,
    label: item.topLabel,
    score: item.scores[item.topLabel],
  }));
}

async function smoke() {
  const compressInput = ledgerEvidenceSample();
  const genericLabels = [
    {
      name: "release-ready",
      rubric:
        "Does this text state that verification completed successfully with concrete supporting evidence?",
    },
    {
      name: "release-blocked",
      rubric:
        "Does this text state that a defect or missing verification prevents release?",
    },
  ];
  const genericTexts = [
    "The typecheck passed, the PTY frame stayed inside 80 columns, and the signed ledger head matched the exported bundle.",
    "The right border is broken at 40 columns and no verification command has completed, so the release cannot be accepted.",
  ];
  const ptyScreen = [
    "╭─ Workspace ─────────────╮",
    "│ Sessions  Ledger  Usage │",
    "│ row one  █████ overlapping panel fragment",
    "│ row two ╰─ stray border fragment ─╯",
    "╰─────────────────────────╯",
  ].join("\n");
  const ledgerEntry =
    "Claimed the workspace release was correct, but no command output, test result, artifact, hash, or signed verification was attached.";

  // Sequential calls keep the latency measurements independent and avoid
  // self-inflicted backpressure in a smoke whose purpose is measurement.
  const compression = await compressContext({
    context: compressInput,
    prompt: "Summarize the verified evidence and any remaining uncertainty for a release reviewer.",
  });
  const generic = await classifyText({ texts: genericTexts, labels: genericLabels, reasoning: false });
  const pty = await triagePtyScreen({ screen: ptyScreen });
  const ledger = await triageLedgerEntries({ entries: [ledgerEntry] });

  const checks = {
    compress:
      compression.success &&
      compression.compressedContext.length > 0 &&
      compression.originalTokens >= 2000 &&
      compression.originalTokens <= 4000 &&
      compression.compressedTokens < compression.originalTokens,
    classify:
      generic.results[0]?.topLabel === "release-ready" &&
      generic.results[1]?.topLabel === "release-blocked",
    ptyTriage: pty.label === "broken-layout",
    ledgerTriage: ledger.results[0]?.topLabel === "unverified-claim",
  };

  const summary = {
    ok: Object.values(checks).every(Boolean),
    checks,
    compress: {
      latencyMs: compression.latencyMs,
      providerLatencyMs: compression.providerLatencyMs,
      fallback: compression.fallback,
      originalChars: compression.originalChars,
      compressedChars: compression.compressedChars,
      originalTokens: compression.originalTokens,
      compressedTokens: compression.compressedTokens,
      compressionRatio: compression.compressionRatio,
      tokenReductionRatio: compression.tokenReductionRatio,
      modelUsed: compression.modelUsed,
    },
    classify: {
      latencyMs: generic.latencyMs,
      inputTokens: generic.inputTokens,
      reasoning: false,
      answers: answerSummary(generic),
    },
    ptyTriage: {
      latencyMs: pty.latencyMs,
      inputTokens: pty.inputTokens,
      answer: {
        label: pty.label,
        score: pty.results[0]?.scores?.[pty.label],
      },
    },
    ledgerTriage: {
      latencyMs: ledger.latencyMs,
      inputTokens: ledger.inputTokens,
      answer: {
        label: ledger.results[0]?.topLabel,
        score: ledger.results[0]?.scores?.[ledger.results[0]?.topLabel],
      },
    },
  };
  console.log(JSON.stringify(summary, null, 2));
  if (!summary.ok) process.exitCode = 1;
}

async function readStdin() {
  process.stdin.setEncoding("utf8");
  let input = "";
  for await (const chunk of process.stdin) input += chunk;
  return input;
}

function usage() {
  return [
    "Usage:",
    "  node scripts/scaledown.mjs compress --prompt 'question' [--rate auto|0.5] [--timeout-ms 30000] < context.txt",
    "  node scripts/scaledown.mjs classify --labels labels.json [--timeout-ms 30000] < text.txt",
    "  node scripts/scaledown.mjs smoke",
    "",
    "labels.json may be an array of {name, rubric} or an object with a labels array.",
    "classify treats all of stdin as one input text; use classifyText() for batches.",
  ].join("\n");
}

function parseCli(argv) {
  const [command, ...rest] = argv;
  const options = { command };
  for (let index = 0; index < rest.length; index += 1) {
    const arg = rest[index];
    const readValue = () => {
      if (arg.includes("=")) return arg.slice(arg.indexOf("=") + 1);
      index += 1;
      return rest[index];
    };
    if (arg === "--prompt" || arg.startsWith("--prompt=")) options.prompt = readValue();
    else if (arg === "--labels" || arg.startsWith("--labels=")) options.labels = readValue();
    else if (arg === "--rate" || arg.startsWith("--rate=")) options.rate = readValue();
    else if (arg === "--timeout-ms" || arg.startsWith("--timeout-ms=")) {
      options.timeoutMs = Number.parseFloat(readValue());
    } else if (arg === "--help" || arg === "-h") options.help = true;
    else throw new Error(`unknown argument: ${arg}\n${usage()}`);
  }
  return options;
}

function parseLabelsSpec(text) {
  let parsed;
  try {
    parsed = JSON.parse(text);
  } catch (error) {
    throw new Error(`labels spec is not valid JSON: ${error instanceof Error ? error.message : String(error)}`);
  }
  return Array.isArray(parsed) ? parsed : parsed?.labels;
}

async function cli(argv) {
  const options = parseCli(argv);
  if (options.help || !options.command) {
    console.log(usage());
    return;
  }
  const timeoutMs = options.timeoutMs ?? DEFAULT_TIMEOUT_MS;

  if (options.command === "compress") {
    if (!options.prompt) throw new Error(`compress requires --prompt.\n${usage()}`);
    const context = await readStdin();
    const rate = options.rate === undefined || options.rate === "auto" ? "auto" : Number.parseFloat(options.rate);
    const result = await compressContext({ context, prompt: options.prompt, timeoutMs, rate });
    console.log(JSON.stringify(result, null, 2));
    return;
  }

  if (options.command === "classify") {
    if (!options.labels) throw new Error(`classify requires --labels.\n${usage()}`);
    const labels = parseLabelsSpec(await readFile(options.labels, "utf8"));
    const text = await readStdin();
    const result = await classifyText({ texts: [text], labels, reasoning: false, timeoutMs });
    console.log(JSON.stringify(result, null, 2));
    return;
  }

  if (options.command === "smoke") {
    await smoke();
    return;
  }

  throw new Error(`unknown command: ${options.command}\n${usage()}`);
}

const invokedDirectly =
  process.argv[1] !== undefined && resolve(process.argv[1]) === fileURLToPath(import.meta.url);

if (invokedDirectly) {
  cli(process.argv.slice(2)).catch((error) => {
    console.error(error instanceof Error ? error.message : String(error));
    process.exitCode = 1;
  });
}
