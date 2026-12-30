import process from "node:process";
import { readFile } from "node:fs/promises";

import {
  classifyTool,
  loadFacts,
  toEvaluationContext,
  validateFactsFile,
} from "../../registry/src/index.ts";
import type { EvaluationResult, FactsFile, FactsReport } from "../../registry/src/index.ts";
import { decide, HoldQueue, loadPolicy, policyDigest } from "../../policy/src/index.ts";
import { devKeyProvider } from "../../ledger/src/sign.ts";
import { jsonlStore } from "../../ledger/src/store.ts";
import type { JsonlEntry, JsonlReceipt } from "../../ledger/src/store.ts";
import type { LedgerStore, KeyProvider } from "../../ledger/src/index.ts";
import type {
  PolicyCall,
  PolicyDecision,
  ValidPolicy,
} from "../../policy/src/index.ts";

import { forwardPromptMessage } from "./forward/prompts.ts";
import { forwardResourceMessage } from "./forward/resources.ts";
import {
  captureLegacyEnvelope,
  validateLegacyCapture,
  validateLegacyOutcome,
  type LegacyBindingResolver,
  type LegacyCaptureEvidence,
  type LegacyProxyBinding,
} from "./forward/legacy-binding.ts";
import { interceptCall, LegacyCaptureRefusalError } from "./forward/tools.ts";
import {
  evaluateWithAgentPolicy,
  type AgentPolicyGate,
} from "./forward/agent-policy.ts";
import {
  loadAgentPolicy,
  type GrantedIdentity,
  type LoadedAgentPolicy,
  type Scope,
} from "../../agent-policy/src/index.ts";
import type {
  InterceptedCall,
  JsonRpcError,
  JsonRpcResult,
} from "./forward/tools.ts";
import type {
  JsonObject,
  JsonRpcErrorBody,
  JsonRpcId,
  JsonRpcMessage,
  JsonRpcNotification,
  JsonRpcRequest,
} from "./rpc.ts";
import { LEGACY_BINDING_NAMES } from "./legacy-root.ts";
import { relayNotification } from "./relay/notifications.ts";
import { relayServerRequest, relayServerResponse } from "./relay/requests.ts";
import type { JsonRpcResponse } from "./relay/requests.ts";
import { Session } from "./session.ts";
import {
  DEFAULT_INBOUND_MAX_BYTES,
  JsonRpcInputError,
  ProxyOutputError,
  assertInboundLineCeiling,
  assertOutboundLineCeiling,
  assertOutboundQueueCeiling,
  assertSingleJsonRpcMessage,
} from "./hardening.ts";
import { ReadBuffer, spawnUpstream } from "./transport/stdio.ts";
import { upstreamHttp } from "./transport/http.ts";
import type { UpstreamProcess } from "./transport/stdio.ts";

export type ProxyPosture = "fail-closed" | "observe" | "observe-only";
export type ProxyTransport = "stdio" | "http";
export type ProxyShutdownSignal = "SIGINT" | "SIGTERM";

export type ProxyShutdownSignals = {
  readonly on: (signal: ProxyShutdownSignal, handler: () => void) => void;
  readonly off: (signal: ProxyShutdownSignal, handler: () => void) => void;
  readonly setExitCode?: (code: number) => void;
};

export const SUPPORTED_TRANSPORTS: readonly ProxyTransport[] = [
  "stdio",
  "http",
];

export type UpstreamEvents = {
  readonly onMessage: (line: string) => void;
  readonly onClose: (
    code: number | null,
    signal: NodeJS.Signals | null,
  ) => void;
  readonly onError: (error: Error) => void;
};

export type ProxyOptions = {
  readonly upstreamCommand?: readonly string[];
  readonly upstreamEnv?: Record<string, string>;
  readonly transport?: ProxyTransport;
  readonly upstreamUrl?: string;
  readonly policyPath: string;
  readonly factsPath?: string;
  readonly posture: ProxyPosture;
  readonly onHold?: (queue: HoldQueue) => void | (() => void);
  /** Optional synchronous check immediately before forwarding an agent tool call. */
  readonly beforeToolDispatch?: (requestId: JsonRpcId) => void;
  /** Ledger directory for the dev tier store; fail-closed also accepts ledgerStore. */
  readonly ledgerDir?: string;
  /**
   * NOMO agent policy, `policy/agents.yaml`. Setting it puts the grant gate
   * and the per-agent rules in front of every tools/call, before the call is
   * forwarded. Absent, the proxy decides with the class policy alone, which is
   * the behaviour every host that does not configure it keeps.
   */
  readonly agentPolicyPath?: string;
  /**
   * The identity the Workbench local agent grant verified for this call, or
   * null when the grant is missing, expired or revoked. Never an agent id from
   * the request body. Absent, or answering null, is `nomo:no-grant`: a deny,
   * not a fallback to the class policy.
   */
  readonly agentIdentity?: (
    call: InterceptedCall,
  ) => GrantedIdentity | null;
  /**
   * The resource the connector acts on, as it derives it. Absent, or answering
   * null, makes the request invalid and the call denied. The proxy will not
   * invent one.
   */
  readonly agentTarget?: (call: InterceptedCall) => string | null;
  /** What the agent asks to be allowed to do. Absent is invalid, never a default. */
  readonly agentScope?: (call: InterceptedCall) => Scope | null;
  /** Optional signer for an embedded proxy; defaults to the development key. */
  readonly keyProvider?: KeyProvider;
  /** Optional precomposed ledger store for hosts that must share one append queue with a binding. */
  readonly ledgerStore?: LedgerStore<unknown, JsonlEntry, JsonlReceipt>;
  readonly workspace?: string;
  /**
   * WP-R02 capture gate for the legacy proxy path. Defaults to an envelope
   * snapshot of the call; rejection blocks the upstream forward. Tests inject
   * a failure here to prove a failed snapshot never reaches the upstream.
   */
  readonly legacyCapture?: (call: InterceptedCall) => Promise<unknown>;
  /** Optional durable host binding for explicitly supported legacy tools. */
  readonly legacyBinding?: LegacyBindingResolver;
  /**
   * In fail-closed mode, refuse a recoverable legacy tool when this host has
   * no durable connector binding for it. Hosts that allow envelope-only
   * capture leave this off; the standalone binary turns it on because it has
   * no connector wiring.
   */
  readonly refuseUnboundLegacyBindings?: boolean;
  readonly upstreamSpawn?: (events: UpstreamEvents) => UpstreamProcess;
  readonly input?: AsyncIterable<string>;
  readonly output?: (line: string) => void;
  readonly error?: (line: string) => void;
  readonly inboundMaxBytes?: number;
  /** Cap for one outbound line and for bytes buffered in stdout behind a notification flood. Defaults to four inbound ceilings, which cannot be reached by relayed content; see the note in runProxy. */
  /**
   * Cap for upstream messages parsed but not yet handled. The transport reads
   * lines synchronously and each one joins a promise chain, so an upstream
   * that writes faster than a legacy binding resolves grows that chain without
   * bound. Past the cap, further lines are dropped with one named refusal.
   */
  readonly maxInflightUpstreamMessages?: number;
  /**
   * Cap for unanswered requests in either direction. Every forwarded request
   * holds a session row until its response arrives, so a peer that reads
   * everything and answers nothing - or an upstream flooding server-originated
   * requests the agent never answers - would grow those rows without bound.
   * Past the cap a new agent request is refused busy and a new server request
   * is dropped with one named refusal.
   */
  readonly maxUnansweredRequests?: number;
  readonly outboundMaxBytes?: number;
  readonly shutdownSignals?: ProxyShutdownSignals | false;
};

