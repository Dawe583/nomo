import type { PublicKeyLookup } from '../../ledger/src/verify.ts';
import type { s3Executor } from "./s3.ts";
import type { postgresExecutor } from "./postgres.ts";
import { readFile, stat } from "node:fs/promises";
import { homedir } from "node:os";
import { basename, dirname, join } from "node:path";

import { readLedgerFeed, type FeedPage, type LedgerFeedRecord } from "../../ledger/src/feed.ts";
import { connectorFor, makeConnector } from "../../connectors/src/registry.ts";
import type { ConnectorId, InversePlan as ConnectorInversePlan, QueryExecutor, S3Client } from "../../connectors/src/registry.ts";
import { LocalSnapshotStore } from "../../connectors/src/snapshot/local.ts";
import { jsonlStore } from "../../ledger/src/store.ts";
import { buildReversal } from "../../ledger/src/reversal.ts";
import { retainedKeyProvider, sha256Hex } from "../../ledger/src/sign.ts";
import { canonicalJson } from "../../ledger/src/canonical.ts";
import { sanitizeWorkspace } from "../../ledger/src/hardening.ts";
import type { KeyProvider } from "../../ledger/src/index.ts";
import { dataDir } from "../../ledger/src/paths.ts";
import {
  pinnedKey,
  publicKeyFromSpkiBase64,
  resolveVerificationKey,
} from "../../ledger/src/verify-key.ts";

export type SnapshotReference = {
  readonly namespace: string;
  readonly digest: `sha256:${string}`;
  readonly uri: string;
};

export type ConnectorCall = {
  readonly tool: string;
  readonly connector: string;
  readonly arguments: Readonly<Record<string, unknown>>;
  readonly workspace: string | undefined;
};

export type InverseStep = {
  readonly id: string;
  readonly target: string;
  readonly operation: string;
  readonly dependsOn: readonly string[];
  readonly inputDigest: `sha256:${string}`;
};

export type InversePlan = {
  readonly connector: string;
  readonly call: ConnectorCall;
  readonly capture: SnapshotReference;
  readonly steps: readonly InverseStep[];
  readonly facts: readonly unknown[];
};

export type DriftChange = {
  readonly target: string;
  readonly key: Readonly<Record<string, string>>;
  readonly field: string;
  readonly capturedDigest: `sha256:${string}`;
  readonly currentDigest: `sha256:${string}`;
};

export type ReplayRefusal = {
  readonly stepId: string;
  readonly reason: "drift" | "missing_target" | "permission_denied" | "internal_error" | "verification_failed" | "verification_unavailable";
  readonly changed: readonly DriftChange[];
  readonly report?: string;
};

export type ApplyReport = {
  readonly applied: readonly string[];
  readonly refused: readonly ReplayRefusal[];
  /**
   * Post-write proof from the connector, when it has one. Postgres re-reads
   * the rows it restored and refuses a mismatch; S3 now re-reads the object
   * and stores the comparison through the snapshot store.
   */
  readonly receipts?: readonly RestoreReceipt[];
};

export type RestoreReceipt = {
  readonly stepId: string;
  readonly restoredDigest: string;
  readonly reference?: string;
};

export type ReplayConnector = {
  readonly id: string;
  readonly surface: string;
  readonly inverse: (capture: SnapshotReference) => Promise<InversePlan>;
  readonly apply: (plan: InversePlan) => Promise<ApplyReport>;
};

export type ReplayConnectorRegistry = Readonly<Record<string, ReplayConnector>>;

export type ReplayCommandIo = {
  readonly stdout: (line: string) => void;
  readonly stderr: (line: string) => void;
  readonly env?: Readonly<NodeJS.ProcessEnv>;
};

export type ReplayCommandOptions = {
  readonly readFeed?: typeof readLedgerFeed;
  readonly publicKey?: PublicKeyLookup;
  readonly readManifest?: (snapshotDir: string) => Promise<readonly SnapshotManifestRecord[]>;
  readonly connectors?: ReplayConnectorRegistry;
  readonly exec?: QueryExecutor;
  readonly s3?: S3Client;
  /**
   * The key the reversal record is signed with. It must be the key that
   * signed the record being reversed, and a host that already knows it can
   * supply it here instead of relying on the environment.
   */
  readonly signer?: KeyProvider;
};

export class ReplayConfigurationError extends Error {
  readonly kind: "ExecutorNotConfigured" | "ExecutorAdapterUnavailable";
  readonly connector: ConnectorId;

