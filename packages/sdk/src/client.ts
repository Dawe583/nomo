import { mkdtemp, stat, writeFile } from "node:fs/promises";
import { homedir, tmpdir } from "node:os";
import { join } from "node:path";

import { ledgerDir as defaultLedgerDir, jsonlStore } from "../../ledger/src/store.ts";
import { devKeyProvider } from "../../ledger/src/sign.ts";
import { verifyLedgerFile } from "../../ledger/src/verify.ts";
import {
  DEGRADED_VERIFICATION_NOTE,
  resolveVerificationKey,
  type VerificationKey,
} from "../../ledger/src/verify-key.ts";
import { ApprovalBroker } from "../../policy/src/index.ts";
import type { ApprovalRecord, HeldCall, HoldQueue, PolicyCall } from "../../policy/src/index.ts";
import { PolicyStartupError as ProxyPolicyStartupError, runProxy } from "../../proxy/src/bin.ts";
import type { ProxyPosture, UpstreamEvents } from "../../proxy/src/bin.ts";
import type { LegacyBindingResolver } from "../../proxy/src/forward/legacy-binding.ts";
import type { ConnectorRegistry } from "../../connectors/src/registry.ts";
import { connectorLegacyBinding } from "./connector-binding.ts";
import type { JsonObject, JsonRpcError, JsonRpcId, JsonRpcMessage, JsonRpcResult } from "../../proxy/src/rpc.ts";
import { upstreamHttp } from "../../proxy/src/transport/http.ts";

import { HoldDeniedError, LedgerVerifyError, PolicyStartupError } from "./errors.ts";
import { holdHandle } from "./hold.ts";
import type { HoldHandle } from "./hold.ts";
import { dataDir } from "../../ledger/src/paths.ts";

export type NomoConnect =
  | { readonly upstreamCommand: readonly string[]; readonly upstreamEnv?: Record<string, string> }
  | { readonly httpUrl: string; readonly headers?: Readonly<Record<string, string>> };

export type NomoClock = {
  readonly setTimeout: (callback: () => void, ms: number) => unknown;
  readonly clearTimeout: (handle: unknown) => void;
};

export type NomoClientOptions = {
  readonly ledgerDir?: string;
  readonly workspace?: string;
  readonly connect: NomoConnect;
  readonly policyPath?: string;
  readonly factsPath?: string;
  readonly posture?: ProxyPosture;
  readonly requestTimeoutMs?: number;
  /**
   * A legacy external tool binding, resolved through `legacyBindingRoot` in
   * `@nomo/proxy`. Supplying one is what makes the proxy capture a before image
   * and record a durable outcome for that tool instead of treating it as an
   * envelope-only capture. Omitting it is allowed: the embedded client keeps
   * envelope capture and forwards the call without a durable connector binding.
   */
  readonly legacyBinding?: LegacyBindingResolver;
  /**
   * Connector-backed legacy binding inputs. The host owns executor and client
   * lifecycles inside the connector registry; the client owns the shared ledger
   * append queue for this run. Mutually exclusive with legacyBinding.
   */
  readonly connectorBinding?: {
    readonly connectors: ConnectorRegistry;
    readonly snapshotDir: string;
    readonly completed?: (result: unknown) => boolean;
  };
  /**
   * Environment the verification key is resolved from. Defaults to the
   * process environment; injectable so an embedder resolves against the same
   * env it hands the proxy.
   */
  readonly env?: Readonly<NodeJS.ProcessEnv>;
  /**
   * Opt in to verifying an existing workspace ledger with signing key
   * material when no public key is pinned. Off by default: the key that
   * writes the records must not be the key that decides they are valid, or a
   * replaced key file silently redefines what "valid" means
   * (docs/THREAT-MODEL.md §2.4). A degraded answer is reported on `errors`,
   * and is not authentication against the agent either way.
   */
  readonly allowDegradedVerifyKey?: boolean;
  readonly holdPollMs?: number;
  readonly clock?: NomoClock;
};

export type McpLikeClient = {
  readonly request: (method: string, params?: JsonObject) => Promise<unknown>;
  readonly awaitHold: (holdId: string) => Promise<unknown>;
};

type PendingRequest = {
  readonly id: JsonRpcId;
  readonly method: string;
  readonly params: JsonObject | undefined;
  readonly promise: Promise<unknown>;
  readonly resolve: (value: unknown) => void;
  readonly reject: (error: Error) => void;
  holdId: string | undefined;
};