type InitializeRequest = {
  readonly agentId: JsonRpcId;
  readonly requestedVersion: string;
};

const PARSE_ERROR = -32700;
const INVALID_REQUEST = -32600;
const INTERNAL_ERROR = -32603;
const REQUEST_CANCELLED = -32800;
const DEFAULT_MAX_INFLIGHT_UPSTREAM_MESSAGES = 512;
// Unanswered-request rows share the same order of magnitude: a live session
// never legitimately pipelines hundreds of requests with no response coming
// back in either direction.
const DEFAULT_MAX_UNANSWERED_REQUESTS = 512;
// Bound agent-side tool work independently of upstream response buffering.
const DEFAULT_MAX_PENDING_TOOL_CALLS = 16;
const SERVER_BUSY = -32000;

export async function runProxy(options: ProxyOptions): Promise<void> {
  const inboundMaxBytes = options.inboundMaxBytes ?? DEFAULT_INBOUND_MAX_BYTES;
  // The per-message outbound ceiling is four inbound ceilings by default, and
  // at that setting it cannot fire for relayed content: every sendJson payload
  // derives from one upstream line, and a line above the inbound ceiling is
  // refused at parse time. The effective bound on relayed bytes is the inbound
  // ceiling; this one exists for messages that compose several upstream parts.
  const outboundMaxBytes = options.outboundMaxBytes ?? inboundMaxBytes * 4;
  const maxInflightUpstreamMessages =
    options.maxInflightUpstreamMessages ?? DEFAULT_MAX_INFLIGHT_UPSTREAM_MESSAGES;
  if (!Number.isSafeInteger(maxInflightUpstreamMessages) || maxInflightUpstreamMessages < 1) {
    throw new RangeError("maxInflightUpstreamMessages must be a positive safe integer");
  }
  const maxUnansweredRequests =
    options.maxUnansweredRequests ?? DEFAULT_MAX_UNANSWERED_REQUESTS;
  if (!Number.isSafeInteger(maxUnansweredRequests) || maxUnansweredRequests < 1) {
    throw new RangeError("maxUnansweredRequests must be a positive safe integer");
  }
  // The default stdout writer is drain aware: when a valid notification flood
  // leaves more than the queue cap unflushed, the line is refused with a named
  // error instead of queueing behind it without bound. Buffered bytes are read
  // from the stream itself, so no new queue is introduced to bound.
  const write =
    options.output ??
    ((line: string) => {
      assertOutboundQueueCeiling(
        process.stdout.writableLength,
        Buffer.byteLength(line, "utf8") + 1,
        outboundMaxBytes,
      );
      process.stdout.write(`${line}\n`);
    });
  const writeError =
    options.error ??
    ((line: string) => {
      process.stderr.write(`${line}\n`);
    });
  const startup = validateStartup(options, writeError);
  let policy: ValidPolicy;
  let facts: FactsReport;
  let agentPolicy: LoadedAgentPolicy | undefined;
  try {
    policy = await readPolicy(options.policyPath);
    facts = await readFacts(options.factsPath);
    agentPolicy = await readAgentPolicy(options.agentPolicyPath);
  } catch (error) {
    writeError(`startup failed: ${errorMessage(error)}`);
    throw error;
  }
  if (
    options.posture === "fail-closed" &&
    options.ledgerDir === undefined &&
    options.ledgerStore === undefined
  ) {
    // The fail-closed posture promises every decided call leaves a ledger
    // record. Without either store input that promise cannot be kept, so the
    // proxy refuses at startup instead of crashing on the first tools/call.
    throw new Error("fail-closed posture requires a ledger store or ledger directory");
  }
  const session = new Session();
  const queue = new HoldQueue();
  // Built once, decided per call. A configured agent policy changes the answer
  // for every tool call on this transport, so it is not an opt-in per request.
  let agentPolicyRequests = 0;
  const agentPolicyGate: AgentPolicyGate | undefined =
    agentPolicy === undefined
      ? undefined
      : {
          agentPolicy,
          classPolicy: policy,
          requestId: () => `nomo-${++agentPolicyRequests}`,
          identity: (call) => options.agentIdentity?.(call) ?? null,
          target: (call) => options.agentTarget?.(call) ?? null,
          scope: (call) => options.agentScope?.(call) ?? null,
        };
  const stopHold = options.onHold?.(queue);
  // The dev tier ledger is a JSONL file store with a local ed25519 signer. In the
  // fail-closed posture the store must open before the first call routes, because
  // the posture promises that a call without a ledger record never forwards.
  const ledgerStore:
    LedgerStore<unknown, JsonlEntry, JsonlReceipt> | undefined =
    options.ledgerStore ?? (options.ledgerDir === undefined
      ? undefined
      : jsonlStore(options.keyProvider ?? (await devKeyProvider()), {
          dir: options.ledgerDir,
        }));
  let resolveUpstreamClosed: () => void = () => {};
  const upstreamClosed = new Promise<void>((resolve) => {
    resolveUpstreamClosed = resolve;
  });

  const initializeByUpstream = new Map<JsonRpcId, InitializeRequest>();
  const activeToolCalls = new Map<
    JsonRpcId,
    { readonly controller: AbortController; dispatched: boolean }
  >();
  const activeToolCallsByUpstream = new Map<JsonRpcId, JsonRpcId>();
  const pendingToolCalls = new Set<Promise<void>>();
  const pendingLegacy = new Map<
    JsonRpcId,
    {
      readonly binding: LegacyProxyBinding;
      readonly evidence: LegacyCaptureEvidence;
    }
  >();
  // Lifetime invariant: an entry names an upstream id whose legacy outcome
  // was recorded unknown while a response may still arrive, and it exists
  // only to drop that response with a named log instead of relaying it. The
  // entry dies with the response (its rows retire with it, so duplicates
  // then drop as unknown), with the connection (nothing can arrive after
  // close), and with cancellation of the request. Every surviving entry
  // corresponds to a live session row, so the unanswered-request cap bounds
  // the set; entries for sends that never reached the upstream are dead on
  // arrival and removed there.
  const unknownLegacy = new Set<JsonRpcId>();
  let upstreamWork = Promise.resolve();
  let inflightUpstreamMessages = 0;
  let upstreamBacklogRefused = false;
  let serverRequestCapRefused = false;
  let upstream: UpstreamProcess | null = null;

  const sendJson = (message: unknown): void => {
    // The per-message outbound ceiling gates upstream-relayed content only.
    // Oversize throws a named error; the upstream path below drops it.
    const line = JSON.stringify(message);
    assertOutboundLineCeiling(line, outboundMaxBytes);
    write(line);
  };
  const sendLocal = (message: unknown): void => {
    // Locally generated answers (parse errors, deny and hold verdicts) are
    // bounded by the inbound ceiling plus operator policy text, never by
    // upstream content, so they bypass the relay cap: capping them would turn
    // every small-cap deployment into a self denial on its first error.
    // The stdout queue guard in write still applies to every line.
    write(JSON.stringify(message));
  };
  const sendUpstream = (message: unknown): void => {
    if (upstream === null) throw new Error("upstream is not open");
    upstream.send(JSON.stringify(message));
  };

  const forwardAfterTranslate = (request: JsonRpcRequest): JsonRpcRequest => {
    const translated = session.translateRequestOut(request);
    try {
      sendUpstream(translated);
    } catch (error) {
      // A send that never reached the upstream must not leave the session rows
      // behind: no response can ever arrive for them, they would pin the agent
      // id as a permanent duplicate, and a hostile upstream that fills its
      // write buffer would grow the maps with every retried line.
      session.drop(request.id);
      throw error;
    }
    return translated;
  };

  const finishLegacy = async (
    upstreamId: JsonRpcId,
    response: JsonRpcResult | JsonRpcError | null,
  ): Promise<void> => {
    const pending = pendingLegacy.get(upstreamId);
    if (pending === undefined) return;
    try {
      const outcome = await pending.binding.outcome(pending.evidence, response);
      validateLegacyOutcome(pending.evidence, response, outcome);
    } catch (error) {
      pendingLegacy.delete(upstreamId);
      unknownLegacy.add(upstreamId);
      throw error;
    }
    pendingLegacy.delete(upstreamId);
    if (response === null) unknownLegacy.add(upstreamId);
  };

  const markPendingLegacyUnknown = async (): Promise<void> => {
    for (const upstreamId of [...pendingLegacy.keys()]) {
      try {
        await finishLegacy(upstreamId, null);
      } catch {
        writeError("legacy outcome recording failed");
      }
    }
  };

  const forwardToolCall = async (
    request: JsonRpcRequest,
    bound: {
      readonly binding: LegacyProxyBinding;
      readonly evidence: LegacyCaptureEvidence;
    } | null,
    beforeDispatch?: () => void,
    onDispatched?: (upstreamId: JsonRpcId) => void,
  ): Promise<JsonRpcRequest> => {
    const translated = session.translateRequestOut(request);
    const checkBeforeDispatch = (): void => {
      try {
        beforeDispatch?.();
      } catch (error) {
        session.drop(request.id);
        throw error;
      }
    };
    if (bound === null) {
      checkBeforeDispatch();
      try {
        sendUpstream(translated);
      } catch (error) {
        // Same contract as the legacy path below: an undispatched send drops
        // its session rows instead of pinning the agent id forever.
        session.drop(request.id);
        throw error;
      }
      onDispatched?.(translated.id);
      return translated;
    }
    try {
      await bound.binding.dispatched(bound.evidence);
    } catch {
      session.drop(request.id);
      const failed: JsonRpcError = {
        jsonrpc: "2.0",
        id: translated.id,
        error: { code: INTERNAL_ERROR, message: "dispatch evidence append failed" },
      };
      try {
        const outcome = await bound.binding.outcome(bound.evidence, failed);
        validateLegacyOutcome(bound.evidence, failed, outcome);
      } catch {
        throw new Error(`legacy dispatch and failure evidence recording failed for request ${JSON.stringify(translated.id)}`);
      }
      throw new Error(`legacy dispatch evidence failed for request ${JSON.stringify(translated.id)}`);
    }
    try {
      checkBeforeDispatch();
    } catch (error) {
      const failed: JsonRpcError = {
        jsonrpc: "2.0",
        id: translated.id,
        error: { code: INTERNAL_ERROR, message: "pre-dispatch check failed" },
      };
      try {
        const outcome = await bound.binding.outcome(bound.evidence, failed);
        validateLegacyOutcome(bound.evidence, failed, outcome);
      } catch {
        throw new Error(`legacy pre-dispatch and failure evidence recording failed for request ${JSON.stringify(translated.id)}`);
      }
      throw error;
    }
    pendingLegacy.set(translated.id, bound);
    try {
      sendUpstream(translated);
      onDispatched?.(translated.id);
    } catch {
      session.drop(request.id);
      try {
        await finishLegacy(translated.id, null);
        // The send never reached the upstream, so no response can ever
        // arrive for it: the unknown-outcome entry finishLegacy just added
        // is dead on arrival rather than a lifetime the session must carry.
        unknownLegacy.delete(translated.id);
      } catch {
        throw new Error(`legacy send and unknown evidence recording failed for request ${JSON.stringify(translated.id)}`);
      }
      throw new Error(`legacy upstream send failed for request ${JSON.stringify(translated.id)}`);
    }
    return translated;
  };

  const handleUpstreamLine = async (line: string): Promise<void> => {
    let message: JsonRpcMessage;
    try {
      message = parseMessage(line, inboundMaxBytes);
    } catch (error) {
      await markPendingLegacyUnknown();
      writeError(
        `upstream sent malformed JSON-RPC message: ${error instanceof Error ? error.message : String(error)}`,
      );
      return;
    }

    try {
      if (isResponse(message) && message.id !== undefined) {
        if (unknownLegacy.has(message.id)) {
          unknownLegacy.delete(message.id);
          // The exchange is terminal even though this response is dropped:
          // the rows must retire with it or they would leak with every
          // unknown outcome. Translation performs the retirement as its
          // documented side effect; the translated frame is not relayed.
          // Once the rows are gone a duplicate of this response drops as
          // unknown on its own, which is why the entry can die here.
          const completedToolId = activeToolCallsByUpstream.get(message.id);
          session.translateInbound(message);
          activeToolCallsByUpstream.delete(message.id);
          if (completedToolId !== undefined) activeToolCalls.delete(completedToolId);
          writeError("late legacy response dropped after unknown outcome");
          return;
        }
        if (pendingLegacy.has(message.id)) {
          await finishLegacy(message.id, message);
        }
      }

      if (isRequest(message)) {
        if (session.maps.upstreamToAgent.size >= maxUnansweredRequests) {
          // A server-originated request holds a session row until the agent
          // answers it. An upstream flooding requests the agent never answers
          // would grow those rows without bound, so past the cap the request
          // is dropped with one named refusal rather than relayed.
          if (!serverRequestCapRefused) {
            serverRequestCapRefused = true;
            writeError(
              `unanswered server requests reached ${maxUnansweredRequests}; further server requests are dropped until the agent answers`,
            );
          }
          return;
        }
        serverRequestCapRefused = false;
        sendJson(relayServerRequest(message, session));
        return;
      }

      if (isNotification(message)) {
        const relayed = session.translateInbound(message);
        if (relayed !== null) sendJson(relayed);
        return;
      }

      if (
        isResponse(message) &&
        message.id !== undefined &&
        initializeByUpstream.has(message.id)
      ) {
        const init = initializeByUpstream.get(message.id)!;
        initializeByUpstream.delete(message.id);
        const translated = session.translateInbound(message);
        if (translated !== null)
          sendJson(rewriteInitializeResult(translated, session, init));
        return;
      }

      const completedToolId =
        isResponse(message) && message.id !== undefined
          ? activeToolCallsByUpstream.get(message.id)
          : undefined;
      const translated = session.translateInbound(message);
      if (translated !== null) sendJson(translated);
      if (isResponse(message) && message.id !== undefined)
        activeToolCallsByUpstream.delete(message.id);
      if (completedToolId !== undefined) activeToolCalls.delete(completedToolId);
    } catch (error) {
      // Fail closed on the relay path: a refused outbound line is dropped
      // with a named reason, never forwarded half-framed, and the session
      // stays up for the messages that fit. Anything else is a bug, rethrow.
      if (error instanceof ProxyOutputError) {
        writeError(`upstream message dropped: ${error.message}`);
        return;
      }
      throw error;
    }
  };

  let drained = false;
  let upstreamClosedFlag = false;
  let shutdownPromise: Promise<void> | null = null;
  const drainHolds = (): void => {
    if (drained) return;
    drained = true;
    if (typeof stopHold === "function") stopHold();
    queue.close();
  };
  const shutdown = (): Promise<void> => {
    shutdownPromise ??= (async () => {
      drainHolds();
      if (!upstreamClosedFlag) upstream?.close();
      upstreamWork = upstreamWork.then(markPendingLegacyUnknown);
      await upstreamWork;
      resolveUpstreamClosed();
    })();
    return shutdownPromise;
  };

  const handleUpstreamClose = (): void => {
    upstreamClosedFlag = true;
    drainHolds();
    upstreamWork = upstreamWork
      .then(markPendingLegacyUnknown)
      // No response can arrive after close, so every unknown-outcome entry -
      // including the ones the mark above just recorded - is dead with the
      // connection rather than held for the rest of the process.
      .then(() => {
        unknownLegacy.clear();
      })
      .finally(resolveUpstreamClosed);
  };

  try {
    const upstreamEvents: UpstreamEvents = {
      onMessage(line) {
        if (inflightUpstreamMessages >= maxInflightUpstreamMessages) {
          if (!upstreamBacklogRefused) {
            upstreamBacklogRefused = true;
            writeError(
              `upstream backlog exceeded ${maxInflightUpstreamMessages} unhandled messages; further lines are dropped until it drains`,
            );
          }
          return;
        }
        inflightUpstreamMessages += 1;
        upstreamWork = upstreamWork
          .then(() => handleUpstreamLine(line))
          .catch(() => {
            writeError("upstream message handling failed");
          })
          .finally(() => {
            inflightUpstreamMessages -= 1;
            upstreamBacklogRefused = false;
          });
      },
      onClose: handleUpstreamClose,
      onError() {
        writeError("upstream error");
        upstreamWork = upstreamWork.then(markPendingLegacyUnknown);
      },
    };
    upstream =
      startup.transport === "http"
        ? upstreamHttp(startup.url, { events: upstreamEvents })
        : options.upstreamSpawn === undefined
          ? spawnUpstream(
              startup.command,
              options.upstreamEnv ?? cleanEnv(process.env),
              { events: upstreamEvents },
            )
          : options.upstreamSpawn(upstreamEvents);
  } catch (error) {
    throw new UpstreamStartError(errorMessage(error));
  }

  const shutdownSignals =
    options.shutdownSignals === false
      ? null
      : (options.shutdownSignals ?? processShutdownSignals());
  const sigint = (): void => {
    shutdownSignals?.setExitCode?.(130);
    void shutdown();
  };
  const sigterm = (): void => {
    shutdownSignals?.setExitCode?.(143);
    void shutdown();
  };
  shutdownSignals?.on("SIGINT", sigint);
  shutdownSignals?.on("SIGTERM", sigterm);

  const handleAgentLine = async (line: string): Promise<void> => {
    let message: JsonRpcMessage;
    try {
      message = parseMessage(line, inboundMaxBytes);
    } catch (error) {
      const failure = parseFailure(error);
      sendLocal(jsonRpcError(null, failure.code, failure.message));
      return;
    }

    const responseId =
      "id" in message && message.id !== undefined ? message.id : null;
    try {
      if (isRequest(message)) {
        if (activeToolCalls.has(message.id) || session.maps.agentToUpstream.has(message.id)) {
          sendLocal(jsonRpcError(message.id, INVALID_REQUEST, "Duplicate request id"));
          return;
        }
        if (session.maps.agentToUpstream.size >= maxUnansweredRequests) {
          // Every forwarded request holds a session row until its response
          // arrives. An upstream that reads everything and answers nothing
          // would otherwise let a flooding agent grow those rows without
          // bound; the busy refusal mirrors the pending tool call cap.
          sendLocal(jsonRpcError(message.id, SERVER_BUSY, "Too many unanswered upstream requests"));
          return;
        }
        if (message.method === "initialize") {
          const translated = session.translateRequestOut(message);
          initializeByUpstream.set(translated.id, {
            agentId: message.id,
            requestedVersion: readProtocolVersion(message.params),
          });
          try {
            sendUpstream(translated);
          } catch (error) {
            // Roll the registration back with the session rows: the upstream
            // never saw this initialize, so neither row may outlive the send.
            initializeByUpstream.delete(translated.id);
            session.drop(message.id);
            throw error;
          }
          return;
        }

        if (message.method === "tools/call") {
          if (pendingToolCalls.size >= DEFAULT_MAX_PENDING_TOOL_CALLS) {
            sendLocal(jsonRpcError(message.id, SERVER_BUSY, "Too many pending tool calls"));
            return;
          }
          const state = { controller: new AbortController(), dispatched: false };
          activeToolCalls.set(message.id, state);
          const task = handleToolCall(
            message,
            policy,
            facts,
            queue,
            forwardToolCall,
            sendLocal,
            writeError,
            normalizePosture(options.posture),
            ledgerStore,
            options.workspace ?? "default",
            options.legacyCapture,
            options.legacyBinding,
            options.refuseUnboundLegacyBindings,
            state.controller.signal,
            () => {
              if (state.controller.signal.aborted)
                throw new Error("Request cancelled before dispatch");
              options.beforeToolDispatch?.(message.id);
            },
            (upstreamId) => {
              state.dispatched = true;
              activeToolCallsByUpstream.set(upstreamId, message.id);
            },
            agentPolicyGate,
          ).catch((error: unknown) => {
            writeError(`request failed: ${errorMessage(error)}`);
            sendLocal(jsonRpcError(
              message.id,
              state.controller.signal.aborted && !state.dispatched
                ? REQUEST_CANCELLED
                : INTERNAL_ERROR,
              state.controller.signal.aborted && !state.dispatched
                ? "Request cancelled"
                : "Internal error",
            ));
          }).finally(() => {
            if (!state.dispatched) activeToolCalls.delete(message.id);
          });
          pendingToolCalls.add(task);
          void task.then(
            () => { pendingToolCalls.delete(task); },
            () => { pendingToolCalls.delete(task); },
          );
          return;
        }

        if (isResourceMethod(message.method)) {
          await forwardResourceMessage(message, async (request) =>
            forwardAfterTranslate(request),
          );
          return;
        }

        if (isPromptMethod(message.method)) {
          await forwardPromptMessage(message, async (request) =>
            forwardAfterTranslate(request),
          );
          return;
        }

        forwardAfterTranslate(message);
        return;
      }

      if (isNotification(message)) {
        const params = message.params;
        const requestId = params?.requestId;
        if (message.method === "notifications/cancelled" &&
          (typeof requestId === "number" || typeof requestId === "string")) {
          const active = activeToolCalls.get(requestId);
          if (active !== undefined && !active.dispatched) {
            active.controller.abort(new Error("Request cancelled by caller"));
            return;
          }
        }
        const cancel = cancellationFromAgent(message, session);
        if (cancel !== null) {
          try {
            sendUpstream(cancel);
          } finally {
            const upstreamId = cancel.params?.requestId;
            if (typeof upstreamId === "number" || typeof upstreamId === "string") {
              activeToolCallsByUpstream.delete(upstreamId);
              // Cancellation retires the session row, so a late response for
              // it drops as unknown on its own and the entry is dead weight.
              unknownLegacy.delete(upstreamId);
            }
            if (typeof requestId === "number" || typeof requestId === "string")
              activeToolCalls.delete(requestId);
          }
          return;
        }
        if (message.method === "notifications/cancelled") {
          // cancellationFromAgent already returned null, so no live outbound
          // row claims this id: the upstream has nothing to stop, and the
          // untranslatable id must not pass through verbatim - a guessed
          // minted id could otherwise retire the wrong in-flight request.
          writeError("agent cancellation without a live outbound request dropped");
          return;
        }
        sendUpstream(relayNotification(message, session.maps).notification);
        return;
      }

      // A response is only ever an answer to a server-originated request.
      // The translation must be computed while the row is still live, because
      // it is the row that maps the agent id back to the upstream id. The
      // release right after decides both remaining questions on the same
      // tick: a live row means the upstream asked, and its answer is terminal
      // whether or not the send lands, so the row retires here either way.
      // Anything else - an id no server request ever carried, one a live
      // client request still claims, a second answer, or no id at all - is
      // protocol noise in the wrong direction and is dropped rather than
      // relayed verbatim upstream.
      const relayedAnswer = relayServerResponse(
        message as JsonRpcResponse,
        session.maps.upstreamToAgent,
      );
      const answerId = (message as JsonRpcResponse).id;
      if (
        answerId === undefined ||
        answerId === null ||
        !session.releaseServerAnswer(answerId)
      ) {
        writeError("agent response without a live server request dropped");
        return;
      }
      sendUpstream(relayedAnswer);
    } catch (error) {
      writeError(`request failed: ${errorMessage(error)}`);
      sendLocal(jsonRpcError(responseId, INTERNAL_ERROR, "Internal error"));
    }
  };

  const input = (options.input ?? stdinLines(inboundMaxBytes))[
    Symbol.asyncIterator
  ]();
  try {
    for (;;) {
      let next: IteratorResult<string>;
      try {
        next = await Promise.race([
          input.next(),
          upstreamClosed.then(
            () => ({ done: true, value: undefined }) as IteratorResult<string>,
          ),
        ]);
      } catch (error) {
        // Fail closed on unreadable stdin: one overlong unterminated line ends
        // the agent session after a single Invalid Request. Resuming mid-stream
        // would misframe the line's tail as a new message, so the session ends
        // instead of guessing where the next message starts.
        if (error instanceof JsonRpcInputError) {
          sendLocal(jsonRpcError(null, INVALID_REQUEST, "Invalid Request"));
          break;
        }
        throw error;
      }
      if (next.done === true) break;
      await handleAgentLine(next.value);
    }
  } finally {
    await input.return?.();
    // A tool call parked on a human decision settles when a shutdown signal
    // drains the hold queue, so the handlers stay live until every in-flight
    // call has finished; unregistering first would strand them until timeout.
    await Promise.allSettled([...pendingToolCalls]);
    shutdownSignals?.off("SIGINT", sigint);
    shutdownSignals?.off("SIGTERM", sigterm);
    await shutdown();
  }
}