  constructor(connector: ConnectorId, message: string, kind: ReplayConfigurationError["kind"] = "ExecutorNotConfigured") {
    super(message);
    this.name = kind;
    this.kind = kind;
    this.connector = connector;
  }
}

export type SnapshotManifestRecord = {
  readonly digest: string;
  readonly reference: SnapshotReference;
  readonly tool: string;
};

type ReplayArgs = {
  readonly ledger: string;
  readonly snapshotDir: string;
  readonly seq: number;
  readonly dryRun: boolean;
  readonly key?: string;
};

const USAGE = "usage: nomo replay --ledger <path> --snapshot-dir <dir> --seq <n> [--dry-run] [--key base64-spki], or nomo replay --list-connectors";

export async function runReplayCommand(
  argv: readonly string[],
  io: ReplayCommandIo,
  options: ReplayCommandOptions = {},
): Promise<number> {
  let s3: ReturnType<typeof s3Executor> | undefined;
  let connection: Awaited<ReturnType<typeof postgresExecutor>> | undefined;
  try {
    const env = io.env ?? process.env;
    if (argv.includes("--list-connectors")) {
      if (argv.length !== 1) throw new Error("--list-connectors must be used alone");
      printConnectors(options, env, io.stdout);
      return 0;
    }
    const parsed = await parseReplayArgs(argv, env);
    // The key is resolved exactly as the other verifier surfaces resolve it:
    // `--key` wins and is validated as a base64 SPKI public key rather than
    // decoded blind (Node's base64 decoder silently drops invalid characters,
    // so a mistyped key used to become different bytes without a word), and
    // without it the environment and the pinned trust file answer, which is
    // the pin `nomo init --pin-verify-key` provisions.
    const trustedKey = options.publicKey ?? (parsed.key !== undefined
      ? pinnedKey(publicKeyFromSpkiBase64(parsed.key, "--key")).publicKey
      : (await resolveVerificationKey({ env }))?.publicKey);
    const page = await (options.readFeed ?? readLedgerFeed)(parsed.ledger, { publicKey: trustedKey });
    const record = findRecord(page, parsed.seq);
    const manifest = await (options.readManifest ?? readSnapshotManifest)(parsed.snapshotDir);
    const snapshot = findSnapshot(manifest, record);
    if (!parsed.dryRun) {
      if (!page.signed) throw new Error("Replay apply requires authenticated ledger signatures. Pin one with `nomo init --pin-verify-key`, or supply --key or NOMO_VERIFY_KEY; legacy history remains available with --dry-run.");
      if (record.decision !== "execute:completed") throw new Error("Replay apply requires signed execution completion, not an authorization decision.");
      if (record.captureDigest !== snapshot.reference.digest) throw new Error("Snapshot manifest is not bound to the signed captureDigest. Refusing replay apply.");
    }
    if (!parsed.dryRun && options.connectors === undefined && options.exec === undefined && env.NOMO_PG_URL && connectorFor(record.tool)?.connectorId === "postgres") {
      const { postgresExecutor } = await import("./postgres.ts");
      connection = await postgresExecutor(env.NOMO_PG_URL);
      options = { ...options, exec: connection };
    }
    if (!parsed.dryRun && options.connectors === undefined && options.s3 === undefined && env.NOMO_S3_ENABLED === "1" && connectorFor(record.tool)?.connectorId === "s3") {
      const { s3Executor } = await import("./s3.ts");
      s3 = s3Executor(env); options = { ...options, s3 };
    }
    const connector = options.connectors === undefined
      ? configuredConnector(record.tool, parsed, env, options)
      : findConnector(options.connectors, record.tool);
    const plan = await connector.inverse(snapshot.reference);

    printReplayHeader(record, snapshot, io.stdout);
    if (plan.connector === "s3") io.stdout("S3 restore returns captured bytes as a new object version; it is not a history-preserving inverse.");
    if (parsed.dryRun) {
      printPlan(plan, io.stdout);
      return 0;
    }

    // Resolved before the inverse dispatches, because an inverse nobody can
    // record is an effect that happened with no evidence it did. A reversal
    // signed by a second key would also make the file unverifiable by whoever
    // holds only the key that wrote the record being reversed, so the key is
    // checked rather than assumed.
    const signer = options.signer ?? await reversalSigner(env);
    if ((await signer.currentKeyId()) !== record.keyId)
      throw new Error(
        `The local signing key is not the key that wrote seq ${record.seq} (${record.keyId}). ` +
        "Appending a reversal under another key would leave the chain unverifiable to the reader who holds the original. Refusing replay apply.",
      );

    const report = await connector.apply(plan);
    printApplyReport(report, io.stdout);
    if (report.refused.length > 0) return 1;
    // Appended after the report and before the exit code, so a reversal that
    // could not be written is a failure of this command rather than a line of
    // output claiming a record that is not in the file.
    const receipt = await appendReversal(parsed.ledger, signer, record, report);
    io.stdout(
      `reversal: seq ${receipt.seq} records the inversion of seq ${record.seq} ${record.digest}`,
    );
    return 0;
  } catch (error) {
    const reason = error instanceof ReplayConfigurationError
      ? `${error.kind}: ${error.message}`
      : error instanceof Error ? error.message : String(error);
    io.stderr(`nomo replay failed: ${reason}`);
    return 1;
  } finally { s3?.close(); await connection?.close(); }
}

