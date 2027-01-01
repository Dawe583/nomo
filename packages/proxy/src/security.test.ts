import test from "node:test";
import assert from "node:assert/strict";
import { interceptCall } from "./forward/tools.ts";
import { loadPolicy, decide } from "../../policy/src/index.ts";
import { upstreamHttp } from "./transport/http.ts";

import { createServer } from "node:http";
import type { Server } from "node:http";
import { mkdtemp, writeFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { runProxy } from "./bin.ts";
import type { UpstreamEvents } from "./bin.ts";
import { createHttpRequestRelay } from "./relay/http-requests.ts";
import { generateKeyPairSync } from "node:crypto";
import { keyProviderFromPkcs8 } from "../../ledger/src/sign.ts";
import type { UpstreamProcess } from "./transport/stdio.ts";

const call = { tool: "postgres.row.delete", connector: "postgres", args: {} };
const classified = {
  outcome: "classified",
  entryId: call.tool,
  caseIndex: 0,
  tone: "r1",
  reason: "matched",
} as const;

test("dependency failures cannot leak their messages to the agent", async () => {
  const verdict = await interceptCall(call, {
    classify: () => classified,
    policy: () => ({ kind: "allow" }),
    hold: async () => {
      throw new Error("unexpected hold");
    },
    ledger: () => {
      throw new Error("synthetic-sensitive-marker");
    },
  });
  assert.equal(verdict.kind, "deny");
  assert.doesNotMatch(JSON.stringify(verdict), /synthetic-sensitive-marker/);
});

test("oversized SSE lines are refused before a newline arrives", async () => {
  let controller: ReadableStreamDefaultController<Uint8Array> | undefined;
  let cancelled = false;
  let finish: () => void = () => {};
  const completed = new Promise<void>((resolve) => {
    finish = resolve;
  });
  const errors: Error[] = [];
  const stream = new ReadableStream<Uint8Array>({
    start(value) {
      controller = value;
    },
    cancel() {
      cancelled = true;
    },
  });
  const upstream = upstreamHttp(new URL("http://localhost/mcp"), {
    maxBufferSize: 16,
    fetch: async () =>
      new Response(stream, {
        headers: { "content-type": "text/event-stream" },
      }),
    clock: {
      setTimeout() {
        finish();
        return 0;
      },
      clearTimeout() {},
    },
    events: {
      onMessage() {
        assert.fail("no message may escape");
      },
      onClose() {},
      onError(error) {
        errors.push(error);
      },
    },
  });
  try {
    controller!.enqueue(new TextEncoder().encode(":" + "x".repeat(17)));
    controller!.enqueue(new TextEncoder().encode("more"));
    controller!.close();
    await completed;
    assert.equal(errors.length, 1);
    assert.match(errors[0]!.message, /exceeded 16 bytes/);
    assert.equal(cancelled, true);
  } finally {
    upstream.close();
  }
});

test("invalid agent blast radii cannot satisfy a small-write allow rule", async () => {
  for (const radius of [-1, Number.NaN, Number.POSITIVE_INFINITY, "0"]) {
    const verdict = await interceptCall(
      { ...call, args: { rows: radius } },
      {
        classify: () => classified,
        policy: (input) =>
          input.blastRadius !== undefined && input.blastRadius < 10
            ? { kind: "allow" }
            : {
                kind: "deny",
                ruleIndex: 0,
                rationale: "unknown radius needs review",
              },
        hold: async () => {
          throw new Error("unexpected hold");
        },
        ledger() {},
      },
    );
    assert.equal(verdict.kind, "deny");
  }
});

test("S07: an unclassified call cannot pass a broad allow rule at the shared decide path", async () => {
  const broad = loadPolicy(
    "version: 1\nrules:\n  - match: {}\n    decision: allow\n",
  );
  if (!broad.ok) throw new Error("fixture policy must load");
  const verdict = await interceptCall(call, {
    classify: () => ({
      outcome: "unclassified",
      entryId: call.tool,
      assumeTone: null,
      missingFacts: [],
    }),
    policy: (input) => decide(broad, input),
    hold: async () => {
      throw new Error("unexpected hold");
    },
    ledger() {},
  });
  assert.equal(verdict.kind, "deny");
});

test("S07: an explicit unknown allow still authorizes an unclassified call", async () => {
  const explicit = loadPolicy(
    "version: 1\nrules:\n  - match: { class: unknown }\n    decision: allow\n  - match: {}\n    decision: deny\n",
  );
  if (!explicit.ok) throw new Error("fixture policy must load");
  const verdict = await interceptCall(call, {
    classify: () => ({ outcome: "unknown-tool", entryId: call.tool }),
    policy: (input) => decide(explicit, input),
    hold: async () => {
      throw new Error("unexpected hold");
    },
    ledger() {},
  });
  assert.deepEqual(verdict, { kind: "allow" });
});

// ---------------------------------------------------------------------------
// Adversarial pass 4 regressions: proxy transport surface.
// ---------------------------------------------------------------------------

type LineQueue = {
  readonly push: (line: string) => void;
  readonly close: () => void;
  readonly iterable: AsyncIterable<string>;
};

function lineQueue(): LineQueue {
  const values: string[] = [];
  const waiters: Array<(result: IteratorResult<string>) => void> = [];
  let closed = false;
  return {
    push(line) {
      if (closed) throw new Error("input queue is closed");
      const waiter = waiters.shift();
      if (waiter === undefined) values.push(line);
      else waiter({ done: false, value: line });
    },
    close() {
      closed = true;
      while (waiters.length > 0) waiters.shift()?.({ done: true, value: undefined });
    },
    iterable: {
      [Symbol.asyncIterator]() {
        return {
          next: () => {
            const value = values.shift();
            if (value !== undefined) return Promise.resolve({ done: false, value });
            if (closed) return Promise.resolve({ done: true, value: undefined });
            return new Promise<IteratorResult<string>>((resolve) => { waiters.push(resolve); });
          },
        };
      },
    },
  };
}

async function pollFor(condition: () => boolean, label: string): Promise<void> {
  const deadline = Date.now() + 5_000;
  while (!condition()) {
    if (Date.now() > deadline) throw new Error(`timed out waiting for ${label}`);
    await new Promise<void>((resolve) => setTimeout(resolve, 5));
  }
}

async function policyFile(dir: string): Promise<string> {
  const path = join(dir, "policy.yml");
  await writeFile(path, "version: 1\nrules:\n  - match: {}\n    decision: allow\n");
  return path;
}

test("a failed upstream send releases the session rows on every non-legacy path", async (t) => {
  const dir = await mkdtemp(join(tmpdir(), "nomo-sec-sendfail-"));
  t.after(() => rm(dir, { recursive: true, force: true }));
  const policyPath = await policyFile(dir);

  // Each sub-case exercises one forward path whose send never reaches the
  // upstream: resources/prompts (forwardAfterTranslate), initialize, and the
  // non-legacy tools/call path. The reused id must reach the send again -
  // a "Duplicate request id" answer means the rows leaked.
  const cases: Array<{ readonly label: string; readonly make: (id: number) => Record<string, unknown> }> = [
    { label: "resources", make: (id) => ({ jsonrpc: "2.0", id, method: "resources/list", params: {} }) },
    { label: "initialize", make: (id) => ({ jsonrpc: "2.0", id, method: "initialize", params: { protocolVersion: "2025-11-25" } }) },
    { label: "tools/call", make: (id) => ({ jsonrpc: "2.0", id, method: "tools/call", params: { name: "aws.s3.object.delete", arguments: {} } }) },
  ];

  for (const entry of cases) {
    const output: Array<Record<string, unknown>> = [];
    const failing: UpstreamProcess = {
      send() { throw new Error("stdio upstream write buffer exceeded"); },
      close() {},
      onStderr() { return () => {}; },
    };
    const queue = lineQueue();
    const run = runProxy({
      upstreamSpawn: () => failing,
      policyPath,
      posture: "observe-only",
      input: queue.iterable,
      output: (line) => output.push(JSON.parse(line) as Record<string, unknown>),
      error: () => {},
    });
    queue.push(JSON.stringify(entry.make(1)));
    await pollFor(() => output.length === 1, `${entry.label} first answer`);
    queue.push(JSON.stringify(entry.make(1)));
    await pollFor(() => output.length === 2, `${entry.label} reused-id answer`);
    queue.close();
    await run;
    const second = output[1]!;
    assert.ok(
      !(second.error as { message?: string } | undefined)?.message?.includes("Duplicate request id"),
      `${entry.label}: reused id after a failed send must not report a duplicate`,
    );
  }
});

test("unanswered agent requests are capped busy and recover after a response", async (t) => {
  const dir = await mkdtemp(join(tmpdir(), "nomo-sec-cap-"));
  t.after(() => rm(dir, { recursive: true, force: true }));
  const policyPath = await policyFile(dir);

  const output: Array<Record<string, unknown>> = [];
  const upstreamSeen: Array<{ id?: number | string; method?: string }> = [];
  let upstreamEvents: UpstreamEvents | null = null;
  const reading: UpstreamProcess = {
    send(line) {
      upstreamSeen.push(JSON.parse(line) as { id?: number | string; method?: string });
    },
    close() {},
    onStderr() { return () => {}; },
  };
  const queue = lineQueue();
  const run = runProxy({
    upstreamSpawn: (events) => {
      upstreamEvents = events;
      return reading;
    },
    policyPath,
    posture: "observe-only",
    input: queue.iterable,
    output: (line) => output.push(JSON.parse(line) as Record<string, unknown>),
    error: () => {},
    maxUnansweredRequests: 2,
  });
  t.after(() => queue.close());

  const list = (id: number) => JSON.stringify({ jsonrpc: "2.0", id, method: "resources/list", params: {} });
  queue.push(list(1));
  queue.push(list(2));
  await pollFor(() => upstreamSeen.length === 2, "both requests forwarded");
  queue.push(list(3));
  await pollFor(() => output.some((m) => (m.error as { code?: number } | undefined)?.code === -32000), "busy refusal");
  assert.equal(upstreamSeen.length, 2, "the refused request never reaches the upstream");

  // The upstream answers the first request; the released row must admit new work.
  upstreamEvents!.onMessage(JSON.stringify({ jsonrpc: "2.0", id: upstreamSeen[0]!.id, result: { resources: [] } }));
  await pollFor(() => output.some((m) => m.id === 1 && "result" in m), "first response relayed");
  queue.push(list(4));
  await pollFor(() => upstreamSeen.length === 3, "post-answer request forwarded");
  queue.close();
  await run;
});

test("an upstream server-request flood is capped instead of growing rows without bound", async (t) => {
  const dir = await mkdtemp(join(tmpdir(), "nomo-sec-flood-"));
  t.after(() => rm(dir, { recursive: true, force: true }));
  const policyPath = await policyFile(dir);

  const output: Array<Record<string, unknown>> = [];
  const errors: string[] = [];
  let upstreamEvents: UpstreamEvents | null = null;
  const silent: UpstreamProcess = {
    send() {},
    close() {},
    onStderr() { return () => {}; },
  };
  const queue = lineQueue();
  const run = runProxy({
    upstreamSpawn: (events) => {
      upstreamEvents = events;
      return silent;
    },
    policyPath,
    posture: "observe-only",
    input: queue.iterable,
    output: (line) => output.push(JSON.parse(line) as Record<string, unknown>),
    error: (line) => errors.push(line),
    maxUnansweredRequests: 2,
  });
  t.after(() => queue.close());
  await pollFor(() => upstreamEvents !== null, "upstream spawn");


  for (let index = 0; index < 5; index += 1) {
    upstreamEvents!.onMessage(JSON.stringify({
      jsonrpc: "2.0",
      id: `srv-${index}`,
      method: "sampling/createMessage",
      params: {},
    }));
  }
  await pollFor(() => errors.some((line) => line.includes("unanswered server requests")), "cap refusal logged");
  const relayed = output.filter((m) => typeof m.method === "string");
  assert.equal(relayed.length, 2, "only requests up to the cap reach the agent");
  queue.close();
  await run;
});

test("the HTTP relay refuses an invalid batch id before anything dispatches", async (t) => {
  const sent: unknown[] = [];
  const upstream: UpstreamProcess = {
    send(line) { sent.push(JSON.parse(line)); },
    close() {},
    onStderr() { return () => {}; },
  };
  const relay = createHttpRequestRelay({ upstream });
  const server: Server = createServer((request, response) => {
    void relay.handle(request, response);
  });
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  t.after(() => { server.close(); });
  const address = server.address();
  assert.ok(address !== null && typeof address !== "string");

  const response = await fetch(`http://127.0.0.1:${address.port}/mcp`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify([
      { jsonrpc: "2.0", id: 1, method: "resources/list", params: {} },
      { jsonrpc: "2.0", id: 9007199254740992, method: "resources/list", params: {} },
    ]),
  });
  assert.equal(response.status, 400);
  assert.equal(sent.length, 0, "no batch member may dispatch when a later member is invalid");
  relay.close();
});