export class PolicyStartupError extends Error {}
export class ProxyStartupError extends Error {}
export class UpstreamStartError extends Error {}

type StartupConfig =
  | { readonly transport: "stdio"; readonly command: readonly string[] }
  | { readonly transport: "http"; readonly url: URL };

function validateStartup(
  options: ProxyOptions,
  writeError: (line: string) => void,
): StartupConfig {
  const transport = options.transport ?? "stdio";
  if (!isSupportedProxyTransport(transport)) {
    throw new ProxyStartupError(
      `transport must be one of ${SUPPORTED_TRANSPORTS.join(", ")}`,
    );
  }

  if (transport === "http") {
    if (options.upstreamUrl === undefined || options.upstreamUrl === "") {
      const error = new ProxyStartupError(
        "http transport requires upstreamUrl",
      );
      writeError(`startup failed: ${error.message}`);
      throw error;
    }
    try {
      return { transport, url: new URL(options.upstreamUrl) };
    } catch (error) {
      throw new ProxyStartupError(
        `invalid upstreamUrl: ${errorMessage(error)}`,
      );
    }
  }

  if (options.upstreamUrl !== undefined) {
    writeError("startup warning: upstreamUrl is ignored for stdio transport");
  }
  if (
    options.upstreamSpawn === undefined &&
    (options.upstreamCommand === undefined ||
      options.upstreamCommand.length === 0)
  ) {
    throw new UpstreamStartError(
      "stdio transport requires an upstream command",
    );
  }
  return { transport, command: options.upstreamCommand ?? [] };
}