/**
 * The key the reversal is signed with, opened without creating one. A replay
 * that cannot sign a reversal must not perform the inverse, so the refusal
 * names the missing key rather than silently applying and staying silent.
 */
async function reversalSigner(
  env: Readonly<NodeJS.ProcessEnv>,
): Promise<KeyProvider> {
  try {
    return await retainedKeyProvider({ env });
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code !== "ENOENT") throw error;
    throw new Error(
      "Replay apply needs the signing key that wrote the record it inverts. " +
      "No retained key was found, and an inverse that cannot be recorded is an effect with no evidence. " +
      "Run replay where the recorder's key is retained, or set NOMO_SIGNING_KEY.",
    );
  }
}

/**
 * The reversal record, appended to the same chain the inverse was read from.
 * The workspace comes from the file name because the store writes one file per
 * workspace and refuses any name outside its pattern, and it is re-checked
 * through the same function rather than trusted: a ledger path that is not a
 * store file is refused here instead of creating a second chain next to it.
 */
async function appendReversal(
  ledgerPath: string,
  signer: KeyProvider,
  record: LedgerFeedRecord,
  report: ApplyReport,
): Promise<{ readonly seq: number }> {
  const workspace = sanitizeWorkspace(
    basename(ledgerPath, ".jsonl"),
  );
  const entry = await jsonlStore(signer, { dir: dirname(ledgerPath) }).append({
    workspace,
    at: new Date().toISOString(),
    tool: record.tool,
    klass: record.klass,
    decision: "execute:reversal",
    argsDigest: record.argsDigest,
    // What was applied, and the post-write proof where the connector produced
    // one. A reversal that says which record it inverts but not what was
    // applied, or that names no proof, is a claim with nothing behind it.
    inverseDigest: `sha256:${await sha256Hex(
      canonicalJson({
        capture: record.captureDigest,
        applied: report.applied,
        receipts: report.receipts ?? [],
      }),
    )}`,
    reversal: buildReversal(record.seq, record.digest),
    ...(report.receipts === undefined
      ? {}
      : {
          receipts: report.receipts.map((receipt) => ({
            stepId: receipt.stepId,
            restoredDigest: receipt.restoredDigest,
            ...(receipt.reference === undefined ? {} : { reference: receipt.reference }),
          })),
        }),
  });
  return { seq: entry.seq };
}

function printConnectors(
  options: ReplayCommandOptions,
  env: Readonly<NodeJS.ProcessEnv>,
  stdout: (line: string) => void,
): void {
  if (options.connectors !== undefined) {
    for (const connector of Object.values(options.connectors)) {
      stdout(`${connector.id}: host connector supplied; executor state is host managed`);
    }
    return;
  }
  stdout(options.exec !== undefined
    ? "postgres: executor configured (host injected)"
    : env.NOMO_PG_URL
      ? "postgres: connection configured via NOMO_PG_URL (validated on replay)"
      : "postgres: executor absent (NOMO_PG_URL unset; host adapter required)");
  stdout(options.s3 !== undefined
    ? "s3: executor configured (host injected); persisted replay metadata unavailable"
    : "s3: executor absent (host adapter required); persisted replay metadata unavailable");
}