test("an upstream frame with an unrepresentable id cannot throw out of the relay", async () => {
  const errors: Error[] = [];
  const relay = createHttpRequestRelay({
    upstream: { send() {}, close() {}, onStderr() { return () => {}; } },
    onError: (error) => errors.push(error),
  });
  const frame = JSON.stringify({ jsonrpc: "2.0", id: 9007199254740992, result: {} });
  relay.receiveUpstreamLine(frame);
  assert.equal(errors.length, 1, "the refusal is reported through the named error path");
  relay.close();
});

test("an answered server-originated request retires its session row", async (t) => {
  const dir = await mkdtemp(join(tmpdir(), "nomo-sec-srvrow-"));
  t.after(() => rm(dir, { recursive: true, force: true }));
  const policyPath = await policyFile(dir);

  const output: Array<Record<string, unknown>> = [];
  const upstreamSent: Array<Record<string, unknown>> = [];
  let upstreamEvents: UpstreamEvents | null = null;
  const silent: UpstreamProcess = {
    send(line) {
      upstreamSent.push(JSON.parse(line) as Record<string, unknown>);
    },
    close() {},
    onStderr() { return () => {}; },
  };
  const queue = lineQueue();
  const run = runProxy({
    upstreamSpawn: (events) => {
      upstreamEvents = events;
      return silent;
    },
    policyPath,
    posture: "observe-only",
    input: queue.iterable,
    output: (line) => output.push(JSON.parse(line) as Record<string, unknown>),
    error: () => {},
    maxUnansweredRequests: 2,
  });
  t.after(() => queue.close());
  await pollFor(() => upstreamEvents !== null, "upstream spawn");

  const serverRequest = (id: string) => JSON.stringify({
    jsonrpc: "2.0",
    id,
    method: "roots/list",
    params: {},
  });
  upstreamEvents!.onMessage(serverRequest("srv-1"));
  await pollFor(() => output.some((m) => m.method === "roots/list"), "first server request relayed");
  const relayed = output.find((m) => m.method === "roots/list")!;
  queue.push(JSON.stringify({ jsonrpc: "2.0", id: relayed.id, result: { rootUris: [] } }));
  await pollFor(
    () => upstreamSent.some((m) => m.id === "srv-1"),
    "agent answer forwarded upstream",
  );
  // The answered row must be retired: with a cap of two, the second and third
  // server requests are both admissible only if the first row is gone.
  upstreamEvents!.onMessage(serverRequest("srv-2"));
  upstreamEvents!.onMessage(serverRequest("srv-3"));
  await pollFor(
    () => output.filter((m) => m.method === "roots/list").length === 3,
    "server requests after the answer relayed",
  );
  queue.close();
  await run;
});

