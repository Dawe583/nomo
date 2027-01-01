import { PROVIDER_PRESETS } from "./provider-defaults.ts";
import { harnessItems } from "./tui-harness-admin.ts";
import { CONFIGURABLE_PROVIDER_DESCRIPTORS } from "./provider-catalog.ts";
import { RecoveryConflict, type RecoveryDecision } from "./project-workspace.ts";
import { createHash, randomUUID } from "node:crypto";
import { StringDecoder } from "node:string_decoder";
import { mkdir, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { canonicalJson } from "../../ledger/src/canonical.ts";
import {
  buildShareDocument,
  serializeShareDocument,
} from "./share-redaction.ts";
import { sha256Hex } from "../../ledger/src/sign.ts";
import {
  HARNESS_SETTINGS,
  HARNESS_TEXT_SETTINGS,
  expandHarnessPresetPatch,
  harnessPresetName,
  harnessSettingsView,
  harnessTextSettingsView,
  harnessTextSettingRejection,
  type HarnessSettingKey,
  type HarnessTextSettingKey,
} from "./harness-settings.ts";
import type { SessionView } from "./index.ts";
import { learnedRule, learnedRuleGroups } from "./learned-rules.ts";
import {
  measureBoard,
  scoreCases,
  unmeasuredMetrics,
} from "./harness-scores.ts";
import { mineRefinementEffects } from "./refinement-outcomes.ts";
import {
  parseTuiClientMessage,
  parseTuiProtocolMessage,
  serializeTuiProtocolMessage,
  tuiSnapshotFromWorkbench,
  tuiTranscriptPage,
  type TuiApprovalInput,
  type TuiDocumentsPanel,
  type TuiLedgerChain,
  type TuiLearnedPanel,
  type TuiPaletteCommand,
  type TuiProviderStatus,
  type TuiHealthCheck,
  type TuiHealthPanel,
  type TuiHealthState,
  type TuiToolsPanel,
  type TuiContextPanel,
  type TuiMemoryPanel,
  type TuiPolicyPanel,
  type TuiProjectsPanel,
  type TuiSessionCreateInput,
  type TuiRunState,
  type TuiRunsPanel,
  type TuiServerEvent,
  type TuiSnapshot,
  TUI_RUN_STATES,
} from "./tui-protocol.ts";

/** Threat-model note (F5, security review 2026-12-01): concurrent intent
 * execution is unbounded and each publish re-projects the full snapshot ,
 * a client flooding intents costs CPU and memory in proportion. This is a
 * known self-inflicted exposure accepted under the current threat model:
 * the client is the operator's own child process on the same machine, the
 * same operator who could run the workbench directly. The finding is
 * documented rather than mechanized; if the wire ever crosses a trust
 * boundary (remote clients, shared hosts), intent concurrency limits and
 * publish coalescing become mandatory machinery, not notes. */
/** The narrow read/write shape the transport needs, spelled out as methods
 * rather than `NodeJS.ReadableStream`/`WritableStream` because those interface
 * types do not declare the event emitter surface the framing depends on.
 * Production wiring passes the Rust child's stdio pipes (which satisfy this
 * structurally); tests pass in-memory streams. */
export type TuiTransportIo = {
  readonly input: {
    on(event: "data", listener: (chunk: Buffer | string) => void): unknown;
    on(event: "end" | "error", listener: () => void): unknown;
  };
  readonly output: {
    write(chunk: string): boolean;
    end(): void;
    on(event: "drain" | "error" | "close", listener: () => void): unknown;
  };
};

/** The cached provider projection shape the transport reads for provider
 * status, catalog and health aggregation. Declared once and shared between
 * the structural workbench type and the health aggregator so the contract
 * is a named boundary rather than a re-derived implementation type. */
export type TuiProviderModelsProjection = {
  activeProviderId: string | null;
  providers: readonly {
    id: string;
    name?: string;
    attached?: boolean;
    catalogStatus: "ready" | "unavailable" | "idle";
    models?: readonly {
      id: string;
      name: string;
      contextWindow?: number;
      /** Provider-reported output cap. Named `maxTokens` on the workbench
       * `Model`; the wire calls it `maxOutputTokens` to match the harness
       * setting of the same name. */
      maxTokens?: number;
      /** Provider-reported price strings, passed through verbatim. Never
       * parsed, normalized or defaulted here. */
      inputPrice?: string;
      outputPrice?: string;
      capabilities?: readonly string[];
    }[];
  }[];
};

/** The structural minimum of the Workbench the server executes against. The
 * real `Workbench` satisfies it; the shape is spelled out so the boundary the
 * protocol depends on is visible in one place. */
export type TuiTransportWorkbench = {
  configure?: import("./index.ts").Workbench["configure"];
  connectChatGpt?: import("./index.ts").Workbench["connectChatGpt"];
  start(
    prompt: string,
    model?: string,
    key?: string,
    project?: string,
    agent?: string,
  ): Promise<SessionView>;
  send(sessionId: string, prompt: string, key?: string): void;
  stopRun(sessionId: string): void;
  decide(
    holdId: string,
    decision: { kind: "approved" | "denied"; by: string; reason?: string },
  ): boolean;
  allViews(): readonly SessionView[];
  approvals(): readonly TuiApprovalInput[];
  subscribe(listener: () => void): () => void;
  /** Project access confirmation. Structural rather than imported so the
   * skill snapshot type does not leak into the transport surface; the wire
   * only ever carries the display-safe offer derived from it. */
  takeProjectPreview?(id:string): {runId:string; target?:import("./project-suggestion.ts").ProjectExcerpt | undefined} | undefined;
  editorChange?(id:string,path:string,expected:string):Promise<import("./project-editor.ts").EditorFile[]>;
  editorGit?(id:string):Promise<import("./project-editor.ts").EditorFile[]>;
  editorHistory?(id:string,seq:number):Promise<import("./project-editor.ts").EditorFile[]>;
  editorProposal?(id:string,targets:readonly import("./project-editor.ts").EditorTarget[]):Promise<import("./project-editor.ts").EditorReview>;
  stageProjectAnswer?(
    sessionId: string,
    path: string,
    first: number,
    last: number,
    confirmedDigest?: string,
  ): Promise<{ diff: string; digest: string; revision?: string }>;
  projectWorkspaceStatus?(): Promise<
    import("./project-workspace.ts").ProjectWorkspaceStatus | null
  >;
  projectWorkspaceDiff?(
    path: string,
  ): Promise<{ digest: string; file: { diff: string; operation: string } }>;
  applyProjectBatch?(id:string,runId:string,files:readonly (import("./project-suggestion.ts").ProjectSpan & {digest:string})[]):Promise<void>;
  projectBatchUndo?(id:string,seq:number,confirmed?:string):Promise<{digest:string;diff:string;count:number}>;
  applyProjectWorkspaceChange?(
    path: string,
    digest: string,
    sessionId?: string,
    revision?: string,
  ): Promise<{ alreadyApplied: boolean }>;
  confirmProjectAccess(
    projectRoot: string,
    skills: readonly {
      id: string;
      path: string;
      content: string;
      actualHash: string;
      lockedHash: string;
      drifted: boolean;
    }[],
    resolution?: RecoveryDecision,
  ): Promise<{
    readonly rootDigest: string;
    readonly restoredSessions: number;
  }>;
  /** Optional cached provider projection. Declared on the structural type so
   * the status derivation narrows with `typeof` rather than an unchecked cast;
   * absent on a workbench that cannot report provider state. */
  providerModelsProjection?(): TuiProviderModelsProjection;
  /** Managed workspace state for one session: files plus the operation
   * history. Synchronous in-memory read; the documents panel renders this
   * directly and only the diff previews go through the async cache. Absent
   * on a workbench that cannot report workspace state. */
  workspace?(id: string): {
    readonly files: Readonly<Record<string, string>>;
    readonly operations: readonly {
      readonly id: string;
      readonly kind: "write" | "delete" | "undo";
      readonly path: string;
      readonly before: string | null;
      readonly after: string | null;
      readonly at: string;
      readonly digest: string;
      readonly undoes?: string;
    }[];
  };
  /** Numeric harness run limits as resolved, a copy. Synchronous shallow
   * read; absent on a workbench that cannot report harness state. */
  harnessSettings?(): Record<string, number>;
  /** Text selections (currently just the reviewer model), a copy. */
  harnessTextSettings?(): Record<string, string>;
  /** Ledger mutation revision counter: changes only after a signed ledger
   * append has been persisted. The cache refresh keys on it exactly like
   * the TypeScript surface does. Absent on a workbench that cannot report
   * ledger state; the wire then carries no chains rather than guesses. */
  ledgerRevision?(): number;
  /** Every record of one workspace chain with its per-record verdict, the
   * same read the operator surfaces use. Async because verification walks
   * the chain cryptographically; the transport never calls it inside the
   * synchronous snapshot path. */
  ledgerStatus?(workspace: string): Promise<
    | {
        readonly records: readonly {
          readonly id: string;
          readonly seq: number;
          readonly hash: string;
          readonly status: "verified" | "corrupt" | "unverified";
          readonly reason?: string;
        }[];
        readonly result: { readonly head: string };
        readonly keyError?: string;
        /** The signed chain entries in chain order, the mining input the
         *  learned-rules surface is derived from. Server-side only by
         *  design: record bodies never cross the wire, so the transport
         *  mines in the same verification pass the chains come from and
         *  ships only the derived output. Absent on a workbench that can
         *  report verdicts but not entries; the learned surface is then
         *  absent too, never fabricated rows. */
        readonly entries?: readonly {
          readonly body: unknown;
          readonly seq?: number;
        }[];
      }
    | undefined
  >;
  /** Workspace-scoped run rows derived from live session activity, the same
   * read the TS surface's runs view consumes. Synchronous in-memory read;
   * absent on a workbench that cannot report run state, the wire then
   * carries no runs panel rather than fabricated rows. */
  runs?(): readonly {
    readonly id: string;
    readonly runId: string;
    readonly sessionId: string;
    readonly model: string;
    readonly provider?: string;
    readonly status: string;
    readonly state: string;
    readonly progress: number | null;
    readonly createdAt: string;
    readonly updatedAt: string | undefined;
    readonly durationMs: number | null;
    readonly steps: number;
    readonly legacy: boolean;
    readonly reconcileRequired: boolean;
  }[];
  /** Connector consent state, the same read the TypeScript health surface
   * uses for its connectors check. Synchronous in-memory read; absent on a
   * workbench that cannot report connectors, the connectors check then
   * reports unmeasured rather than a guessed pass. */
  connectionState?(): {
    readonly connectors: readonly {
      readonly id: string;
      readonly name?: string;
      readonly builtin?: boolean;
      readonly tools?: readonly unknown[];
      readonly consentState?: string;
    }[];
  };
  /** Managed documents across every session workspace, the same read the
   *  TS memoryLines() view consumes for its managed-documents count.
   *  Synchronous in-memory read; absent on a workbench that cannot report
   *  documents, the memory panel then carries no panel at all rather than
   *  a zero. */
  documentsList?(): readonly unknown[];
  /** The agents catalog: presets plus custom profiles. The wire carries
   *  only id/description rows of the runtime catalog and the profile ids
   *  plus positive context limits for the context panel; system prompts
   *  and limit internals never cross. Absent on a workbench that cannot
   *  report agents. */
  agents?(): {
    readonly agents: readonly {
      readonly id: string;
      readonly description: string;
    }[];
    readonly profiles: readonly {
      readonly id: string;
      readonly maxContextTokens?: number;
    }[];
  };
  /** The persisted project catalog, newest first, exactly as the TS
   *  projects view consumes it. Absent on a workbench that cannot report
   *  projects, the wire then carries no projects panel and no project
   *  catalog rows, never empty arrays. */
  listProjects?(): readonly {
    readonly id: string;
    readonly name: string;
    readonly root: string;
    readonly updatedAt: string;
  }[];
  /** Local-node agent revocation read, the same read the workbench exposes
   * for its proxy gate. Synchronous; absent on a workbench that cannot
   * report revocation state, the agent revocation check then reports
   * unmeasured with the fleet-unavailable wording rather than a pass. */
  isAgentRevoked?(agentId: string): boolean;
  /** Session metadata mutation (rename/pin/archive/tags). Sync, validates
   * through sessionPatch, throws unknown session, returns the updated
   * view. Absent on a workbench that cannot mutate sessions. */
  patchSession?(id: string, body: Record<string, unknown>): unknown;
  /** Session-scoped model override, the selectSessionModel mutation:
   * settle-state, provider-identity and catalog refusals live inside it
   * with their TS-verbatim messages. Async because the session catalog
   * resolution is async. Absent on a workbench that cannot mutate session
   * models. */
  selectSessionModel?(id: string, modelId: string): Promise<unknown>;
  /** Local agent revocation, the revokeAgent mutation: drops local
   * grants through the identity issuer, cancels every running session
   * of the agent and appends signed agent_revoke workspace evidence per
   * affected session. Returns the real counts the success notice names.
   * Absent on a workbench that cannot revoke agents. */
  revokeAgent?(
    agentId: string,
    by: string,
  ): Promise<{ droppedGrants: number; stoppedSessions: string[] }>;
  /** The tool catalog exactly as the TypeScript surface reads it: scope
   *  plus redacted rows, secrets already scrubbed inside toolCatalog. The
   *  wire projection reuses this output verbatim because the redaction
   *  already happened inside it; rebuilding the catalog here would bypass
   *  that contract. Session-scoped when an id is given. Absent on a
   *  workbench that cannot report tools, the wire then carries no tools
   *  panel at all, never an empty array. */
  availableTools?(id?: string): {
    readonly scope: string;
    readonly tools: readonly {
      readonly id: string;
      readonly name: string;
      readonly description: string;
      readonly inputSchema?: unknown;
      readonly source: string;
      readonly klass: string;
      readonly capturedUndo: boolean;
    }[];
  };
  planRecoveryJob?(
    id: string,
    input: { readonly jobId: string; readonly selection: unknown },
  ): Promise<unknown>;
  recoveryJobStatus?(id: string, jobId: string): Promise<unknown>;
  editDocument?(
    id: string,
    input: {
      readonly path: string;
      readonly content: string;
      readonly expectedRevision: string | null;
    },
    operator: "tui-operator",
  ): Promise<unknown>;
  branch?(
    id: string,
    body: {
      readonly seq: number;
      readonly snapshotDocuments: boolean;
      readonly idempotencyKey: string;
    },
  ): Promise<unknown>;
  applyRecoveryJob?(
    id: string,
    input: {
      readonly jobId: string;
      readonly planDigest: string;
      readonly approved: boolean;
    },
    operator: "tui-operator",
  ): Promise<unknown>;
  /** Strict ledger verification read: THROWS when the chain fails
   * verification, that throw IS the export gate's refusal. Returns
   * verified entries plus the verification report. Undefined when the
   * workspace has no managed documents at all. */
  ledger?(workspace: string): Promise<
    | {
        readonly entries: readonly unknown[];
        readonly result: unknown;
      }
    | undefined
  >;
  /** Document content read: documentView shape, content is null when the
   * document does not exist, never invented. */
  document?(
    id: string,
    path: string,
  ): {
    readonly content: string | null;
    readonly bytes: number;
    readonly revision: string | null;
  };
  /** Context compaction. Sync (never async, the summary path is a
   * separate call the wire does not expose); throws on unknown session or
   * an active run. Returns the CompactionResult shape. */
  compact?(id: string): {
    readonly summary: string;
    readonly retainedMessageIds: readonly string[];
    readonly omittedMessageCount: number;
    readonly createdAt: string;
  };
  /** The undo preview the operator surfaces confirm against, exactly the
   * read the TypeScript surface runs before `/undo`. Async because it
   * verifies signed evidence; throws on evidence mismatch. Absent on a
   * workbench that cannot run workspace mutations, undo intents are then
   * rejected honestly rather than pretending a mutation path exists. */
  undoPreview?(
    sessionId: string,
    operationId: string,
  ): Promise<{
    readonly operationId: string;
    readonly path: string;
    readonly canApply: boolean;
    readonly reason?: string;
    readonly before: string | null;
    readonly after: string | null;
  }>;
  /** The signed workspace undo itself. Serialized inside the workbench,
   * re-previews itself and appends signed evidence; the transport never
   * weakens that discipline. Absent under the same rule as undoPreview. */
  undo?(
    sessionId: string,
    operationId: string,
    operator?: "web-operator" | "tui-operator",
  ): Promise<unknown>;
  /** Numeric harness limit patch. The workbench validates keys and CLAMPS
   * values silently, the transport therefore validates ranges against the
   * HARNESS_SETTINGS spec itself before calling, so out-of-range input is
   * rejected rather than clamped into a different value than the operator
   * typed. Absent on a workbench that cannot mutate harness state. */
  patchHarnessSettings?(body: Record<string, unknown>): unknown;
  /** The harness proposal gate. Absent on a workbench without a harness. */
  harnessProgress?(): string;
  harnessStyle?(command: string, value?: string): {
    readonly digest: string;
    readonly notice: string;
    readonly lines: readonly string[];
  };
  pendingApprovalsFor?(sessionId: string): Promise<Parameters<typeof harnessItems>[0]>;
  approveHarnessProposal?(sessionId: string, digest: string): Promise<unknown>;
  rejectHarnessProposal?(sessionId: string, digest: string, reason?: string): Promise<unknown>;
  /** Text selection patch (currently refinementModel). Validates strictly ,
   * empty string is the honest unset selection, never a rejection. Absent
   * under the same rule as patchHarnessSettings. */
  patchHarnessTextSettings?(body: Record<string, unknown>): unknown;
};

export type TuiTransportServerOptions = {
  readonly projectEditor?:import("./project-editor.ts").ProjectEditor;
  /** Transcript page bound; defaults to the protocol default inside the
   * snapshot adapter. The server never loads more than one page into a
   * snapshot. */
  readonly transcriptLimit?: number;
  /** Session to project before the first intent arrives. The CLI validates
   * existence at startup; the server still tolerates a stale id the same way
   * it treats any missing explicit selection: the newest session is projected
   * instead, so a deleted conversation never wedges the client on a blank
   * surface. */
  readonly initialSessionId?: string;
  readonly palette?: readonly TuiPaletteCommand[];
  readonly diagnostics?: readonly string[];
  /** A pending project-access offer. The server keeps the full material ,
   * including skill content, in memory and publishes only the display-safe
   * projection on the wire. The offer leaves the snapshot when the operator
   * decides through `project.decide`: confirmed executes
   * `confirmProjectAccess` with the held material, refused drops the offer.
   * Either way the decision is exactly-once; a second intent finds no offer
   * and is rejected honestly. */
  readonly projectOffer?: {
    readonly root: string;
    readonly skills: readonly {
      id: string;
      path: string;
      content: string;
      actualHash: string;
      lockedHash: string;
      drifted: boolean;
    }[];
    readonly sandbox: string;
  };
  /** Provider status override. When absent, the server derives the status
   * from the workbench's cached provider projection when it exposes one, and
   * otherwise reports unavailable rather than guessing. */
  readonly provider?: TuiProviderStatus;
};

export type TuiTransportServer = {
  /** Stop listening, unsubscribe from the workbench and end the output
   * stream. Idempotent. */
  close(): void;
};

/** Read the cached provider projection without probing the network. A
 * workbench that does not expose the projection is reported as unavailable:
 * publishing a guessed ready state would be a lie on the wire. */
function providerStatus(
  app: TuiTransportWorkbench,
  override: TuiProviderStatus | undefined,
): TuiProviderStatus {
  if (override) return override;
  const probe = app.providerModelsProjection;
  if (typeof probe !== "function") return { status: "unavailable" };
  try {
    const projection = probe.call(app);
    const active = projection.providers.find(
      (provider) => provider.id === projection.activeProviderId,
    );
    if (!active) return { status: "setup-required" };
    if (active.catalogStatus === "ready")
      return { providerId: active.id, status: "ready" };
    return {
      providerId: active.id,
      status: "unavailable",
      detail: "provider catalog is not ready",
    };
  } catch {
    return { status: "unavailable" };
  }
}

const bounded = (error: unknown): string =>
  (error instanceof Error ? error.message : String(error)).slice(0, 500);

/** The production TUI transport server: one versioned R0 protocol peer over
 * a pair of byte streams, executing validated operator intents against a real
 * Workbench and streaming projection diffs driven by `subscribe`
 * invalidation. NDJSON framing: one envelope per line in both directions.
 *
 * Ownership boundary, deliberately narrow: the server owns the projection
 * (which session is projected) and the intent execution path. It does not
 * render, does not own palette execution or view selection (client render
 * context), does not probe providers, and never polls: every projection
 * event originates in a Workbench invalidation or an executed intent. */
/** Maximum queued wire bytes before the server drops a client that cannot
 * keep up (R25): the alternative is memory growing invisibly for the length
 * of a stuck client, and dropping superseded events is not available, the
 * streaming invariant requires either a full snapshot or every granular
 * event. Exported so tests can pump to the cap without magic numbers. */
export const TUI_WIRE_QUEUE_MAX_BYTES = 8 * 1024 * 1024;
/** Connect one public preset. The catalog read is the key check, and a failed
 *  attempt keeps the previous configuration. Errors never carry the key. */
async function connectPreset(
  app: Pick<TuiTransportWorkbench, "configure">,
  providerId: string,
  apiKey: string,
  fetcher: typeof fetch = fetch,
): Promise<void> {
  if (typeof app.configure !== "function")
    throw new Error("this workbench cannot connect providers");
  // OpenAI is not a compatible preset: it goes through its Responses adapter,
  // the same descriptor an OPENAI_API_KEY in the environment uses.
  if (providerId === "openai") {
    const descriptor = CONFIGURABLE_PROVIDER_DESCRIPTORS.find(
      (entry) => entry.providerId === "openai" && entry.transport === "openai-responses",
    );
    if (!descriptor?.endpoint || !descriptor.model)
      throw new Error("OpenAI is missing from the provider manifest.");
    if (!apiKey) throw new Error("OpenAI needs an API key.");
    try {
      await app.configure({
        providerId: descriptor.providerId,
        transport: descriptor.transport,
        baseUrl: descriptor.endpoint,
        auth: { kind: "api-key", apiKey },
        model: descriptor.model,
      });
    } catch (error) {
      const message = error instanceof Error ? error.message : "connection failed";
      throw new Error(`Could not connect OpenAI: ${message.replaceAll(apiKey, "[key]")}`);
    }
    return;
  }
  const preset = PROVIDER_PRESETS.find((entry) => entry.id === providerId);
  if (!preset) throw new Error("Unknown provider, nothing changed.");
  const keyless = ("local" in preset && preset.local) || preset.id === "pollinations" || preset.id === "puter";
  if (!apiKey && !keyless) throw new Error(`${preset.name} needs an API key.`);
  // OpenRouter lists models to anyone, so its key is checked on its own route.
  if (preset.id === "openrouter") {
    const check = await fetcher(`${preset.baseUrl}/key`, {
      headers: { authorization: `Bearer ${apiKey}` },
      signal: AbortSignal.timeout(15_000),
    }).catch(() => {
      throw new Error("Could not reach OpenRouter. Check your connection, nothing changed.");
    });
    if (!check.ok) throw new Error(`OpenRouter refused that key (${check.status}), nothing changed.`);
  }
  try {
    // Keyless endpoints still receive a placeholder, as the loopback path does.
    await app.configure({ baseUrl: preset.baseUrl, apiKey: apiKey || "local-only", kind: preset.kind });
  } catch (error) {
    const message = error instanceof Error ? error.message : "connection failed";
    throw new Error(
      `Could not connect ${preset.name}: ${apiKey ? message.replaceAll(apiKey, "[key]") : message}`,
    );
  }
}

/** Inbound pending-input cap (F1, security review 2026-12-01): output had
 * the stream-debt cap since r22b but input accumulation was unbounded, a
 * newline-less stream or one giant line grew memory until the host died.
 * 1 MiB is generous: the largest legitimate intent is a session.create
 * prompt at TUI_DEFAULT_PROMPT_MAX_CHARACTERS (32000) plus envelope, and
 * even a batch of mutation intents never approaches this. Anything beyond
 * is a peer that is not speaking the protocol. */
export const TUI_WIRE_INPUT_MAX_BYTES = 1024 * 1024;

export function createTuiTransportServer(
  app: TuiTransportWorkbench,
  io: TuiTransportIo,
  options: TuiTransportServerOptions = {},
): TuiTransportServer {
  const input = io.input;
  const output = io.output;

  let closed = false;
  const pendingWrites: string[] = [];
  // Bytes handed to the stream since its last drain. Node streams consume a
  // chunk even when write() returns false, so the queue above only ever
  // holds lines a single flush could not start; the real exposure R25 named
  // is everything the stream itself buffers for a client that stopped
  // reading. Drain is the reader's proof of catching up: it resets the debt.
  let streamDebt = 0;
  const flushWrites = () => {
    if (closed) {
      pendingWrites.length = 0;
      streamDebt = 0;
      return;
    }
    while (pendingWrites.length) {
      const line = pendingWrites[0]!;
      let accept = false;
      try {
        accept = output.write(line);
      } catch {
        close();
        return;
      }
      pendingWrites.shift();
      streamDebt += Buffer.byteLength(line);
      // Backpressure honesty: when the stream is full the remaining lines
      // stay queued and resume on drain; nothing is silently dropped.
      if (!accept) return;
    }
  };
  output.on("drain", () => {
    streamDebt = 0;
    flushWrites();
  });

  // The queue is bounded (R25): a client that cannot keep up is dropped
  // explicitly rather than buffered without bound. 8 MiB of queued wire
  // bytes is two orders of magnitude above anything an interactive session
  // produces, only the pathological case (a stopped or stalled client)
  // ever hits it. Nothing is dropped under the cap: the drain discipline
  // above stands unchanged.
  const closeForOverflow = () => {
    // One final best-effort direct write, bypassing the queue: a client
    // that is merely slow may still read the reason before the close; a
    // client that is truly stuck never reads it, and the write failing
    // changes nothing, close either way.
    try {
      const line = serializeTuiProtocolMessage({
        type: "diagnostic",
        message:
          "wire queue overflow, client not keeping up, connection closed",
      });
      parseTuiProtocolMessage(line);
      output.write(`${line}
`);
    } catch {
      // The stream is already untrustworthy; the close carries the signal.
    }
    close();
  };

  // Encode every outgoing event through the versioned codec and validate the
  // line before it crosses the boundary: a server bug that produced a malformed
  // envelope fails here, in process, instead of corrupting the client.
  const emit = (event: TuiServerEvent) => {
    if (closed) return;
    const line = serializeTuiProtocolMessage(event);
    parseTuiProtocolMessage(line);
    pendingWrites.push(`${line}\n`);
    flushWrites();
    if (!closed && streamDebt > TUI_WIRE_QUEUE_MAX_BYTES) closeForOverflow();
  };

  const reject = (error: unknown, code: string, idempotencyKey?: string) => {
    emit({
      type: "intent.rejected",
      ...(idempotencyKey === undefined ? {} : { idempotencyKey }),
      error: { code, message: bounded(error) },
    });
  };

  // The projected session is server-owned. An explicit selection wins while
  // the session exists; otherwise the newest session is projected, or none.
  let activeSessionId: string | undefined = options.initialSessionId;
  const projectedSessionId = (): string | undefined => {
    const views = app.allViews();
    if (
      activeSessionId !== undefined &&
      views.some((view) => view.id === activeSessionId)
    )
      return activeSessionId;
    return views.at(-1)?.id;
  };

  // Only an operator reviewing a file gets a single-use token. Keep the
  // actual path and digest server-side, outside model tools and session history.
  type AutoReview = {
    id:string;
    runId:string;
    remaining: readonly import("./project-suggestion.ts").ProjectSpan[];
    count:number;
  };
  let reviewed:
    | {
        path: string;
        digest: string;
        token: string;
        sourceSession?: string | undefined;
        undo?:{id:string;seq:number};
        message?:string;
        studio?:{id:string;review:import("./project-editor.ts").EditorReview;apply?:()=>Promise<void>};
        all?: { token:string; files: (import("./project-suggestion.ts").ProjectSpan & {digest:string})[] };
        proposal?: { id: string; first: number; last: number; batch?:AutoReview };
      }
    | undefined;
  // The offer is consumed once. Skill content stays in this process.
  let pendingOffer = options.projectOffer;
  let recovery:
    | { offer: NonNullable<typeof pendingOffer>; token: string; preview: string }
    | undefined;
  async function openReviewedProject(
    offer: NonNullable<typeof pendingOffer>,
    decision?: RecoveryDecision,
  ) {
    try {
      await app.confirmProjectAccess(offer.root, offer.skills, decision);
    } catch (error) {
      if (!(error instanceof RecoveryConflict)) throw error;
      recovery = { offer, token: randomUUID(), preview: error.preview };
      publish();
      emit({
        type: "project.reviewed",
        recovery: true,
        token: recovery.token,
        message: error.review,
      });
      return;
    }
    publish();
    if (decision)
      emit({
        type: "project.reviewed",
        message: "Recovery complete. Project ready.",
      });
  }
  const offerWire = () =>
    pendingOffer === undefined
      ? undefined
      : {
          root: pendingOffer.root,
          skills: pendingOffer.skills.map((skill) => skill.id),
          drifted: pendingOffer.skills
            .filter((skill) => skill.drifted)
            .map((skill) => ({
              id: skill.id,
              lockedHash: skill.lockedHash,
              actualHash: skill.actualHash,
            })),
          sandbox: pendingOffer.sandbox,
        };

  // The model catalog rides every snapshot rather than a dedicated event:
  // it changes only when the provider attachment changes, which already
  // forces a full publish, so a granular catalog event would add a second
  // truth for the same fact. Only the attached provider carries models ,
  // idle providers are picker rows, not payload.
  const catalogWire = () => {
    const probe = app.providerModelsProjection;
    if (typeof probe !== "function") return undefined;
    try {
      const projection = probe.call(app);
      return projection.providers.map((provider) => ({
        id: provider.id,
        name: provider.name ?? provider.id,
        attached: provider.attached ?? false,
        catalogStatus: provider.catalogStatus,
        models: (provider.models ?? []).map((model) => ({
          id: model.id,
          name: model.name,
          ...(model.contextWindow === undefined
            ? {}
            : { contextWindow: model.contextWindow }),
          // Additive R0 fields. Each rides only when the provider actually
          // reported it: a model without a published price or output cap
          // stays absent rather than carrying a zero or a guess, because
          // the picker renders "unknown" from absence and a fabricated
          // value would be indistinguishable from a measured one.
          ...(model.maxTokens === undefined
            ? {}
            : { maxOutputTokens: model.maxTokens }),
          ...(model.inputPrice === undefined
            ? {}
            : { inputPrice: model.inputPrice }),
          ...(model.outputPrice === undefined
            ? {}
            : { outputPrice: model.outputPrice }),
          ...(model.capabilities === undefined
            ? {}
            : { capabilities: model.capabilities }),
        })),
      }));
    } catch {
      return undefined;
    }
  };

  // The usage panel aggregates exactly what the transcript window carries:
  // provider-reported usage events, harness-reviewer spend excluded, absent
  // numbers never flattened to zero. The window is the server's trimmed view,
  // so the panel shares its honesty limit with the transcript.
  const usageWire = () => {
    const sessionId = projectedSessionId();
    if (sessionId === undefined) return undefined;
    const view = app.allViews().find((candidate) => candidate.id === sessionId);
    if (view === undefined) return undefined;
    const records = view.events
      .filter(
        (event) =>
          event.kind === "usage" && event.payload?.source !== "harness",
      )
      .map((event) => {
        const payload = event.payload ?? {};
        const number = (key: string): number | undefined =>
          typeof payload[key] === "number" &&
          Number.isFinite(payload[key] as number) &&
          (payload[key] as number) >= 0
            ? (payload[key] as number)
            : undefined;
        return {
          seq: event.seq,
          at: event.at,
          ...(typeof payload.model === "string"
            ? { model: payload.model }
            : {}),
          ...(number("prompt_tokens") === undefined
            ? {}
            : { inputTokens: number("prompt_tokens") }),
          ...(number("completion_tokens") === undefined
            ? {}
            : { outputTokens: number("completion_tokens") }),
          ...(number("total_tokens") === undefined
            ? {}
            : { totalTokens: number("total_tokens") }),
          ...(number("cost") === undefined ? {} : { cost: number("cost") }),
        };
      });
    const tokenRecords = records.filter(
      (record) => record.totalTokens !== undefined,
    );
    const costRecords = records.filter((record) => record.cost !== undefined);
    return {
      sessionId,
      records,
      ...(tokenRecords.length === 0
        ? {}
        : {
            totalTokens: tokenRecords.reduce(
              (sum, record) => sum + (record.totalTokens ?? 0),
              0,
            ),
          }),
      ...(costRecords.length === 0
        ? {}
        : {
            totalCost: costRecords.reduce(
              (sum, record) => sum + (record.cost ?? 0),
              0,
            ),
          }),
      recordCount: records.length,
    };
  };

  // --- Ledger wire surface -------------------------------------------------
  // Verification is async (verifyChainRecords walks the chain
  // cryptographically) while snapshotFor is synchronous. The shape that
  // resolves it is the one the TypeScript surface already uses: an async
  // refresh keyed on the workbench's ledgerRevision fills a cache, and the
  // synchronous wire read renders only the cache. This module uses
  // ledgerStatus rather than the strict ledger() read because the wire type
  // is designed around per-record verdicts, unverified records under a
  // keyError are carried honestly instead of hiding the chain.
  //
  // Cache states:
  //  - revision === -1: the workbench exposes no ledger read at all; the
  //    wire carries no chains (the field is absent), never fabricated rows.
  //  - refreshedRevision !== current revision: verification is pending; the
  //    field is absent rather than serving counts computed against a chain
  //    that has since mutated. The refresh completes in microtasks and
  //    republishes, so the absent window is bounded and self-healing.
  let ledgerCache: readonly TuiLedgerChain[] = [];
  let ledgerCacheRevision = -2; // never equal to a real revision (>= 0)
  let ledgerCacheKey = "";
  // The learned-rules surface is mined in the same verification pass the
  // chains come from: identical input (the verified entries per workspace),
  // identical cache key (the ledger revision plus the workspace set), so a
  // second walk or a second key would only drift the two surfaces apart.
  // `undefined` in the cache means the workbench could not expose entries
  // for mining on this pass; the panel is then absent from the wire, never
  // fabricated rows.
  let learnedCache: TuiLearnedPanel | undefined = undefined;
  // Serialization tail: one refresh in flight at a time, a newer revision
  // requested mid-flight re-verifies afterwards, and the publish of fresh
  // rows rides the same tail so completions can never interleave.
  let ledgerRefreshTail: Promise<void> = Promise.resolve();
  let ledgerRefreshRunning = false;
  let ledgerRefreshWanted = false;

  // Record rows per chain are bounded at the newest 50. The wire records
  // are evidence indexes (id/seq/hash/status), never bodies; the bound
  // mirrors the panel's reading shape, newest records are what an operator
  // inspects live, without shipping unbounded history down a line-based
  // protocol on every republish.
  const LEDGER_WIRE_RECORD_LIMIT = 50;

  const ledgerCapable = (): boolean =>
    typeof app.ledgerRevision === "function" &&
    typeof app.ledgerStatus === "function";

  // A workspace set change re-verifies too: sessions sharing a ledger chain
  // are the only enumeration the server has, and a session can appear
  // without any append landing in the same revision window.
  const workspaceKey = () =>
    [...new Set(app.allViews().map((view) => view.workspace))].sort().join(" ");

  const ledgerStale = (): boolean => {
    if (!ledgerCapable()) return false;
    return (
      app.ledgerRevision!() !== ledgerCacheRevision ||
      workspaceKey() !== ledgerCacheKey
    );
  };

  const ledgerWire = (): readonly TuiLedgerChain[] | undefined => {
    if (!ledgerCapable()) return undefined;
    if (ledgerStale()) return undefined;
    return ledgerCache;
  };

  // The learned panel rides exactly the cache discipline the chains do:
  // synchronous wire read over the revision-keyed cache, absent whenever
  // the chains are absent. No separate revision comparison exists because
  // the cache is written by the same pass that writes the chains; the
  // publish loop's ledger comparison therefore already carries every
  // learned change, which is the honest minimum republish discipline.
  const learnedWire = (): TuiLearnedPanel | undefined => {
    if (!ledgerCapable()) return undefined;
    if (ledgerStale()) return undefined;
    return learnedCache;
  };

  const refreshLedger = () => {
    if (!ledgerCapable() || closed) return;
    if (ledgerRefreshRunning) {
      ledgerRefreshWanted = true;
      return;
    }
    ledgerRefreshRunning = true;
    const revision = app.ledgerRevision!();
    ledgerRefreshTail = ledgerRefreshTail
      .then(async () => {
        // Workspaces are enumerated through the session views: every managed
        // workspace has at least one session, and dedupe keeps one chain per
        // workspace even when sessions share one.
        const workspaces = [
          ...new Set(app.allViews().map((view) => view.workspace)),
        ];
        const chains: TuiLedgerChain[] = [];
        // The learned-rules mining rides this same pass because its input is
        // exactly the verification output this pass produces. The TypeScript
        // surface keys its proofs by SESSION, not workspace: two sessions
        // sharing one workspace chain count that chain twice in the learned
        // aggregation and the verified total, while the harness score cases
        // deduplicate by the workspace the first entry names. The session
        // enumeration here mirrors that exactly, including the duplication;
        // the per-workspace memo only avoids walking one chain twice, it
        // never changes what counts.
        const sessions = app.allViews();
        const statusByWorkspace = new Map<
          string,
          Awaited<ReturnType<NonNullable<typeof app.ledgerStatus>>> | null
        >();
        const learnedRules: {
          readonly workspaceId8: string;
          readonly tool: string;
          readonly klass: string;
          readonly decision: string;
          readonly rationale: string;
          readonly repeats: number;
          readonly seqs: readonly number[];
        }[] = [];
        const learnedWorkspaces: {
          readonly workspaceId8: string;
          readonly verified: number;
          readonly zeroState: string;
        }[] = [];
        const scoreChains: {
          workspace: string | undefined;
          entries: readonly { readonly body: unknown; readonly seq?: number }[];
        }[] = [];
        const flatEntries: { readonly body: unknown; readonly seq?: number }[] =
          [];
        let verifiedTotal = 0;
        let miningPossible = true;
        for (const view of sessions) {
          const workspace = view.workspace;
          let status = statusByWorkspace.get(workspace);
          if (status === undefined) {
            try {
              status = (await app.ledgerStatus!(workspace)) ?? null;
            } catch {
              status = null;
            }
            statusByWorkspace.set(workspace, status);
          }
          if (status === null || status === undefined) continue;
          if (status.entries === undefined) {
            // The workbench reports verdicts but not the entries they were
            // computed over: mining input does not exist, so the whole
            // surface is absent rather than partially mined.
            miningPossible = false;
            continue;
          }
          // The TypeScript proofs hold only entries the strict ledger()
          // read returned, and that read throws unless every record
          // verifies. Mining from per-record-filtered entries instead
          // would teach rules from evidence the operator surface itself
          // refuses to trust, so a chain with any non-verified record
          // contributes nothing here, exactly like the strict read.
          if (
            status.entries.length !== status.records.length ||
            status.records.some((record) => record.status !== "verified")
          )
            continue;
          const entries = status.entries;
          const groups = learnedRuleGroups(entries);
          for (const group of groups) {
            const rule = learnedRule(group);
            learnedRules.push({
              workspaceId8: view.id.slice(0, 8),
              tool: group.tool,
              klass: group.klass,
              decision: rule.decision,
              rationale: rule.rationale ?? "",
              repeats: group.repeats,
              seqs: group.seqs,
            });
          }
          learnedWorkspaces.push({
            workspaceId8: view.id.slice(0, 8),
            verified: entries.length,
            zeroState: entries.length
              ? `0 recurring refusals across ${entries.length} verified ${entries.length === 1 ? "entry" : "entries"}.`
              : "0 verified entries, so no refusal has been observed and no rule was mined.",
          });
          verifiedTotal += entries.length;
          scoreChains.push({
            workspace: entries.length > 0 ? workspace : undefined,
            entries,
          });
          flatEntries.push(...entries);
        }
        for (const workspace of workspaces) {
          try {
            // Reuse the verification the mining pass already ran for this
            // workspace: one walk, two projections. A workspace with no
            // session view is impossible here because workspaces are
            // enumerated from the same views, so a missing memo entry is a
            // defect, not a state to read again.
            const status = statusByWorkspace.get(workspace) ?? undefined;
            if (status === undefined || status === null) continue;
            const records = status.records;
            // The tail of the chain is the live surface; the bound drops
            // oldest records first, and the count fields still report the
            // whole chain so nothing is silently narrowed.
            const shown = records.slice(-LEDGER_WIRE_RECORD_LIMIT);
            chains.push({
              workspace,
              entries: records.length,
              verified: records.filter((record) => record.status === "verified")
                .length,
              corrupt: records.filter((record) => record.status === "corrupt")
                .length,
              unverified: records.filter(
                (record) => record.status === "unverified",
              ).length,
              head: status.result.head,
              ...(records.length === 0
                ? {}
                : { headSeq: records[records.length - 1]!.seq }),
              records: shown.map((record) => ({
                id: record.id,
                seq: record.seq,
                hash: record.hash,
                status: record.status,
                ...(record.reason === undefined
                  ? {}
                  : { reason: record.reason.slice(0, 240) }),
              })),
              ...(status.keyError === undefined
                ? {}
                : { keyError: status.keyError.slice(0, 240) }),
            });
          } catch {
            // A workspace whose verification throws contributes no chain at
            // all: omitting it is the honest answer because the wire type
            // carries counts-as-verification-output, and a failed walk has
            // no counts to report. The other chains still ride.
          }
        }
        if (closed) return;
        ledgerCache = chains;
        ledgerCacheRevision = revision;
        ledgerCacheKey = workspaces.sort().join(" ");
        if (!miningPossible) {
          learnedCache = undefined;
        } else {
          // Score the deduplicated cases exactly like the TypeScript
          // verifiedScoreCases: one case chain per workspace, the first
          // session to carry it wins, an empty chain keys on the session
          // id the way the TypeScript fallback does, unreachable here in
          // practice because workspace names derive from session ids, but
          // the fallback exists so the dedupe key is never a guess.
          const seenWorkspaces = new Set<string>();
          const deduped: { readonly body: unknown; readonly seq?: number }[] =
            [];
          for (const chain of scoreChains) {
            if (chain.workspace !== undefined) {
              if (seenWorkspaces.has(chain.workspace)) continue;
              seenWorkspaces.add(chain.workspace);
            }
            deduped.push(...chain.entries);
          }
          const board = measureBoard(scoreCases(deduped), "");
          // The rollback-candidate sentence: the newest STANDING refinement
          // activation across the same flat, session-keyed entry list the
          // TypeScript ledger tab reads (not deduplicated there either).
          // No activation means no sentence, never a fabricated one.
          let rollbackCandidate: string | undefined;
          const newest = mineRefinementEffects(flatEntries).sort(
            (a, b) => b.activationSeq - a.activationSeq,
          )[0];
          if (newest !== undefined && newest.status === "activated") {
            const short = newest.digest ? newest.digest.slice(0, 8) : null;
            const breaches = newest.effect.guardrailBreaches;
            const unmeasured = newest.effect.unmeasuredGuardrails;
            if (breaches.length > 0)
              rollbackCandidate = `Rollback candidate: ${short ?? "activation"} at seq ${newest.activationSeq} regressed ${breaches.join(", ")}.`;
            else if (unmeasured.length > 0)
              rollbackCandidate = `Last activation ${short ?? "at seq " + newest.activationSeq}: ${unmeasured.join(", ")} unmeasured, so no pass is claimed.`;
            else
              rollbackCandidate = `Last activation ${short ?? "at seq " + newest.activationSeq}: no guardrail regressed.`;
          }
          // Bounded like every other panel surface: the rule list caps at
          // the same count the ledger record rows do, totalRules reports
          // the honest whole so a truncated list is never indistinguishable
          // from a complete one, and the per-rule seqs cap identically.
          const LEARNED_WIRE_RULE_LIMIT = 50;
          const LEARNED_WIRE_SEQ_LIMIT = 50;
          learnedCache = {
            rules: learnedRules
              .slice(0, LEARNED_WIRE_RULE_LIMIT)
              .map((rule) => ({
                ...rule,
                seqs: rule.seqs.slice(0, LEARNED_WIRE_SEQ_LIMIT),
              })),
            totalRules: learnedRules.length,
            workspaces: learnedWorkspaces,
            verifiedCount: verifiedTotal,
            scores: {
              verdict: board.verdict,
              reasons: board.reasons,
              caseCount: board.caseCount,
              unmeasured: unmeasuredMetrics(board),
              ...(rollbackCandidate === undefined ? {} : { rollbackCandidate }),
            },
          };
        }
        ledgerRefreshRunning = false;
        // Rows changed while verification ran: the cache just written is
        // already stale, so verify once more rather than publishing counts
        // against the wrong chain.
        if (ledgerRefreshWanted || app.ledgerRevision!() !== revision) {
          ledgerRefreshWanted = false;
          refreshLedger();
          return;
        }
        // The republish discipline picks the changed ledger up through the
        // lastLedgerJson comparison, exactly like the usage panel.
        publish();
      })
      .catch(() => {
        // A defect inside the refresh itself: keep the server alive, mark
        // nothing verified, and let the next invalidation retry.
        ledgerRefreshRunning = false;
      });
  };

  // --- Documents wire surface ----------------------------------------------
  // Session-scoped like the usage panel: documents belong to the session
  // workspace, so the surface re-keys on the projected session. Files and
  // operation metadata are synchronous in-memory reads; only the bounded
  // diff previews are expensive (content-sized Myers diff) and they ride
  // the same async-cache pattern as the ledger: a refresh tail computes
  // them off the synchronous publish path, the snapshot reads only the
  // cache, and the completion republishes.
  //
  // Cache key: the projected session plus the newest operation id and the
  // operation count, an append or an undo invalidates exactly, and a
  // session switch drops the whole surface rather than showing the previous
  // workspace's documents.
  // Recovery bounding: plans can carry many steps; the wire carries a
  // bounded window with honest truncation flags, the planDigest covers the
  // FULL canonical plan regardless, so the drift check never weakens.
  const RECOVERY_STEPS_WIRE_CAP = 100;
  const RECOVERY_RESIDUALS_WIRE_CAP = 100;
  const RECOVERY_DETAIL_MAX_BYTES = 256_000;
  const DOCUMENTS_DIFF_PREVIEW_COUNT = 10;
  const DOCUMENTS_DIFF_MAX_LINES = 200;
  const DOCUMENTS_DIFF_MAX_BYTES = 16_384;

  let documentsDiffCache = new Map<
    string,
    {
      readonly diff: readonly string[];
      readonly truncated: boolean;
    }
  >();
  let documentsDiffKey = "";
  let documentsRefreshTail: Promise<void> = Promise.resolve();
  let documentsRefreshRunning = false;
  let documentsRefreshWanted = false;

  // Small bounded unified diff for wire previews: display only, the ledger
  // stays authoritative, same discipline as the TS surface's unifiedDiff.
  // O(n*m) Myers over lines, bounded because workspace documents cap at
  // 256 KB per file and previews cut at 200 lines / 16 KB regardless.
  const previewDiff = (
    before: string | null,
    after: string | null,
  ): { diff: readonly string[]; truncated: boolean } => {
    const a = (before ?? "").split("\n");
    const b = (after ?? "").split("\n");
    // Simple LCS over lines. Document sizes are workspace-bounded; the
    // preview path only ever diffs before/after pairs the workspace itself
    // already holds in memory.
    const rows = a.length + 1;
    const cols = b.length + 1;
    const table = new Uint32Array(rows * cols);
    for (let i = a.length - 1; i >= 0; i -= 1)
      for (let j = b.length - 1; j >= 0; j -= 1)
        table[i * cols + j] =
          a[i] === b[j]
            ? table[(i + 1) * cols + j + 1]! + 1
            : Math.max(table[(i + 1) * cols + j]!, table[i * cols + j + 1]!);
    const ops: string[] = [];
    let i = 0;
    let j = 0;
    while (i < a.length && j < b.length) {
      if (a[i] === b[j]) {
        ops.push(` ${a[i]!}`);
        i += 1;
        j += 1;
      } else if (table[(i + 1) * cols + j]! >= table[i * cols + j + 1]!) {
        ops.push(`-${a[i]!}`);
        i += 1;
      } else {
        ops.push(`+${b[j]!}`);
        j += 1;
      }
    }
    while (i < a.length) {
      ops.push(`-${a[i]!}`);
      i += 1;
    }
    while (j < b.length) {
      ops.push(`+${b[j]!}`);
      j += 1;
    }
    if (ops.every((op) => op.startsWith(" ")))
      return { diff: ["No changes."], truncated: false };
    // Collapse unchanged runs to 2 lines of context on each side of a change
    // so previews stay panel-sized even when the documents are large.
    const out: string[] = [];
    let index = 0;
    while (index < ops.length) {
      if (ops[index]!.startsWith(" ")) {
        let runEnd = index;
        while (runEnd < ops.length && ops[runEnd]!.startsWith(" ")) runEnd += 1;
        const keepHead = index === 0 ? 0 : 2;
        const keepTail = runEnd === ops.length ? 0 : 2;
        const head = ops.slice(index, index + keepHead);
        const tail = ops.slice(
          Math.max(index + keepHead, runEnd - keepTail),
          runEnd,
        );
        if (
          index + keepHead < runEnd - keepTail &&
          runEnd !== ops.length &&
          index !== 0
        )
          out.push("@@");
        out.push(...head, ...tail);
        index = runEnd;
      } else {
        out.push(ops[index]!);
        index += 1;
      }
    }
    let truncated = false;
    let lines = out;
    if (lines.length > DOCUMENTS_DIFF_MAX_LINES) {
      lines = lines.slice(0, DOCUMENTS_DIFF_MAX_LINES);
      truncated = true;
    }
    let bytes = 0;
    const sized: string[] = [];
    for (const line of lines) {
      bytes += line.length + 1;
      if (bytes > DOCUMENTS_DIFF_MAX_BYTES) {
        truncated = true;
        break;
      }
      sized.push(line);
    }
    if (truncated)
      sized.push(
        "... diff preview truncated at the wire bound, full content stays in the workspace, never on the wire",
      );
    return { diff: sized, truncated };
  };

  type WorkspaceRead = NonNullable<
    ReturnType<NonNullable<typeof app.workspace>>
  >;

  const documentsSessionKey = (
    sessionId: string,
    workspace: WorkspaceRead,
  ): string =>
    `${sessionId}:${workspace.operations.length}:${workspace.operations.at(-1)?.id ?? "empty"}`;

  const refreshDocuments = (sessionId: string, workspace: WorkspaceRead) => {
    if (documentsRefreshRunning) {
      documentsRefreshWanted = true;
      return;
    }
    documentsRefreshRunning = true;
    const key = documentsSessionKey(sessionId, workspace);
    const operations = [...workspace.operations];
    const previewTargets = operations.slice(-DOCUMENTS_DIFF_PREVIEW_COUNT);
    documentsRefreshTail = documentsRefreshTail
      .then(async () => {
        const diffs = new Map<
          string,
          {
            readonly diff: readonly string[];
            readonly truncated: boolean;
          }
        >();
        for (const operation of previewTargets) {
          try {
            diffs.set(
              operation.id,
              previewDiff(operation.before, operation.after),
            );
          } catch {
            // A preview that cannot be computed rides metadata-only rather
            // than failing the panel: absence of diff is the honest state.
          }
        }
        if (closed) return;
        documentsDiffCache = diffs;
        documentsDiffKey = key;
        documentsRefreshRunning = false;
        if (documentsRefreshWanted) {
          documentsRefreshWanted = false;
          const current = documentsWorkspace();
          if (current) refreshDocuments(current.sessionId, current.workspace);
          return;
        }
        publish();
      })
      .catch(() => {
        documentsRefreshRunning = false;
      });
  };

  const documentsWorkspace = () => {
    if (typeof app.workspace !== "function") return undefined;
    const sessionId = projectedSessionId();
    if (sessionId === undefined) return undefined;
    let workspace: WorkspaceRead;
    try {
      workspace = app.workspace(sessionId);
    } catch {
      return undefined;
    }
    return { sessionId, workspace };
  };

  const documentsWire = (): TuiDocumentsPanel | undefined => {
    const current = documentsWorkspace();
    if (current === undefined) return undefined;
    const { sessionId, workspace } = current;
    const key = documentsSessionKey(sessionId, workspace);
    if (documentsDiffKey !== key) return undefined;
    const undone = new Set(
      workspace.operations.flatMap((operation) =>
        operation.undoes ? [operation.undoes] : [],
      ),
    );
    return {
      sessionId,
      workspace:
        app.allViews().find((view) => view.id === sessionId)?.workspace ?? "",
      files: Object.entries(workspace.files).map(([path, content]) => ({
        path,
        bytes: Buffer.byteLength(content, "utf8"),
        digestShort: createHash("sha256")
          .update(content, "utf8")
          .digest("hex")
          .slice(0, 12),
      })),
      operations: workspace.operations.map((operation) => {
        const settled = operation.kind === "undo" || undone.has(operation.id);
        const cached = documentsDiffCache.get(operation.id);
        return {
          id: operation.id,
          kind: operation.kind,
          path: operation.path,
          at: operation.at,
          digestShort: operation.digest.slice(0, 12),
          ...(operation.undoes === undefined
            ? {}
            : { undoes: operation.undoes }),
          recoverable: settled
            ? operation.kind === "undo"
              ? ("already-undone" as const)
              : ("kept" as const)
            : ("recoverable" as const),
          ...(cached === undefined
            ? {}
            : {
                diff: cached.diff,
                ...(cached.truncated ? { diffTruncated: true } : {}),
              }),
        };
      }),
    };
  };

  // --- Settings wire surface ------------------------------------------------
  // Harness run limits and selections. Unlike ledger and documents these
  // reads are synchronous shallow copies of in-memory state, trivially
  // cheap, so there is no async cache here: the rows project the server's
  // own view helpers directly inside the synchronous snapshot path, exactly
  // like usageWire. Workbench-scoped, not session-scoped: the limits govern
  // every run. Read-only in this wave.
  const settingsWire = () => {
    if (
      typeof app.harnessSettings !== "function" ||
      typeof app.harnessTextSettings !== "function"
    )
      return undefined;
    try {
      const numeric = harnessSettingsView(app.harnessSettings() as never);
      const text = harnessTextSettingsView(
        app.harnessTextSettings() as never,
      ).map((row) => ({
        ...row,
        // The view row omits the spec's length bound; the wire carries it so
        // a client can render the honest shape of the selection.
        maxLength:
          HARNESS_TEXT_SETTINGS[row.key as keyof typeof HARNESS_TEXT_SETTINGS]
            ?.maxLength ?? 0,
      }));
      // The active level is derived server-side from the same registry the
      // patch validates against, so the client never mirrors preset values:
      // it prints this name (a level or "custom") and sends levels back.
      return {
        numeric,
        text,
        preset: harnessPresetName(app.harnessSettings() as never),
      };
    } catch {
      return undefined;
    }
  };

  // --- Runs wire surface ----------------------------------------------------
  // Workspace-scoped like the ledger panel: runs outlive any one session,
  // so a session switch never clears the surface. The rows derive from
  // live session activity already held in memory, trivially cheap, so the
  // projection computes synchronously inside the snapshot path exactly
  // like usageWire and settingsWire, no async cache. Honest absence: a
  // workbench that cannot report runs (structural type lacks `runs`)
  // yields no panel on the wire, never an empty array.
  // Rows are bounded at the newest 50 by updatedAt/createdAt; the total
  // count rides so the client can print "showing N of total" honestly.
  const RUNS_WIRE_ROW_LIMIT = 50;

  const runsWire = (): TuiRunsPanel | undefined => {
    if (typeof app.runs !== "function") return undefined;
    let rows;
    try {
      rows = app.runs();
    } catch {
      // A workbench whose runs read throws contributes no panel at all:
      // honest absence, never fabricated rows.
      return undefined;
    }
    const stamp = (row: {
      readonly updatedAt: string | undefined;
      readonly createdAt: string;
    }) => Date.parse(row.updatedAt ?? row.createdAt) || 0;
    const sorted = [...rows].sort((a, b) => stamp(b) - stamp(a));
    const shown = sorted.slice(0, RUNS_WIRE_ROW_LIMIT).map((row) => ({
      runId: row.runId,
      sessionId: row.sessionId,
      model: row.model,
      ...(row.provider === undefined ? {} : { provider: row.provider }),
      status: row.status,
      state: (TUI_RUN_STATES.includes(row.state as TuiRunState)
        ? row.state
        : "unknown") as TuiRunState,
      // Null is the honest unmeasured marker; never flatten to zero.
      progress: typeof row.progress === "number" ? row.progress : null,
      createdAt: row.createdAt,
      // In-progress rows are intentionally stabilized: updatedAt and an
      // elapsed duration would change on every transcript event, forcing a
      // full snapshot per streamed token and starving the incremental
      // transcript channel. For a nonterminal run the final update time and
      // duration are honestly unmeasured, so they are absent/null here;
      // terminal rows carry the workbench truth exactly.
      ...(row.updatedAt === undefined ||
      ["running", "awaiting-approval", "stopping", "paused"].includes(row.state)
        ? {}
        : { updatedAt: row.updatedAt }),
      durationMs:
        typeof row.durationMs === "number" &&
        Number.isFinite(row.durationMs) &&
        !["running", "awaiting-approval", "stopping", "paused"].includes(
          row.state,
        )
          ? row.durationMs
          : null,
      steps: row.steps,
      reconcileRequired: row.reconcileRequired === true,
    }));
    return { rows: shown, total: rows.length, shown: shown.length };
  };

  // --- Health wire surface --------------------------------------------------
  // Workspace-scoped like the runs and ledger panels: subsystem health
  // never depends on which session is focused. The aggregation replicates
  // the TypeScript surface's healthChecks() semantics exactly against
  // server-side sources, ordered worst-first with the TS orderChecks
  // discipline so every client renders the same reading order. Honest
  // absence: where the server cannot know a fact, the check reports
  // unmeasured as a visible row, never omitted silently and never
  // fabricated as a pass.

  // The TS orderChecks severity ladder verbatim: a check that could not
  // run outranks a known degradation because it can hide a failure;
  // skipped outranks ok only because it is unmeasured, never because it
  // is bad.
  const healthSeverity = (state: TuiHealthState): number => {
    switch (state) {
      case "fail":
        return 0;
      case "unknown":
        return 1;
      case "unmeasured":
        return 2;
      case "warn":
        return 3;
      case "skipped":
        return 4;
      case "ok":
        return 5;
    }
  };

  // Plain byte-order comparisons in the sort below, never localeCompare:
  // the order must be identical on every host regardless of ICU locale
  // data, exactly the TS compareText discipline.
  const orderHealthChecks = (
    checks: readonly TuiHealthCheck[],
  ): TuiHealthCheck[] =>
    checks
      .map((check, index) => ({ check, index }))
      .sort(
        (a, b) =>
          healthSeverity(a.check.state) - healthSeverity(b.check.state) ||
          (a.check.area < b.check.area
            ? -1
            : a.check.area > b.check.area
              ? 1
              : 0) ||
          (a.check.name < b.check.name
            ? -1
            : a.check.name > b.check.name
              ? 1
              : 0) ||
          a.index - b.index,
      )
      .map((entry) => entry.check);

  const healthWire = (): TuiHealthPanel | undefined => {
    const checks: TuiHealthCheck[] = [];
    const add = (
      name: string,
      area: string,
      state: TuiHealthState,
      detail: string,
      remedy?: string,
    ) =>
      checks.push({
        name,
        area,
        state,
        detail,
        ...(remedy === undefined ? {} : { remedy }),
      });

    // Provider, mirroring the TS healthChecks branch structure against the
    // same projection the wire provider status already derives. The TS
    // client reads providerState() freshly; the server reads the cached
    // projection the transport already tracks, never probing the network.
    let projection: TuiProviderModelsProjection | undefined;
    let projectionKnown = false;
    if (typeof app.providerModelsProjection === "function") {
      try {
        projection = app.providerModelsProjection();
        projectionKnown = true;
      } catch {
        // A throwing projection read is exactly the TS "provider state has
        // not been read" case: unknown, never fine.
        projectionKnown = false;
      }
    }
    if (!projectionKnown || projection === undefined) {
      add(
        "provider",
        "runtime",
        "unknown",
        "Provider state has not been read yet.",
        "Run /connect, or r to retry.",
      );
    } else {
      const active = projection.providers.find(
        (provider) => provider.id === projection.activeProviderId,
      );
      const connected =
        active !== undefined && active.catalogStatus === "ready";
      add(
        "provider",
        "runtime",
        connected ? "ok" : "fail",
        connected ? `Connected to ${active!.id}.` : "No provider is connected.",
        connected ? undefined : "Run /connect to attach one.",
      );
      const models = active?.models?.length ?? 0;
      add(
        "models",
        "runtime",
        connected && models === 0 ? "warn" : "ok",
        connected
          ? models === 0
            ? "Connected, but no model is listed."
            : `${models} model(s) available.`
          : "Not listed until a provider is connected.",
        connected && models === 0
          ? "Reconnect to refresh the model list."
          : undefined,
      );
    }

    // Ledger verification over the server verification cache the ledger
    // wave built, mirroring the TS proofErrors/managedVerificationStatus
    // split: a key resolution failure or a corrupt record is a fail
    // because it invalidates recovery and export; every verified chain is
    // ok; a cache that has not landed yet is honestly unmeasured, never
    // fabricated as either pass or fail.
    if (!ledgerCapable()) {
      add(
        "ledger verification",
        "records",
        "unmeasured",
        "This server cannot report ledger verification state.",
        "Verify with nomo verify in the workspace.",
      );
    } else if (ledgerStale()) {
      add(
        "ledger verification",
        "records",
        "unmeasured",
        "Verification still computing.",
      );
    } else {
      const chains = ledgerCache;
      const keyFailed = chains.filter((chain) => chain.keyError !== undefined);
      const corruptChains = chains.filter((chain) => chain.corrupt > 0);
      if (keyFailed.length > 0) {
        for (const chain of keyFailed) {
          add(
            `ledger ${chain.workspace.slice(0, 8)}`,
            "records",
            "fail",
            "Signature / integrity ERROR. Recovery and export cannot be considered verified.",
            "Run /verify, then /rewind to inspect what the chain lost.",
          );
        }
      } else if (corruptChains.length > 0) {
        for (const chain of corruptChains) {
          add(
            `ledger ${chain.workspace.slice(0, 8)}`,
            "records",
            "fail",
            `Hash chain ${chain.workspace}: ${chain.corrupt} corrupt record(s).`,
            "Run /verify, then /rewind to inspect what the chain lost.",
          );
        }
      } else if (
        chains.length > 0 &&
        chains.every((chain) => chain.entries > 0)
      ) {
        const unverified = chains.reduce(
          (total, chain) => total + chain.unverified,
          0,
        );
        add(
          "ledger verification",
          "records",
          unverified === 0 ? "ok" : "warn",
          unverified === 0
            ? `Hash chain verified, ${chains.length} managed workspace(s).`
            : `Hash chain integrity only, ${unverified} record(s) unverified.`,
          unverified === 0
            ? undefined
            : "Supply a verification key out of band for authenticated verification.",
        );
      } else {
        add(
          "ledger",
          "records",
          "unknown",
          "No managed workspace has been verified yet.",
          "Run /verify.",
        );
      }
    }

    // Ledger head presence: a signed chain head exists for managed
    // workspaces, from the same revision-keyed cache. This is the r35
    // brief's separate presence check, distinct from verification above:
    // a workspace whose verification is still computing can already carry
    // a head honestly.
    if (!ledgerCapable()) {
      add(
        "ledger head",
        "records",
        "unmeasured",
        "This server cannot report ledger chain state.",
      );
    } else if (ledgerStale()) {
      add(
        "ledger head",
        "records",
        "unmeasured",
        "Chain state still computing.",
      );
    } else if (ledgerCache.length === 0) {
      add(
        "ledger head",
        "records",
        "skipped",
        "No managed workspace carries a chain yet.",
      );
    } else {
      const headless = ledgerCache.filter((chain) => chain.entries === 0);
      add(
        "ledger head",
        "records",
        headless.length === 0 ? "ok" : "warn",
        headless.length === 0
          ? `${ledgerCache.length} chain(s) carry a signed head.`
          : `${headless.length} chain(s) carry no signed head.`,
        headless.length === 0
          ? undefined
          : "A signed head appears with the first managed document write.",
      );
    }

    // Runs needing reconciliation, the TS healthChecks wording verbatim
    // against the same workbench.runs() read.
    if (typeof app.runs === "function") {
      let stuck = 0;
      let runsKnown = true;
      try {
        stuck = app.runs().filter((run) => run.reconcileRequired).length;
      } catch {
        runsKnown = false;
      }
      if (!runsKnown) {
        add(
          "runs",
          "records",
          "unmeasured",
          "Run state could not be read on this server.",
        );
      } else {
        add(
          "runs",
          "records",
          stuck ? "warn" : "ok",
          stuck
            ? `${stuck} run(s) need reconciliation.`
            : "No run needs reconciliation.",
          stuck ? "Open /runs to decide each one." : undefined,
        );
      }
    } else {
      add(
        "runs",
        "records",
        "unmeasured",
        "This server cannot report run state.",
      );
    }

    // Connectors by consent state, the TS healthChecks wording verbatim.
    // An unconfirmed connector is skipped, not failed: it has not been
    // asked for anything yet.
    if (typeof app.connectionState === "function") {
      let connectors;
      let connectorsKnown = true;
      try {
        connectors = app.connectionState().connectors;
      } catch {
        connectorsKnown = false;
      }
      if (!connectorsKnown || connectors === undefined) {
        add(
          "connectors",
          "integrations",
          "unmeasured",
          "Connector state could not be read on this server.",
        );
      } else {
        const unconfirmed = connectors.filter(
          (connector) =>
            connector.consentState !== undefined &&
            connector.consentState !== "confirmed",
        );
        add(
          "connectors",
          "integrations",
          unconfirmed.length ? "warn" : "ok",
          connectors.length
            ? `${connectors.length} connector(s), ${unconfirmed.length} not confirmed.`
            : "No connector configured.",
          unconfirmed.length
            ? "Confirm the ones you intend to use."
            : undefined,
        );
      }
    } else {
      add(
        "connectors",
        "integrations",
        "unmeasured",
        "This server cannot report connector state.",
      );
    }

    // Workspace storage, the TS healthChecks wording verbatim: an init
    // that never ran is the difference between a workspace that survives
    // a restart and one that does not.
    {
      let storage = 0;
      let storageKnown = true;
      try {
        storage = app.allViews().length;
      } catch {
        storageKnown = false;
      }
      if (!storageKnown) {
        add(
          "storage",
          "runtime",
          "unmeasured",
          "Workspace view state could not be read on this server.",
        );
      } else {
        add(
          "storage",
          "runtime",
          storage ? "ok" : "warn",
          storage
            ? `${storage} workspace view(s) on disk.`
            : "No workspace view has been created.",
          storage ? undefined : "Run /init to set up workspace storage.",
        );
      }
    }

    // Agent revocation over the newest run-scoped identity. The newest
    // identity is the agent of the most recently updated session view,
    // the same per-run agent binding the workbench revokes against. The
    // revocation read is local to this node: fleet-wide revocation across
    // nodes is not claimed anywhere in the system, so a revoked agent on
    // another node is honestly invisible here and the detail says so.
    if (typeof app.isAgentRevoked !== "function") {
      add(
        "agent revocation",
        "integrations",
        "unmeasured",
        "Revocation state is unavailable on this server; fleet-wide revocation cannot be checked here.",
      );
    } else {
      let newestAgent: string | undefined;
      let newestStamp = 0;
      try {
        for (const view of app.allViews()) {
          if (view.agent === undefined) continue;
          const stamp = Date.parse(view.updatedAt ?? view.createdAt ?? "") || 0;
          if (stamp >= newestStamp) {
            newestStamp = stamp;
            newestAgent = view.agent;
          }
        }
      } catch {
        newestAgent = undefined;
      }
      if (newestAgent === undefined) {
        add(
          "agent revocation",
          "integrations",
          "skipped",
          "No run-scoped agent identity exists yet.",
        );
      } else {
        let revoked = false;
        let revocationKnown = true;
        try {
          revoked = app.isAgentRevoked(newestAgent) === true;
        } catch {
          revocationKnown = false;
        }
        if (!revocationKnown) {
          add(
            "agent revocation",
            "integrations",
            "unmeasured",
            "Revocation state could not be read; fleet-wide revocation cannot be checked here.",
          );
        } else if (revoked) {
          add(
            "agent revocation",
            "integrations",
            "fail",
            `Agent ${newestAgent} is revoked on this node; fleet-wide revocation is not checked here.`,
          );
        } else {
          add(
            "agent revocation",
            "integrations",
            "ok",
            `Agent ${newestAgent} is not revoked on this node; fleet-wide revocation is not checked here.`,
          );
        }
      }
    }

    return { checks: orderHealthChecks(checks) };
  };

  // --- Tools wire surface ---------------------------------------------------
  // Session-scoped unlike the runs and health panels: availableTools(id)
  // adds harness, todo, plan and search tools and gates project tools, so
  // the catalog for the focused session is the honest one. When no session
  // is active the configured-scope catalog rides instead and the scope
  // field says so, never silently mixed. The rows are the workbench's own
  // toolCatalog output verbatim: secrets are redacted inside that builder,
  // so reusing it is the only redaction-safe path.

  // Schema cap: 4 KiB serialized per schema. Schemas are operator
  // documentation, not execution payload; a schema larger than 4 KiB is
  // documentation that does not fit a reading surface, so the row carries
  // schemaTruncated: true and no schema at all rather than a partial one,
  // partial JSON schema text invites misreading, absence with the flag is
  // honest.
  const TOOLS_SCHEMA_CAP = 4096;

  const toolsWire = (
    sessionId: string | undefined,
  ): TuiToolsPanel | undefined => {
    if (typeof app.availableTools !== "function") return undefined;
    let catalog;
    try {
      catalog = app.availableTools(sessionId);
    } catch {
      // A session-scoped read can throw because the session ended between
      // the projection read and this call: fall back to the configured
      // scope honestly, exactly the no-session path.
      try {
        catalog = app.availableTools();
      } catch {
        // A workbench whose tools read throws contributes no panel at
        // all: honest absence, never a fabricated empty catalog.
        return undefined;
      }
    }
    if (
      !catalog ||
      (catalog.scope !== "session" && catalog.scope !== "configured")
    )
      return undefined;
    const rows = catalog.tools.map((tool) => {
      const schema =
        tool.inputSchema !== null &&
        typeof tool.inputSchema === "object" &&
        !Array.isArray(tool.inputSchema)
          ? (tool.inputSchema as Record<string, unknown>)
          : undefined;
      const serialized =
        schema === undefined ? 0 : JSON.stringify(schema).length;
      const truncated = serialized > TOOLS_SCHEMA_CAP;
      return {
        id: tool.id,
        name: tool.name,
        description: tool.description,
        source: tool.source,
        klass: tool.klass,
        capturedUndo: tool.capturedUndo === true,
        // Truncation is visible, never silent: over-cap schemas carry the
        // flag instead of the schema, so the client can say so in words.
        ...(schema !== undefined && !truncated ? { inputSchema: schema } : {}),
        schemaTruncated: truncated,
      };
    });
    return { scope: catalog.scope, rows };
  };

  const snapshotFor = (): TuiSnapshot => {
    // Computed once per snapshot: the documents wire walk hashes every file,
    // and a double invocation would pay that twice per publish.
    const documents = documentsWire();
    return tuiSnapshotFromWorkbench(app, {
      sessionId: projectedSessionId(),
      provider: providerStatus(app, options.provider),
      ...(options.palette === undefined ? {} : { palette: options.palette }),
      ...(options.diagnostics === undefined
        ? {}
        : { diagnostics: options.diagnostics }),
      ...(options.transcriptLimit === undefined
        ? {}
        : { transcriptLimit: options.transcriptLimit }),
      ...(offerWire() === undefined ? {} : { projectOffer: offerWire() }),
      ...(catalogWire() === undefined ? {} : { modelCatalog: catalogWire() }),
      ...(usageWire() === undefined ? {} : { usagePanel: usageWire() }),
      ...(ledgerWire() === undefined ? {} : { ledger: ledgerWire() }),
      ...(learnedWire() === undefined ? {} : { learned: learnedWire() }),
      ...(documents === undefined ? {} : { documents }),
      ...(settingsWire() === undefined ? {} : { settings: settingsWire() }),
      ...(runsWire() === undefined ? {} : { runs: runsWire() }),
      ...(healthWire() === undefined ? {} : { health: healthWire() }),
      ...(toolsWire(projectedSessionId()) === undefined
        ? {}
        : { tools: toolsWire(projectedSessionId()) }),
      ...(memoryWire() === undefined ? {} : { memory: memoryWire() }),
      ...(contextWire(projectedSessionId()) === undefined
        ? {}
        : { context: contextWire(projectedSessionId()) }),
      ...(policyWire() === undefined ? {} : { policy: policyWire() }),
      ...(projectsWire() === undefined ? {} : { projects: projectsWire() }),
      ...(createInputWire() === undefined
        ? {}
        : { sessionCreateInput: createInputWire() }),
    });
  };

  // --- r37 small read surfaces ------------------------------------------
  // Memory: workspace-scoped retained-history counts exactly as the TS
  // memoryLines() view derives them, a full enumeration, so zero is an
  // honest zero and never an unknown. Byte counts are absent by design:
  // the workbench exposes none, and a fabricated byte count is worse than
  // an absent one. Blind-workbench absence: no documentsList means no
  // panel at all, never a zeroed one.
  const memoryWire = (): TuiMemoryPanel | undefined => {
    if (typeof app.documentsList !== "function") return undefined;
    const views = app.allViews();
    const rows = views
      .map((view) => ({
        sessionId: view.id,
        events: view.events.length,
        status: view.status,
      }))
      .sort((a, b) => b.events - a.events)
      .slice(0, 10);
    return {
      conversations: views.length,
      events: views.reduce((sum, view) => sum + view.events.length, 0),
      documents: app.documentsList().length,
      rows,
    };
  };

  // Context: session-scoped like the usage panel, the focused session's
  // context composition exactly as the TS contextNumbers() derives it.
  // cumulativeTokens is absent when no usage event ever reported
  // total_tokens; the context limit is absent when no agent profile
  // declares a positive one, the TS ceiling discipline exactly: a meter
  // against an invented maximum would lie. files are the session
  // workspace paths with byte counts, bounded at the first 50 with the
  // honest total. Blind spots are absence, never zero: no session means
  // no panel, no agents() means no limit and no profile list, a workspace
  // read that throws means no files section at all.
  const CONTEXT_FILES_CAP = 50;
  const contextWire = (
    sessionId: string | undefined,
  ): TuiContextPanel | undefined => {
    if (sessionId === undefined) return undefined;
    const view = app.allViews().find((candidate) => candidate.id === sessionId);
    if (view === undefined) return undefined;
    const messages = view.events.filter(
      (event) => event.kind === "user" || event.kind === "assistant",
    ).length;
    const usageEvents = view.events.filter((event) => event.kind === "usage");
    const known = usageEvents.some(
      (event) => typeof event.payload?.total_tokens === "number",
    );
    const tokens = usageEvents.reduce(
      (sum, event) =>
        sum +
        (typeof event.payload?.total_tokens === "number"
          ? (event.payload.total_tokens as number)
          : 0),
      0,
    );
    let files: { readonly path: string; readonly bytes: number }[] = [];
    let filesTotal = 0;
    let filesKnown = false;
    if (typeof app.workspace === "function") {
      try {
        const workspace = app.workspace(sessionId);
        const entries = Object.entries(workspace.files ?? {})
          .map(([path, content]) => ({
            path,
            bytes: Buffer.byteLength(content, "utf8"),
          }))
          .sort((a, b) => a.path.localeCompare(b.path));
        filesTotal = entries.length;
        files = entries.slice(0, CONTEXT_FILES_CAP);
        filesKnown = true;
      } catch {
        // The session ended between the projection read and this call, or
        // the workspace is unreadable: the files section is honestly
        // absent rather than a fabricated empty list.
        filesKnown = false;
      }
    }
    let profiles: readonly string[] = [];
    let limitTokens: number | undefined;
    let limitProfile: string | undefined;
    if (typeof app.agents === "function") {
      try {
        const catalog = app.agents();
        profiles = catalog.profiles.map((profile) => profile.id);
        const declaring = catalog.profiles.find(
          (profile) =>
            typeof profile.maxContextTokens === "number" &&
            profile.maxContextTokens > 0,
        );
        if (declaring !== undefined) {
          limitTokens = declaring.maxContextTokens;
          limitProfile = declaring.id;
        }
      } catch {
        // An agents read that throws contributes no catalog facts at all:
        // no profiles, no limit, never a guessed ceiling.
      }
    }
    return {
      sessionId,
      transcriptMessages: messages,
      ...(typeof view.contextMessages === "number"
        ? { contextMessages: view.contextMessages }
        : {}),
      ...(known ? { cumulativeTokens: tokens } : {}),
      ...(filesKnown ? { documentsCount: filesTotal, files, filesTotal } : {}),
      agentProfiles: profiles,
      ...(limitTokens === undefined ? {} : { contextLimitTokens: limitTokens }),
      ...(limitProfile === undefined
        ? {}
        : { contextLimitProfile: limitProfile }),
    };
  };

  // Policy: workspace-scoped connector consent rows exactly as
  // connectionState().connectors carries them, one surface serving both
  // /policy and /permissions because the TS /permissions command is a
  // pure redirect to the policy tab. The consent counts derive from the
  // rows themselves so they can never disagree with them. Blind-workbench
  // absence: no connectionState means no panel, never a zeroed one.
  const policyWire = (): TuiPolicyPanel | undefined => {
    if (typeof app.connectionState !== "function") return undefined;
    const state = app.connectionState();
    const rows = state.connectors.map((connector) => {
      const consent: "staged" | "probed" | "confirmed" =
        connector.consentState === "staged" ||
        connector.consentState === "probed" ||
        connector.consentState === "confirmed"
          ? connector.consentState
          : // The builtin workspace connector predates the consent machine
            // and carries no field: confirmed is its structural truth, an
            // unknown external value degrades to staged rather than a
            // fabricated pass.
            connector.builtin === true
            ? "confirmed"
            : "staged";
      return {
        id: connector.id,
        name:
          typeof connector.name === "string" && connector.name.trim()
            ? connector.name
            : connector.id,
        builtin: connector.builtin === true,
        consentState: consent,
        toolCount: Array.isArray(connector.tools) ? connector.tools.length : 0,
      };
    });
    return {
      rows,
      staged: rows.filter((row) => row.consentState === "staged").length,
      probed: rows.filter((row) => row.consentState === "probed").length,
      confirmed: rows.filter((row) => row.consentState === "confirmed").length,
    };
  };

  // Projects: the persisted catalog exactly as listProjects returns it,
  // newest first, bounded at 50 with the honest total. Blind-workbench
  // absence: no listProjects means no panel, never an empty array.
  const PROJECTS_CAP = 50;
  const projectsWire = (): TuiProjectsPanel | undefined => {
    if (typeof app.listProjects !== "function") return undefined;
    const all = app.listProjects();
    return {
      rows: all.slice(0, PROJECTS_CAP).map((project) => ({
        id: project.id,
        name: project.name,
        root: project.root,
        updatedAt: project.updatedAt,
      })),
      total: all.length,
    };
  };

  // Session create input: the read-only catalogs an operator needs for a
  // /project or /agent selection that is not blind. agents carries only
  // id and description exactly like the TS runtime-catalog section; system
  // prompts and limit internals never cross the wire, the management
  // surface stays TS-only. Each side is independently honest: a blind
  // agents read drops only agents, a blind projects read drops only
  // projects, and the whole surface is absent only when both are blind.
  const createInputWire = (): TuiSessionCreateInput | undefined => {
    let agents:
      { readonly id: string; readonly description: string }[] | undefined;
    if (typeof app.agents === "function") {
      try {
        agents = app
          .agents()
          .agents.map((row) => ({ id: row.id, description: row.description }));
      } catch {
        agents = undefined;
      }
    }
    let projects: TuiProjectsPanel["rows"] | undefined;
    if (typeof app.listProjects === "function") {
      try {
        projects = app.listProjects().map((project) => ({
          id: project.id,
          name: project.name,
          root: project.root,
          updatedAt: project.updatedAt,
        }));
      } catch {
        projects = undefined;
      }
    }
    if (agents === undefined && projects === undefined) return undefined;
    return {
      ...(agents === undefined ? {} : { agents }),
      ...(projects === undefined ? {} : { projects }),
    };
  };

  // Incremental streaming state. The invariant: the client has either a full
  // snapshot newer than every mutation the server knows about, or a snapshot
  // plus every granular event needed to reconstruct the projection. Any doubt
  //, session switch, sequence regression, a gap in the page window, an
  // approval vanishing, is resolved by a fresh full snapshot, never by a
  // guess.
  let initialized = false;
  let streamSessionId: string | undefined;
  let sentTranscriptSeq = 0;
  let lastSessionJson = "";
  let approvalJson = new Map<string, string>();
  let lastOfferJson = "unset";
  let lastUsagePanelJson = "unset";
  let lastLedgerJson = "unset";
  let lastDocumentsJson = "unset";
  let lastSettingsJson = "unset";
  let lastRunsJson = "unset";
  let lastHealthJson = "unset";
  let lastToolsJson = "unset";
  let lastMemoryJson = "unset";
  let lastContextJson = "unset";
  let lastPolicyJson = "unset";
  let lastProjectsJson = "unset";
  let lastCreateInputJson = "unset";

  const publishFull = (snapshot: TuiSnapshot) => {
    emit({ type: "snapshot", snapshot });
    initialized = true;
    streamSessionId = snapshot.session?.id;
    sentTranscriptSeq = snapshot.transcript?.latestSeq ?? 0;
    lastSessionJson = JSON.stringify(snapshot.session ?? null);
    approvalJson = new Map(
      snapshot.approvals.map((approval) => [
        approval.holdId,
        JSON.stringify(approval),
      ]),
    );
    lastOfferJson = JSON.stringify(snapshot.projectOffer ?? null);
    lastUsagePanelJson = JSON.stringify(snapshot.usagePanel ?? null);
    lastLedgerJson = JSON.stringify(snapshot.ledger ?? null);
    lastDocumentsJson = JSON.stringify(snapshot.documents ?? null);
    lastSettingsJson = JSON.stringify(snapshot.settings ?? null);
    lastRunsJson = JSON.stringify(snapshot.runs ?? null);
    lastHealthJson = JSON.stringify(snapshot.health ?? null);
    // Workspace+session keyed: the catalog is session-scoped, so the key
    // carries the session id alongside the content json. A session switch
    // republishes full through the session guard before this comparison
    // ever matters, but an identical catalog under a different session is
    // honestly a different surface and must reproject if it ever recurs.
    lastToolsJson = JSON.stringify([
      snapshot.session?.id ?? null,
      snapshot.tools ?? null,
    ]);
    lastMemoryJson = JSON.stringify(snapshot.memory ?? null);
    // Session-keyed like tools: the composition is the focused session's
    // own, so the key carries the session id alongside the content json.
    lastContextJson = JSON.stringify([
      snapshot.session?.id ?? null,
      snapshot.context ?? null,
    ]);
    lastPolicyJson = JSON.stringify(snapshot.policy ?? null);
    lastProjectsJson = JSON.stringify(snapshot.projects ?? null);
    lastCreateInputJson = JSON.stringify(snapshot.sessionCreateInput ?? null);
  };

  const publish = () => {
    if (closed) return;
    // Every publish is the invalidation point the workbench gives us: kick
    // the async verification when the chain revision or the workspace set
    // moved. The refresh completion publishes again, so the wire converges
    // exactly like the TypeScript surface's revision-checked cache.
    if (ledgerStale()) refreshLedger();
    // Same invalidation point for the documents surface: the workspace
    // operation log is read synchronously, but the diff previews are not
    // free, so a changed key kicks the async preview refresh and the panel
    // rides the republish when it lands.
    {
      const current = documentsWorkspace();
      if (
        current !== undefined &&
        documentsDiffKey !==
          documentsSessionKey(current.sessionId, current.workspace)
      )
        refreshDocuments(current.sessionId, current.workspace);
    }
    let snapshot: TuiSnapshot;
    try {
      snapshot = snapshotFor();
    } catch (error) {
      // A projection that cannot be built is a server defect, not client
      // input. The diagnostic is the honest wire surface for it.
      try {
        emit({
          type: "diagnostic",
          message: `snapshot projection failed: ${bounded(error)}`,
        });
      } catch {
        // Even the diagnostic cannot be encoded; nothing truthful remains to send.
      }
      return;
    }
    try {
      if (!initialized || snapshot.session?.id !== streamSessionId) {
        publishFull(snapshot);
        return;
      }
      const offerJson = JSON.stringify(snapshot.projectOffer ?? null);
      if (offerJson !== lastOfferJson) {
        // There is no granular project.offer event: any change, arrival,
        // confirmation or refusal, republishes the full snapshot rather than
        // leaving the client rendering a decided offer.
        publishFull(snapshot);
        return;
      }
      const usagePanelJson = JSON.stringify(snapshot.usagePanel ?? null);
      if (usagePanelJson !== lastUsagePanelJson) {
        // There is no granular usage event: the panel is snapshot-only, so a
        // provider usage record arriving mid-stream would otherwise never
        // reach a client connected before the run. Same republish discipline
        // as the offer and approval-vanish paths.
        publishFull(snapshot);
        return;
      }
      const ledgerJson = JSON.stringify(snapshot.ledger ?? null);
      if (ledgerJson !== lastLedgerJson) {
        // Ledger entries arrive mid-session through workspace operations and
        // there is no granular ledger event: the chains are snapshot-only,
        // so a change, including the verification-pending absence window ,
        // republishes the full snapshot, same discipline as the usage panel.
        publishFull(snapshot);
        return;
      }

      const settingsJson = JSON.stringify(snapshot.settings ?? null);
      if (settingsJson !== lastSettingsJson) {
        // Settings patch through patchHarnessSettings/patchHarnessTextSettings
        // persist and invalidate like any mutation; there is no granular
        // settings event, so a change republishes the full snapshot, same
        // discipline as usage, ledger and documents.
        publishFull(snapshot);
        return;
      }

      const runsJson = JSON.stringify(snapshot.runs ?? null);
      if (runsJson !== lastRunsJson) {
        // Runs change mid-session constantly while anything executes and
        // there is no granular runs event: the panel is snapshot-only, so
        // any change republishes the full snapshot, same discipline as the
        // usage panel and the ledger chains.
        publishFull(snapshot);
        return;
      }

      const toolsJson = JSON.stringify([
        snapshot.session?.id ?? null,
        snapshot.tools ?? null,
      ]);
      if (toolsJson !== lastToolsJson) {
        // The catalog changes mid-session when connectors confirm or a
        // project binding lands, and there is no granular tools event: any
        // change republishes the full snapshot, same discipline as every
        // other snapshot-only surface.
        publishFull(snapshot);
        return;
      }

      const healthJson = JSON.stringify(snapshot.health ?? null);
      if (healthJson !== lastHealthJson) {
        // Health is derived from the same sources the other panels carry,
        // but it derives rather than copies: a ledger verification landing,
        // a connector consent change or a run entering reconciliation moves
        // the verdict without necessarily moving any single source panel's
        // json. There is no granular health event, so a changed verdict
        // republishes the full snapshot, same discipline as every other
        // snapshot-only surface.
        publishFull(snapshot);
        return;
      }

      const memoryJson = JSON.stringify(snapshot.memory ?? null);
      if (memoryJson !== lastMemoryJson) {
        // Sessions gain retained events with every turn and there is no
        // granular memory event: the panel is snapshot-only, so a change
        // republishes the full snapshot, same discipline as every other
        // snapshot-only surface.
        publishFull(snapshot);
        return;
      }

      const contextJson = JSON.stringify([
        snapshot.session?.id ?? null,
        snapshot.context ?? null,
      ]);
      if (contextJson !== lastContextJson) {
        // Context composition moves with every message and usage record
        // and there is no granular context event: a change republishes
        // the full snapshot, same discipline as the session-scoped tools
        // and usage panels.
        publishFull(snapshot);
        return;
      }

      const policyJson = JSON.stringify(snapshot.policy ?? null);
      if (policyJson !== lastPolicyJson) {
        // Connector consent changes mid-session and there is no granular
        // policy event: a change republishes the full snapshot.
        publishFull(snapshot);
        return;
      }

      const projectsJson = JSON.stringify(snapshot.projects ?? null);
      if (projectsJson !== lastProjectsJson) {
        // Projects persist through operator mutations and there is no
        // granular projects event: a change republishes the full snapshot.
        publishFull(snapshot);
        return;
      }

      const createInputJson = JSON.stringify(
        snapshot.sessionCreateInput ?? null,
      );
      if (createInputJson !== lastCreateInputJson) {
        // The create input catalogs change when an agent profile lands or
        // a project is upserted and there is no granular event for either:
        // a change republishes the full snapshot.
        publishFull(snapshot);
        return;
      }

      const documentsJson = JSON.stringify(snapshot.documents ?? null);
      if (documentsJson !== lastDocumentsJson) {
        // Workspace operations arrive mid-session through document edits;
        // there is no granular documents event, so a change republishes the
        // full snapshot, same discipline as usage and ledger.
        publishFull(snapshot);
        return;
      }

      const page = snapshot.transcript;
      if (page) {
        const fresh = page.events.filter((row) => row.seq > sentTranscriptSeq);
        let contiguous = true;
        if (page.latestSeq < sentTranscriptSeq) contiguous = false;
        for (let index = 0; index < fresh.length; index += 1) {
          if (fresh[index]!.seq !== sentTranscriptSeq + index + 1) {
            contiguous = false;
            break;
          }
        }
        if (!contiguous) {
          // Regression, or more events arrived than one page window holds and
          // rows scrolled out of reach: the incremental channel can no longer
          // prove completeness, so the projection restarts from a snapshot.
          publishFull(snapshot);
          return;
        }
        for (const row of fresh) {
          emit({
            type: "transcript.appended",
            sessionId: page.sessionId,
            event: row,
          });
          sentTranscriptSeq = row.seq;
        }
      }
      const sessionJson = JSON.stringify(snapshot.session ?? null);
      if (sessionJson !== lastSessionJson && snapshot.session) {
        emit({ type: "session.updated", session: snapshot.session });
        lastSessionJson = sessionJson;
      }
      const seen = new Set<string>();
      let vanished = false;
      for (const approval of snapshot.approvals) {
        seen.add(approval.holdId);
        const json = JSON.stringify(approval);
        if (approvalJson.get(approval.holdId) !== json) {
          emit({ type: "approval.changed", approval });
          approvalJson.set(approval.holdId, json);
        }
      }
      for (const holdId of approvalJson.keys())
        if (!seen.has(holdId)) vanished = true;
      if (vanished) {
        // The protocol has no approval.removed event; a hold leaving the
        // projection is republished as a full snapshot rather than patched.
        publishFull(snapshot);
      }
    } catch (error) {
      try {
        emit({
          type: "diagnostic",
          message: `projection streaming failed: ${bounded(error)}`,
        });
      } catch {
        // Nothing truthful remains to send.
      }
    }
  };

  // session.create dedupe: the in-flight promise joins concurrent retries of
  // the same key before the workbench's own persistent key dedupe can see the
  // result, so a terminal retry during startup cannot double-start a run.
  const creations = new Map<string, Promise<SessionView>>();

  // workspace.undo exactly-once cache: same in-flight join discipline as
  // session.create, one key joins one execution promise. Completed entries
  // are retained (bounded, oldest-first) because the R26 contract is that
  // a retried key returns the same accepted outcome. Retention is a fast
  // path, not a correctness dependency: executeUndo converges already-
  // undone operations to accepted from workspace truth, so an evicted
  // key's retry still answers honestly. See the executeUndo docstring for
  // the audit that forces this design.
  const UNDO_CACHE_LIMIT = 64;
  const undoInflight = new Map<string, Promise<void>>();
  // F2 (security review 2026-12-01): completion records carry the payload
  // identity, never just the key. A key-only record accepted a DIFFERENT
  // payload under a reused key, an acceptance of a mutation that never
  // happened. Match joins; mismatch rejects with reuse wording.
  const undoCompleted = new Map<
    string,
    {
      readonly sessionId: string;
      readonly operationId: string;
      readonly confirmedPreviewDigest: string;
    }
  >();
  // In-flight joins compare payload identity too: a same-key different-
  // payload retry arriving mid-execution must not wait for a mutation it
  // never asked for and then claim it.
  const undoInflightPayloads = new Map<
    string,
    {
      readonly sessionId: string;
      readonly operationId: string;
      readonly confirmedPreviewDigest: string;
    }
  >();
  // session.compact dedupe: the retry discipline of session.create because
  // compaction is NOT naturally idempotent, compact twice compacts
  // differently. The execution is synchronous, so an in-flight join is only
  // ever theoretical inside one drain; the case that matters is the retry
  // after completion, which returns the recorded outcome rather than
  // compacting again.
  // F2: payload identity, same as undo. F3: NO eviction within the
  // connection lifetime, eviction would convert a legitimate retry into a
  // false drift rejection because compaction moves the tail seq by design.
  // The volume justification: compaction is an operator-paced action on a
  // small session registry; even a pathological operator cannot produce
  // enough keys in one connection to matter against process memory. The
  // memory cost is bounded by what the operator actually does, and the
  // alternative (eviction) is a correctness defect, so the honest shape is
  // retention.
  const compactCompleted = new Map<
    string,
    {
      readonly sessionId: string;
      readonly confirmedTailSeq: number;
    }
  >();
  // agent.revoke exactly-once: revocation is NOT convergent, the second
  // execution refuses already-revoked, so a retried key must join the
  // recorded completion. Payload identity collapses to the agent id
  // itself: the same key naming a different agent is key reuse across
  // different mutations. Operator-paced volume, bounded eviction mirrors
  // undo because a forgotten completion degrades into the honest
  // already-revoked refusal, never a double execution.
  const revokeInflight = new Map<string, Promise<unknown>>();
  const revokeCompleted = new Map<string, string>();
  // Recovery apply completion cache: payload identity bound, NO eviction ,
  // recovery applies are rare, operator-paced events and the apply is NOT
  // convergent underneath (the runtime tracks job execution state).
  const recoveryCompleted = new Map<
    string,
    {
      readonly sessionId: string;
      readonly jobId: string;
      readonly confirmedPlanDigest: string;
    }
  >();
  // Document edit completion cache: payload identity bound, NO eviction -
  // edits are operator-paced and a duplicate write would be a real mutation
  // artifact. Retried keys re-accept with the stored outcome.
  const editCompleted = new Map<
    string,
    {
      readonly sessionId: string;
      readonly path: string;
      readonly content: string;
      readonly expectedRevision: string | null;
    }
  >();
  // session.export completion cache: payload identity bound (F2 discipline)
  // and NO eviction within the connection lifetime, a retried key must
  // never write a second file (wx means a duplicate artifact is real), and
  // unlike undo there is no convergence underneath to make eviction safe.
  // Volume is operator-small: exports are deliberate, rare actions.
  const exportCompleted = new Map<
    string,
    {
      readonly kind: string;
      readonly sessionId: string;
      readonly documentPath?: string;
      readonly confirmedShareDigest?: string;
      readonly path: string;
      readonly bytes: number;
      readonly entriesCount?: number;
    }
  >();

  // In-flight joins for the three async mutation intents, mirroring the
  // undo discipline exactly (P2-2 closeout, 2026-12-02): handleIntent is
  // async, so two same-key intents inside one drain could both pass the
  // completed-cache check before the first awaited, executing the mutation
  // twice. A duplicate export writes a real second artifact (wx), a
  // duplicate document edit double-applies, a duplicate recovery apply
  // rewinds twice. The in-flight promise is the single execution truth:
  // concurrent same-key same-payload arrivals join it and receive its
  // outcome; a mismatched payload under a live key rejects with the same
  // key-reuse wording the completed path uses.
  const exportInflight = new Map<
    string,
    Promise<{
      readonly kind: string;
      readonly path: string;
      readonly bytes: number;
      readonly entriesCount?: number;
    }>
  >();
  const exportInflightPayloads = new Map<
    string,
    {
      readonly kind: string;
      readonly sessionId: string;
      readonly documentPath?: string;
      readonly confirmedShareDigest?: string;
    }
  >();
  // The recovery outcome shape one execution resolves to: the wire payload
  // verbatim, success or unconfirmed-error alike, a joiner must receive
  // exactly what the executor received, never a fabricated replay.
  type RecoveryApplyOutcome = {
    readonly jobId: string;
    readonly status: string;
    readonly outcomes?: readonly unknown[];
    readonly residuals?: readonly unknown[];
    readonly pause?: { code: string; operationId: string };
    readonly unconfirmed?: true;
    readonly message?: string;
  };
  const recoveryInflight = new Map<string, Promise<RecoveryApplyOutcome>>();
  const recoveryInflightPayloads = new Map<
    string,
    {
      readonly sessionId: string;
      readonly jobId: string;
      readonly confirmedPlanDigest: string;
    }
  >();
  // Edit in-flight payloads carry the sha256 of the content, never the
  // content itself: the map is payload identity, not a document mirror.
  const editInflight = new Map<string, Promise<void>>();
  const editInflightPayloads = new Map<
    string,
    {
      readonly sessionId: string;
      readonly path: string;
      readonly contentDigest: string;
      readonly expectedRevision: string | null;
    }
  >();

  /** Execute one undo intent exactly once under its idempotency key.
   *
   * The order of checks is the honesty spine of the mutation wave, and it
   * diverges deliberately from the wave brief's claim that "a second undo
   * of the same operation fails preview honestly". Audited truth in
   * workspace.ts: previewWorkspaceUndo for an already-undone operation
   * RETURNS {canApply: false, reason: 'Operation has already been undone.'}
   * rather than throwing, and app.undo does not throw for it either, the
   * `undoes` exemption plus duplicate() replay makes it a silent no-op
   * success. Meanwhile the digest gate fires before any of that, because
   * the recomputed preview after a successful undo can never match the
   * confirmed digest (the operator confirmed a canApply=true transition;
   * the settled truth is canApply=false with a different before/after
   * pair). A bare gate would therefore answer a legitimate retry with
   * "no change applied" about a change the server itself applied, a lie
   * on the wire. The resolution:
   *
   *   1. Already-undone converges to accepted BEFORE the digest check.
   *      The undo outcome already holds in the workspace regardless of
   *      which key or digest arrives; the signed evidence says so. This is
   *      also the crash-recovery path, an undo that committed but whose
   *      acceptance never reached the client retries into exactly this.
   *   2. Digest mismatch otherwise rejects with drift wording: the
   *      operator confirmed a particular transition, not whatever state
   *      exists when the intent arrives.
   *   3. A digest-matched but non-applicable preview rejects with the
   *      preview's own reason, never the silent no-op acceptance
   *      app.undo's duplicate replay would produce, because a client
   *      confirming a canApply=false transition must hear the truth.
   */
  const executeUndo = (
    sessionId: string,
    operationId: string,
    confirmedPreviewDigest: string,
    idempotencyKey: string,
  ): Promise<void> => {
    const execution = (async () => {
      if (
        typeof app.undo !== "function" ||
        typeof app.undoPreview !== "function"
      )
        throw new Error(
          "this workbench cannot run workspace undo, no mutation path exists to execute honestly",
        );
      if (!app.allViews().some((view) => view.id === sessionId))
        throw new Error(`unknown session ${sessionId}`);
      if (
        typeof app.workspace === "function" &&
        app
          .workspace(sessionId)
          .operations.some((operation) => operation.undoes === operationId)
      )
        // Already undone: the outcome the intent asks for is the settled
        // truth, signed in evidence. Converge to accepted.
        return;
      const preview = await app.undoPreview(sessionId, operationId);
      const digest = await sha256Hex(canonicalJson(preview));
      if (digest !== confirmedPreviewDigest)
        throw new Error(
          "the preview changed, refresh and request again, no change applied",
        );
      if (!preview.canApply)
        throw new Error(preview.reason ?? "undo cannot be applied");
      await app.undo(sessionId, operationId, "tui-operator");
    })();
    const payload = { sessionId, operationId, confirmedPreviewDigest };
    undoInflight.set(idempotencyKey, execution);
    undoInflightPayloads.set(idempotencyKey, payload);
    execution.then(
      () => {
        undoInflight.delete(idempotencyKey);
        undoInflightPayloads.delete(idempotencyKey);
        undoCompleted.set(idempotencyKey, payload);
        // Bounded retention: only completed keys evict, and only the
        // oldest. An in-flight key is never evicted, dropping it would
        // break the exactly-once join the cache exists to provide. Evicted
        // completed keys stay correct anyway because the already-undone
        // convergence above is workspace truth, not cache memory.
        while (undoCompleted.size > UNDO_CACHE_LIMIT)
          undoCompleted.delete(undoCompleted.keys().next().value!);
      },
      () => {
        // A rejected execution never joins later retries: the operator
        // correcting drift and confirming again deserves a real attempt.
        undoInflight.delete(idempotencyKey);
        undoInflightPayloads.delete(idempotencyKey);
      },
    );
    return execution;
  };

  /** Execute one export exactly once under its idempotency key. The
   * completion record is written INSIDE the execution promise before it
   * resolves, so a joining intent that awaits the same promise always finds
   * the completed truth afterwards, a joiner reading the cache empty after
   * a resolved execution would be a server defect, and the emit below never
   * invents an outcome for it. A rejected execution clears the in-flight
   * entry without recording completion: the operator retrying a genuinely
   * failed export (unverified chain, missing document) deserves a real
   * attempt, exactly like undo. */
  const executeExport = (
    kind: "ledger" | "chat" | "document" | "share",
    sessionId: string,
    documentPath: string | undefined,
    confirmedShareDigest: string | undefined,
    idempotencyKey: string,
  ) => {
    const execution = (async () => {
      // The write discipline mirrors the TS surface exactly: server-side
      // env resolution, recursive 0700 mkdir, generated filename, wx/0600.
      // The server resolves its own environment, never anything the
      // client supplies, so the export lands where the host operator
      // configured it, and a client can never steer the path.
      const folder = resolve(process.env.NOMO_EXPORT_DIR ?? "nomo-exports");
      await mkdir(folder, { recursive: true, mode: 0o700 });
      // The share filename carries the TS prepareShare shape verbatim,
      // session-share-<ts>-<uuid8>.json; the generic kinds keep theirs.
      const stamp = Date.now();
      const uuid8 = randomUUID().slice(0, 8);
      const name =
        kind === "share"
          ? `session-share-${stamp}-${uuid8}`
          : `${kind}-${stamp}-${uuid8}`;

      let content: string;
      let suffix: string;
      let entriesCount: number | undefined;
      if (kind === "ledger") {
        // The verification gate: strict app.ledger THROWS on a chain that
        // fails verification, and that throw is the refusal, caught here
        // into rejection with the TS wording verbatim. Undefined means the
        // workspace has no managed documents at all; the TS surface exports
        // an empty chain without complaint in that case, so the wire does
        // the same rather than inventing strictness TS lacks.
        if (typeof app.ledger !== "function")
          throw new Error(
            "this workbench cannot read ledger evidence, no export path exists to answer honestly",
          );
        const view = app
          .allViews()
          .find((candidate) => candidate.id === sessionId)!;
        let entries: readonly unknown[] = [];
        try {
          const chain = await app.ledger(view.workspace);
          entries = chain?.entries ?? [];
        } catch {
          throw new Error("Export refused: a ledger has not been verified.");
        }
        // The workspace chain carries proxy-sourced records already, the
        // workbench's syncStdio commits them verified into the same chain,
        // so this jsonl is the complete deduplicated evidence picture, not
        // a partial one. No proxy section exists or is needed.
        content =
          entries.map((entry) => JSON.stringify(entry)).join("\n") + "\n";
        entriesCount = entries.length;
        suffix = ".jsonl";
      } else if (kind === "chat") {
        // The session view serialized exactly as the TS surface does:
        // JSON.stringify of the view object, events included.
        const view = app
          .allViews()
          .find((candidate) => candidate.id === sessionId)!;
        content = JSON.stringify(view, null, 2);
        suffix = ".json";
      } else if (kind === "share") {
        // The share document is built server-side over the SAME trimmed
        // view.events the client paged in, redacted through the vector-
        // pinned pipeline, then digest-compared against what the operator
        // confirmed. A drifted digest is an honest refusal mirroring the
        // undo drift discipline: the preview changed, refresh and confirm
        // again, nothing is written.
        const view = app
          .allViews()
          .find((candidate) => candidate.id === sessionId)!;
        const document = buildShareDocument(
          view.title,
          view.events.map((event) => ({
            at: event.at,
            kind: event.kind,
            ...(event.type === undefined ? {} : { type: event.type }),
            text: event.text,
          })),
        );
        content = serializeShareDocument(document);
        const digest = createHash("sha256").update(content).digest("hex");
        if (digest !== confirmedShareDigest)
          throw new Error(
            "the preview changed, refresh and request again, no change applied",
          );
        suffix = ".json";
      } else {
        if (typeof app.document !== "function")
          throw new Error(
            "this workbench cannot read documents, no export path exists to answer honestly",
          );
        const view = app.document(sessionId, documentPath!);
        if (view.content === null)
          throw new Error(
            `No document ${JSON.stringify(documentPath)} exists in this session's workspace.`,
          );
        content = view.content;
        suffix = ".txt";
      }

      const filePath = join(folder, name + suffix);
      await writeFile(filePath, content, { flag: "wx", mode: 0o600 });
      const bytes = Buffer.byteLength(content);
      exportCompleted.set(idempotencyKey, {
        kind,
        sessionId,
        ...(documentPath === undefined ? {} : { documentPath }),
        ...(confirmedShareDigest === undefined ? {} : { confirmedShareDigest }),
        path: filePath,
        bytes,
        ...(entriesCount === undefined ? {} : { entriesCount }),
      });
      return {
        kind,
        path: filePath,
        bytes,
        ...(entriesCount === undefined ? {} : { entriesCount }),
      };
    })();
    const payloadIdentity = {
      kind,
      sessionId,
      ...(documentPath === undefined ? {} : { documentPath }),
      ...(confirmedShareDigest === undefined ? {} : { confirmedShareDigest }),
    };
    exportInflight.set(idempotencyKey, execution);
    exportInflightPayloads.set(idempotencyKey, payloadIdentity);
    execution.then(
      () => {
        exportInflight.delete(idempotencyKey);
        exportInflightPayloads.delete(idempotencyKey);
      },
      () => {
        exportInflight.delete(idempotencyKey);
        exportInflightPayloads.delete(idempotencyKey);
      },
    );
    return execution;
  };

  /** Execute one recovery apply exactly once under its idempotency key.
   * The promise resolves to the wire outcome VERBATIM for success and
   * apply-error alike, TS parity means an apply throw is unconfirmed,
   * never a rejection, and a joining intent must receive exactly what the
   * executor received rather than a fabricated replay. Completion records
   * only the confirmed success: the unconfirmed outcome deliberately leaves
   * no cache entry because partial application is unresolved truth the
   * operator must reconcile, and a later retry gets a real attempt. */
  const executeRecoveryApply = (
    sessionId: string,
    jobId: string,
    confirmedPlanDigest: string,
    idempotencyKey: string,
  ): Promise<RecoveryApplyOutcome> => {
    const execution = (async (): Promise<RecoveryApplyOutcome> => {
      try {
        const result = await app.applyRecoveryJob!(
          sessionId,
          {
            jobId,
            planDigest: confirmedPlanDigest,
            approved: true,
          },
          "tui-operator",
        );
        recoveryCompleted.set(idempotencyKey, {
          sessionId,
          jobId,
          confirmedPlanDigest,
        });
        const shapedResult = result as {
          jobId: string;
          status: string;
          outcomes?: readonly unknown[];
          residuals?: readonly unknown[];
          pause?: { code: string; operationId: string };
        };
        return {
          jobId: shapedResult.jobId,
          status: shapedResult.status,
          ...(shapedResult.outcomes === undefined
            ? {}
            : { outcomes: shapedResult.outcomes }),
          ...(shapedResult.residuals === undefined
            ? {}
            : { residuals: shapedResult.residuals }),
          ...(shapedResult.pause === undefined
            ? {}
            : { pause: shapedResult.pause }),
        };
      } catch (error) {
        // TS parity exactly: an apply ERROR is UNCONFIRMED, never a
        // refusal, the recovery may have partially applied, and the
        // only honest surface is reconciliation. The intent was
        // processed; acceptance is correct, the outcome carries the
        // uncertainty.
        return {
          jobId,
          status: "unknown",
          unconfirmed: true,
          message: error instanceof Error ? error.message : String(error),
        };
      }
    })();
    recoveryInflight.set(idempotencyKey, execution);
    recoveryInflightPayloads.set(idempotencyKey, {
      sessionId,
      jobId,
      confirmedPlanDigest,
    });
    execution.then(
      () => {
        recoveryInflight.delete(idempotencyKey);
        recoveryInflightPayloads.delete(idempotencyKey);
      },
      () => {
        recoveryInflight.delete(idempotencyKey);
        recoveryInflightPayloads.delete(idempotencyKey);
      },
    );
    return execution;
  };

  /** Execute one document edit exactly once under its idempotency key.
   * The completion record is written inside the execution promise before
   * it resolves, same discipline as export; a rejected edit (revision
   * conflict, unknown path) clears the in-flight entry so a corrected
   * retry executes for real. */
  const executeEdit = (
    payload: {
      readonly sessionId: string;
      readonly path: string;
      readonly content: string;
      readonly expectedRevision: string | null;
    },
    idempotencyKey: string,
  ): Promise<void> => {
    const execution = (async () => {
      await app.editDocument!(
        payload.sessionId,
        {
          path: payload.path,
          content: payload.content,
          expectedRevision: payload.expectedRevision,
        },
        "tui-operator",
      );
      editCompleted.set(idempotencyKey, payload);
    })();
    editInflight.set(idempotencyKey, execution);
    editInflightPayloads.set(idempotencyKey, {
      sessionId: payload.sessionId,
      path: payload.path,
      contentDigest: createHash("sha256").update(payload.content).digest("hex"),
      expectedRevision: payload.expectedRevision,
    });
    execution.then(
      () => {
        editInflight.delete(idempotencyKey);
        editInflightPayloads.delete(idempotencyKey);
      },
      () => {
        editInflight.delete(idempotencyKey);
        editInflightPayloads.delete(idempotencyKey);
      },
    );
    return execution;
  };

  const handleIntent = async (line: string) => {
    let message;
    try {
      message = parseTuiClientMessage(line);
    } catch (error) {
      reject(error, "malformed-client-message");
      return;
    }
    const intent = message.intent;
    try {
      if (intent.type === "session.create") {
        let creation = creations.get(intent.idempotencyKey);
        if (!creation) {
          // Project/agent selections pass through positionally exactly
          // like the TypeScript composer (workspace.ts:8699); the
          // workbench's own refusal of an unknown selection surfaces as
          // intent.rejected through the shared catch below, never a
          // server-side pre-validation that could disagree with it.
          creation = app.start(
            intent.prompt,
            intent.model,
            intent.idempotencyKey,
            intent.project,
            intent.agent,
          );
          creations.set(intent.idempotencyKey, creation);
          // The workbench remembers the key once the session exists; retries
          // after that replay there, so only the in-flight window needs the map.
          creation
            .finally(() => {
              if (creations.get(intent.idempotencyKey) === creation)
                creations.delete(intent.idempotencyKey);
            })
            .catch(() => {});
        }
        const view = await creation;
        activeSessionId = view.id;
        publish();
        emit({
          type: "intent.accepted",
          idempotencyKey: intent.idempotencyKey,
        });
        return;
      }
      if (intent.type === "prompt.submit") {
        if (!app.allViews().some((view) => view.id === intent.sessionId))
          throw new Error(`unknown session ${intent.sessionId}`);
        app.send(intent.sessionId, intent.prompt, intent.idempotencyKey);
        publish();
        emit({
          type: "intent.accepted",
          idempotencyKey: intent.idempotencyKey,
        });
        return;
      }
      if (intent.type === "session.select") {
        if (!app.allViews().some((view) => view.id === intent.sessionId))
          throw new Error(`unknown session ${intent.sessionId}`);
        // Projection switching is server-local render coordination, not a
        // workbench mutation: publish immediately rather than waiting on an
        // invalidation that will never come.
        activeSessionId = intent.sessionId;
        publish();
        return;
      }
      if (intent.type === "run.stop") {
        app.stopRun(intent.sessionId);
        // No acknowledgement: the state transition streaming back through the
        // projection is the evidence, matching the protocol contract.
        return;
      }
      if (intent.type === "transcript.page") {
        const view = app
          .allViews()
          .find((candidate) => candidate.id === intent.sessionId);
        if (!view) throw new Error(`unknown session ${intent.sessionId}`);
        // Paging reads the retained in-memory window: rows the workbench has
        // already dropped for byte budget are honestly absent, signalled by
        // hasMore/nextBeforeSeq rather than invented.
        emit({
          type: "transcript.paged",
          page: tuiTranscriptPage(view, {
            ...(intent.beforeSeq === undefined
              ? {}
              : { beforeSeq: intent.beforeSeq }),
            ...(intent.limit === undefined ? {} : { limit: intent.limit }),
          }),
        });
        return;
      }
      if (intent.type === "approval.decide") {
        const decided = app.decide(intent.holdId, {
          kind: intent.decision,
          by: intent.by,
          ...(intent.reason === undefined ? {} : { reason: intent.reason }),
        });
        if (!decided)
          throw new Error(
            `hold ${intent.holdId} is not a pending approval; it is unknown, expired or already decided`,
          );
        publish();
        // The hold id is the decision's identity on the wire: approvals carry
        // no idempotency key because a repeated decision on the same hold is
        // already a no-op that decides false above.
        emit({ type: "intent.accepted", idempotencyKey: intent.holdId });
        return;
      }
      if (intent.type === "project.stage") {
        reviewed = undefined;
        const id = projectedSessionId();
        if (!id || !app.stageProjectAnswer)
          throw new Error("Ask for a replacement in this project first.");
        const match = /^(.+):([1-9]\d*)(?:-([1-9]\d*))?$/.exec(intent.target);
        if (!match) throw new Error("Use /stage path:first-last");
        const path = match[1]!;
        const first = Number(match[2]);
        const last = Number(match[3] ?? match[2]);
        const { diff, digest } = await app.stageProjectAnswer(
          id,
          path,
          first,
          last,
        );
        const message = "Model proposal: " + JSON.stringify(path) + "\n" + diff;
        if (message.length > 65536)
          throw new Error("Diff exceeds the review limit.");
        reviewed = {
          path,
          digest,
          token: randomUUID(),
          message, proposal: { id, first, last },
        };
        emit({ type: "project.reviewed", message, token: reviewed.token });
        return;
      }
      if (intent.type === "project.git") {
        reviewed = undefined;
        const id = projectedSessionId();
        if (!options.projectEditor || !id || !app.editorGit)
          throw new Error("Confirm a local project first.");
        const files = await app.editorGit(id);
        if (id !== projectedSessionId()) throw new Error("Session changed.");
        await options.projectEditor(files, "edit", true);
        emit({ type: "project.reviewed", message: "Git history closed." });
        return;
      }
      if (intent.type === "project.editor") {
        const editor = options.projectEditor;
        const id = projectedSessionId();
        if (!editor || !id)
          throw new Error(
            "Neovim requires the local terminal and a project session.",
          );
        const prior = reviewed;
        reviewed = undefined;
        if (intent.seq !== undefined) {
          if (!app.editorHistory)
            throw new Error("Timeline editor unavailable.");
          const snapshots = await app.editorHistory(id, intent.seq);
          if (id !== projectedSessionId()) throw new Error("Session changed.");
          await editor(snapshots, intent.mode, true);
          emit({
            type: "project.reviewed",
            message: "Timeline · read-only comparison closed.",
          });
          return;
        }
        if (!prior || prior.token !== intent.token)
          throw new Error("Expired editor review.");
        try {
          if (
            !prior.studio &&
            !prior.proposal &&
            prior.sourceSession === id &&
            app.editorChange
          ) {
            const files = await app.editorChange(id, prior.path, prior.digest);
            await editor(files, intent.mode, true);
            if (projectedSessionId() !== id)
              throw new Error("Session changed.");
            reviewed = { ...prior, token: randomUUID() };
            emit({
              type: "project.reviewed",
              message: prior.message!,
              token: reviewed.token,
            });
            return;
          }
          let studio = prior.studio;
          if (!studio) {
            const proposal = prior.proposal;
            if (!app.editorProposal || !proposal || proposal.id !== id)
              throw new Error("Open an AI proposal to edit it.");
            const files = prior.all?.files ?? [
              {
                path: prior.path,
                first: proposal.first,
                last: proposal.last,
                digest: prior.digest,
              },
            ];
            studio = { id, review: await app.editorProposal(id, files) };
          }
          if (id !== projectedSessionId() || studio.id !== id)
            throw new Error("Session changed.");
          const { drafts, selection } = await editor(
            studio.review.files,
            intent.mode,
            false,
          );
          const prepared = await studio.review.prepare(drafts);
          if (id !== projectedSessionId()) throw new Error("Session changed.");
          const files = studio.review.files.map((file, i) => ({
            ...file,
            ai: file.ai ?? file.draft,
            draft: drafts[i]!,
          }));
          if (selection)
            prepared.message +=
              "\nSelected in Neovim · c to ask NOMO\n" + selection;
          if (prepared.message.length > 65536)
            throw new Error("Review exceeds the display limit.");
          reviewed = {
            path: prior.path,
            digest: "",
            token: randomUUID(),
            studio: {
              id,
              review: { ...studio.review, files },
              apply: prepared.apply,
            },
            message: prepared.message,
          };
          emit({
            type: "project.reviewed",
            message: prepared.message,
            token: reviewed.token,
          });
        } catch (error) {
          if (prior.message && id === projectedSessionId()) {
            reviewed = {
              ...prior,
              token: randomUUID(),
              ...(prior.all
                ? { all: { ...prior.all, token: randomUUID() } }
                : {}),
            };
            const message = bounded(error) + "\n" + prior.message;
            if (message.length <= 65536) {
              emit({
                type: "project.reviewed",
                message,
                token: reviewed.token,
                ...(reviewed.all ? { allToken: reviewed.all.token } : {}),
              });
              return;
            }
          }
          throw error;
        }
        return;
      }
      if (intent.type === "project.undo") {
        reviewed = undefined;
        const id = projectedSessionId();
        if (!id || !app.projectBatchUndo)
          throw new Error("No project batch selected.");
        const { digest, diff, count } = await app.projectBatchUndo(
          id,
          intent.seq,
        );
        if (id !== projectedSessionId()) throw new Error("Session changed.");
        reviewed = {
          token: randomUUID(),
          path: "",
          digest,
          undo: { id, seq: intent.seq },
        };
        emit({
          type: "project.reviewed",
          undo: true,
          token: reviewed.token,
          message: "Undo batch · " + count + " files · reverse diff\n" + diff,
        });
        return;
      }
      if (intent.type === "project.review") {
        reviewed = undefined;
        const sourceSession = projectedSessionId();
        const status = await app.projectWorkspaceStatus?.();
        if (!status)
          throw new Error(
            "Open nomo tui --project <path> and confirm access first.",
          );
        const changes = status.changes;
        if (intent.index === undefined) {
          const message = changes.length
            ? [
                "Review one file with /changes <number>.",
                ...changes.map(
                  (c, i) =>
                    i + 1 + "  " + c.operation + "  " + JSON.stringify(c.path),
                ),
              ].join("\n")
            : "No changes in the project copy.";
          if (message.length > 65536)
            throw new Error("Project change list exceeds the review limit.");
          emit({ type: "project.reviewed", message });
          return;
        }
        const change = changes[intent.index - 1];
        if (!change || !app.projectWorkspaceDiff)
          throw new Error("File not found. Refresh with /changes.");
        const { file, digest } = await app.projectWorkspaceDiff(change.path);
        if (digest !== change.digest)
          throw new Error("Change is stale. Review again.");
        const message =
          file.operation +
          "  " +
          JSON.stringify(change.path) +
          "\n" +
          file.diff;
        if (message.length > 65536)
          throw new Error("Diff exceeds the review limit.");
        reviewed = { message, path: change.path, digest, token: randomUUID(), sourceSession };
        emit({ type: "project.reviewed", message, token: reviewed.token });
        return;
      }
      if (intent.type === "project.apply") {
        if (
          !reviewed ||
          (reviewed.token !== intent.token && reviewed.all?.token !== intent.token) ||
          !app.applyProjectWorkspaceChange
        )
          throw new Error("Review the current change again before applying.");
        const change = reviewed;
        reviewed = undefined;
        if(change.studio){
          if(change.studio.id!==projectedSessionId()||!change.studio.apply)throw new Error("Session changed.");
          await change.studio.apply();
          emit({type:"project.reviewed",message:"Studio edits applied · Timeline → U to undo"});
          return;
        }
        if (change.undo) {
          const { id, seq } = change.undo;
          if (!app.projectBatchUndo || id !== projectedSessionId())
            throw new Error("Session changed.");
          const { count } = await app.projectBatchUndo(id, seq, change.digest);
          emit({
            type: "project.reviewed",
            message: "Undo complete. Restored " + count + " files.",
          });
          return;
        }
        if (change.all && intent.token === change.all.token) {
          const batch = change.proposal?.batch;
          if (
            !batch ||
            !app.applyProjectBatch ||
            batch.id !== projectedSessionId()
          )
            throw new Error("Review all files again.");
          await app.applyProjectBatch(batch.id, batch.runId, change.all.files);
          emit({
            type: "project.reviewed",
            message:
              "Applied all " +
              change.all.files.length +
              " files · Timeline → U to undo\n" +
              change.all.files
                .map((file) => JSON.stringify(file.path))
                .join("\n"),
          });
          return;
        }
        if (change.proposal?.batch && app.applyProjectBatch) {
          const { id, first, last, batch } = change.proposal;
          if (id !== projectedSessionId()) throw new Error("Session changed.");
          await app.applyProjectBatch(id, batch.runId, [
            { path: change.path, first, last, digest: change.digest },
          ]);
          if (batch.remaining.length) await previewNext(batch, change.path);
          else
            emit({
              type: "project.reviewed",
              message:
                "Applied to original project: " + JSON.stringify(change.path),
            });
          return;
        }
        let revision: string | undefined;
        if (change.proposal) {
          const { id, first, last } = change.proposal;
          if (!app.stageProjectAnswer || id !== projectedSessionId())
            throw new Error("Session changed. Review again.");
          const staged = await app.stageProjectAnswer(
            id,
            change.path,
            first,
            last,
            change.digest,
          );
          revision = staged.revision;
        }
        const result = await app.applyProjectWorkspaceChange(
          change.path,
          change.digest,
          change.proposal?.id ?? change.sourceSession,
          revision,
        );
        const batch=change.proposal?.batch;
        if (batch?.remaining.length) {
          await previewNext(batch,change.path);
          return;
        }
        emit({
          type: "project.reviewed",
          message:
            (result.alreadyApplied
              ? "Already applied: "
              : "Applied to original project: ") + JSON.stringify(change.path),
        });
        return;
      }
      if (intent.type === "project.decide") {
        if (!pendingOffer)
          throw new Error(
            "no pending project offer; it was already decided or never existed",
          );
        const offer = pendingOffer;
        // Exactly-once: the offer leaves before the decision executes so a
        // concurrent retry of the same intent can never double-confirm.
        pendingOffer = undefined;
        if (intent.decision === "confirmed") {
          try {
            await openReviewedProject(offer);
          } catch (error) {
            publish();
            throw error;
          }
        } else publish();
        return;
      }
      if (intent.type === "project.recover") {
        if (!recovery || recovery.token !== intent.token)
          throw new Error("Recovery preview expired. Reopen this project.");
        const { offer, preview } = recovery;
        recovery = undefined;
        if (intent.choice === "later") {
          emit({
            type: "project.reviewed",
            message: "Recovery postponed. Reopen the project to continue.",
          });
        } else {
          await openReviewedProject(offer, { preview, choice: intent.choice });
        }
        return;
      }
      if (intent.type === "workspace.undo-preview") {
        if (typeof app.undoPreview !== "function")
          throw new Error(
            "this workbench cannot preview workspace undo, no mutation path exists to answer honestly",
          );
        if (!app.allViews().some((view) => view.id === intent.sessionId))
          throw new Error(`unknown session ${intent.sessionId}`);
        // A thrown preview (evidence mismatch, missing journal) is a
        // rejection, not a crash: the evidence verdict is exactly what the
        // operator must read before deciding anything.
        const preview = await app.undoPreview(
          intent.sessionId,
          intent.operationId,
        );
        // The digest is sha256 over the canonical JSON of the full preview
        // result, mirroring the TypeScript surface's canonicalJson compare:
        // the operator confirms this exact transition, and the apply path
        // recomputes the same digest to detect drift.
        const previewDigest = await sha256Hex(canonicalJson(preview));
        // The reversal transition diffed the way the confirmation reads it:
        // current content (preview.before) toward restored content
        // (preview.after), bounded exactly like the documents previews ,
        // content never crosses raw, only through the bounded rows.
        const boundedDiff = previewDiff(preview.before, preview.after);
        emit({
          type: "workspace.undo-preview-result",
          result: {
            operationId: preview.operationId,
            path: preview.path,
            canApply: preview.canApply,
            ...(preview.reason === undefined ? {} : { reason: preview.reason }),
            diff: boundedDiff.diff,
            ...(boundedDiff.truncated ? { diffTruncated: true } : {}),
            previewDigest,
          },
        });
        return;
      }
      if (intent.type === "workspace.undo") {
        // F2: payload identity decides what a reused key means. A matching
        // payload is the retry the cache exists for; a mismatch is key
        // reuse across different mutations, rejected explicitly, never
        // silently accepted and never executed.
        const undoPayloadMatches = (stored: {
          readonly sessionId: string;
          readonly operationId: string;
          readonly confirmedPreviewDigest: string;
        }): boolean =>
          stored.sessionId === intent.sessionId &&
          stored.operationId === intent.operationId &&
          stored.confirmedPreviewDigest === intent.confirmedPreviewDigest;
        const inflightPayload = undoInflightPayloads.get(intent.idempotencyKey);
        const completedPayload = undoCompleted.get(intent.idempotencyKey);
        if (
          (inflightPayload !== undefined &&
            !undoPayloadMatches(inflightPayload)) ||
          (completedPayload !== undefined &&
            !undoPayloadMatches(completedPayload))
        )
          throw new Error(
            `idempotency key reuse: ${JSON.stringify(intent.idempotencyKey)} already belongs to a different undo, a key names one mutation, never two`,
          );
        let execution = undoInflight.get(intent.idempotencyKey);
        if (execution === undefined && completedPayload !== undefined) {
          // The completed join: a retried key returns the same accepted
          // outcome without re-executing anything.
          emit({
            type: "intent.accepted",
            idempotencyKey: intent.idempotencyKey,
          });
          return;
        }
        if (execution === undefined)
          execution = executeUndo(
            intent.sessionId,
            intent.operationId,
            intent.confirmedPreviewDigest,
            intent.idempotencyKey,
          );
        await execution;
        publish();
        emit({
          type: "intent.accepted",
          idempotencyKey: intent.idempotencyKey,
        });
        return;
      }
      if (intent.type === "session.export") {
        if (!app.allViews().some((view) => view.id === intent.sessionId))
          throw new Error(`unknown session ${intent.sessionId}`);
        // Payload-identity binding (F2): a reused key for a different export
        // rejects; the same export retries with the recorded outcome, never
        // a second file, because wx makes duplicates real artifacts. The
        // in-flight join closes the concurrent-drain hole the completed
        // cache cannot see: two same-key intents inside one drain used to
        // pass the cache check before the first awaited and write two files.
        const inflightPayload = exportInflightPayloads.get(
          intent.idempotencyKey,
        );
        const completed = exportCompleted.get(intent.idempotencyKey);
        if (
          (inflightPayload !== undefined &&
            (inflightPayload.kind !== intent.kind ||
              inflightPayload.sessionId !== intent.sessionId ||
              inflightPayload.documentPath !== intent.documentPath ||
              inflightPayload.confirmedShareDigest !==
                intent.confirmedShareDigest)) ||
          (completed !== undefined &&
            (completed.kind !== intent.kind ||
              completed.sessionId !== intent.sessionId ||
              completed.documentPath !== intent.documentPath ||
              completed.confirmedShareDigest !== intent.confirmedShareDigest))
        )
          throw new Error(
            `idempotency key reuse: ${JSON.stringify(intent.idempotencyKey)} already belongs to a different export, a key names one mutation, never two`,
          );
        let execution = exportInflight.get(intent.idempotencyKey);
        if (execution === undefined && completed !== undefined) {
          // The completed replay: a retried key reports the SAME recorded
          // outcome, the recorded file, never a duplicate artifact.
          emit({
            type: "session.export-result",
            result: {
              kind: completed.kind as "ledger" | "chat" | "document" | "share",
              path: completed.path,
              bytes: completed.bytes,
              ...(completed.entriesCount === undefined
                ? {}
                : { entriesCount: completed.entriesCount }),
            },
          });
          emit({
            type: "intent.accepted",
            idempotencyKey: intent.idempotencyKey,
          });
          return;
        }
        if (execution === undefined)
          execution = executeExport(
            intent.kind,
            intent.sessionId,
            intent.documentPath,
            intent.confirmedShareDigest,
            intent.idempotencyKey,
          );
        // The in-flight join: executor and joiner alike emit the outcome the
        // single execution produced, the joiner never invents one, and a
        // rejected execution rejects both intents with the same truth.
        const outcome = await execution;
        emit({
          type: "session.export-result",
          result: {
            kind: outcome.kind as "ledger" | "chat" | "document" | "share",
            path: outcome.path,
            bytes: outcome.bytes,
            ...(outcome.entriesCount === undefined
              ? {}
              : { entriesCount: outcome.entriesCount }),
          },
        });
        emit({
          type: "intent.accepted",
          idempotencyKey: intent.idempotencyKey,
        });
        return;
      }
      if (intent.type === "workspace.recovery-plan") {
        if (
          typeof app.planRecoveryJob !== "function" ||
          typeof app.recoveryJobStatus !== "function" ||
          typeof app.applyRecoveryJob !== "function"
        )
          throw new Error("this workbench cannot run recovery mutations");
        if (!app.allViews().some((view) => view.id === intent.sessionId))
          throw new Error(`unknown session ${intent.sessionId}`);
        // Replanning with the same jobId converges: the job record keyed
        // `${sessionId}:${jobId}` is overwritten with the identical
        // request, and the runtime recomputes the same signed plan. The
        // key discipline is still payload-bound below via the apply cache ,
        // for plans the jobId itself is the identity.
        const plan = await app.planRecoveryJob(intent.sessionId, {
          jobId: intent.jobId,
          selection:
            intent.selection.kind === "operations"
              ? {
                  kind: "operations",
                  operationIds: [...intent.selection.operationIds],
                }
              : { kind: "run", runId: intent.selection.runId },
        });
        const shaped = plan as {
          jobId: string;
          planDigest: string;
          selection: { kind: string };
          boundary: { sequence: number; digest: string };
          steps: readonly {
            operationId: string;
            sequence: number;
            scope: string;
            resources: readonly string[];
          }[];
          residuals: readonly unknown[];
        };
        // The digest is the FULL canonical plan's identity, bounding the
        // display never weakens what the operator confirms.
        const stepsTruncated = shaped.steps.length > RECOVERY_STEPS_WIRE_CAP;
        const steps = shaped.steps
          .slice(0, RECOVERY_STEPS_WIRE_CAP)
          .map((step) => ({
            operationId: step.operationId,
            sequence: step.sequence,
            scope: step.scope,
            resources: step.resources,
          }));
        const residualsTruncated =
          shaped.residuals.length > RECOVERY_RESIDUALS_WIRE_CAP;
        const residuals = shaped.residuals.slice(
          0,
          RECOVERY_RESIDUALS_WIRE_CAP,
        );
        emit({
          type: "workspace.recovery-plan-result",
          result: {
            jobId: shaped.jobId,
            planDigest: shaped.planDigest,
            selectionKind: shaped.selection.kind as "operations" | "run",
            boundarySequence: shaped.boundary.sequence,
            boundaryDigest: shaped.boundary.digest,
            steps,
            stepCount: shaped.steps.length,
            stepsTruncated,
            residuals,
            residualCount: shaped.residuals.length,
            residualsTruncated,
          },
        });
        emit({
          type: "intent.accepted",
          idempotencyKey: intent.idempotencyKey,
        });
        return;
      }
      if (intent.type === "workspace.recovery-apply") {
        if (
          typeof app.applyRecoveryJob !== "function" ||
          typeof app.recoveryJobStatus !== "function"
        )
          throw new Error("this workbench cannot run recovery mutations");
        if (!app.allViews().some((view) => view.id === intent.sessionId))
          throw new Error(`unknown session ${intent.sessionId}`);
        // Payload identity binding (r26 F2 discipline): a reused key with
        // a different job or digest is idempotency-key-reuse rejection, in
        // flight or completed alike, because the mutation one key names is
        // fixed from its first arrival, not only after completion.
        const inflightPayload = recoveryInflightPayloads.get(
          intent.idempotencyKey,
        );
        const stored = recoveryCompleted.get(intent.idempotencyKey);
        if (
          (inflightPayload !== undefined &&
            (inflightPayload.sessionId !== intent.sessionId ||
              inflightPayload.jobId !== intent.jobId ||
              inflightPayload.confirmedPlanDigest !==
                intent.confirmedPlanDigest)) ||
          (stored !== undefined &&
            (stored.sessionId !== intent.sessionId ||
              stored.jobId !== intent.jobId ||
              stored.confirmedPlanDigest !== intent.confirmedPlanDigest))
        )
          throw new Error(
            `idempotency key reuse: ${JSON.stringify(intent.idempotencyKey)} already belongs to a different recovery apply - a key names one mutation, never two`,
          );
        if (inflightPayload === undefined && stored !== undefined) {
          // The retry of an already-applied mutation accepts honestly:
          // the stored completion IS the proof the workbench saw it once.
          emit({
            type: "intent.accepted",
            idempotencyKey: intent.idempotencyKey,
          });
          return;
        }
        // The in-flight join: executor and joiner alike emit the outcome the
        // single execution produced, verbatim, including the unconfirmed
        // shape when the apply threw, because a joiner handed a fabricated
        // replay would misreport an unresolved mutation as settled truth.
        const execution =
          recoveryInflight.get(intent.idempotencyKey) ??
          executeRecoveryApply(
            intent.sessionId,
            intent.jobId,
            intent.confirmedPlanDigest,
            intent.idempotencyKey,
          );
        const outcome = await execution;
        publish(); // the session status changes with the outcome
        emit({
          type: "workspace.recovery-outcome",
          result: {
            jobId: outcome.jobId,
            status: outcome.status,
            ...(outcome.outcomes === undefined
              ? {}
              : { outcomes: outcome.outcomes }),
            ...(outcome.residuals === undefined
              ? {}
              : { residuals: outcome.residuals }),
            ...(outcome.pause === undefined ? {} : { pause: outcome.pause }),
            ...(outcome.unconfirmed === undefined
              ? {}
              : { unconfirmed: outcome.unconfirmed }),
            ...(outcome.message === undefined
              ? {}
              : { message: outcome.message }),
          },
        });
        emit({
          type: "intent.accepted",
          idempotencyKey: intent.idempotencyKey,
        });
        return;
      }
      if (intent.type === "workspace.recovery-status") {
        if (typeof app.recoveryJobStatus !== "function")
          throw new Error("this workbench cannot run recovery mutations");
        if (!app.allViews().some((view) => view.id === intent.sessionId))
          throw new Error(`unknown session ${intent.sessionId}`);
        const status = await app.recoveryJobStatus(
          intent.sessionId,
          intent.jobId,
        );
        const shaped = status as Record<string, unknown>;
        const isPlan = "planDigest" in shaped || "digest" in shaped;
        const detailJson = JSON.stringify(shaped);
        if (detailJson.length > RECOVERY_DETAIL_MAX_BYTES)
          throw new Error(
            "the recovery detail exceeds the wire bound, read it in the TS surface",
          );
        emit({
          type: "workspace.recovery-status-result",
          result: {
            jobId: intent.jobId,
            shape: isPlan ? "plan" : "result",
            ...(typeof shaped.status === "string"
              ? { status: shaped.status }
              : {}),
            ...(typeof shaped.planDigest === "string"
              ? { planDigest: shaped.planDigest }
              : {}),
            ...(Array.isArray(shaped.steps)
              ? { steps: shaped.steps as readonly unknown[] }
              : {}),
            ...(Array.isArray(shaped.outcomes)
              ? { outcomes: shaped.outcomes as readonly unknown[] }
              : {}),
            ...(Array.isArray(shaped.residuals)
              ? { residuals: shaped.residuals as readonly unknown[] }
              : {}),
            detailJson,
          },
        });
        return;
      }
      if (intent.type === "workspace.document-read") {
        if (typeof app.document !== "function")
          throw new Error("this workbench cannot read documents");
        if (!app.allViews().some((view) => view.id === intent.sessionId))
          throw new Error(`unknown session ${intent.sessionId}`);
        const doc = await app.document(intent.sessionId, intent.path);
        const shaped = doc as {
          content: string | null;
          revision: string | null;
        };
        if (shaped.content === null || shaped.revision === null)
          throw new Error(`unknown document ${intent.path}`);
        emit({
          type: "workspace.document-content",
          result: {
            path: intent.path,
            content: shaped.content,
            revision: shaped.revision,
          },
        });
        return;
      }
      if (intent.type === "documents.diff") {
        // The one lazy pair r20's no-lazy decision sanctions (R39): a
        // read-only point query against the caller's projected session
        // workspace. No republish machinery: the answer is point-queried,
        // the operation list itself rides the existing r20 projection.
        if (typeof app.workspace !== "function")
          throw new Error("this workbench cannot report workspace operations");
        const sessionId = projectedSessionId();
        if (sessionId === undefined)
          throw new Error("no session is projected for this client");
        let workspace: WorkspaceRead;
        try {
          workspace = app.workspace(sessionId);
        } catch {
          throw new Error(`unknown session workspace ${sessionId}`);
        }
        const operation = workspace.operations.find(
          (candidate) => candidate.id === intent.operationId,
        );
        if (!operation)
          throw new Error(
            `unknown operation ${intent.operationId} in the projected session workspace - the operation list rides the documents projection, nothing is fabricated`,
          );
        const before = operation.before ?? "[does not exist]";
        const after = operation.after ?? "[does not exist]";
        // Content truncation of a review surface is a lie: before/after are
        // bounded by the wire caps, and a single operation whose combined
        // content would exceed the review cap refuses honestly with the size
        // named rather than truncating silently. 256000 is the workspace's
        // own per-file bound, the same scale document-content validates.
        const DIFF_REVIEW_MAX_BYTES = 256_000;
        const combinedBytes =
          Buffer.byteLength(before, "utf8") + Buffer.byteLength(after, "utf8");
        if (combinedBytes > DIFF_REVIEW_MAX_BYTES)
          throw new Error(
            `operation ${intent.operationId} carries ${combinedBytes} bytes of before/after content, over the ${DIFF_REVIEW_MAX_BYTES} byte diff-review cap - review it in the workspace directly, the viewer refuses to truncate a review surface`,
          );
        emit({
          type: "documents.diff-result",
          result: {
            operationId: operation.id,
            path: operation.path,
            kind: operation.kind,
            before,
            after,
          },
        });
        return;
      }
      if (intent.type === "workspace.document-edit") {
        if (typeof app.editDocument !== "function")
          throw new Error("this workbench cannot edit documents");
        if (!app.allViews().some((view) => view.id === intent.sessionId))
          throw new Error(`unknown session ${intent.sessionId}`);
        // Payload identity binding (r26 F2): a reused key with a different
        // edit is idempotency-key-reuse rejection, in flight or completed
        // alike. The in-flight identity carries the sha256 of the content,
        // never the content itself; the completed record is the full payload
        // because it IS the exact mutation the key names.
        const payload = {
          sessionId: intent.sessionId,
          path: intent.path,
          content: intent.content,
          expectedRevision: intent.expectedRevision,
        };
        const contentDigest = createHash("sha256")
          .update(payload.content)
          .digest("hex");
        const inflightPayload = editInflightPayloads.get(intent.idempotencyKey);
        const stored = editCompleted.get(intent.idempotencyKey);
        if (
          (inflightPayload !== undefined &&
            (inflightPayload.sessionId !== payload.sessionId ||
              inflightPayload.path !== payload.path ||
              inflightPayload.contentDigest !== contentDigest ||
              inflightPayload.expectedRevision !== payload.expectedRevision)) ||
          (stored !== undefined &&
            (stored.sessionId !== payload.sessionId ||
              stored.path !== payload.path ||
              stored.content !== payload.content ||
              stored.expectedRevision !== payload.expectedRevision))
        )
          throw new Error(
            `idempotency key reuse: ${JSON.stringify(intent.idempotencyKey)} already belongs to a different edit - a key names one mutation, never two`,
          );
        if (inflightPayload === undefined && stored !== undefined) {
          // The honest retry answer: already applied. A fresh revision guard
          // would conflict because the first application already moved the
          // revision forward - the cache exists precisely for this.
          emit({
            type: "intent.accepted",
            idempotencyKey: intent.idempotencyKey,
          });
          return;
        }
        // The in-flight join: executor and joiner alike await the single
        // application. A rejected execution rejects both intents with the
        // same verdict; neither claims acceptance for a mutation that never
        // happened.
        const execution =
          editInflight.get(intent.idempotencyKey) ??
          executeEdit(payload, intent.idempotencyKey);
        await execution;
        // The edit rides the existing operation-log republish: the documents
        // panel refresh is invalidation-driven already, and the acceptance
        // follows the effect on the wire (R30 ordering).
        publish();
        emit({
          type: "intent.accepted",
          idempotencyKey: intent.idempotencyKey,
        });
        return;
      }
      if (intent.type === "session.branch") {
        if (typeof app.branch !== "function")
          throw new Error("this workbench cannot run branch mutations");
        const parent = app
          .allViews()
          .find((view) => view.id === intent.sessionId);
        if (!parent) throw new Error(`unknown session ${intent.sessionId}`);
        // Default seq mirrors TS exactly: the newest user event when the
        // intent carries none. An absent transcript means there is nothing
        // to branch from, the honest refusal, not a guess.
        let seq = intent.seq;
        if (seq === undefined) {
          const newest = [...parent.events]
            .reverse()
            .find((event) => event.kind === "user");
          if (!newest) throw new Error("no user message to branch from");
          seq = newest.seq;
        }
        // Idempotency is the workbench's own: branch keys by
        // (idempotencyKey, payload) through this.request, a retried key with
        // the same payload returns the SAME child without duplicating, a
        // reused key with a different payload throws inside the domain. The
        // transport adds nothing because adding anything would be looser or
        // stricter than the truth.
        const child = (await app.branch(intent.sessionId, {
          seq,
          snapshotDocuments: true,
          idempotencyKey: intent.idempotencyKey,
        })) as { id: string };
        publish(); // the child joins the sessions list, R30 ordering
        emit({
          type: "session.branched",
          result: { parentId: intent.sessionId, childId: child.id, seq },
        });
        emit({
          type: "intent.accepted",
          idempotencyKey: intent.idempotencyKey,
        });
        return;
      }
      if (intent.type === "settings.patch") {
        if (
          typeof app.patchHarnessSettings !== "function" ||
          typeof app.patchHarnessTextSettings !== "function"
        )
          throw new Error(
            "this workbench cannot mutate harness settings, no mutation path exists to execute honestly",
          );
        // Validation is fully upfront so the patch applies atomically: a
        // mixed patch never half-applies. The transport validates ranges
        // itself because patchHarnessSettings CLAMPS silently, the wire
        // contract is that out-of-range input is rejected with the bounds
        // named, never clamped into a different value than the operator
        // typed.
        const numericEntries: [string, number][] = [];
        const textEntries: [string, string][] = [];
        for (const [key, value] of Object.entries(expandHarnessPresetPatch(intent.patch))) {
          if (key === "permissionMode")
            throw new Error(
              "permissionMode is server-controlled authority, not a preference, the wire is not a path around that",
            );
          if (Object.hasOwn(HARNESS_SETTINGS, key)) {
            const spec = HARNESS_SETTINGS[key as HarnessSettingKey];
            if (typeof value !== "number" || !Number.isFinite(value))
              throw new Error(
                `Invalid ${key}: expected a finite number, got ${typeof value === "string" ? JSON.stringify(value) : typeof value}.`,
              );
            if (value < spec.min || value > spec.max)
              throw new Error(
                `${key} must be between ${spec.min} and ${spec.max}; got ${value}, nothing applied.`,
              );
            if (spec.precision === undefined && !Number.isInteger(value))
              throw new Error(
                `Invalid ${key}: ${spec.label} is an integer limit between ${spec.min} and ${spec.max}; got ${value}.`,
              );
            if (spec.precision !== undefined) {
              const factor = 10 ** spec.precision;
              if (Math.round(value * factor) / factor !== value)
                throw new Error(
                  `Invalid ${key}: ${spec.label} carries at most ${spec.precision} decimal places between ${spec.min} and ${spec.max}; got ${value}.`,
                );
            }
            numericEntries.push([key, value]);
            continue;
          }
          if (Object.hasOwn(HARNESS_TEXT_SETTINGS, key)) {
            const rejection = harnessTextSettingRejection(
              key as HarnessTextSettingKey,
              value,
            );
            if (rejection) throw new Error(rejection);
            textEntries.push([key, value as string]);
            continue;
          }
          throw new Error(
            `Unknown harness setting ${key}. Known numeric: ${Object.keys(HARNESS_SETTINGS).sort().join(", ")}. Known selections: ${Object.keys(HARNESS_TEXT_SETTINGS).sort().join(", ")}.`,
          );
        }
        // Naturally idempotent and synchronous: applying the same patch
        // twice converges to the same resolved state, so the intent key
        // needs no execution cache, the republished panel echoing the
        // resolved value is the honesty loop closing.
        if (numericEntries.length)
          app.patchHarnessSettings(Object.fromEntries(numericEntries));
        if (textEntries.length)
          app.patchHarnessTextSettings(Object.fromEntries(textEntries));
        // Audit note: persist() inside both patch paths ends in
        // notifyStateListeners(), so the reactive publish fires on a
        // microtask, but the explicit publish here is synchronous-order
        // insurance exactly like executeUndo, and the comparison-based
        // republish discipline makes the duplicate a no-op when nothing
        // further changed.
        publish();
        emit({
          type: "intent.accepted",
          idempotencyKey: intent.idempotencyKey,
        });
        return;
      }
      if (intent.type === "session.patch") {
        if (typeof app.patchSession !== "function")
          throw new Error(
            "this workbench cannot mutate session metadata, no mutation path exists to answer honestly",
          );
        // The wire never carries `project`: rebinding a session's project is
        // an authority-relevant action (the binding gates filesystem access
        // through projectAccess confirmation flows) and deserves its own
        // boundary analysis, same discipline as permissionMode in settings.
        // sessionPatch itself would accept it; the wire is not a path around
        // that decision.
        const keys = Object.keys(intent.patch);
        if (keys.includes("project"))
          throw new Error(
            "project rebinding is an authority decision, not wire metadata, the wire carries title, pinned, archived and tags only",
          );
        const unknown = keys.filter(
          (key) => !["title", "pinned", "archived", "tags"].includes(key),
        );
        if (unknown.length > 0)
          throw new Error(
            `Unknown session patch keys: ${unknown.join(", ")}. The wire carries title, pinned, archived and tags.`,
          );
        // A thrown patchSession (unknown session, invalid value shapes) is
        // rejection, not a crash, the validation verdict is the answer.
        app.patchSession(intent.sessionId, intent.patch);
        // R30 ordering: publish before acceptance so the snapshot carrying
        // the renamed/archived session precedes intent.accepted on the wire.
        publish();
        emit({
          type: "intent.accepted",
          idempotencyKey: intent.idempotencyKey,
        });
        return;
      }
      if (intent.type === "provider.connect") {
        if (intent.providerId === "chatgpt") {
          if (typeof app.connectChatGpt !== "function")
            throw new Error("this workbench cannot sign in with ChatGPT");
          await app.connectChatGpt((url) => emit({ type: "provider.signin", url }));
        } else {
          await connectPreset(app, intent.providerId, intent.apiKey);
        }
        publish();
        emit({ type: "intent.accepted", idempotencyKey: intent.idempotencyKey });
        return;
      }
      if (intent.type === "session.model.select") {
        if (typeof app.selectSessionModel !== "function")
          throw new Error(
            "this workbench cannot select session models, no mutation path exists to answer honestly",
          );
        // selectSessionModel is the mutation's full authority: settle-state
        // refusals (running/queued/recovery), the saved-provider-identity
        // chain and the catalog membership check all live there with their
        // TS-verbatim messages, and any throw is rejection through the shared
        // catch, never a server-side pre-validation that could disagree.
        // Naturally idempotent: setting the same model twice converges, so
        // the intent key needs no execution cache, exactly like settings.patch.
        await app.selectSessionModel(intent.sessionId, intent.modelId);
        // R30 ordering: publish before acceptance so the snapshot carrying
        // the session's new model field precedes intent.accepted on the wire.
        publish();
        emit({
          type: "intent.accepted",
          idempotencyKey: intent.idempotencyKey,
        });
        return;
      }
      if (intent.type === "agent.revoke") {
        if (typeof app.revokeAgent !== "function")
          throw new Error(
            "this workbench cannot revoke agents, no mutation path exists to answer honestly",
          );
        // Exactly-once through the completion cache: revocation is NOT
        // convergent (the second execution refuses already-revoked), so the
        // join must be evaluated BEFORE the revocation-state checks, or a
        // legitimate retry would die on the refusal it itself caused.
        // Payload identity is the agent id itself: the same key naming a
        // different agent is key reuse across different mutations.
        const completedAgent = revokeCompleted.get(intent.idempotencyKey);
        if (completedAgent !== undefined && completedAgent !== intent.agentId)
          throw new Error(
            `idempotency key reuse: ${JSON.stringify(intent.idempotencyKey)} already belongs to a different revocation, a key names one mutation, never two`,
          );
        if (completedAgent === intent.agentId) {
          publish();
          emit({
            type: "intent.accepted",
            idempotencyKey: intent.idempotencyKey,
          });
          return;
        }
        // The TS-verbatim pre-checks live server-side now (the client holds
        // no revocation list): the session-usage check first, then the
        // already-revoked check, same order as the TS slash handler.
        if (!app.allViews().some((view) => view.agent === intent.agentId))
          throw new Error(
            "No local Workbench session uses that agent identity.",
          );
        if (
          typeof app.isAgentRevoked === "function" &&
          app.isAgentRevoked(intent.agentId)
        )
          throw new Error(
            `Agent ${intent.agentId} is already revoked locally.`,
          );
        let execution = revokeInflight.get(intent.idempotencyKey);
        if (execution === undefined) {
          execution = (async () => {
            const result = await app.revokeAgent!(
              intent.agentId,
              "tui-operator",
            );
            revokeCompleted.set(intent.idempotencyKey, intent.agentId);
            while (revokeCompleted.size > UNDO_CACHE_LIMIT) {
              const oldest = revokeCompleted.keys().next().value;
              if (oldest === undefined) break;
              revokeCompleted.delete(oldest);
            }
            return result;
          })();
          revokeInflight.set(intent.idempotencyKey, execution);
          try {
            await execution;
          } finally {
            revokeInflight.delete(intent.idempotencyKey);
          }
        } else {
          await execution;
        }
        // R30 ordering: publish before acceptance so the health and session
        // surfaces carrying the revocation precede intent.accepted.
        publish();
        emit({
          type: "intent.accepted",
          idempotencyKey: intent.idempotencyKey,
        });
        return;
      }
      if (intent.type === "harness.admin") {
        if (!app.pendingApprovalsFor || !app.approveHarnessProposal || !app.rejectHarnessProposal)
          throw new Error("this workbench has no harness to administer");
        if (!app.allViews().some((view) => view.id === intent.sessionId))
          throw new Error(`unknown session ${intent.sessionId}`);
        let notice = "";
        if (intent.verb === "style") {
          if (!app.harnessStyle) throw new Error("this workbench has no style search");
          const status = app.harnessStyle(intent.command!, intent.value);
          emit({
            type: "harness.admin-result",
            result: {
              sessionId: intent.sessionId,
              notice: status.notice,
              items: [{ digest: status.digest, complete: true, lines: status.lines }],
              style: true,
            },
          });
          emit({ type: "intent.accepted", idempotencyKey: intent.idempotencyKey });
          return;
        }
        if (intent.verb === "approve") {
          const item = harnessItems(await app.pendingApprovalsFor(intent.sessionId))
            .find((candidate) => candidate.digest === intent.digest);
          if (!item?.complete)
            throw new Error("No proposal shown in full matches that digest. Use /harness list, or the CLI for a very large one.");
          await app.approveHarnessProposal(intent.sessionId, intent.digest!);
          notice = "Approved. The lesson applies from the next turn.";
          publish();
        } else if (intent.verb === "reject") {
          await app.rejectHarnessProposal(intent.sessionId, intent.digest!, "rejected in the terminal");
          notice = "Rejected. Nothing changed.";
          publish();
        }
        const items = intent.verb === "progress"
          ? []
          : harnessItems(await app.pendingApprovalsFor(intent.sessionId));
        if (intent.verb === "progress") {
          if (!app.harnessProgress) throw new Error("this workbench cannot measure progress");
          notice = app.harnessProgress();
        }
        notice ||= `${items.length} awaiting a decision in this conversation.`;
        emit({
          type: "harness.admin-result",
          result: { sessionId: intent.sessionId, notice, items },
        });
        emit({ type: "intent.accepted", idempotencyKey: intent.idempotencyKey });
        return;
      }
      if (intent.type === "session.compact") {
        if (typeof app.compact !== "function")
          throw new Error(
            "this workbench cannot compact sessions, no mutation path exists to answer honestly",
          );
        if (!app.allViews().some((view) => view.id === intent.sessionId))
          throw new Error(`unknown session ${intent.sessionId}`);
        const completedPayload = compactCompleted.get(intent.idempotencyKey);
        if (completedPayload !== undefined) {
          if (
            completedPayload.sessionId !== intent.sessionId ||
            completedPayload.confirmedTailSeq !== intent.confirmedTailSeq
          )
            throw new Error(
              `idempotency key reuse: ${JSON.stringify(intent.idempotencyKey)} already belongs to a different compaction, a key names one mutation, never two`,
            );
          // A retried key with the same payload returns the recorded outcome:
          // compaction is not idempotent, so executing again would silently
          // compact twice. Acceptance either way, the first execution did it.
          emit({
            type: "intent.accepted",
            idempotencyKey: intent.idempotencyKey,
          });
          return;
        }
        // The drift gate mirrors the TS apply path: the operator confirmed
        // compaction of the conversation as they last saw it; events that
        // arrived since are truth they never reviewed.
        const view = app
          .allViews()
          .find((candidate) => candidate.id === intent.sessionId)!;
        const liveTailSeq = view.events.at(-1)?.seq ?? 0;
        if (liveTailSeq !== intent.confirmedTailSeq)
          throw new Error("The conversation changed. Request /compact again.");
        const result = app.compact(intent.sessionId);
        compactCompleted.set(intent.idempotencyKey, {
          sessionId: intent.sessionId,
          confirmedTailSeq: intent.confirmedTailSeq,
        });
        // The bounded result event: counts and bounded identity lists mirror
        // the TS detail panel; the summary caps at 2000 characters with an
        // honest truncation flag.
        const RETAINED_WIRE_LIMIT = 50;
        const SUMMARY_WIRE_LIMIT = 2000;
        const retainedTruncated =
          result.retainedMessageIds.length > RETAINED_WIRE_LIMIT;
        const summaryTruncated = result.summary.length > SUMMARY_WIRE_LIMIT;
        // R30 ordering: the snapshot carrying the compaction (context counts,
        // the context.compacted transcript row) precedes the result event and
        // the acceptance.
        publish();
        emit({
          type: "session.compact-result",
          result: {
            sessionId: intent.sessionId,
            omittedMessageCount: result.omittedMessageCount,
            createdAt: result.createdAt,
            retainedMessageIds: result.retainedMessageIds.slice(
              0,
              RETAINED_WIRE_LIMIT,
            ),
            retainedCount: result.retainedMessageIds.length,
            retainedTruncated,
            summary: result.summary.slice(0, SUMMARY_WIRE_LIMIT),
            summaryTruncated,
          },
        });
        emit({
          type: "intent.accepted",
          idempotencyKey: intent.idempotencyKey,
        });
        return;
      }
      if (intent.type === "palette.execute")
        throw new Error(
          "palette execution is UI-owned render context; the transport server does not execute palette commands",
        );
      if (intent.type === "view.select")
        throw new Error(
          "view selection is client-owned render context; the transport server does not mirror client panels",
        );
      throw new Error(`unsupported intent`);
    } catch (error) {
      if (
        intent.type === "project.recover" ||
        intent.type === "project.git" ||
        intent.type === "project.editor" ||
        intent.type === "project.undo" ||
        intent.type === "project.apply" ||
        intent.type === "project.review" ||
        intent.type === "project.stage"
      ) {
        emit({
          type: "project.reviewed",
          message: "Review stopped: " + bounded(error),
        });
        return;
      }
      reject(
        error,
        "intent-execution-failed",
        "idempotencyKey" in intent ? intent.idempotencyKey : undefined,
      );
    }
  };

  // Every diff gets its own approval. Cancelling discards the rest of the
  // review. Nothing from a cancelled or hidden run can become a write.
  async function previewNext(batch: AutoReview, applied?: string) {
    const { id, runId, remaining, count } = batch;
    const target = remaining[0];
    const current = () =>
      !closed &&
      id === projectedSessionId() &&
      app
        .allViews()
        .some((v) => v.id === id && v.runId === runId && v.status === "idle");
    if (!target || !current() || !app.stageProjectAnswer) return;
    const { path, first, last } = target;
    const prefix = applied ? "Applied: " + JSON.stringify(applied) + "\n" : "";
    try {
      const { diff, digest } = await app.stageProjectAnswer(
        id,
        path,
        first,
        last,
      );
      if (!current()) return;
      const position =
        count > 1 ? count - remaining.length + 1 + "/" + count + " · " : "";
      // Validate every pending replacement before offering the first write.
      const files = [{ path, first, last, digest }];
      let diffs = diff;
      for (const peer of remaining.slice(1)) {
        const next = await app.stageProjectAnswer(
          id,
          peer.path,
          peer.first,
          peer.last,
        );
        if (!current()) return;
        files.push({ ...peer, digest: next.digest });
        diffs += next.diff;
      }
      const hint =
        remaining.length > 1
          ? "B  Apply all " +
            remaining.length +
            " files  ·  A  First file only  ·  c  Revise all\n"
          : "";
      const message =
        prefix +
        hint +
        position +
        "Local model: " +
        JSON.stringify(path) +
        " · " +
        first +
        (first === last ? "" : "-" + last) +
        "\n" +
        diffs;
      if (message.length > 65536)
        throw new Error("Diff exceeds the review limit.");
      const all = files.length > 1 ? { token: randomUUID(), files } : undefined;
      reviewed = {
        path,
        digest,
        token: randomUUID(),
        message, ...(all ? { all } : {}),
        proposal: {
          id,
          first,
          last,
          batch: { ...batch, remaining: remaining.slice(1) },
        },
      };
      emit({
        type: "project.reviewed",
        message,
        token: reviewed.token,
        ...(all ? { allToken: all.token } : {}),
      });
    } catch (error) {
      if (current())
        emit({
          type: "project.reviewed",
          message: prefix + "No write proposed: " + bounded(error),
        });
    }
  }
  const unsubscribe = app.subscribe(() => {
    publish();
    const id = projectedSessionId();
    if (!id || closed || !app.stageProjectAnswer) return;
    const preview=app.takeProjectPreview?.(id);
    if (!preview) return;
    reviewed=undefined;
    if (!preview.target) {
      emit({type:"project.reviewed",message:"No matching source found. Mention the behavior, a symbol or a literal from the project."});
      return;
    }
    const {path,first,last,related}=preview.target;
    const spans = [{path,first,last},...(related??[]).map(({path,first,last})=>({path,first,last}))];
    const remaining = spans.filter((span,i)=>spans.findIndex(p=>p.path===span.path)===i);
    void previewNext({id,runId:preview.runId,remaining,count:remaining.length});
  });

  const close = () => {
    if (closed) return;
    closed = true;
    pendingWrites.length = 0;
    unsubscribe();
    try {
      output.end();
    } catch {
      // The peer is already gone.
    }
  };

  output.on("error", () => close());
  output.on("close", () => close());

  // UTF-8 framing integrity: pipe chunks split at kernel byte boundaries,
  // never at character boundaries, so a per-chunk toString() would decode a
  // multi-byte character split across two chunks as U+FFFD in both halves -
  // silently corrupting operator text (non-ASCII prompts, document content)
  // before JSON parsing, with no downstream validation able to detect it.
  // The StringDecoder holds partial sequences across chunks; string chunks
  // (in-memory test streams) pass through unchanged.
  const decoder = new StringDecoder("utf8");
  let incoming = "";
  input.on("data", (chunk: Buffer | string) => {
    if (closed) return;
    incoming += typeof chunk === "string" ? chunk : decoder.write(chunk);
    // F1: the pending-input cap mirrors closeForOverflow's discipline
    // exactly, one best-effort diagnostic, then close. The check runs
    // BEFORE newline consumption so a giant single line is caught at the
    // same bound as a newline-less stream; legitimately sized intents are
    // two orders of magnitude below the cap, so no real flow can trip it.
    if (!closed && incoming.length > TUI_WIRE_INPUT_MAX_BYTES) {
      try {
        const line = serializeTuiProtocolMessage({
          type: "diagnostic",
          message:
            "wire input overflow, intent bytes without a newline exceeded the cap, connection closed",
        });
        parseTuiProtocolMessage(line);
        output.write(`${line}\n`);
      } catch {
        // The stream is already untrustworthy; the close carries the signal.
      }
      close();
      return;
    }
    let index = incoming.indexOf("\n");
    while (index >= 0) {
      const line = incoming.slice(0, index);
      incoming = incoming.slice(index + 1);
      if (line.trim()) void handleIntent(line);
      index = incoming.indexOf("\n");
    }
  });
  input.on("end", () => {
    // Flush any trailing partial sequence before closing: a complete final
    // character must still decode; a genuinely truncated tail surfaces as
    // U+FFFD, which is the honest rendering of corrupt input.
    incoming += decoder.end();
    close();
  });
  input.on("error", () => close());

  // Exactly one initial full snapshot per connection, before anything else.
  publish();

  return { close };
}