// No service can be assumed present. The environment is supplied at the binary
// boundary, but a URL is not an executor. Hosts with service adapters compose
// the library with exec or s3; replay must never substitute local fake services.
function configuredConnector(
  tool: string,
  args: ReplayArgs,
  env: Readonly<NodeJS.ProcessEnv>,
  options: ReplayCommandOptions,
): ReplayConnector {
  const resolved = connectorFor(tool);
  if (resolved === null) throw new Error(`no connector for tool vendor ${toolVendor(tool)}`);
  const id = resolved.connectorId;
  if (!args.dryRun && id === "postgres" && options.exec === undefined) {
    throw new ReplayConfigurationError(id, env.NOMO_PG_URL
      ? "postgres executor adapter is not available in this binary; inject exec through runReplayCommand"
      : "postgres executor not configured: NOMO_PG_URL is absent; hosts must inject exec through runReplayCommand",
    env.NOMO_PG_URL ? "ExecutorAdapterUnavailable" : "ExecutorNotConfigured");
  }
  if (!args.dryRun && id === "s3" && options.s3 === undefined) {
    throw new ReplayConfigurationError(id, "s3 executor not configured: this binary has no S3 adapter; hosts must inject s3 through runReplayCommand");
  }
  const connector = makeConnector({
    store: LocalSnapshotStore(args.snapshotDir),
    ...(options.exec === undefined ? {} : { exec: options.exec }),
    ...(options.s3 === undefined ? {} : { s3: options.s3 }),
  })[id];
  return {
    id: connector.id,
    surface: connector.surface,
    inverse: async (capture) => {
      try {
        return await connector.inverse(capture);
      } catch (error) {
        // JSON parser errors can quote customer snapshot bytes.
        if (error instanceof SyntaxError) throw new Error(`${id} inverse planning failed: invalid snapshot JSON`);
        throw error;
      }
    },
    // The native inverse carries private connector data that apply validates.
    apply: (plan) => connector.apply(plan as ConnectorInversePlan),
  };
}

async function parseReplayArgs(argv: readonly string[], env: Readonly<NodeJS.ProcessEnv>): Promise<ReplayArgs> {
  let ledger: string | undefined;
  let snapshotDir: string | undefined;
  let seq: number | undefined;
  let dryRun = false;
  let key: string | undefined;
  for (let index = 0; index < argv.length; index += 1) {
    const arg = argv[index]!;
    if (arg === "--ledger") {
      ledger = needValue(argv, index, "--ledger");
      index += 1;
    } else if (arg === "--snapshot-dir") {
      snapshotDir = needValue(argv, index, "--snapshot-dir");
      index += 1;
    } else if (arg === "--seq") {
      const raw = needValue(argv, index, "--seq");
      const value = Number(raw);
      if (!Number.isInteger(value) || value < 1) throw new Error("--seq needs a positive integer");
      seq = value;
      index += 1;
    } else if (arg === "--key") {
      key = needValue(argv, index, "--key"); index += 1;
    } else if (arg === "--dry-run") {
      dryRun = true;
    } else {
      throw new Error(`unknown replay option ${JSON.stringify(arg)}. ${USAGE}`);
    }
  }
  if (seq === undefined) throw new Error(USAGE);
  if (snapshotDir === undefined) throw new Error(USAGE);
  return { ledger: await resolveLedgerPath(ledger, env), snapshotDir, seq, dryRun, ...(key ? { key } : {}) };
}

function needValue(argv: readonly string[], index: number, name: string): string {
  const value = argv[index + 1];
  if (value === undefined || value === "") throw new Error(`${name} needs a value`);
  return value;
}

async function resolveLedgerPath(ledger: string | undefined, env: Readonly<NodeJS.ProcessEnv>): Promise<string> {
  const path = ledger ?? join(env.NOMO_LEDGER_DIR ?? join(dataDir(homedir()), "ledger"), `${env.NOMO_WORKSPACE ?? "default"}.jsonl`);
  try {
    const info = await stat(path);
    if (info.isDirectory()) return join(path, `${env.NOMO_WORKSPACE ?? "default"}.jsonl`);
  } catch {
    return path;
  }
  return path;
}

function findRecord(page: FeedPage, seq: number): LedgerFeedRecord {
  if (page.verified !== true) throw new Error("ledger chain was not verified");
  const record = page.records.find((candidate) => candidate.seq === seq);
  if (record === undefined) throw new Error(`ledger has no entry with seq ${seq}`);
  return record;
}