function isSupportedProxyTransport(value: string): value is ProxyTransport {
  return (SUPPORTED_TRANSPORTS as readonly string[]).includes(value);
}

function processShutdownSignals(): ProxyShutdownSignals {
  return {
    on(signal, handler) {
      process.on(signal, handler);
    },
    off(signal, handler) {
      process.off(signal, handler);
    },
    setExitCode(code) {
      process.exitCode = code;
    },
  };
}

async function readPolicy(path: string): Promise<ValidPolicy> {
  const text = await readFile(path, "utf8");
  const loaded = loadPolicy(text);
  if (!loaded.ok) throw new PolicyStartupError(loaded.errors.join("; "));
  return loaded;
}

/**
 * The agent policy is read once, next to the class policy, and a broken or
 * missing file is a startup refusal rather than a runtime deny: an operator
 * who configured a rule file that does not load should learn that from the
 * proxy refusing to start, not from every call coming back as
 * `nomo:engine-error`. Contract section 6.
 */
async function readAgentPolicy(
  path: string | undefined,
): Promise<LoadedAgentPolicy | undefined> {
  if (path === undefined) return undefined;
  let text: string;
  try {
    text = await readFile(path, "utf8");
  } catch (error) {
    throw new PolicyStartupError(
      `agent policy ${path} could not be read: ${errorMessage(error)}`,
    );
  }
  const loaded = loadAgentPolicy(text);
  if (!loaded.ok)
    throw new PolicyStartupError(
      `agent policy ${path} is invalid: ${loaded.errors.join("; ")}`,
    );
  return loaded;
}