test("an agent response no server request asked for never reaches the upstream", async (t) => {
  const dir = await mkdtemp(join(tmpdir(), "nomo-sec-junkresp-"));
  t.after(() => rm(dir, { recursive: true, force: true }));
  const policyPath = await policyFile(dir);

  const errors: string[] = [];
  const upstreamSent: unknown[] = [];
  const queue = lineQueue();
  const run = runProxy({
    upstreamSpawn: () => ({
      send(line) { upstreamSent.push(JSON.parse(line)); },
      close() {},
      onStderr() { return () => {}; },
    }),
    policyPath,
    posture: "observe-only",
    input: queue.iterable,
    output: () => {},
    error: (line) => errors.push(line),
  });
  t.after(() => queue.close());
  // A response with a small minted-shaped id and one with an arbitrary id:
  // neither names a server-originated request, so neither may go upstream.
  queue.push(JSON.stringify({ jsonrpc: "2.0", id: 3, result: { rootUris: [] } }));
  queue.push(JSON.stringify({ jsonrpc: "2.0", id: "srv-guess", result: {} }));
  await pollFor(
    () => errors.filter((line) => line.includes("without a live server request")).length === 2,
    "both junk responses dropped",
  );
  assert.equal(upstreamSent.length, 0, "unmapped responses never reach the upstream");
  queue.close();
  await run;
});