type HoldWaiter = {
  readonly resolve: (value: unknown) => void;
  readonly reject: (error: Error) => void;
};

type CompletedHold =
  | { readonly ok: true; readonly value: unknown }
  | { readonly ok: false; readonly error: Error };

const defaultClock: NomoClock = {
  setTimeout: (callback, ms) => setTimeout(callback, ms),
  clearTimeout: (handle) => { clearTimeout(handle as ReturnType<typeof setTimeout>); },
};

/**
 * Retention bounds for the proxy's stderr notes. Each line can be as large as
 * the proxy's inbound ceiling, so an upstream that floods malformed messages
 * would otherwise grow this list for the life of the client. Both ceilings are
 * named so a caller reading `errors` knows the list is bounded rather than
 * complete, and `errorsDropped` reports how much of it was dropped.
 */
export const CLIENT_MAX_ERROR_LINES = 512;
export const CLIENT_MAX_ERROR_BYTES = 256 * 1024;

export class NomoClient implements McpLikeClient {
  readonly approvals = new ApprovalBroker();

  readonly #input = new ScriptInput();
  readonly #ledgerDir: string;
  readonly #workspace: string;
  readonly #connect: NomoConnect;
  readonly #policyPath: string | undefined;
  readonly #factsPath: string | undefined;
  readonly #posture: ProxyPosture;
  readonly #legacyBinding: LegacyBindingResolver | undefined;
  readonly #connectorBinding: NomoClientOptions["connectorBinding"];
  readonly #requestTimeoutMs: number;
  readonly #holdPollMs: number;
  readonly #clock: NomoClock;
  readonly #pending = new Map<JsonRpcId, PendingRequest>();
  readonly #registeredHolds = new Set<string>();
  readonly #holdToRequest = new Map<string, JsonRpcId>();
  readonly #holdWaiters = new Map<string, HoldWaiter[]>();
  readonly #completedHolds = new Map<string, CompletedHold>();
  readonly #errors: string[] = [];
  #errorBytes = 0;
  #errorsDropped = 0;
  #queue: HoldQueue | undefined;
  #running: Promise<void> | undefined;
  #nextId = 1;
  #closed = false;
  #pumpTimer: unknown;
  #defaultPolicyPath: string | undefined;
  readonly #env: Readonly<NodeJS.ProcessEnv>;
  readonly #allowDegradedVerifyKey: boolean;
  #verification: VerificationKey | undefined;

  constructor(options: NomoClientOptions) {
    this.#ledgerDir = options.ledgerDir ?? defaultLedgerDir();
    this.#workspace = options.workspace ?? "default";
    this.#connect = options.connect;
    this.#policyPath = options.policyPath;
    this.#factsPath = options.factsPath;
    this.#posture = options.posture ?? "fail-closed";
    if (options.legacyBinding !== undefined && options.connectorBinding !== undefined)
      throw new Error("legacyBinding and connectorBinding are mutually exclusive");
    this.#legacyBinding = options.legacyBinding;
    this.#connectorBinding = options.connectorBinding;
    this.#requestTimeoutMs = options.requestTimeoutMs ?? 60_000;
    this.#holdPollMs = options.holdPollMs ?? 10;
    this.#clock = options.clock ?? defaultClock;
    this.#env = options.env ?? process.env;
    this.#allowDegradedVerifyKey = options.allowDegradedVerifyKey ?? false;
  }

  /**
   * How the existing workspace ledger was verified, once the client has
   * started. Undefined before the first request, and undefined when the
   * check never ran because no ledger file existed yet.
   */
  get verification(): VerificationKey | undefined {
    return this.#verification;
  }