async function readFacts(path: string | undefined): Promise<FactsReport> {
  if (path === undefined) return loadFacts({ facts: {} }, new Date());
  const raw = JSON.parse(await readFile(path, "utf8")) as unknown;
  const errors = validateFactsFile(raw);
  if (errors.length > 0) throw new PolicyStartupError(errors.join("; "));
  return loadFacts(raw as FactsFile, new Date());
}

async function handleToolCall(
  request: JsonRpcRequest,
  policy: ValidPolicy,
  facts: FactsReport,
  queue: HoldQueue,
  forward: (
    request: JsonRpcRequest,
    bound: {
      readonly binding: LegacyProxyBinding;
      readonly evidence: LegacyCaptureEvidence;
    } | null,
    beforeDispatch?: () => void,
    onDispatched?: (upstreamId: JsonRpcId) => void,
  ) => Promise<JsonRpcRequest>,
  sendJson: (message: unknown) => void,
  writeError: (line: string) => void,
  posture: "fail-closed" | "observe",
  ledgerStore: LedgerStore<unknown, JsonlEntry, JsonlReceipt> | undefined,
  workspace: string,
  legacyCapture?: (call: InterceptedCall) => Promise<unknown>,
  legacyBinding?: LegacyBindingResolver,
  refuseUnboundLegacyBindings?: boolean,
  signal?: AbortSignal,
  beforeDispatch?: () => void,
  onDispatched?: (upstreamId: JsonRpcId) => void,
  agentPolicyGate?: AgentPolicyGate,
): Promise<void> {
  const call = { ...interceptedCall(request), workspace };
  let binding: LegacyProxyBinding | null = null;
  if (posture === "fail-closed" && legacyBinding !== undefined) {
    try {
      binding = legacyBinding(call);
    } catch {
      throw new Error(`legacy binding resolution failed for the call tool ${JSON.stringify(call.tool)}`);
    }
  }
  if (binding !== null && binding.tool !== call.tool) {
    throw new Error(`legacy binding tool mismatch: binding resolves ${JSON.stringify(binding.tool)}, the call carries ${JSON.stringify(call.tool)}`);
  }
  let capturedEvidence: LegacyCaptureEvidence | null = null;
  let lastPolicyCall: PolicyCall | null = null;
  let lastDecision: PolicyDecision | null = null;
  const policyFn = (
    policyCall: PolicyCall,
    classification?: EvaluationResult,
  ): PolicyDecision => {
    lastPolicyCall = policyCall;
    if (agentPolicyGate !== undefined) {
      // No classification means the hook cannot judge the call the ledger
      // records, so it does not fall back to the class policy alone.
      if (classification === undefined)
        throw new Error("agent policy requires the call classification");
      const verdict = evaluateWithAgentPolicy(
        agentPolicyGate,
        policyCall,
        classification,
        call,
      );
      lastDecision = verdict.decision;
      if (verdict.decision.kind !== "allow") {
        // Observe posture forwards a rule-file non-allow so an operator can
        // watch what a rule would have caught. It never forwards a decision
        // the grant or the engine produced: a trial mode that runs an expired,
        // revoked or unidentifiable agent is not a trial of anything.
        // docs/nomo/CONTRACT.md section 6.
        if (posture === "observe" && verdict.identityBound) {
          writeError(
            `observe: ${verdict.result.ruleId} is identity-bound and was not forwarded`,
          );
          return verdict.decision;
        }
        if (posture === "observe") {
          writeError(
            `observe: ${verdict.decision.kind} verdict for ${policyCall.tool} forwarded`,
          );
          return { kind: "allow" };
        }
      }
      return verdict.decision;
    }
    const decision = decide(policy, policyCall);
    lastDecision = decision;
    if (posture === "observe" && decision.kind !== "allow") {
      writeError(
        `observe: ${decision.kind} verdict for ${policyCall.tool} forwarded`,
      );
      return { kind: "allow" };
    }
    return decision;
  };

  const verdict = await interceptCall(call, {
    classify: () =>
      classifyTool(call.tool, toEvaluationContext(facts, call.args)),
    policy: policyFn,
    signal,
    // One digest of the loaded policy, computed from the content rather than
    // the file bytes, so the record names the policy a reviewer can also
    // obtain. Scoped to this request because the policy is reloaded for one.
    policyDigest: () => policyDigest(policy.policy),
    capture:
      binding === null
        ? async (candidate, argsDigest) => {
            if (
              posture === "fail-closed" &&
              refuseUnboundLegacyBindings === true &&
              (LEGACY_BINDING_NAMES as readonly string[]).includes(candidate.tool)
            ) {
              throw new LegacyCaptureRefusalError(
                `host has no durable connector binding for ${candidate.tool}`,
              );
            }
            if (legacyCapture !== undefined) return legacyCapture(candidate);
            return captureLegacyEnvelope(
              candidate.tool,
              candidate.args,
              candidate.workspace ?? workspace,
              argsDigest,
            );
          }
        : async (candidate, argsDigest) => {
            const evidence = await binding.capture(candidate, argsDigest);
            validateLegacyCapture(candidate, argsDigest, evidence);
            capturedEvidence = evidence;
            return evidence;
          },
    hold: (seconds, _signal, context) => {
      const decision = lastDecision;
      const policyCall = lastPolicyCall;
      if (decision === null || decision.kind !== "hold" || policyCall === null)
        throw new Error("hold decision state missing");
      return queue.hold(
        {
          tool: call.tool,
          klass: policyCall.klass,
          blastRadius: policyCall.blastRadius,
          ruleIndex: decision.ruleIndex,
          rationale: decision.rationale,
          args: call.args,
          notify: decision.notify,
          ...(context?.argsDigest === undefined
            ? {}
            : { argsDigest: context.argsDigest }),
          ...(context?.policyDigest === undefined
            ? {}
            : { policyDigest: context.policyDigest }),
        },
        seconds,
        signal,
      );
    },
    ledger: async (entry) => {
      // Fail-closed startup already refuses to run without a store. Reaching
      // here without one can only be observe posture, which degrades to a
      // loud stderr note per call rather than blocking the trial it exists
      // for; silently recording nothing would be the dishonest middle.
      if (ledgerStore === undefined) {
        writeError(
          `observe: no ledger directory, record skipped for ${entry.tool}`,
        );
        return;
      }
      await ledgerStore.append({ ...entry, workspace });
    },
  });

  if (verdict.kind === "deny") {
    sendJson({ ...verdict.error, id: request.id });
    return;
  }

  if (verdict.kind === "hold") {
    const held = await verdict.promise;
    if ("error" in held) {
      sendJson({ ...held, id: request.id });
      return;
    }
  }
  // Skip the dispatch record for calls already cancelled. The host check
  // still runs immediately before the upstream send.
  signal?.throwIfAborted();
  await forward(
    request,
    binding === null || capturedEvidence === null
      ? null
      : { binding, evidence: capturedEvidence },
    beforeDispatch,
    onDispatched,
  );
}