test("a cancellation naming no live outbound request never reaches the upstream", async (t) => {
  const dir = await mkdtemp(join(tmpdir(), "nomo-sec-junkcancel-"));
  t.after(() => rm(dir, { recursive: true, force: true }));
  const policyPath = await policyFile(dir);

  const errors: string[] = [];
  const upstreamSent: Array<{ method?: string }> = [];
  const queue = lineQueue();
  const run = runProxy({
    upstreamSpawn: () => ({
      send(line) { upstreamSent.push(JSON.parse(line) as { method?: string }); },
      close() {},
      onStderr() { return () => {}; },
    }),
    policyPath,
    posture: "observe-only",
    input: queue.iterable,
    output: () => {},
    error: (line) => errors.push(line),
  });
  t.after(() => queue.close());
  queue.push(JSON.stringify({
    jsonrpc: "2.0",
    method: "notifications/cancelled",
    params: { requestId: 7 },
  }));
  await pollFor(
    () => errors.some((line) => line.includes("without a live outbound request")),
    "unmapped cancellation dropped",
  );
  assert.equal(
    upstreamSent.filter((m) => m.method === "notifications/cancelled").length,
    0,
    "the untranslatable cancellation never reaches the upstream",
  );
  queue.close();
  await run;
});

test("a duplicate live server request id is refused before it reaches the agent", async (t) => {
  const dir = await mkdtemp(join(tmpdir(), "nomo-sec-dupe-"));
  t.after(() => rm(dir, { recursive: true, force: true }));
  const policyPath = await policyFile(dir);

  const output: Array<Record<string, unknown>> = [];
  const errors: string[] = [];
  let upstreamEvents: UpstreamEvents | null = null;
  const queue = lineQueue();
  const run = runProxy({
    upstreamSpawn: (events) => {
      upstreamEvents = events;
      return { send() {}, close() {}, onStderr() { return () => {}; } };
    },
    policyPath,
    posture: "observe-only",
    input: queue.iterable,
    output: (line) => output.push(JSON.parse(line) as Record<string, unknown>),
    error: (line) => errors.push(line),
  });
  t.after(() => queue.close());
  await pollFor(() => upstreamEvents !== null, "upstream spawn");

  const serverRequest = JSON.stringify({ jsonrpc: "2.0", id: 42, method: "roots/list", params: {} });
  upstreamEvents!.onMessage(serverRequest);
  upstreamEvents!.onMessage(serverRequest);
  await pollFor(
    () => output.some((m) => m.method === "roots/list"),
    "first server request relayed",
  );
  await pollFor(
    () => errors.some((line) => line.includes("upstream message handling failed")),
    "duplicate refused",
  );
  assert.equal(
    output.filter((m) => m.method === "roots/list").length,
    1,
    "the duplicate never reaches the agent",
  );
  queue.close();
  await run;
});