async function readSnapshotManifest(snapshotDir: string): Promise<readonly SnapshotManifestRecord[]> {
  const text = await readFile(join(snapshotDir, "manifest.jsonl"), "utf8");
  const records: SnapshotManifestRecord[] = [];
  const lines = text.split("\n");
  for (let index = 0; index < lines.length; index += 1) {
    const line = lines[index]!.trim();
    if (line === "") continue;
    let parsed: unknown;
    try {
      parsed = JSON.parse(line);
    } catch {
      throw new Error(`manifest line ${index + 1} is not JSON`);
    }
    records.push(asManifestRecord(parsed, index + 1));
  }
  return records;
}

function asManifestRecord(value: unknown, line: number): SnapshotManifestRecord {
  if (typeof value !== "object" || value === null)
    throw new Error(`manifest line ${line} is not an object`);
  const record = value as Partial<SnapshotManifestRecord>;
  if (typeof record.digest !== "string" || record.digest === "")
    throw new Error(`manifest line ${line} has no digest`);
  if (typeof record.tool !== "string" || record.tool === "")
    throw new Error(`manifest line ${line} has no tool`);
  if (typeof record.reference !== "object" || record.reference === null)
    throw new Error(`manifest line ${line} has no reference`);
  const reference = record.reference as Partial<SnapshotReference>;
  if (typeof reference.namespace !== "string" || reference.namespace === "")
    throw new Error(`manifest line ${line} reference has no namespace`);
  if (typeof reference.digest !== "string" || !reference.digest.startsWith("sha256:"))
    throw new Error(`manifest line ${line} reference has invalid digest`);
  if (typeof reference.uri !== "string" || reference.uri === "")
    throw new Error(`manifest line ${line} reference has no uri`);
  return { digest: record.digest, tool: record.tool, reference: reference as SnapshotReference };
}

function findSnapshot(
  manifest: readonly SnapshotManifestRecord[],
  record: LedgerFeedRecord,
): SnapshotManifestRecord {
  const matches = manifest.filter(
    (candidate) => candidate.digest === record.argsDigest && candidate.tool === record.tool,
  );
  if (matches.length > 1) throw new Error(`ambiguous snapshot manifest match for seq ${record.seq}; refusing to choose a before image`);
  const snapshot = matches[0];
  if (snapshot === undefined)
    throw new Error(`no snapshot manifest match for seq ${record.seq}, tool ${record.tool}, argsDigest ${record.argsDigest}`);
  return snapshot;
}

function findConnector(registry: ReplayConnectorRegistry, tool: string): ReplayConnector {
  const candidates = Object.values(registry);
  const connector = candidates.find((candidate) => tool.startsWith(`${candidate.surface}.`))
    ?? candidates.find((candidate) => tool.split(".").includes(candidate.id))
    ?? registry[tool.split(".")[0] ?? ""];
  if (connector === undefined) throw new Error(`no connector for tool vendor ${toolVendor(tool)}`);
  return connector;
}

function toolVendor(tool: string): string {
  const [first, second] = tool.split(".");
  return first === "aws" && second === "s3" ? "s3" : first ?? tool;
}

function printReplayHeader(
  record: LedgerFeedRecord,
  snapshot: SnapshotManifestRecord,
  stdout: (line: string) => void,
): void {
  stdout(`seq: ${record.seq}`);
  stdout(`tool: ${record.tool}`);
  stdout(`argsDigest: ${record.argsDigest}`);
  stdout(`snapshot: ${snapshot.reference.uri}`);
}

function printPlan(plan: InversePlan, stdout: (line: string) => void): void {
  stdout(`inverse plan: ${plan.connector}`);
  for (const step of plan.steps) {
    const dependsOn = step.dependsOn.length === 0 ? "none" : step.dependsOn.join(",");
    stdout(`step ${step.id}: ${step.operation} ${step.target} inputDigest ${step.inputDigest} dependsOn ${dependsOn}`);
  }
}

function printApplyReport(report: ApplyReport, stdout: (line: string) => void): void {
  stdout(`applied: ${report.applied.length === 0 ? "none" : report.applied.join(",")}`);
  for (const refusal of report.refused) {
    stdout(`refused ${refusal.stepId}: ${refusal.reason}`);
    if (refusal.reason === "drift" && refusal.report !== undefined) stdout(refusal.report);
    for (const change of refusal.changed) {
      stdout(`drift ${change.target} ${JSON.stringify(change.key)} ${change.field} ${change.capturedDigest} -> ${change.currentDigest}`);
    }
  }
}