function interceptedCall(request: JsonRpcRequest): InterceptedCall {
  const params = request.params ?? {};
  const name = params.name;
  const args = params.arguments;
  if (typeof name !== "string" || name === "")
    throw new TypeError("tools/call params.name is required");
  if (args !== undefined && !isObject(args))
    throw new TypeError("tools/call params.arguments must be an object");
  return {
    tool: name,
    connector: connectorFromName(name),
    args: immutableClone(args === undefined ? {} : args),
  };
}

function immutableClone<T>(value: T): T {
  return deepFreeze(structuredClone(value));
}

function deepFreeze<T>(value: T): T {
  if (typeof value !== "object" || value === null || Object.isFrozen(value)) {
    return value;
  }
  for (const nested of Object.values(value)) deepFreeze(nested);
  return Object.freeze(value);
}

function connectorFromName(name: string): string {
  const dot = name.indexOf(".");
  return dot === -1 ? name : name.slice(0, dot);
}

function rewriteInitializeResult(
  message: JsonRpcMessage,
  session: Session,
  init: InitializeRequest,
): JsonRpcMessage {
  if (!("result" in message) || !isObject(message.result)) return message;
  const upstreamVersion =
    typeof message.result.protocolVersion === "string"
      ? message.result.protocolVersion
      : init.requestedVersion;
  return {
    ...message,
    id: init.agentId,
    result: {
      ...message.result,
      protocolVersion: session.negotiatedVersion(
        init.requestedVersion,
        upstreamVersion,
      ),
    },
  };
}