  get errors(): readonly string[] {
    return [...this.#errors];
  }

  /**
   * How many error lines were dropped because the retention ceilings were
   * reached. Reported next to `errors` because a silently truncated list reads
   * as "there were no more errors".
   */
  get errorsDropped(): number {
    return this.#errorsDropped;
  }

  /**
   * Retains one error line under both named ceilings, dropping the oldest
   * beyond either. A single line larger than the byte budget is kept, since
   * dropping it would leave a caller with no record that anything failed.
   */
  #recordError(line: string): void {
    this.#errors.push(line);
    this.#errorBytes += Buffer.byteLength(line);
    while (
      this.#errors.length > CLIENT_MAX_ERROR_LINES ||
      (this.#errorBytes > CLIENT_MAX_ERROR_BYTES && this.#errors.length > 1)
    ) {
      const dropped = this.#errors.shift();
      if (dropped === undefined) break;
      this.#errorBytes -= Buffer.byteLength(dropped);
      this.#errorsDropped += 1;
    }
  }

  async request(method: string, params?: JsonObject): Promise<unknown> {
    if (this.#closed) throw new Error("NOMO client is closed");
    const running = this.#ensureStarted();
    const id = this.#nextId;
    this.#nextId += 1;
    const pending = this.#pendingRequest(id, method, params);
    this.#pending.set(id, pending);
    this.#input.push({ jsonrpc: "2.0", id, method, ...(params === undefined ? {} : { params }) });
    this.#adoptHolds();
    // One text for every consumer of this request: a timeout means the
    // client will never report the outcome, and the upstream may still have
    // executed the call.
    const timeoutMessage = `request ${method} timed out; the upstream outcome of this call is unknown`;
    return this.#withTimeout(
      pending.promise,
      this.#requestTimeoutMs,
      timeoutMessage,
      () => {
        this.#pending.delete(id);
        this.#input.remove(id);
        // The wrapper promise rejects through the timer, but nothing ever
        // settles `pending.promise` itself on this path, and both `awaitHold`
        // and the waiters chained in `#bindHoldToPending` read that promise
        // directly. Rejecting it here is what ends those waits; without it
        // they hang forever.
        const error = new Error(timeoutMessage);
        pending.reject(error);
        if (pending.holdId !== undefined) {
          this.#holdToRequest.delete(pending.holdId);
          this.#completeHold(pending, { ok: false, error });
        }
      },
      running,
    );
  }

  async awaitHold(holdId: string): Promise<unknown> {
    this.#adoptHolds();
    const completed = this.#completedHolds.get(holdId);
    if (completed !== undefined) {
      if (completed.ok) return completed.value;
      throw completed.error;
    }

    const requestId = this.#holdToRequest.get(holdId);
    if (requestId !== undefined) {
      const pending = this.#pending.get(requestId);
      if (pending !== undefined) return pending.promise;
    }

    return new Promise((resolve, reject) => {
      const waiters = this.#holdWaiters.get(holdId) ?? [];
      waiters.push({ resolve, reject });
      this.#holdWaiters.set(holdId, waiters);
      this.#adoptHolds();
    });
  }

  hold(holdId: string): HoldHandle {
    return holdHandle(this.approvals, holdId, { pollMs: this.#holdPollMs, clock: this.#clock });
  }

  pendingHolds(): readonly ApprovalRecord[] {
    this.#adoptHolds();
    return this.approvals.pending();
  }

  close(): void {
    if (this.#closed) return;
    this.#closed = true;
    if (this.#pumpTimer !== undefined) {
      this.#clock.clearTimeout(this.#pumpTimer);
      this.#pumpTimer = undefined;
    }
    this.#input.end();
    this.#rejectAll(new Error("NOMO client closed"));
  }

  #ensureStarted(): Promise<void> {
    if (this.#running !== undefined) return this.#running;
    this.#running = (async () => {
      await this.#verifyLedger();
      const policyPath = this.#policyPath ?? await this.#ensureDefaultPolicyPath();
      const connect = this.#connect;
      const upstreamSpawn = "httpUrl" in connect
        ? (events: UpstreamEvents) => upstreamHttp(new URL(connect.httpUrl), {
            events,
            headers: connect.headers,
          })
        : undefined;
      const upstreamCommand = "upstreamCommand" in connect ? connect.upstreamCommand : ["http", connect.httpUrl];
      const upstreamEnv = "upstreamEnv" in connect ? connect.upstreamEnv : undefined;
      let ledgerStore;
      let legacyBinding = this.#legacyBinding;
      if (this.#connectorBinding !== undefined) {
        ledgerStore = jsonlStore(await devKeyProvider({ env: this.#env }), { dir: this.#ledgerDir });
        const store = ledgerStore;
        legacyBinding = connectorLegacyBinding({
          connectors: this.#connectorBinding.connectors,
          snapshotDir: this.#connectorBinding.snapshotDir,
          ledger: { append: (body) => store.append(body) },
          workspace: this.#workspace,
          ...(this.#connectorBinding.completed === undefined
            ? {}
            : { completed: this.#connectorBinding.completed }),
        });
      }
      await runProxy({
        upstreamCommand,
        upstreamEnv,
        legacyBinding,
        ledgerStore,
        upstreamSpawn,
        policyPath,
        factsPath: this.#factsPath,
        posture: this.#posture,
        ledgerDir: this.#ledgerDir,
        workspace: this.#workspace,
        input: this.#input,
        output: (line) => { this.#receive(line); },
        error: (line) => { this.#recordError(line); },
        onHold: (queue) => {
          this.#queue = queue;
          this.#schedulePump();
        },
      });
    })().catch((error: unknown) => {
      const mapped = mapStartupError(error);
      this.#rejectAll(mapped);
      throw mapped;
    }).finally(() => {
      if (!this.#closed) this.#closed = true;
      if (this.#pumpTimer !== undefined) {
        this.#clock.clearTimeout(this.#pumpTimer);
        this.#pumpTimer = undefined;
      }
    });
    return this.#running;
  }

  async #verifyLedger(): Promise<void> {
    const path = join(this.#ledgerDir, `${this.#workspace}.jsonl`);
    try {
      await stat(path);
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code === "ENOENT") return;
      throw error;
    }

    // The key that writes the records must not be the key that decides they
    // are valid, so this resolves a pinned public key and only falls back to
    // signing key material when the embedder asked for that by name.
    const key = await this.#verificationKey();
    if (key === undefined) {
      throw new LedgerVerifyError(
        "no verification key is configured for an existing workspace ledger: pin one with `nomo init --pin-verify-key`, or set NOMO_VERIFY_KEY",
      );
    }
    this.#verification = key;
    if (key.degraded)
      this.#recordError(
        `ledger verification is DEGRADED (${key.source}): ${DEGRADED_VERIFICATION_NOTE}`,
      );
    try {
      const result = await verifyLedgerFile(path, { publicKey: key.publicKey });
      if (!result.ok) {
        throw new LedgerVerifyError(`ledger verification failed: ${result.reason ?? "unknown"}`, {
          reason: result.reason,
          checked: result.checked,
        });
      }
    } catch (error) {
      if (error instanceof LedgerVerifyError) throw error;
      throw new LedgerVerifyError(`ledger verification failed: ${errorMessage(error)}`);
    }
  }

  /**
   * The key an existing workspace ledger is checked with.
   *
   * The default never opens private key material: a pinned public key comes
   * from NOMO_VERIFY_KEY or the trust file. The degraded path that does read
   * the signing key exists for an embedder that opts in by name, and the
   * answer reports itself as degraded. A missing key file resolves to no key
   * rather than an error, so an unset opt-in reads as unset.
   */
  async #verificationKey(): Promise<VerificationKey | undefined> {
    return resolveVerificationKey({
      env: this.#env,
      allowDegraded: this.#allowDegradedVerifyKey,
      // The proxy signs with devKeyProvider({ env }), whose default directory
      // is this one; naming it keeps a single answer. keyDir rather than a
      // signingKey callback, so a machine with no key yet resolves to "no
      // key" instead of an error, and so this read-only check never mints
      // signing capability.
      keyDir: join(dataDir(homedir()), "keys"),
    });
  }

  async #ensureDefaultPolicyPath(): Promise<string> {
    if (this.#defaultPolicyPath !== undefined) return this.#defaultPolicyPath;
    const dir = await mkdtemp(join(tmpdir(), "nomo-sdk-"));
    const path = join(dir, "policy.yaml");
    await writeFile(path, "version: 1\nrules:\n  - match: {}\n    decision: deny\n    rationale: configure an SDK policy before forwarding writes\n");
    this.#defaultPolicyPath = path;
    return path;
  }

  #pendingRequest(id: JsonRpcId, method: string, params: JsonObject | undefined): PendingRequest {
    let resolvePending: (value: unknown) => void = () => {};
    let rejectPending: (error: Error) => void = () => {};
    const promise = new Promise<unknown>((resolve, reject) => {
      resolvePending = resolve;
      rejectPending = reject;
    });
    return {
      id,
      method,
      params,
      promise,
      resolve: resolvePending,
      reject: rejectPending,
      holdId: undefined,
    };
  }

  #receive(line: string): void {
    let message: JsonRpcMessage;
    try {
      message = JSON.parse(line) as JsonRpcMessage;
    } catch (error) {
      // A peer that frames garbage once cannot be trusted to frame the next
      // response either, so the client closes: pending requests reject now
      // and later ones fail fast instead of hanging until their timeouts.
      this.#rejectAll(new Error(`proxy returned malformed JSON: ${errorMessage(error)}`));
      this.close();
      return;
    }

    // A parsed but non-object frame (null, a bare string, a number) would
    // throw inside the `in` checks below and the exception would escape into
    // the proxy's output pump, leaving every pending request hanging. The
    // proxy speaking this protocol is trusted to frame objects; anything
    // else is the same protocol break as unparseable JSON and fails closed.
    if (!isObject(message)) {
      this.#rejectAll(new Error("proxy returned a non-object JSON-RPC frame"));
      this.close();
      return;
    }

    if (!isResponse(message) || message.id === undefined) return;
    const pending = this.#pending.get(message.id);
    if (pending === undefined) return;
    this.#pending.delete(message.id);

    if ("error" in message) {
      const error = errorFromJsonRpc(message, pending.holdId);
      pending.reject(error);
      this.#completeHold(pending, { ok: false, error });
      return;
    }

    pending.resolve(message.result);
    this.#completeHold(pending, { ok: true, value: message.result });
  }

  #completeHold(pending: PendingRequest, completed: CompletedHold): void {
    if (pending.holdId === undefined) return;
    this.#completedHolds.set(pending.holdId, completed);
    this.#drainHoldWaiters(pending.holdId, completed);
  }

  /**
   * Settles waiters that registered with `awaitHold` but were never chained
   * onto a pending request, either because the binding never matched or the
   * waiter arrived after the binding. Without this drain they hang until
   * close even though the hold's outcome is already known.
   */
  #drainHoldWaiters(holdId: string, completed: CompletedHold): void {
    const waiters = this.#holdWaiters.get(holdId);
    if (waiters === undefined) return;
    this.#holdWaiters.delete(holdId);
    for (const waiter of waiters) {
      if (completed.ok) waiter.resolve(completed.value);
      else waiter.reject(completed.error);
    }
  }

  #adoptHolds(): void {
    if (this.#queue === undefined) return;
    for (const held of this.#queue.list()) {
      if (this.#registeredHolds.has(held.id)) continue;
      this.approvals.register(this.#queue, callFromHeld(held, this.#workspace), held.policyDigest, held.argsDigest);
      this.#registeredHolds.add(held.id);
      this.#bindHoldToPending(held);
    }
  }

  #bindHoldToPending(held: HeldCall): void {
    // Tool name alone is not enough: two concurrent calls to one tool with
    // different arguments would otherwise pair the hold (and its approval)
    // with whichever request happens to be oldest, delivering the outcome of
    // one invocation to the caller that approved another. Arguments are part
    // of the match; a hold whose exact call is not in flight stays unbound
    // rather than attaching to a lookalike.
    const pending = [...this.#pending.values()].find((candidate) =>
      candidate.holdId === undefined && candidate.method === "tools/call" &&
      toolName(candidate.params) === held.tool &&
      jsonEqual(callArguments(candidate.params), held.args),
    );
    if (pending === undefined) return;
    pending.holdId = held.id;
    this.#holdToRequest.set(held.id, pending.id);
    const waiters = this.#holdWaiters.get(held.id) ?? [];
    this.#holdWaiters.delete(held.id);
    for (const waiter of waiters) {
      pending.promise.then(waiter.resolve, waiter.reject);
    }
  }

  #schedulePump(): void {
    if (this.#pumpTimer !== undefined || this.#closed) return;
    this.#pumpTimer = this.#clock.setTimeout(() => {
      this.#pumpTimer = undefined;
      this.#adoptHolds();
      if (!this.#closed) this.#schedulePump();
    }, this.#holdPollMs);
    if (hasUnref(this.#pumpTimer)) this.#pumpTimer.unref();
  }

  #rejectAll(error: Error): void {
    for (const pending of this.#pending.values()) pending.reject(error);
    this.#pending.clear();
    for (const waiters of this.#holdWaiters.values()) {
      for (const waiter of waiters) waiter.reject(error);
    }
    this.#holdWaiters.clear();
  }

  #withTimeout(
    promise: Promise<unknown>,
    ms: number,
    message: string,
    onTimeout: () => void,
    running: Promise<void>,
  ): Promise<unknown> {
    if (ms <= 0) return promise;
    return new Promise((resolve, reject) => {
      const timer = this.#clock.setTimeout(() => {
        onTimeout();
        reject(new Error(message));
      }, ms);
      if (hasUnref(timer)) timer.unref();
      const done = (): void => { this.#clock.clearTimeout(timer); };
      promise.then((value) => {
        done();
        resolve(value);
      }, (error: unknown) => {
        done();
        reject(error);
      });
      running.catch((error: unknown) => {
        done();
        reject(error instanceof Error ? error : new Error(String(error)));
      });
    });
  }
}

export function createNomoClient(options: NomoClientOptions): NomoClient {
  return new NomoClient(options);
}

class ScriptInput implements AsyncIterable<string>, AsyncIterator<string> {
  readonly #lines: Array<{ readonly line: string; readonly id: JsonRpcId | undefined }> = [];
  readonly #waiters: Array<(result: IteratorResult<string>) => void> = [];
  #done = false;
  push(message: JsonRpcMessage): void {
    this.pushLine(JSON.stringify(message), "id" in message ? message.id : undefined);
  }

  pushLine(line: string, id: JsonRpcId | undefined): void {
    const waiter = this.#waiters.shift();
    if (waiter !== undefined) {
      waiter({ value: line, done: false });
      return;
    }
    this.#lines.push({ line, id });
  }

  remove(id: JsonRpcId): void {
    const index = this.#lines.findIndex((entry) => entry.id === id);
    if (index !== -1) this.#lines.splice(index, 1);
  }

  end(): void {
    this.#done = true;
    this.#lines.length = 0;
    for (const waiter of this.#waiters.splice(0)) waiter({ value: undefined, done: true });
  }

  [Symbol.asyncIterator](): AsyncIterator<string> {
    return this;
  }

  next(): Promise<IteratorResult<string>> {
    const entry = this.#lines.shift();
    if (entry !== undefined) return Promise.resolve({ value: entry.line, done: false });
    if (this.#done) return Promise.resolve({ value: undefined, done: true });
    return new Promise((resolve) => { this.#waiters.push(resolve); });
  }

  return(): Promise<IteratorResult<string>> {
    this.end();
    return Promise.resolve({ value: undefined, done: true });
  }
}

function callFromHeld(held: HeldCall, workspace: string): PolicyCall {
  return {
    tool: held.tool,
    connector: connectorFromName(held.tool),
    workspace,
    klass: held.klass,
    blastRadius: held.blastRadius,
  };
}

function connectorFromName(name: string): string {
  const dot = name.indexOf(".");
  return dot === -1 ? name : name.slice(0, dot);
}

function toolName(params: JsonObject | undefined): string | undefined {
  const name = params?.name;
  return typeof name === "string" ? name : undefined;
}

function callArguments(params: JsonObject | undefined): unknown {
  return params?.["arguments"] ?? {};
}

/**
 * Structural equality over JSON values. Key order is insignificant, matching
 * how both ends parse the same frame. Anything not a plain JSON value
 * compares unequal, which is the conservative answer for a match that
 * decides which approval an outcome belongs to.
 */
function jsonEqual(left: unknown, right: unknown): boolean {
  if (left === right) return true;
  if (Array.isArray(left) || Array.isArray(right)) {
    if (!Array.isArray(left) || !Array.isArray(right)) return false;
    if (left.length !== right.length) return false;
    return left.every((value, index) => jsonEqual(value, right[index]));
  }
  if (isObject(left) && isObject(right)) {
    const leftKeys = Object.keys(left);
    const rightKeys = Object.keys(right);
    if (leftKeys.length !== rightKeys.length) return false;
    return leftKeys.every((key) =>
      Object.prototype.hasOwnProperty.call(right, key) && jsonEqual(left[key], right[key]),
    );
  }
  return false;
}

function isResponse(message: JsonRpcMessage): message is JsonRpcResult | JsonRpcError {
  return "result" in message || "error" in message;
}

function errorFromJsonRpc(message: JsonRpcError, holdId: string | undefined): Error {
  // The error member of a frame is not shape checked by the parse, so every
  // access here is defensive: a misbehaving upstream must produce a rejection
  // with an error outcome, never a throw escaping the receive path.
  const errorObject: Readonly<Record<string, unknown>> = isObject(message.error) ? message.error : {};
  const text = typeof errorObject.message === "string" ? errorObject.message : "upstream returned a malformed error frame";
  const data = errorObject.data;
  if (isObject(data) && (data.result === "denied" || data.result === "expired")) {
    return new HoldDeniedError(text, { holdId, data });
  }
  return new Error(text);
}

function mapStartupError(error: unknown): Error {
  if (error instanceof LedgerVerifyError) return error;
  if (error instanceof ProxyPolicyStartupError) return new PolicyStartupError(error.message);
  return error instanceof Error ? error : new Error(String(error));
}

function isObject(value: unknown): value is Readonly<Record<string, unknown>> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function hasUnref(value: unknown): value is { readonly unref: () => void } {
  return typeof value === "object" && value !== null && "unref" in value;
}

function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}