test("an unknown-outcome legacy exchange retires every row when the late response lands", async (t) => {
  const dir = await mkdtemp(join(tmpdir(), "nomo-sec-legacylife-"));
  t.after(() => rm(dir, { recursive: true, force: true }));
  const policyPath = await policyFile(dir);

  const output: Array<Record<string, unknown>> = [];
  const upstreamSent: Array<{ id?: number | string; method?: string }> = [];
  let upstreamEvents: UpstreamEvents | null = null;
  const captureDigest = `sha256:${"a".repeat(64)}`;
  const binding = {
    tool: "postgres.row.update",
    async capture(call: { tool: string; workspace?: string }, argsDigest: string) {
      return {
        schema: "void.legacy.capture.v1" as const,
        at: new Date().toISOString(),
        tool: call.tool,
        workspace: call.workspace,
        argsDigest,
        captureDigest,
        reference: { namespace: "test/postgres", digest: captureDigest, uri: "file:///snapshot" },
      };
    },
    async dispatched() {},
    async outcome(evidence: { tool: string; workspace?: string; argsDigest: string }, response: unknown) {
      const status = response === null ? "unknown" : "error" in (response as object) ? "failed" : "completed";
      return {
        schema: "void.legacy.outcome.v1" as const,
        at: new Date().toISOString(),
        status: status as "unknown" | "failed" | "completed",
        tool: evidence.tool,
        workspace: evidence.workspace,
        argsDigest: evidence.argsDigest,
        captureDigest,
      };
    },
  };
  const queue = lineQueue();
  const run = runProxy({
    keyProvider: keyProviderFromPkcs8(
      generateKeyPairSync("ed25519").privateKey.export({ format: "der", type: "pkcs8" }),
    ),
    upstreamSpawn: (events) => {
      upstreamEvents = events;
      return {
        send(line) {
          const message = JSON.parse(line) as { id?: number | string; method?: string };
          upstreamSent.push(message);
          if (message.method === "tools/call") {
            // The malformed line marks the pending legacy outcome unknown; the
            // late response then lands in a session whose rows must retire.
            events.onMessage("not json");
            events.onMessage(JSON.stringify({ jsonrpc: "2.0", id: message.id, result: { applied: true } }));
          }
        },
        close() {},
        onStderr() { return () => {}; },
      };
    },
    policyPath,
    posture: "fail-closed",
    ledgerDir: join(dir, "ledger"),
    workspace: "test",
    input: queue.iterable,
    output: (line) => output.push(JSON.parse(line) as Record<string, unknown>),
    error: () => {},
    legacyBinding: ((call: { tool: string }) => (call.tool === binding.tool ? binding : null)) as never,
    maxUnansweredRequests: 1,
  });
  t.after(() => queue.close());
  await pollFor(() => upstreamEvents !== null, "upstream spawn");

  const call = (id: number) => JSON.stringify({
    jsonrpc: "2.0",
    id,
    method: "tools/call",
    params: { name: "postgres.row.update", arguments: {} },
  });
  queue.push(call(1));
  await pollFor(() => upstreamSent.some((m) => m.method === "tools/call"), "legacy call dispatched");
  // The unknown outcome plus its late, dropped response must retire every row:
  // with a cap of one, a second call is admitted only if nothing leaks.
  queue.push(call(2));
  await pollFor(
    () => upstreamSent.filter((m) => m.method === "tools/call").length === 2,
    "second call admitted after the rows retired",
  );
  assert.equal(
    output.filter((m) => (m.error as { code?: number } | undefined)?.code === -32000).length,
    0,
    "no busy refusal: the unknown-outcome exchange left no rows behind",
  );
  queue.close();
  await run;
});