function cancellationFromAgent(
  notification: JsonRpcNotification,
  session: Session,
): JsonRpcNotification | null {
  if (notification.method !== "notifications/cancelled") return null;
  const params = notification.params;
  if (params === undefined) return null;
  const requestId = params.requestId;
  if (typeof requestId !== "number" && typeof requestId !== "string")
    return null;
  return session.translateCancellation(requestId);
}

/**
 * Bounded agent stdin. readline buffers an unterminated line without limit
 * before the line ceiling ever sees it, so raw chunks go through the same
 * ReadBuffer the upstream transport uses. An overlong line throws the named
 * input error and ends the read; the caller answers one Invalid Request and
 * closes the session rather than framing the line's tail as a new message.
 * The stream parameter exists so tests can feed hostile chunks without stdin.
 */
export async function* stdinLines(
  maxBytes = DEFAULT_INBOUND_MAX_BYTES,
  stream: AsyncIterable<Buffer | string> = process.stdin,
): AsyncIterable<string> {
  const buffer = new ReadBuffer(maxBytes);
  for await (const chunk of stream) {
    try {
      buffer.append(chunk);
    } catch {
      // ReadBuffer already cleared itself; name the refusal for the log.
      throw new JsonRpcInputError(
        "invalid",
        `inbound message exceeded ${maxBytes} bytes`,
      );
    }
    for (;;) {
      const line = buffer.readLine();
      if (line === null) break;
      yield line;
    }
  }
}

function parseMessage(
  line: string,
  maxBytes = DEFAULT_INBOUND_MAX_BYTES,
): JsonRpcMessage {
  assertInboundLineCeiling(line, maxBytes);
  let parsed: unknown;
  try {
    parsed = JSON.parse(line) as unknown;
  } catch {
    throw new JsonRpcInputError("parse", "Parse error");
  }
  assertSingleJsonRpcMessage(parsed);
  return parsed;
}

function parseFailure(error: unknown): {
  readonly code: number;
  readonly message: string;
} {
  if (error instanceof JsonRpcInputError) {
    return {
      code: error.kind === "parse" ? PARSE_ERROR : INVALID_REQUEST,
      message: error.kind === "parse" ? "Parse error" : "Invalid Request",
    };
  }
  return { code: INVALID_REQUEST, message: "Invalid Request" };
}

function jsonRpcError(
  id: JsonRpcId | null,
  code: number,
  message: string,
  data?: unknown,
): {
  readonly jsonrpc: "2.0";
  readonly id: JsonRpcId | null;
  readonly error: JsonRpcErrorBody;
} {
  return {
    jsonrpc: "2.0",
    id,
    error: data === undefined ? { code, message } : { code, message, data },
  };
}

function isRequest(message: JsonRpcMessage): message is JsonRpcRequest {
  return "method" in message && "id" in message;
}

function isNotification(
  message: JsonRpcMessage,
): message is JsonRpcNotification {
  return "method" in message && !("id" in message);
}

function isResponse(
  message: JsonRpcMessage,
): message is JsonRpcResult | JsonRpcError {
  return "result" in message || "error" in message;
}

function isObject(value: unknown): value is JsonObject {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function readProtocolVersion(params: JsonObject | undefined): string {
  return typeof params?.protocolVersion === "string"
    ? params.protocolVersion
    : "2025-11-25";
}

function isResourceMethod(method: string): boolean {
  return (
    method === "resources/list" ||
    method === "resources/read" ||
    method === "resources/subscribe" ||
    method === "resources/unsubscribe"
  );
}

function isPromptMethod(method: string): boolean {
  return method === "prompts/list" || method === "prompts/get";
}

function normalizePosture(posture: ProxyPosture): "fail-closed" | "observe" {
  return posture === "observe" || posture === "observe-only"
    ? "observe"
    : "fail-closed";
}

const UPSTREAM_ENV_ALLOWLIST = [
  "HOME",
  "PATH",
  "TMPDIR",
  "TEMP",
  "TMP",
  "USERPROFILE",
  "LANG",
  "LC_ALL",
  "SYSTEMROOT",
  "COMSPEC",
  "APPDATA",
  "LOCALAPPDATA",
  "PROGRAMFILES",
] as const;

function cleanEnv(env: NodeJS.ProcessEnv): Record<string, string> {
  const out: Record<string, string> = {};
  for (const [key, value] of Object.entries(env)) {
    const name = process.platform === "win32" ? key.toUpperCase() : key;
    if (
      value !== undefined &&
      UPSTREAM_ENV_ALLOWLIST.some((allowed) => allowed === name)
    )
      out[key] = value;
  }
  return out;
}

function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

export type LocalProxyRpcBridgeOptions = Omit<
  ProxyOptions,
  "input" | "output" | "shutdownSignals"
>;

export type LocalProxyTool = Readonly<{
  name: string;
  description?: string;
  inputSchema: Record<string, unknown>;
}>;

type BridgeReply = {
  readonly resolve: (value: unknown) => void;
  readonly reject: (error: Error) => void;
};

class AsyncLineQueue implements AsyncIterable<string> {
  readonly #lines: string[] = [];
  readonly #readers: Array<(result: IteratorResult<string>) => void> = [];
  #closed = false;

  [Symbol.asyncIterator](): AsyncIterator<string> {
    return {
      next: () => this.#next(),
      return: async () => {
        this.close();
        return { done: true, value: undefined };
      },
    };
  }

  push(line: string): void {
    if (this.#closed) throw new Error("Local proxy input is closed");
    const reader = this.#readers.shift();
    if (reader) reader({ done: false, value: line });
    else this.#lines.push(line);
  }

  close(discard = false): void {
    if (this.#closed) return;
    this.#closed = true;
    if (discard) this.#lines.length = 0;
    for (const reader of this.#readers.splice(0))
      reader({ done: true, value: undefined });
  }

  #next(): Promise<IteratorResult<string>> {
    const line = this.#lines.shift();
    if (line !== undefined) return Promise.resolve({ done: false, value: line });
    if (this.#closed) return Promise.resolve({ done: true, value: undefined });
    return new Promise((resolve) => this.#readers.push(resolve));
  }
}

/**
 * Runs the established JSON-RPC interception path behind an in-process line
 * bridge. The inbound HTTP server owns the local grant; it is never added to
 * these upstream proxy options or forwarded to the target.
 */
export class LocalProxyRpcBridge {
  readonly #options: LocalProxyRpcBridgeOptions;
  readonly #input = new AsyncLineQueue();
  readonly #pending = new Map<number | string, BridgeReply>();
  readonly #dispatchGuards = new Map<number | string, () => void>();
  readonly #signalHandlers = new Map<ProxyShutdownSignal, () => void>();
  readonly #shutdownSignals: ProxyShutdownSignals;
  #nextId = 1;
  #runPromise: Promise<void> | null = null;
  #readyPromise: Promise<readonly LocalProxyTool[]> | null = null;
  #failure: Error | null = null;
  #closeRequested = false;
  #closed = false;

  constructor(options: LocalProxyRpcBridgeOptions) {
    this.#options = options;
    this.#shutdownSignals = {
      on: (signal, handler) => {
        this.#signalHandlers.set(signal, handler);
        if (this.#closeRequested && signal === "SIGTERM") handler();
      },
      off: (signal, handler) => {
        if (this.#signalHandlers.get(signal) === handler)
          this.#signalHandlers.delete(signal);
      },
    };
  }

  listTools(): Promise<readonly LocalProxyTool[]> {
    return this.#start();
  }

  async callTool(
    name: string,
    args: Record<string, unknown>,
    signal?: AbortSignal,
    beforeDispatch?: () => void,
  ): Promise<Record<string, unknown>> {
    await this.#start();
    if (!validProxyToolName(name)) throw new TypeError("Invalid proxy tool name");
    const result = await this.#request("tools/call", {
      name,
      arguments: args,
    }, signal, beforeDispatch);
    if (!isObject(result)) throw new Error("Proxy tool result is invalid");
    return result;
  }

  async close(): Promise<void> {
    if (this.#closed) return;
    this.#closed = true;
    this.#closeRequested = true;
    this.#rejectPending(new Error("Local proxy bridge is closed"));
    this.#signalHandlers.get("SIGTERM")?.();
    this.#input.close(true);
    await this.#runPromise?.catch(() => {});
  }

  #start(): Promise<readonly LocalProxyTool[]> {
    if (this.#closed) return Promise.reject(new Error("Local proxy bridge is closed"));
    if (this.#failure) return Promise.reject(this.#failure);
    if (this.#readyPromise) return this.#readyPromise;

    this.#readyPromise = (async () => {
      this.#runPromise = runProxy({
        ...this.#options,
        input: this.#input,
        output: (line) => this.#receive(line),
        shutdownSignals: this.#shutdownSignals,
        beforeToolDispatch: (requestId) => {
          this.#options.beforeToolDispatch?.(requestId);
          const guard = this.#dispatchGuards.get(requestId);
          this.#dispatchGuards.delete(requestId);
          guard?.();
        },
      });
      void this.#runPromise.then(
        () => this.#fail(new Error("Upstream proxy stopped")),
        (error: unknown) => this.#fail(asError(error)),
      );

      await this.#request("initialize", {
        protocolVersion: "2025-11-25",
        capabilities: {},
        clientInfo: { name: "nomo-local-proxy", version: "1" },
      });
      this.#input.push(
        JSON.stringify({ jsonrpc: "2.0", method: "notifications/initialized" }),
      );
      const result = await this.#request("tools/list", {});
      return parseProxyTools(result);
    })().catch((error: unknown) => {
      const failure = asError(error);
      this.#fail(failure);
      throw failure;
    });
    return this.#readyPromise;
  }

  #request(
    method: string,
    params: Record<string, unknown>,
    signal?: AbortSignal,
    beforeDispatch?: () => void,
  ): Promise<unknown> {
    if (this.#closed) return Promise.reject(new Error("Local proxy bridge is closed"));
    if (this.#failure) return Promise.reject(this.#failure);
    if (signal?.aborted)
      return Promise.reject(asError(signal.reason ?? new Error("Proxy tool call cancelled")));
    const id = this.#nextId++;
    return new Promise((resolve, reject) => {
      let sent = false;
      const cleanup = () => {
        signal?.removeEventListener("abort", onAbort);
        this.#dispatchGuards.delete(id);
      };
      const pending: BridgeReply = {
        resolve(value) {
          cleanup();
          resolve(value);
        },
        reject(error) {
          cleanup();
          reject(error);
        },
      };
      const onAbort = () => {
        this.#pending.delete(id);
        if (sent) {
          try {
            this.#input.push(JSON.stringify({
              jsonrpc: "2.0",
              method: "notifications/cancelled",
              params: { requestId: id },
            }));
          } catch {
            // The proxy is already closing, so no cancellation can be relayed.
          }
        }
        pending.reject(asError(signal?.reason ?? new Error("Proxy tool call cancelled")));
      };
      this.#pending.set(id, pending);
      if (beforeDispatch !== undefined) this.#dispatchGuards.set(id, beforeDispatch);
      signal?.addEventListener("abort", onAbort, { once: true });
      if (signal?.aborted) {
        onAbort();
        return;
      }
      try {
        this.#input.push(JSON.stringify({ jsonrpc: "2.0", id, method, params }));
        sent = true;
      } catch (error) {
        this.#pending.delete(id);
        pending.reject(asError(error));
      }
    });
  }

  #receive(line: string): void {
    let message: unknown;
    try {
      message = JSON.parse(line) as unknown;
    } catch {
      this.#fail(new Error("Proxy emitted invalid JSON"));
      return;
    }
    if (!isObject(message) ||
      (typeof message.id !== "number" && typeof message.id !== "string"))
      return;
    const pending = this.#pending.get(message.id);
    if (!pending) return;
    this.#pending.delete(message.id);
    if (isObject(message.error)) {
      const messageText = typeof message.error.message === "string"
        ? message.error.message
        : "Proxy request failed";
      pending.reject(new Error(messageText));
      return;
    }
    if (!("result" in message)) {
      pending.reject(new Error("Proxy response has no result"));
      return;
    }
    pending.resolve(message.result);
  }

  #fail(error: Error): void {
    if (this.#failure) return;
    this.#failure = error;
    this.#rejectPending(error);
  }

  #rejectPending(error: Error): void {
    for (const pending of this.#pending.values()) pending.reject(error);
    this.#pending.clear();
  }
}

export function createLocalProxyRpcBridge(
  options: LocalProxyRpcBridgeOptions,
): LocalProxyRpcBridge {
  return new LocalProxyRpcBridge(options);
}

function parseProxyTools(result: unknown): readonly LocalProxyTool[] {
  if (!isObject(result) || !Array.isArray(result.tools))
    throw new Error("Upstream tools/list result is invalid");
  const seen = new Set<string>();
  const tools: LocalProxyTool[] = [];
  for (const value of result.tools) {
    if (!isObject(value) ||
      !validProxyToolName(value.name) ||
      !isObject(value.inputSchema) ||
      value.inputSchema.type !== "object" ||
      seen.has(value.name))
      throw new Error("Upstream tools/list contains an invalid tool");
    seen.add(value.name);
    tools.push(Object.freeze({
      name: value.name,
      ...(typeof value.description === "string" && { description: value.description }),
      inputSchema: Object.freeze(structuredClone(value.inputSchema)),
    }));
  }
  return Object.freeze(tools);
}

function validProxyToolName(value: unknown): value is string {
  return typeof value === "string" &&
    value.length > 0 &&
    value.length <= 128 &&
    value.trim() === value &&
    !/[\u0000-\u001f\u007f]/.test(value);
}

function asError(error: unknown): Error {
  return error instanceof Error ? error : new Error(String(error));
}
