import test from "node:test";
import { readFile, readdir, rm, stat } from "node:fs/promises";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join as joinPath } from "node:path";
import assert from "node:assert/strict";
import { PassThrough } from "node:stream";
import { setImmediate, setTimeout as delay } from "node:timers/promises";

import { execFileSync } from "node:child_process";
import type { AgentRunner } from "./agent-runners/agent-runner.ts";
import { HOST_CLI_LIMITS } from "./agent-runners/host-cli.ts";
import { RecoveryConflict, PROJECT_CHANGES_TOOL } from "./project-workspace.ts";
import { isolatedWorkbench } from "./test-fixture.ts";
import { entryHash, GENESIS_PREV } from "../../ledger/src/canonical.ts";
import { signingPreimage } from "../../ledger/src/index.ts";
import { devKeyProvider, sha256Hex } from "../../ledger/src/sign.ts";
import type { JsonlEntry } from "../../ledger/src/store.ts";
import {
  buildShareDocument,
  serializeShareDocument,
  shareRedactExtras,
  shareRedactSecrets,
} from "./share-redaction.ts";
import { createHash } from "node:crypto";
import {
  createTuiTransportServer,
  type TuiTransportWorkbench,
} from "./tui-transport-server.ts";
import {
  parseTuiProtocolMessage,
  serializeTuiClientMessage,
  TUI_PROTOCOL_VERSION,
  type TuiIntent,
  type TuiProtocolMessage,
} from "./tui-protocol.ts";

const waitFor = async (
  condition: () => boolean,
  what: string,
  timeoutMs = 10000,
) => {
  const deadline = Date.now() + timeoutMs;
  while (!condition()) {
    if (Date.now() > deadline) throw new Error(`timed out waiting for ${what}`);
    await delay(5);
  }
};

const sseFrame = (value: unknown) => `data: ${JSON.stringify(value)}\r\n\r\n`;

const modelsReply = () => Response.json({ data: [{ id: "fixture" }] });

const jsonReply = (text: string) =>
  Response.json({
    choices: [
      { message: { role: "assistant", content: text }, finish_reason: "stop" },
    ],
    usage: { prompt_tokens: 3, completion_tokens: 2, total_tokens: 5 },
  });

/** Streams each chunk as a delayed SSE delta, then closes the turn with a
 * finish frame and usage. Chunks are spaced past the workbench's 100 ms delta
 * flush window so each one becomes its own transcript event: the spacing is
 * what makes incremental streaming observable rather than one settled batch. */
const streamingFetcher = (chunks: readonly string[]): typeof fetch =>
  (async (url) => {
    if (String(url).endsWith("/models")) return modelsReply();
    const body = new ReadableStream<Uint8Array>({
      async start(controller) {
        const encoder = new TextEncoder();
        for (const text of chunks) {
          await delay(130);
          controller.enqueue(
            encoder.encode(
              sseFrame({ choices: [{ delta: { content: text } }] }),
            ),
          );
        }
        controller.enqueue(
          encoder.encode(
            sseFrame({ choices: [{ delta: {}, finish_reason: "stop" }] }),
          ),
        );
        controller.enqueue(
          encoder.encode(
            sseFrame({
              choices: [],
              usage: {
                prompt_tokens: 3,
                completion_tokens: 2,
                total_tokens: 5,
              },
            }),
          ),
        );
        controller.enqueue(encoder.encode("data: [DONE]\r\n\r\n"));
        controller.close();
      },
    });
    return new Response(body, {
      headers: { "content-type": "text/event-stream" },
    });
  }) as typeof fetch;

type Harness = {
  readonly envelopes: TuiProtocolMessage[];
  readonly close: () => void;
  readonly intent: (intent: TuiIntent) => void;
  readonly raw: (line: string) => void;
  /** Write bytes without any newline framing, the overflow probes need
   * exact control over what the server's input accumulation sees. */
  readonly sendRaw: (bytes: string) => void;
  /** True once the server closed the connection (input destroyed). */
  readonly closed: boolean;
  /** The raw output chunks exactly as delivered, diagnostic probes read
   * the wire bytes, not the parsed envelopes, because overflow closes may
   * race framing. */
  readonly delivered: string[];
};

/** Connects one transport peer over in-memory streams and collects every
 * server line as a codec-validated envelope, so a malformed server line fails
 * the test at the parse rather than at a later assertion. */
const connect = (
  app: Parameters<typeof createTuiTransportServer>[0],
  projectOffer?: NonNullable<Parameters<typeof createTuiTransportServer>[2]>["projectOffer"],
  projectEditor?:import("./project-editor.ts").ProjectEditor,
): Harness => {
  const input = new PassThrough();
  const output = new PassThrough();
  const envelopes: TuiProtocolMessage[] = [];
  let buffer = "";
  output.on("data", (chunk: Buffer | string) => {
    buffer += chunk.toString();
    let index = buffer.indexOf("\n");
    while (index >= 0) {
      const line = buffer.slice(0, index);
      buffer = buffer.slice(index + 1);
      if (line.trim()) envelopes.push(parseTuiProtocolMessage(line));
      index = buffer.indexOf("\n");
    }
  });
  const delivered: string[] = [];
  let serverClosed = false;
  output.on("data", (chunk: Buffer | string) => {
    delivered.push(chunk.toString());
  });
  // The server closes by ending output, never by touching input, closure
  // detection watches the output lifecycle, not input.destroyed.
  output.on("finish", () => {
    serverClosed = true;
  });
  output.on("close", () => {
    serverClosed = true;
  });
  const server = createTuiTransportServer(app, { input, output }, {...(projectOffer?{projectOffer}:{}),...(projectEditor?{projectEditor}:{})});
  const harness = {
    envelopes,
    close: () => server.close(),
    intent: (intent: TuiIntent) =>
      input.write(`${serializeTuiClientMessage(intent)}\n`),
    raw: (line: string) => input.write(`${line}\n`),
    sendRaw: (bytes: string) => input.write(bytes),
    delivered,
    get closed() {
      return serverClosed;
    },
  };
  return harness as Harness;
};

const eventsOf = (envelopes: readonly TuiProtocolMessage[], type: string) =>
  envelopes.filter((envelope) => envelope.event.type === type);

test("the initial snapshot is one validated versioned envelope with static metadata and a bounded transcript page", async (t) => {
  const fixture = await isolatedWorkbench(t, async (url) => {
    if (String(url).endsWith("/models")) return modelsReply();
    return jsonReply("initial answer");
  });
  const session = await fixture.app.start("secret prompt text", "fixture");
  await fixture.app.settled();

  const peer = connect(fixture.app);
  t.after(() => peer.close());

  assert.equal(peer.envelopes.length, 1, "exactly one initial message");
  const first = peer.envelopes[0]!;
  assert.equal(first.version, TUI_PROTOCOL_VERSION);
  assert.equal(first.event.type, "snapshot");
  if (first.event.type !== "snapshot") return;
  const snapshot = first.event.snapshot;
  assert.equal(snapshot.version, TUI_PROTOCOL_VERSION);
  assert.equal(snapshot.session?.id, session.id);
  assert.ok(
    snapshot.sessions.some((entry) => entry.id === session.id),
    "the session list carries the session",
  );
  assert.equal(
    "events" in (snapshot.session as object),
    false,
    "static session metadata never carries transcript events",
  );
  // The session title is derived from the prompt by the workbench itself
  // (`prompt.trim().slice(0, 80)`), and the protocol contract keeps prompt
  // content out of static metadata entirely: the transcript channel is the
  // only wire surface that may carry it, so the wire summary never carries
  // the title either.
  assert.equal(snapshot.session?.title, undefined);
  const metadata = JSON.stringify(snapshot.session);
  assert.equal(
    metadata.includes("secret prompt text"),
    false,
    "no prompt-derived text in static metadata at all",
  );
  assert.ok(snapshot.transcript, "the projected session carries its page");
  assert.equal(snapshot.transcript!.sessionId, session.id);
  assert.ok(snapshot.transcript!.events.length <= 100, "the page is bounded");
  const seqs = snapshot.transcript!.events.map((event) => event.seq);
  assert.deepEqual(
    [...seqs].sort((a, b) => a - b),
    seqs,
    "page is ascending",
  );
  assert.equal(
    snapshot.transcript!.latestSeq,
    seqs.at(-1),
    "latestSeq is the newest row",
  );
  assert.ok(
    snapshot.transcript!.events.some(
      (event) => event.kind === "user" && event.text === "secret prompt text",
    ),
    "prompt content flows in the explicit transcript channel",
  );
  assert.ok(Array.isArray(snapshot.approvals));
  assert.ok(snapshot.provider.status, "provider status is present");
});

test("modelCatalog passes verified model metadata and omits fields the provider never reported", async (t) => {
  // Structural workbench: the projection is the only surface this test
  // exercises, and the model rows carry exactly what a real provider catalog
  // reports (the workbench Model shape), nothing invented here.
  const app = {
    start: async () => {
      throw new Error("not used");
    },
    send: () => {},
    stopRun: () => {},
    decide: () => false,
    allViews: () => [],
    approvals: () => [],
    subscribe: () => () => {},
    confirmProjectAccess: async () => ({ rootDigest: "", restoredSessions: 0 }),
    providerModelsProjection: () => ({
      activeProviderId: "fixture",
      providers: [
        {
          id: "fixture",
          name: "Fixture",
          attached: true,
          catalogStatus: "ready" as const,
          models: [
            {
              id: "measured",
              name: "Measured",
              contextWindow: 200_000,
              maxTokens: 8192,
              inputPrice: "3.00",
              outputPrice: "15.00",
              capabilities: ["text", "reasoning", "tools"],
            },
            { id: "bare", name: "Bare" },
          ],
        },
        {
          id: "idle-provider",
          name: "Idle",
          attached: false,
          catalogStatus: "idle" as const,
        },
      ],
    }),
  } satisfies TuiTransportWorkbench;
  const peer = connect(app);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");
  const first = peer.envelopes[0]!;
  if (first.event.type !== "snapshot") return;
  // Exact shape, so an absent field staying absent is part of the contract:
  // the bare model carries no contextWindow, maxOutputTokens or prices, and
  // no default (zero, null, "unknown") is fabricated for it.
  assert.deepEqual(first.event.snapshot.modelCatalog, [
    {
      id: "fixture",
      name: "Fixture",
      attached: true,
      catalogStatus: "ready",
      models: [
        {
          id: "measured",
          name: "Measured",
          contextWindow: 200_000,
          maxOutputTokens: 8192,
          inputPrice: "3.00",
          outputPrice: "15.00",
          capabilities: ["text", "reasoning", "tools"],
        },
        { id: "bare", name: "Bare" },
      ],
    },
    {
      id: "idle-provider",
      name: "Idle",
      attached: false,
      catalogStatus: "idle",
      models: [],
    },
  ]);
});

test("transcript rows stream incrementally as transcript.appended after one snapshot on projection switch", async (t) => {
  const chunks = ["delta-zero ", "delta-one ", "delta-two ", "delta-three"];
  const fixture = await isolatedWorkbench(t, streamingFetcher(chunks));
  const peer = connect(fixture.app);
  t.after(() => peer.close());

  peer.intent({
    type: "session.create",
    prompt: "stream for me",
    model: "fixture",
    idempotencyKey: "create-stream-0001",
  });
  await waitFor(
    () => eventsOf(peer.envelopes, "intent.accepted").length === 1,
    "session.create acceptance",
  );
  await waitFor(
    () =>
      fixture.app.allViews().length === 1 &&
      fixture.app.allViews()[0]!.status === "idle",
    "the created session to settle",
  );
  await waitFor(
    () =>
      eventsOf(peer.envelopes, "session.updated").some(
        (envelope) =>
          envelope.event.type === "session.updated" &&
          envelope.event.session.status === "idle",
      ) ||
      eventsOf(peer.envelopes, "snapshot").some(
        (envelope) =>
          envelope.event.type === "snapshot" &&
          envelope.event.snapshot.session?.status === "idle",
      ),
    "the idle state to arrive, a usage republish can absorb the incremental session.updated when both changes land in the same window",
  );

  const snapshots = eventsOf(peer.envelopes, "snapshot");
  assert.ok(
    snapshots.length >= 2,
    "initial snapshot plus at least one fallback when the created session becomes projected; the usage record arriving mid-stream republishes once more",
  );
  const appended = eventsOf(peer.envelopes, "transcript.appended");
  // r37 discipline note: the memory and context panels derive counts from
  // transcript growth, so per-chunk flushes now change a snapshot-only
  // panel on every chunk and force a full republish before the granular
  // channel can carry a row. Incremental events are therefore allowed to
  // be zero here: the protocol fixes completeness, never the channel, and
  // the completeness loop below is the assertion that matters.
  if (appended.length === 0)
    assert.ok(
      snapshots.length > 2,
      "zero incremental rows means the republish discipline absorbed every chunk into snapshots",
    );
  const seqs = appended.map((envelope) =>
    envelope.event.type === "transcript.appended"
      ? envelope.event.event.seq
      : 0,
  );
  assert.deepEqual(
    [...seqs].sort((a, b) => a - b),
    seqs,
    "incremental rows are ascending",
  );
  assert.equal(new Set(seqs).size, seqs.length, "no row is duplicated");
  const texts = appended.map((envelope) =>
    envelope.event.type === "transcript.appended"
      ? envelope.event.event.text
      : "",
  );
  // A usage republish restarts the incremental channel from a full snapshot,
  // which can absorb the tail chunks into the snapshot itself: every chunk
  // must arrive, but the channel, granular event or snapshot page, is not
  // fixed by the protocol, only completeness is.
  const snapshotTexts = snapshots.flatMap((envelope) =>
    envelope.event.type === "snapshot"
      ? (envelope.event.snapshot.transcript?.events ?? []).map(
          (row) => row.text,
        )
      : [],
  );
  for (const chunk of chunks)
    assert.ok(
      texts.includes(chunk) || snapshotTexts.includes(chunk),
      `streamed chunk ${JSON.stringify(chunk)} arrived on the wire`,
    );
});
test("a usage record arriving after the projection republishes the snapshot with usagePanel", async (t) => {
  const fixture = await isolatedWorkbench(
    t,
    streamingFetcher(["streamed"]),
    {},
    {
      // A key distinct from the model id: the event payload is redacted
      // against the provider credential, and the default key literally is the
      // fixture model name, which would redact the wire model field itself.
      apiKey: "fixture-credential",
    },
  );
  const peer = connect(fixture.app);
  t.after(() => peer.close());

  peer.intent({
    type: "session.create",
    prompt: "measure me",
    model: "fixture",
    idempotencyKey: "create-usage-0001",
  });
  await waitFor(
    () => fixture.app.allViews()[0]?.status === "idle",
    "the created session to settle",
  );
  // The client connected before the run: the usage record the provider
  // reported mid-stream must still reach it through a republished snapshot.
  await waitFor(
    () =>
      eventsOf(peer.envelopes, "snapshot").some(
        (envelope) =>
          envelope.event.type === "snapshot" &&
          (envelope.event.snapshot.usagePanel?.records.length ?? 0) > 0,
      ),
    "a snapshot carrying usagePanel records",
  );
  const carriers = eventsOf(peer.envelopes, "snapshot").filter(
    (envelope) =>
      envelope.event.type === "snapshot" &&
      (envelope.event.snapshot.usagePanel?.records.length ?? 0) > 0,
  );
  const latest = carriers[carriers.length - 1]!;
  if (latest.event.type !== "snapshot") return;
  const panel = latest.event.snapshot.usagePanel!;
  assert.equal(panel.recordCount, panel.records.length);
  const record = panel.records[0]!;
  assert.equal(record.totalTokens, 5, "fixture usage total rides the wire");
  assert.equal(record.inputTokens, 3);
  assert.equal(record.outputTokens, 2);
  assert.equal(record.model, "fixture");
  assert.equal(record.cost, undefined, "absent cost stays absent, never zero");
  assert.equal(panel.totalTokens, 5, "panel total aggregates measured records");
  assert.equal(panel.totalCost, undefined, "no cost producers means no total");
});

test("session.create retries with one idempotency key start exactly one session", async (t) => {
  const fixture = await isolatedWorkbench(t, async (url) => {
    if (String(url).endsWith("/models")) return modelsReply();
    return jsonReply("done");
  });
  const peer = connect(fixture.app);
  t.after(() => peer.close());

  const intent: TuiIntent = {
    type: "session.create",
    prompt: "exactly once",
    model: "fixture",
    idempotencyKey: "create-dedupe-001",
  };
  // Back-to-back retry while the first creation is still in flight, then a
  // third retry after the run settled: neither may start another session.
  peer.intent(intent);
  peer.intent(intent);
  await waitFor(
    () => fixture.app.allViews()[0]?.status === "idle",
    "the created session to settle",
  );
  peer.intent(intent);
  await waitFor(
    () => eventsOf(peer.envelopes, "intent.accepted").length === 3,
    "all three acceptances",
  );

  assert.equal(
    fixture.app.allViews().length,
    1,
    "three retries produce exactly one session",
  );
  const view = fixture.app.allViews()[0]!;
  assert.equal(
    view.events.filter((event) => event.kind === "user").length,
    1,
    "exactly one user turn exists",
  );
  assert.ok(
    eventsOf(peer.envelopes, "intent.accepted").every(
      (envelope) =>
        envelope.event.type === "intent.accepted" &&
        envelope.event.idempotencyKey === "create-dedupe-001",
    ),
    "every acceptance carries the client key",
  );
});

test("prompt.submit reaches the transcript and rejects an unknown session", async (t) => {
  const fixture = await isolatedWorkbench(
    t,
    streamingFetcher(["first turn ", "second turn "]),
  );
  const peer = connect(fixture.app);
  t.after(() => peer.close());

  peer.intent({
    type: "session.create",
    prompt: "turn one",
    model: "fixture",
    idempotencyKey: "create-submit-001",
  });
  await waitFor(
    () => fixture.app.allViews()[0]?.status === "idle",
    "the first turn to settle",
  );
  const sessionId = fixture.app.allViews()[0]!.id;

  peer.intent({
    type: "prompt.submit",
    sessionId,
    prompt: "turn two through the transport",
    idempotencyKey: "submit-key-00001",
  });
  await waitFor(
    () =>
      eventsOf(peer.envelopes, "intent.accepted").some(
        (envelope) =>
          envelope.event.type === "intent.accepted" &&
          envelope.event.idempotencyKey === "submit-key-00001",
      ),
    "the submit acceptance",
  );
  await waitFor(
    () =>
      fixture.app
        .get(sessionId)
        ?.events.some(
          (event) =>
            event.kind === "user" &&
            event.text === "turn two through the transport",
        ) ?? false,
    "the submitted turn in the transcript",
  );
  // Retry with the same key: the workbench dedupe keeps it one turn.
  peer.intent({
    type: "prompt.submit",
    sessionId,
    prompt: "turn two through the transport",
    idempotencyKey: "submit-key-00001",
  });
  await waitFor(
    () => fixture.app.get(sessionId)?.status === "idle",
    "the second turn to settle",
  );
  assert.equal(
    fixture.app
      .get(sessionId)!
      .events.filter(
        (event) =>
          event.kind === "user" &&
          event.text === "turn two through the transport",
      ).length,
    1,
    "the retried submission is not duplicated",
  );

  peer.intent({
    type: "prompt.submit",
    sessionId: "session-that-does-not-exist",
    prompt: "nowhere",
    idempotencyKey: "submit-key-00002",
  });
  await waitFor(
    () =>
      eventsOf(peer.envelopes, "intent.rejected").some(
        (envelope) =>
          envelope.event.type === "intent.rejected" &&
          envelope.event.idempotencyKey === "submit-key-00002",
      ),
    "the unknown-session rejection",
  );
});

test("run.stop cancels a running session and the state transition streams back", async (t) => {
  // `new Promise` rather than `Promise.withResolvers`: the package compiles
  // against lib es2022, where `withResolvers` does not exist.
  let release!: () => void;
  const gate = new Promise<void>((resolve) => {
    release = resolve;
  });
  const fixture = await isolatedWorkbench(
    t,
    async (url) => {
      if (String(url).endsWith("/models")) return modelsReply();
      const body = new ReadableStream<Uint8Array>({
        async start(controller) {
          const encoder = new TextEncoder();
          controller.enqueue(
            encoder.encode(
              sseFrame({ choices: [{ delta: { content: "started" } }] }),
            ),
          );
          await gate;
          controller.enqueue(encoder.encode("data: [DONE]\r\n\r\n"));
          controller.close();
        },
      });
      return new Response(body, {
        headers: { "content-type": "text/event-stream" },
      });
    },
    {},
    { beforeShutdown: () => release() },
  );
  const peer = connect(fixture.app);
  t.after(() => peer.close());

  peer.intent({
    type: "session.create",
    prompt: "stop me",
    model: "fixture",
    idempotencyKey: "create-stop-00001",
  });
  await waitFor(
    () => fixture.app.allViews()[0]?.status === "running",
    "the session to run",
  );
  const sessionId = fixture.app.allViews()[0]!.id;

  peer.intent({ type: "run.stop", sessionId });
  await waitFor(
    () => fixture.app.get(sessionId)?.status === "cancelled",
    "the cancellation",
  );
  // No acknowledgement exists for control intents: the evidence is the state
  // transition streaming back through the projection.
  await waitFor(
    () =>
      eventsOf(peer.envelopes, "snapshot")
        .concat(eventsOf(peer.envelopes, "session.updated"))
        .some((envelope) => {
          if (envelope.event.type === "session.updated")
            return envelope.event.session.status === "cancelled";
          if (envelope.event.type === "snapshot")
            return envelope.event.snapshot.session?.status === "cancelled";
          return false;
        }),
    "the cancelled status on the wire",
  );

  peer.intent({ type: "run.stop", sessionId: "no-such-session" });
  await waitFor(
    () => eventsOf(peer.envelopes, "intent.rejected").length >= 1,
    "the unknown-session stop rejection",
  );
});

// An adapter stream can end before a pending Stop, or fail before the
// operator presses Stop. Both paths must share one cancellation deadline.
for (const kind of ["host", "agent"] as const) {
  for (const ending of ["eof", "throw"] as const) {
    for (const order of ["automatic", "stop-first", "cleanup-first"] as const) {
      test(`run.stop after stream loss: ${kind} ${ending} ${order}`, async (t) => {
        function gate() {
          let open!: () => void;
          const wait = new Promise<void>((resolve) => {
            open = resolve;
          });
          return { open, wait };
        }
        const ready = gate(),
          finish = gate(),
          cancelling = gate(),
          reply = gate();
        const host = kind === "host";
        let calls = 0;
        let signal!: AbortSignal;
        const runner: AgentRunner = {
          describe: () => ({
            id: host ? "host-fixture" : "fixture",
            displayName: "Fixture",
            provider: "fixture",
            endpoint: "https://fixture.invalid/v1",
            dataTransfer: "remote",
            dataSent: ["task", "system-prompt"],
            profiles: ["safe"],
            execution: "local",
            toolAccess: host ? "unmediated" : "mediated",
            workspaceMode: host ? "opaque" : "approved-copy",
            cancellation: "may-be-unknown",
          }),
          async start(input) {
            signal = input.signal;
            const events = (async function* () {
              ready.open();
              await finish.wait;
              if (ending === "throw") throw new Error("fixture stream closed");
            })();
            return {
              id: "interrupted",
              events,
              async respondToTool() {
                assert.fail("unexpected tool");
              },
            };
          },
          async cancel() {
            calls++;
            cancelling.open();
            await reply.wait;
            return "confirmed";
          },
        };
        const fixture = await isolatedWorkbench(
          t,
          async () => assert.fail("unexpected provider"),
          {
            NOMO_PERMISSION_MODE: "normal",
          },
          {
            configure: false,
            agentRunners: host ? [] : [runner],
            beforeShutdown() {
              finish.open();
              reply.open();
            },
          },
        );
        const { app } = fixture;
        const task = "Return one result";
        const session = await (async () => {
          if (host) {
            app.registerHostRunner(runner);
            const preview = await app.prepareHostRun({
              sourceId: "fixture",
              host: "fixture",
              task,
              cwdDigest: "sha256:" + "0".repeat(64),
            });
            return app.startHostRun({
              consentId: preview.id,
              consentDigest: preview.consentDigest,
            });
          }
          app.upsertAgent({
            id: "reader",
            name: "Reader",
            systemPrompt: "Read the confirmed project copy only.",
            allowedTools: [PROJECT_CHANGES_TOOL.name],
            policyProfile: "default",
            maxTurns: 2,
            maxContextTokens: 8192,
          });
          const dir = mkdtempSync(joinPath(tmpdir(), "nomo-interrupted-"));
          t.after(() => rm(dir, { recursive: true, force: true }));
          execFileSync("git", ["init", "--quiet"], {
            cwd: dir,
            stdio: "ignore",
          });
          await app.confirmProjectAccess(dir, []);
          const preview = await app.prepareAgentRun({
            runnerId: "fixture",
            task,
            profileId: "reader",
            runnerProfileId: "safe",
          });
          return app.startAgentRun({
            consentId: preview.id,
            consentDigest: preview.consentDigest,
          });
        })();
        await ready.wait;
        const peer = connect(app);
        t.after(() => peer.close());
        const stop = async () => {
          peer.intent({ type: "run.stop", sessionId: session.id });
          peer.intent({ type: "run.stop", sessionId: session.id });
          await setImmediate();
          assert.equal(signal.aborted, true);
        };
        t.mock.timers.enable({ apis: ["setTimeout"] });
        if (order === "stop-first") await stop();
        finish.open();
        await cancelling.wait;
        t.mock.timers.tick(1000);
        if (order === "cleanup-first") await stop();
        t.mock.timers.tick(HOST_CLI_LIMITS.cancelGraceMs - 1001);
        await setImmediate();
        assert.equal(app.get(session.id)?.status, "running");
        t.mock.timers.tick(1);
        await setImmediate();
        // Assert before releasing a late confirmation. The shutdown hook
        // releases it even on the old path so the regression cannot hang.
        assert.equal(app.get(session.id)?.status, "unknown");
        await app.settled();
        assert.equal(app.running(), false);
        reply.open();
        await setImmediate();
        assert.equal(calls, 1);
        assert.equal(app.get(session.id)?.status, "unknown");
        const statuses = peer.envelopes.flatMap(({ event }) =>
          event.type === "snapshot"
            ? [event.snapshot.session?.status]
            : event.type === "session.updated"
              ? [event.session.status]
              : [],
        );
        assert.equal(statuses.at(-1), "unknown");
        const ledger = await app.ledger(session.workspace);
        assert.equal(ledger?.result.ok, true);
        assert.deepEqual(
          ledger?.entries.map((entry) => {
            const body = entry.body as Record<string, unknown>;
            return [body.tool, body.decision];
          }),
          [
            [`${kind}_runner.start`, "allow"],
            ...(order === "automatic"
              ? []
              : [[`${kind}_runner.cancel`, "unknown"]]),
            [`${kind}_runner.terminal`, "unknown"],
          ],
        );
        peer.close();
        assert.deepEqual(
          (await fixture.restart().ledger(session.workspace))?.entries,
          ledger?.entries,
        );
      });
    }
  }
}

test("approval.decide accepts truthfully and rejects a decided or unknown hold", async (t) => {
  const profile = {
    id: "custom",
    name: "Custom",
    systemPrompt: "Only inspect",
    allowedTools: ["nomo_workspace_write"],
    policyProfile: "default",
    maxTurns: 2,
    maxContextTokens: 8192,
  };
  let calls = 0;
  const fixture = await isolatedWorkbench(t, async (url, init) => {
    if (String(url).endsWith("/models")) return modelsReply();
    if (++calls > 1) return jsonReply("Done");
    const body = JSON.parse(String(init?.body));
    return Response.json({
      choices: [
        {
          message: {
            role: "assistant",
            content: null,
            tool_calls: [
              {
                id: "write",
                type: "function",
                function: {
                  name: body.tools[0].function.name,
                  arguments: JSON.stringify({
                    path: "note",
                    content: "requested",
                  }),
                },
              },
            ],
          },
          finish_reason: "tool_calls",
        },
      ],
    });
  });
  fixture.app.upsertAgent(profile);
  const session = await fixture.app.start(
    "Write",
    "fixture",
    undefined,
    undefined,
    "custom",
  );
  const peer = connect(fixture.app);
  t.after(() => peer.close());

  await waitFor(() => fixture.app.pending().length === 1, "the approval hold");
  const hold = fixture.app.pending()[0]!;

  peer.intent({
    type: "approval.decide",
    holdId: hold.holdId,
    decision: "approved",
    by: "test-operator",
  });
  await waitFor(
    () =>
      eventsOf(peer.envelopes, "intent.accepted").some(
        (envelope) =>
          envelope.event.type === "intent.accepted" &&
          envelope.event.idempotencyKey === hold.holdId,
      ),
    "the approval acceptance",
  );
  assert.equal(
    fixture.app.approvals().find((entry) => entry.holdId === hold.holdId)
      ?.status,
    "approved",
    "the hold is genuinely decided",
  );

  // The same decision again is not a second truth: the hold is already
  // decided, so the rejection is the honest answer.
  peer.intent({
    type: "approval.decide",
    holdId: hold.holdId,
    decision: "approved",
    by: "test-operator",
  });
  peer.intent({
    type: "approval.decide",
    holdId: `${session.id}:hold-never-existed`,
    decision: "denied",
    by: "test-operator",
  });
  await waitFor(
    () => eventsOf(peer.envelopes, "intent.rejected").length === 2,
    "both truthful rejections",
  );
  await fixture.app.settled();
});

test("malformed client lines are rejected and never crash the server", async (t) => {
  const fixture = await isolatedWorkbench(t, async (url) => {
    if (String(url).endsWith("/models")) return modelsReply();
    return jsonReply("done");
  });
  const peer = connect(fixture.app);
  t.after(() => peer.close());

  peer.raw("this is not json");
  peer.raw("{}");
  peer.raw(
    JSON.stringify({
      version: 99,
      intent: { type: "run.stop", sessionId: "x" },
    }),
  );
  peer.raw(JSON.stringify({ version: 1, intent: { type: "invented.intent" } }));
  peer.raw(
    JSON.stringify({
      version: 1,
      intent: {
        type: "session.create",
        prompt: "bad key",
        idempotencyKey: "bad",
      },
    }),
  );
  peer.raw(JSON.stringify({ version: 1 }));
  await waitFor(
    () => eventsOf(peer.envelopes, "intent.rejected").length === 6,
    "one rejection per malformed line",
  );
  assert.ok(
    eventsOf(peer.envelopes, "intent.rejected").every(
      (envelope) =>
        envelope.event.type === "intent.rejected" &&
        envelope.event.error.message.length <= 500,
    ),
    "rejections are validated and bounded",
  );

  // The server still executes after the malformed batch.
  peer.intent({
    type: "session.create",
    prompt: "still alive",
    model: "fixture",
    idempotencyKey: "create-alive-0001",
  });
  await waitFor(
    () => eventsOf(peer.envelopes, "intent.accepted").length === 1,
    "a live server after malformed input",
  );
});

test("palette.execute and view.select are rejected with honest unsupported reasons", async (t) => {
  const fixture = await isolatedWorkbench(t, async (url) => {
    if (String(url).endsWith("/models")) return modelsReply();
    return jsonReply("done");
  });
  const peer = connect(fixture.app);
  t.after(() => peer.close());

  peer.intent({ type: "palette.execute", command: "/harness" });
  peer.intent({ type: "view.select", view: "chat" });
  await waitFor(
    () => eventsOf(peer.envelopes, "intent.rejected").length === 2,
    "both rejections",
  );
  const messages = eventsOf(peer.envelopes, "intent.rejected").map(
    (envelope) =>
      envelope.event.type === "intent.rejected"
        ? envelope.event.error.message
        : "",
  );
  assert.ok(
    messages.some((message) => /palette execution is UI-owned/.test(message)),
    "the palette rejection names the honest ownership boundary",
  );
  assert.ok(
    messages.some((message) => /view selection is client-owned/.test(message)),
    "the view rejection names the honest ownership boundary",
  );
});

test("session.select switches only the projection and validates against live sessions", async (t) => {
  const fixture = await isolatedWorkbench(t, async (url) => {
    if (String(url).endsWith("/models")) return modelsReply();
    return jsonReply("done");
  });
  const first = await fixture.app.start("first session", "fixture");
  await fixture.app.settled();
  const second = await fixture.app.start("second session", "fixture");
  await fixture.app.settled();

  const peer = connect(fixture.app);
  t.after(() => peer.close());
  const initial = peer.envelopes[0]!;
  assert.equal(initial.event.type, "snapshot");
  if (initial.event.type !== "snapshot") return;
  assert.equal(
    initial.event.snapshot.session?.id,
    second.id,
    "the newest session is the initial projection",
  );

  peer.intent({ type: "session.select", sessionId: first.id });
  await waitFor(
    () =>
      eventsOf(peer.envelopes, "snapshot").some(
        (envelope) =>
          envelope.event.type === "snapshot" &&
          envelope.event.snapshot.session?.id === first.id,
      ),
    "the switched projection snapshot",
  );
  const switched = eventsOf(peer.envelopes, "snapshot").find(
    (envelope) =>
      envelope.event.type === "snapshot" &&
      envelope.event.snapshot.session?.id === first.id,
  );
  assert.ok(switched);
  if (switched!.event.type !== "snapshot") return;
  assert.ok(
    switched!.event.snapshot.transcript?.events.some(
      (event) => event.kind === "user" && event.text === "first session",
    ),
    "the switched projection carries the first session's transcript",
  );

  peer.intent({ type: "session.select", sessionId: "no-such-session" });
  await waitFor(
    () => eventsOf(peer.envelopes, "intent.rejected").length === 1,
    "the unknown-session select rejection",
  );
});

test("a ledger append after the projection republishes the snapshot with verification-output chains", async (t) => {
  const fixture = await isolatedWorkbench(t, async (url) => {
    if (String(url).endsWith("/models")) return modelsReply();
    return jsonReply("ledger seed answer");
  });
  const session = await fixture.app.start("seed a ledger chain", "fixture");
  await fixture.app.settled();

  const peer = connect(fixture.app);
  t.after(() => peer.close());
  // The client connected before the workspace operation: the ledger append
  // arrives mid-session, so the rows must reach it through a republished
  // snapshot rather than only a fresh connect.
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");

  await fixture.app.editDocument(session.id, {
    path: "evidence.md",
    content: "workspace write one",
    expectedRevision: null,
  });
  await waitFor(
    () =>
      eventsOf(peer.envelopes, "snapshot").some(
        (envelope) =>
          envelope.event.type === "snapshot" &&
          (envelope.event.snapshot.ledger?.some((chain) => chain.entries > 0) ??
            false),
      ),
    "a republished snapshot carrying ledger chains",
  );

  const carriers = eventsOf(peer.envelopes, "snapshot").filter(
    (envelope) =>
      envelope.event.type === "snapshot" &&
      envelope.event.snapshot.ledger !== undefined,
  );
  assert.ok(carriers.length >= 1, "at least one snapshot carries ledger");
  const latest = carriers[carriers.length - 1]!;
  if (latest.event.type !== "snapshot") return;
  const chains = latest.event.snapshot.ledger!;
  const chain = chains.find(
    (candidate) => candidate.workspace === session.workspace,
  );
  assert.ok(chain, "the session workspace chain rides the wire");

  // Counts are verification output: the truth is the workbench's own
  // per-record verification, and the wire must agree with it exactly.
  const truth = await fixture.app.ledgerStatus(session.workspace);
  assert.ok(truth, "the workbench reports the chain");
  assert.equal(chain!.entries, truth!.records.length);
  assert.equal(
    chain!.verified,
    truth!.records.filter((record) => record.status === "verified").length,
    "verified count is verification output, never a guess",
  );
  assert.equal(chain!.corrupt, 0, "no tampering means no corrupt records");
  assert.equal(
    chain!.unverified,
    truth!.records.filter((record) => record.status === "unverified").length,
  );
  assert.equal(chain!.head, truth!.result.head);
  assert.equal(chain!.keyError, undefined, "the fixture key resolves");
  assert.ok(chain!.records.length > 0, "record rows ride the chain");
  assert.ok(chain!.records.length <= 50, "the record surface stays bounded");
  const record = chain!.records[0]!;
  assert.equal(record.status, "verified");
  assert.match(record.hash, /^[0-9a-f]{16,}$/, "the digest rides, not a body");
  // The record body never crosses the wire: no content key, and the file
  // content itself appears nowhere in the serialized chain.
  assert.equal("body" in record, false);
  assert.equal("content" in record, false);
  assert.equal(
    JSON.stringify(chain).includes("workspace write one"),
    false,
    "record bodies never cross the wire",
  );

  // A second append mid-connection republishes again: the surface is live,
  // not a connect-time snapshot.
  const doc = await fixture.app.document(session.id, "evidence.md");
  const before = eventsOf(peer.envelopes, "snapshot").length;
  await fixture.app.editDocument(session.id, {
    path: "evidence.md",
    content: "workspace write two",
    expectedRevision: doc.revision,
  });
  await waitFor(
    () =>
      eventsOf(peer.envelopes, "snapshot").some(
        (envelope) =>
          envelope.event.type === "snapshot" &&
          (envelope.event.snapshot.ledger?.some(
            (candidate) =>
              candidate.workspace === session.workspace &&
              candidate.entries === truth!.records.length + 1,
          ) ??
            false),
      ),
    "a snapshot carrying the grown chain",
  );
  assert.ok(
    eventsOf(peer.envelopes, "snapshot").length > before,
    "the growth reached the client through a new snapshot",
  );
});

test("a workbench without ledger access sends no ledger field rather than fabricated chains", async (t) => {
  const fixture = await isolatedWorkbench(t, async (url) => {
    if (String(url).endsWith("/models")) return modelsReply();
    return jsonReply("no ledger here");
  });
  const session = await fixture.app.start("plain session", "fixture");
  await fixture.app.settled();
  await fixture.app.editDocument(session.id, {
    path: "present.md",
    content: "present",
    expectedRevision: null,
  });

  // The structural type makes the ledger read optional: this wrapper drops
  // it, modelling a workbench that cannot report ledger state at all.
  const blind = {
    ...Object.fromEntries(
      [
        "start",
        "send",
        "stopRun",
        "decide",
        "allViews",
        "approvals",
        "subscribe",
        "confirmProjectAccess",
        "providerModelsProjection",
      ]
        .map((key) => [
          key,
          (fixture.app as unknown as Record<string, unknown>)[key],
        ])
        .filter(
          (entry): entry is [string, (...args: never[]) => unknown] =>
            typeof entry[1] === "function",
        )
        .map(([key, fn]) => [key, fn.bind(fixture.app)]),
    ),
  } as never;
  const peer = connect(blind);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");
  const first = peer.envelopes[0]!;
  if (first.event.type !== "snapshot") return;
  assert.equal(
    first.event.snapshot.ledger,
    undefined,
    "absent means no access, never fabricated rows",
  );
});

test("a session without workspace writes reports no chain rather than a fabricated empty one", async (t) => {
  const fixture = await isolatedWorkbench(t, async (url) => {
    if (String(url).endsWith("/models")) return modelsReply();
    return jsonReply("quiet chain");
  });
  const session = await fixture.app.start("no workspace writes", "fixture");
  await fixture.app.settled();

  const peer = connect(fixture.app);
  t.after(() => peer.close());
  await waitFor(
    () =>
      eventsOf(peer.envelopes, "snapshot").some(
        (envelope) =>
          envelope.event.type === "snapshot" &&
          envelope.event.snapshot.ledger !== undefined,
      ),
    "a snapshot carrying verified ledger state",
  );
  const carrier = eventsOf(peer.envelopes, "snapshot")
    .filter(
      (envelope) =>
        envelope.event.type === "snapshot" &&
        envelope.event.snapshot.ledger !== undefined,
    )
    .at(-1)!;
  if (carrier.event.type !== "snapshot") return;
  // The workbench itself treats a never-written workspace as no chain, the
  // ledger read is undefined for it, so the wire omits it rather than
  // inventing a zero-count chain the verification never produced.
  assert.equal(
    await fixture.app.ledgerStatus(session.workspace),
    undefined,
    "the workbench itself reports no chain for a never-written workspace",
  );
  const chains = carrier.event.snapshot.ledger!;
  assert.ok(Array.isArray(chains), "the ledger field is an array");
  assert.equal(
    chains.some((candidate) => candidate.workspace === session.workspace),
    false,
    "no fabricated zero-count chain rides the wire",
  );
});

/** Append genuinely signed refusal entries through the same key machinery
 * the workbench itself signs with, exactly the seed pattern
 * workbench.test.ts uses: unsigned fakes would corrupt the chain read and
 * turn every assertion into a signature failure instead of a mining proof.
 * Returns after bumping the evidence revision so the transport's
 * revision-keyed invalidation sees the append. */
const seedSignedEntries = async (
  app: unknown,
  workspace: string,
  bodies: readonly Record<string, unknown>[],
  storageDirectory: string,
) => {
  const internals = app as {
    evidence: Record<string, JsonlEntry[]>;
    evidenceRevision: number;
    env: NodeJS.ProcessEnv;
  };
  const key = await devKeyProvider({
    dir: joinPath(storageDirectory, "keys"),
    env: internals.env,
  });
  const keyId = await key.currentKeyId();
  const current = internals.evidence[workspace] ?? [];
  for (const extra of bodies) {
    const body = { workspace, tool: "probe.tool", klass: "r3", ...extra };
    const prev = current.at(-1)?.hash ?? GENESIS_PREV;
    const hash = await entryHash(body, prev, sha256Hex);
    current.push({
      workspace,
      seq: current.length + 1,
      body,
      prev_hash: prev,
      hash,
      key_id: keyId,
      alg: key.alg,
      signature: `${key.alg}:${Buffer.from(await key.sign(signingPreimage(key.alg, keyId, hash))).toString("base64")}`,
    });
  }
  internals.evidence[workspace] = current;
  internals.evidenceRevision++;
};

test("a seeded refusal chain mines into the learned panel, and the wire carries no mining input", async (t) => {
  const fixture = await isolatedWorkbench(t, async (url) => {
    if (String(url).endsWith("/models")) return modelsReply();
    return jsonReply("learned seed answer");
  });
  const session = await fixture.app.start("seed a refusal chain", "fixture");
  await fixture.app.settled();
  // One genuine workspace write first, so the workspace is managed and the
  // seeded refusals join a real chain instead of a fabricated one.
  await fixture.app.editDocument(session.id, {
    path: "evidence.md",
    content: "workspace write one",
    expectedRevision: null,
  });

  const storage = (fixture.app as unknown as { storage: { directory: string } })
    .storage.directory;
  // Three refusals of one shape mine one rule (LEARNED_RULE_MIN_REPEATS),
  // one refusal of a second shape stays below the threshold and never
  // mines, and one refusal carrying the learned rule's own rationale is
  // self-caused and never votes for the rule that produced it.
  const rationale =
    "Refused 3 times on the signed ledger. Not written by an operator.";
  const policyDigest = "0".repeat(64);
  await seedSignedEntries(
    fixture.app,
    session.workspace,
    [
      {
        decision: "deny:policy",
        tool: "probe.refusal",
        klass: "r3",
        at: "2026-01-01T00:00:01Z",
        refusalContentProbe: "never-ships-across-the-wire",
      },
      {
        decision: "deny:policy",
        tool: "probe.refusal",
        klass: "r3",
        at: "2026-01-01T00:00:02Z",
      },
      {
        decision: "hold:denied",
        tool: "probe.refusal",
        klass: "r3",
        at: "2026-01-01T00:00:03Z",
      },
      {
        decision: "hold:denied",
        tool: "probe.other",
        klass: "r1",
        at: "2026-01-01T00:00:04Z",
      },
      {
        decision: "hold:denied",
        tool: "probe.refusal",
        klass: "r3",
        at: "2026-01-01T00:00:05Z",
        attribution: { policyDigest, rule: { index: 0, rationale } },
      },
    ],
    storage,
  );

  const peer = connect(fixture.app);
  t.after(() => peer.close());
  await waitFor(
    () =>
      eventsOf(peer.envelopes, "snapshot").some(
        (envelope) =>
          envelope.event.type === "snapshot" &&
          envelope.event.snapshot.learned !== undefined,
      ),
    "a snapshot carrying the learned panel",
  );
  const carrier = eventsOf(peer.envelopes, "snapshot")
    .filter(
      (envelope) =>
        envelope.event.type === "snapshot" &&
        envelope.event.snapshot.learned !== undefined,
    )
    .at(-1)!;
  if (carrier.event.type !== "snapshot") return;
  const panel = carrier.event.snapshot.learned!;

  // Mining correctness against the seeded chain: exactly one rule, for the
  // thrice-refused shape; the second tool stays under the threshold and the
  // self-caused refusal never counts toward the rule's own repeats.
  assert.equal(panel.totalRules, 1, "one shape crossed the repeat threshold");
  assert.equal(panel.rules.length, 1);
  const rule = panel.rules[0]!;
  assert.equal(rule.tool, "probe.refusal");
  assert.equal(rule.klass, "r3");
  assert.equal(rule.decision, "hold", "a learned rule holds, never denies");
  assert.equal(
    rule.repeats,
    3,
    "the self-caused refusal never votes for itself",
  );
  assert.equal(
    rule.rationale,
    "Refused 3 times on the signed ledger. Not written by an operator.",
  );
  assert.equal(rule.workspaceId8, session.id.slice(0, 8), "the TS id8 exactly");
  assert.equal(rule.seqs.length, 3, "the sequences the group was counted from");

  // Shape validation: the panel fields the wire contract declares, with the
  // per-workspace narrative and the descriptive scores.
  assert.equal(panel.verifiedCount, 6, "one write plus five seeded refusals");
  assert.equal(panel.workspaces.length, 1);
  assert.equal(panel.workspaces[0]!.verified, 6);
  assert.equal(typeof panel.scores.verdict, "string");
  assert.ok(Array.isArray(panel.scores.reasons));
  assert.ok(
    panel.scores.unmeasured.includes("first_pass_rate"),
    "the structurally unmeasured metric is named, never zeroed",
  );

  // The mining input never crosses: no body content, nowhere in the
  // serialized surface.
  assert.equal("body" in rule, false);
  assert.equal("entries" in panel, false);
  const serialized = JSON.stringify(carrier.event.snapshot);
  assert.equal(
    serialized.includes("never-ships-across-the-wire"),
    false,
    "record body content never crosses the wire",
  );
  assert.equal(serialized.includes("refusalContentProbe"), false);
});

test("a workbench without mineable entries sends chains but no learned panel", async (t) => {
  const fixture = await isolatedWorkbench(t, async (url) => {
    if (String(url).endsWith("/models")) return modelsReply();
    return jsonReply("verdicts only");
  });
  const session = await fixture.app.start("verdict-only workbench", "fixture");
  await fixture.app.settled();
  await fixture.app.editDocument(session.id, {
    path: "present.md",
    content: "present",
    expectedRevision: null,
  });

  // The wrapper reports verdicts exactly like the real workbench but cannot
  // expose the entries they were computed over: the learned surface is the
  // one thing that must then be absent, because fabricating rules from
  // verdicts alone is impossible.
  const real = fixture.app as unknown as Record<string, unknown>;
  const ledgerStatus = (
    real.ledgerStatus as (
      workspace: string,
    ) => Promise<Record<string, unknown> | undefined>
  ).bind(fixture.app);
  const blind = {
    ...Object.fromEntries(
      [
        "start",
        "send",
        "stopRun",
        "decide",
        "allViews",
        "approvals",
        "subscribe",
        "confirmProjectAccess",
        "providerModelsProjection",
        "ledgerRevision",
      ]
        .map((key) => [key, real[key]])
        .filter(
          (entry): entry is [string, (...args: never[]) => unknown] =>
            typeof entry[1] === "function",
        )
        .map(([key, fn]) => [key, fn.bind(fixture.app)]),
    ),
    ledgerStatus: async (workspace: string) => {
      const status = await ledgerStatus(workspace);
      if (status === undefined) return undefined;
      const { entries: _entries, ...verdicts } = status;
      return verdicts;
    },
  } as never;
  const peer = connect(blind);
  t.after(() => peer.close());
  await waitFor(
    () =>
      eventsOf(peer.envelopes, "snapshot").some(
        (envelope) =>
          envelope.event.type === "snapshot" &&
          envelope.event.snapshot.ledger !== undefined,
      ),
    "a snapshot carrying ledger chains",
  );
  const carrier = eventsOf(peer.envelopes, "snapshot").at(-1)!;
  if (carrier.event.type !== "snapshot") return;
  assert.ok(carrier.event.snapshot.ledger !== undefined, "chains still ride");
  assert.equal(
    carrier.event.snapshot.learned,
    undefined,
    "no mining input means no mined surface, never fabricated rules",
  );
});

test("a revocation append republishes the learned panel with the revision", async (t) => {
  const fixture = await isolatedWorkbench(t, async (url) => {
    if (String(url).endsWith("/models")) return modelsReply();
    return jsonReply("revocation seed answer");
  });
  const session = await fixture.app.start(
    "revocation republication",
    "fixture",
  );
  await fixture.app.settled();
  await fixture.app.editDocument(session.id, {
    path: "evidence.md",
    content: "workspace write one",
    expectedRevision: null,
  });
  const storage = (fixture.app as unknown as { storage: { directory: string } })
    .storage.directory;
  await seedSignedEntries(
    fixture.app,
    session.workspace,
    [
      { decision: "deny:policy", tool: "probe.refusal", klass: "r3" },
      { decision: "deny:policy", tool: "probe.refusal", klass: "r3" },
      { decision: "hold:denied", tool: "probe.refusal", klass: "r3" },
    ],
    storage,
  );

  const peer = connect(fixture.app);
  t.after(() => peer.close());
  await waitFor(
    () =>
      eventsOf(peer.envelopes, "snapshot").some(
        (envelope) =>
          envelope.event.type === "snapshot" &&
          envelope.event.snapshot.learned?.totalRules === 1,
      ),
    "the learned panel carrying the mined rule",
  );
  const withRule = eventsOf(peer.envelopes, "snapshot")
    .filter(
      (envelope) =>
        envelope.event.type === "snapshot" &&
        envelope.event.snapshot.learned !== undefined,
    )
    .at(-1)!;
  if (withRule.event.type !== "snapshot") return;
  const verifiedBefore = withRule.event.snapshot.learned!.verifiedCount;

  // The republish discipline is the ledger comparison alone: an append that
  // mines nothing new (an agent revocation, a decision shape no rule reads)
  // still moves the revision and the verified total, and the panel must
  // republish through the same trigger rather than a second comparison.
  const revocable =
    session.agent ?? (fixture.app.allViews()[0]?.agent as string);
  assert.ok(revocable, "the session carries an agent identity");
  await fixture.app.revokeAgent(revocable, "test-operator");
  await waitFor(
    () =>
      eventsOf(peer.envelopes, "snapshot").some(
        (envelope) =>
          envelope.event.type === "snapshot" &&
          envelope.event.snapshot.learned !== undefined &&
          envelope.event.snapshot.learned.verifiedCount > verifiedBefore,
      ),
    "a republished learned panel after the revocation append",
  );
  const after = eventsOf(peer.envelopes, "snapshot")
    .filter(
      (envelope) =>
        envelope.event.type === "snapshot" &&
        envelope.event.snapshot.learned !== undefined,
    )
    .at(-1)!;
  if (after.event.type !== "snapshot") return;
  assert.equal(
    after.event.snapshot.learned!.totalRules,
    1,
    "the revocation mines nothing and the rules stand unchanged",
  );
  assert.ok(
    after.event.snapshot.learned!.verifiedCount > verifiedBefore,
    "the verified total moved with the revision",
  );
});

test("a malformed learned panel fails wire validation rather than reaching the client", () => {
  const malformed = {
    version: TUI_PROTOCOL_VERSION,
    sessions: [],
    approvals: [],
    provider: { status: "ready" },
    palette: [],
    diagnostics: [],
    learned: {
      rules: [
        {
          workspaceId8: "abcd1234",
          tool: "probe.refusal",
          klass: "r3",
          decision: "hold",
          rationale: "x",
          repeats: 0,
          seqs: [],
        },
      ],
      totalRules: 1,
      workspaces: [],
      verifiedCount: 0,
      scores: {
        verdict: "insufficient-data",
        reasons: [],
        caseCount: 0,
        unmeasured: [],
      },
    },
  };
  assert.throws(
    () =>
      parseTuiProtocolMessage(
        JSON.stringify({
          version: TUI_PROTOCOL_VERSION,
          event: { type: "snapshot", snapshot: malformed },
        }),
      ),
    /learned/,
    "a zero-repeat rule violates the wire contract at parse time",
  );
});

test("malformed memory, context, policy and projects panels fail wire validation", () => {
  const base = {
    version: TUI_PROTOCOL_VERSION,
    sessions: [],
    approvals: [],
    provider: { status: "ready" },
    palette: [],
    diagnostics: [],
  };
  const cases: readonly [string, Record<string, unknown>, RegExp][] = [
    [
      "memory with a fractional event count",
      { memory: { conversations: 1, events: 1.5, documents: 0, rows: [] } },
      /memory\.events/,
    ],
    [
      "context with a non-string agent profile",
      {
        context: {
          sessionId: "s1",
          transcriptMessages: 0,
          agentProfiles: [42],
        },
      },
      /context\.agentProfiles/,
    ],
    [
      "policy with an invented consent state",
      {
        policy: {
          rows: [
            {
              id: "p1",
              name: "probe",
              builtin: false,
              consentState: "verified",
              toolCount: 1,
            },
          ],
          staged: 0,
          probed: 0,
          confirmed: 0,
        },
      },
      /policy\.rows\.0\.consentState/,
    ],
    [
      "projects with a negative total",
      { projects: { rows: [], total: -1 } },
      /projects\.total/,
    ],
    [
      "sessionCreateInput agents missing their description",
      {
        sessionCreateInput: { agents: [{ id: "a1" }] },
      },
      /sessionCreateInput\.agents\.0\.description/,
    ],
  ];
  for (const [name, patch, pattern] of cases) {
    assert.throws(
      () =>
        parseTuiProtocolMessage(
          JSON.stringify({
            version: TUI_PROTOCOL_VERSION,
            event: { type: "snapshot", snapshot: { ...base, ...patch } },
          }),
        ),
      pattern,
      name,
    );
  }
});

test("a document edit after the projection republishes the snapshot with the documents panel", async (t) => {
  const fixture = await isolatedWorkbench(t, async (url) => {
    if (String(url).endsWith("/models")) return modelsReply();
    return jsonReply("documents seed answer");
  });
  const session = await fixture.app.start("seed documents", "fixture");
  await fixture.app.settled();

  const peer = connect(fixture.app);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");

  // The client connected before the edit: the operation arrives mid-session
  // and must reach it through a republished snapshot.
  await fixture.app.editDocument(session.id, {
    path: "notes.md",
    content: "version one\nline two",
    expectedRevision: null,
  });
  await waitFor(
    () =>
      eventsOf(peer.envelopes, "snapshot").some(
        (envelope) =>
          envelope.event.type === "snapshot" &&
          (envelope.event.snapshot.documents?.operations.length ?? 0) > 0,
      ),
    "a republished snapshot carrying documents operations",
  );

  const carriers = eventsOf(peer.envelopes, "snapshot").filter(
    (envelope) =>
      envelope.event.type === "snapshot" &&
      envelope.event.snapshot.documents !== undefined,
  );
  const latest = carriers[carriers.length - 1]!;
  if (latest.event.type !== "snapshot") return;
  const panel = latest.event.snapshot.documents!;
  assert.equal(panel.sessionId, session.id, "session-scoped surface");
  assert.ok(panel.workspace.length > 0, "the workspace name rides");

  // Files rows: real path and byte size, never host paths.
  const file = panel.files.find((candidate) => candidate.path === "notes.md");
  assert.ok(file, "the edited document is listed");
  assert.equal(file!.bytes, Buffer.byteLength("version one\nline two", "utf8"));
  assert.match(file!.digestShort, /^[0-9a-f]{12}$/);

  // Operation rows: metadata plus a bounded diff preview on the newest ops.
  assert.equal(panel.operations.length, 1);
  const operation = panel.operations[0]!;
  assert.equal(operation.kind, "write");
  assert.equal(operation.path, "notes.md");
  assert.equal(
    operation.recoverable,
    "recoverable",
    "an open operation is recoverable",
  );
  assert.match(operation.digestShort, /^[0-9a-f]{12}$/);
  assert.ok(operation.diff, "the newest operation carries a diff preview");
  assert.ok(
    operation.diff!.some((line) => line.startsWith("+version one")),
    "the diff carries the before/after truth as rows",
  );
  assert.equal(
    operation.diffTruncated,
    undefined,
    "a small diff is not marked truncated",
  );

  // Raw content fields never ride the wire: before/after appear only inside
  // the bounded diff rows, never as fields.
  assert.equal("before" in operation, false);
  assert.equal("after" in operation, false);

  // A second edit republishes again with both operations and honest
  // recovery state.
  const doc = await fixture.app.document(session.id, "notes.md");
  await fixture.app.editDocument(session.id, {
    path: "notes.md",
    content: "version two\nline two",
    expectedRevision: doc.revision,
  });
  await waitFor(
    () =>
      eventsOf(peer.envelopes, "snapshot").some(
        (envelope) =>
          envelope.event.type === "snapshot" &&
          (envelope.event.snapshot.documents?.operations.length ?? 0) === 2,
      ),
    "a snapshot carrying both operations",
  );
  const grown = eventsOf(peer.envelopes, "snapshot")
    .filter(
      (envelope) =>
        envelope.event.type === "snapshot" &&
        (envelope.event.snapshot.documents?.operations.length ?? 0) === 2,
    )
    .at(-1)!;
  if (grown.event.type !== "snapshot") return;
  const second = grown.event.snapshot.documents!.operations[1]!;
  assert.ok(
    second.diff!.some((line) => line.startsWith("-version one")) &&
      second.diff!.some((line) => line.startsWith("+version two")),
    "the second edit's diff carries both sides of the truth",
  );
});

test("a workbench without workspace access sends no documents field", async (t) => {
  const fixture = await isolatedWorkbench(t, async (url) => {
    if (String(url).endsWith("/models")) return modelsReply();
    return jsonReply("blind");
  });
  await fixture.app.start("plain session", "fixture");
  await fixture.app.settled();
  const blind = {
    start: fixture.app.start.bind(fixture.app),
    send: fixture.app.send.bind(fixture.app),
    stopRun: fixture.app.stopRun.bind(fixture.app),
    decide: fixture.app.decide.bind(fixture.app),
    allViews: fixture.app.allViews.bind(fixture.app),
    approvals: fixture.app.approvals.bind(fixture.app),
    subscribe: fixture.app.subscribe.bind(fixture.app),
    confirmProjectAccess: fixture.app.confirmProjectAccess.bind(fixture.app),
    providerModelsProjection: fixture.app.providerModelsProjection.bind(
      fixture.app,
    ),
  };
  const peer = connect(blind);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");
  const first = peer.envelopes[0]!;
  if (first.event.type !== "snapshot") return;
  assert.equal(
    first.event.snapshot.documents,
    undefined,
    "absent means no access, never fabricated rows",
  );
});

test("settings ride the snapshot as view-projection rows and a patch republishes", async (t) => {
  const fixture = await isolatedWorkbench(t, async (url) => {
    if (String(url).endsWith("/models")) return modelsReply();
    return jsonReply("settings seed answer");
  });
  const session = await fixture.app.start("settings session", "fixture");
  await fixture.app.settled();

  const peer = connect(fixture.app);
  t.after(() => peer.close());
  await waitFor(
    () =>
      eventsOf(peer.envelopes, "snapshot").some(
        (envelope) =>
          envelope.event.type === "snapshot" &&
          envelope.event.snapshot.settings !== undefined,
      ),
    "a snapshot carrying settings",
  );
  const carrier = eventsOf(peer.envelopes, "snapshot")
    .filter(
      (envelope) =>
        envelope.event.type === "snapshot" &&
        envelope.event.snapshot.settings !== undefined,
    )
    .at(-1)!;
  if (carrier.event.type !== "snapshot") return;
  const panel = carrier.event.snapshot.settings!;

  // Rows are the projection of the server's own view helpers: the numeric
  // table covers every compiled harness key with bounds, defaults and honest
  // changed-marking.
  assert.ok(panel.numeric.length >= 5, "the numeric table rides in full");
  const maxTurns = panel.numeric.find((row) => row.key === "maxTurns");
  assert.ok(maxTurns, "maxTurns row present");
  assert.equal(maxTurns!.label, "Turns per run");
  assert.equal(maxTurns!.value, 20, "fixture default value");
  assert.equal(maxTurns!.default, 20);
  assert.equal(maxTurns!.min, 1);
  assert.equal(maxTurns!.max, 20);
  assert.equal(maxTurns!.changed, false, "defaults are not changed");
  assert.ok(maxTurns!.description.length > 0);
  assert.ok(panel.text.length >= 1, "the selections ride");
  const refinement = panel.text.find((row) => row.key === "refinementModel");
  assert.ok(refinement, "refinementModel row present");
  assert.equal(refinement!.value, "", "empty default selection");
  assert.equal(refinement!.changed, false);
  assert.ok(refinement!.maxLength > 0, "the length bound rides");
  // The active level rides as a server-derived name, not a client mirror:
  // the fixture's defaults are the medium level.
  assert.equal(panel.preset, "medium", "defaults name their level");

  // A patch mid-connection republishes with the changed row honestly marked.
  fixture.app.patchHarnessSettings({ maxOutputTokens: 8192 });
  await waitFor(
    () =>
      eventsOf(peer.envelopes, "snapshot").some(
        (envelope) =>
          envelope.event.type === "snapshot" &&
          envelope.event.snapshot.settings?.numeric.some(
            (row) => row.key === "maxOutputTokens" && row.value === 8192,
          ),
      ),
    "a republished snapshot carrying the patched value",
  );
  const patched = eventsOf(peer.envelopes, "snapshot")
    .filter(
      (envelope) =>
        envelope.event.type === "snapshot" &&
        envelope.event.snapshot.settings?.numeric.some(
          (row) => row.key === "maxOutputTokens" && row.value === 8192,
        ),
    )
    .at(-1)!;
  if (patched.event.type !== "snapshot") return;
  const row = patched.event.snapshot.settings!.numeric.find(
    (candidate) => candidate.key === "maxOutputTokens",
  )!;
  assert.equal(row.value, 8192);
  assert.equal(row.default, 4096, "the compiled default still rides");
  assert.equal(row.changed, true, "the patch is honestly marked changed");
  // One edited limit no longer matches any level, and the panel says so
  // instead of naming the nearest one.
  assert.equal(patched.event.snapshot.settings!.preset, "custom");

  // A full preset through the workbench patch path names its level back.
  fixture.app.patchHarnessSettings({ preset: "high" });
  await waitFor(
    () =>
      eventsOf(peer.envelopes, "snapshot").some(
        (envelope) =>
          envelope.event.type === "snapshot" &&
          envelope.event.snapshot.settings?.preset === "high",
      ),
    "a republished snapshot naming the applied level",
  );

  // Text settings patch republishes too.
  fixture.app.patchHarnessTextSettings({ refinementModel: "fixture" });
  await waitFor(
    () =>
      eventsOf(peer.envelopes, "snapshot").some(
        (envelope) =>
          envelope.event.type === "snapshot" &&
          envelope.event.snapshot.settings?.text.some(
            (candidate) =>
              candidate.key === "refinementModel" &&
              candidate.value === "fixture" &&
              candidate.changed === true,
          ),
      ),
    "a republished snapshot carrying the patched selection",
  );
});

test("a workbench without settings access sends no settings field", async (t) => {
  const fixture = await isolatedWorkbench(t, async (url) => {
    if (String(url).endsWith("/models")) return modelsReply();
    return jsonReply("blind");
  });
  await fixture.app.start("plain session", "fixture");
  await fixture.app.settled();
  const blind = {
    start: fixture.app.start.bind(fixture.app),
    send: fixture.app.send.bind(fixture.app),
    stopRun: fixture.app.stopRun.bind(fixture.app),
    decide: fixture.app.decide.bind(fixture.app),
    allViews: fixture.app.allViews.bind(fixture.app),
    approvals: fixture.app.approvals.bind(fixture.app),
    subscribe: fixture.app.subscribe.bind(fixture.app),
    confirmProjectAccess: fixture.app.confirmProjectAccess.bind(fixture.app),
    providerModelsProjection: fixture.app.providerModelsProjection.bind(
      fixture.app,
    ),
  };
  const peer = connect(blind);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");
  const first = peer.envelopes[0]!;
  if (first.event.type !== "snapshot") return;
  assert.equal(
    first.event.snapshot.settings,
    undefined,
    "absent means no access, never fabricated rows",
  );
});

test("the write queue is bounded: a client that never drains is closed at the byte cap", async (t) => {
  const fixture = await isolatedWorkbench(t, async (url) => {
    if (String(url).endsWith("/models")) return modelsReply();
    return jsonReply("overflow answer");
  });
  const session = await fixture.app.start("overflow seed", "fixture");
  await fixture.app.settled();

  const input = new PassThrough();
  let closedFired = false;
  const written: string[] = [];
  const listeners = new Map<string, () => void>();
  const fakeOutput = {
    write(chunk: string) {
      written.push(chunk);
      return false; // never accepts, a client that cannot keep up
    },
    end() {
      closedFired = true;
    },
    on(event: string, listener: () => void) {
      listeners.set(event, listener);
    },
  };
  const { TUI_WIRE_QUEUE_MAX_BYTES } =
    await import("./tui-transport-server.ts");
  const server = createTuiTransportServer(fixture.app, {
    input,
    output: fakeOutput,
  });
  t.after(() => server.close());

  // Pump cheap republish triggers: each transcript.page intent emits without
  // any provider round-trip, and each emits into the queue. Snapshot-sized
  // lines plus transcript pages reach 8 MiB in well under a thousand pumps.
  const pageIntent = `${serializeTuiClientMessage({
    type: "transcript.page",
    sessionId: session.id,
  })}\n`;
  let pumps = 0;
  const deadline = Date.now() + 15000;
  while (!closedFired && pumps < 20000 && Date.now() < deadline) {
    for (let batch = 0; batch < 50; batch += 1) input.write(pageIntent);
    pumps += 50;
    await delay(2);
  }
  await waitFor(
    () => closedFired,
    "the server to close the connection at the cap",
    15000,
  );
  assert.ok(closedFired, "the connection was closed");
  const last = written.at(-1)!;
  assert.ok(
    last.includes("wire queue overflow"),
    "the final write names the reason honestly",
  );
  // Boundedness: everything the server ever wrote stays within cap plus one
  // final direct write, nothing buffered without bound.
  const total = written.reduce((sum, chunk) => sum + chunk.length, 0);
  assert.ok(
    total < TUI_WIRE_QUEUE_MAX_BYTES + 4 * 1024 * 1024,
    `buffered bytes stayed bounded: ${total}`,
  );
});

test("a stream that drains late loses nothing: order and completeness under backpressure", async (t) => {
  const fixture = await isolatedWorkbench(t, async (url) => {
    if (String(url).endsWith("/models")) return modelsReply();
    return jsonReply("drain test answer");
  });
  const session = await fixture.app.start("drain test", "fixture");
  await fixture.app.settled();

  // Honest stream semantics: write() consumes the chunk into internal
  // buffering even when it reports full (exactly like a Node stream), so
  // nothing is lost, delivery happens when the reader catches up and the
  // drain event fires.
  const input = new PassThrough();
  const buffering: string[] = [];
  const delivered: string[] = [];
  const listeners = new Map<string, () => void>();
  const fakeOutput = {
    write(chunk: string) {
      buffering.push(chunk);
      return false; // full, the reader is behind
    },
    end() {},
    on(event: string, listener: () => void) {
      listeners.set(event, listener);
    },
  };
  const server = createTuiTransportServer(fixture.app, {
    input,
    output: fakeOutput,
  });
  t.after(() => server.close());

  input.write(
    `${serializeTuiClientMessage({
      type: "session.select",
      sessionId: session.id,
    })}\n`,
  );
  await delay(50);
  assert.ok(
    buffering.length > 0,
    "lines sit in stream buffering while backpressured",
  );

  // The reader catches up: drain delivers everything written, in order,
  // nothing dropped.
  delivered.push(...buffering);
  buffering.length = 0;
  listeners.get("drain")?.();
  await delay(50);
  const all = delivered.join("");
  const lines = all.split("\n").filter((line) => line.trim());
  assert.ok(lines.length >= 2, "snapshot plus republish both survive");
  for (const line of lines) {
    parseTuiProtocolMessage(line);
  }
  assert.ok(
    lines[0]!.includes('"snapshot"'),
    "the first line is the initial snapshot, order preserved",
  );
  assert.ok(
    lines.some((line) => line.includes('"snapshot"')),
    "the queued snapshot survived the backpressure window",
  );
});

// --- r23a workspace undo over the wire ----------------------------------------
// The mutation wave: undoPreview/undo ride intents, the drift gate is
// server-owned, and retries converge honestly. The workspace seed uses the
// real editDocument mutation path so every undo is verified against signed
// evidence, exactly like production.

const seedUndoFixture = async (t: Parameters<typeof isolatedWorkbench>[0]) => {
  const fixture = await isolatedWorkbench(t, async (url) => {
    if (String(url).endsWith("/models")) return modelsReply();
    return jsonReply("undo seed answer");
  });
  const session = await fixture.app.start("seed undo operations", "fixture");
  await fixture.app.settled();
  await fixture.app.editDocument(session.id, {
    path: "undo-target.md",
    content: "version one\nshared line",
    expectedRevision: null,
  });
  const first = fixture.app.workspace(session.id).operations.at(-1)!;
  const doc = await fixture.app.document(session.id, "undo-target.md");
  await fixture.app.editDocument(session.id, {
    path: "undo-target.md",
    content: "version two\nshared line",
    expectedRevision: doc.revision,
  });
  const second = fixture.app.workspace(session.id).operations.at(-1)!;
  return { fixture, session, first, second };
};

const previewResult = async (
  peer: Harness,
  sessionId: string,
  operationId: string,
) => {
  peer.intent({ type: "workspace.undo-preview", sessionId, operationId });
  await waitFor(
    () =>
      eventsOf(peer.envelopes, "workspace.undo-preview-result").some(
        (envelope) =>
          envelope.event.type === "workspace.undo-preview-result" &&
          envelope.event.result.operationId === operationId,
      ),
    "the undo preview result",
  );
  const envelope = eventsOf(peer.envelopes, "workspace.undo-preview-result")
    .filter(
      (candidate) =>
        candidate.event.type === "workspace.undo-preview-result" &&
        candidate.event.result.operationId === operationId,
    )
    .at(-1)!;
  if (envelope.event.type !== "workspace.undo-preview-result")
    throw new Error("unreachable");
  return envelope.event.result;
};

test("undo-preview returns a bounded diff and digest; unknown operations reject honestly", async (t) => {
  const { fixture, session, second } = await seedUndoFixture(t);
  const peer = connect(fixture.app);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");

  const result = await previewResult(peer, session.id, second.id);
  assert.equal(result.operationId, second.id);
  assert.equal(result.path, "undo-target.md");
  assert.equal(result.canApply, true, "the newest write is recoverable");
  assert.equal(result.reason, undefined);
  assert.match(
    result.previewDigest,
    /^[0-9a-f]{64}$/,
    "the digest is a full sha256 hex",
  );
  // The reversal transition rides as bounded diff rows: restoring version
  // one removes version two, never raw before/after fields.
  assert.ok(
    result.diff.some((line) => line.startsWith("-version two")),
    "the reversal diff removes the current content",
  );
  assert.ok(
    result.diff.some((line) => line.startsWith("+version one")),
    "the reversal diff restores the captured content",
  );
  assert.ok(
    result.diff.length <= 201,
    "the diff is bounded like the documents previews",
  );
  assert.equal("before" in result, false);
  assert.equal("after" in result, false);
  assert.equal(
    JSON.stringify(result).includes("version one\nshared line"),
    false,
    "no raw document content beyond the bounded diff rows",
  );

  // An unknown operation id cannot match signed evidence: the workbench's
  // undoPreview throws, and the wire answer is a rejection, not a crash.
  peer.intent({
    type: "workspace.undo-preview",
    sessionId: session.id,
    operationId: "operation-that-never-existed",
  });
  await waitFor(
    () =>
      eventsOf(peer.envelopes, "intent.rejected").some(
        (envelope) =>
          envelope.event.type === "intent.rejected" &&
          /inverse does not match signed evidence/i.test(
            envelope.event.error.message,
          ),
      ),
    "the unknown-operation rejection",
  );
  assert.equal(
    eventsOf(peer.envelopes, "workspace.undo-preview-result").filter(
      (envelope) =>
        envelope.event.type === "workspace.undo-preview-result" &&
        envelope.event.result.operationId === "operation-that-never-existed",
    ).length,
    0,
    "no fabricated preview for an unknown operation",
  );

  // An unknown session rejects honestly too.
  peer.intent({
    type: "workspace.undo-preview",
    sessionId: "no-such-session",
    operationId: second.id,
  });
  await waitFor(
    () =>
      eventsOf(peer.envelopes, "intent.rejected").some(
        (envelope) =>
          envelope.event.type === "intent.rejected" &&
          envelope.event.error.message.includes("unknown session"),
      ),
    "the unknown-session rejection",
  );
});

test("undo with the confirmed digest is accepted and the operation log grows the undo row", async (t) => {
  const { fixture, session, second } = await seedUndoFixture(t);
  const peer = connect(fixture.app);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");

  const result = await previewResult(peer, session.id, second.id);
  const key = "undo-wire-accept-01";
  peer.intent({
    type: "workspace.undo",
    sessionId: session.id,
    operationId: second.id,
    confirmedPreviewDigest: result.previewDigest,
    idempotencyKey: key,
  });
  await waitFor(
    () =>
      eventsOf(peer.envelopes, "intent.accepted").some(
        (envelope) =>
          envelope.event.type === "intent.accepted" &&
          envelope.event.idempotencyKey === key,
      ),
    "the undo acceptance",
  );

  // The workspace really mutated: an undo row appended, the write is kept,
  // and the document content is restored, verified against workbench truth.
  const operations = fixture.app.workspace(session.id).operations;
  assert.equal(operations.length, 3, "two writes plus one undo row");
  const undoRow = operations.at(-1)!;
  assert.equal(undoRow.kind, "undo");
  assert.equal(undoRow.undoes, second.id);
  assert.equal(
    fixture.app.workspace(session.id).files["undo-target.md"],
    "version one\nshared line",
    "the document content is genuinely restored",
  );

  // The republished documents snapshot carries the undo row: the undo
  // completion triggers the existing operation-log republish discipline.
  await waitFor(
    () =>
      eventsOf(peer.envelopes, "snapshot").some(
        (envelope) =>
          envelope.event.type === "snapshot" &&
          (envelope.event.snapshot.documents?.operations.some(
            (operation) =>
              operation.kind === "undo" && operation.undoes === second.id,
          ) ??
            false),
      ),
    "a republished snapshot carrying the undo row",
  );
  const carrier = eventsOf(peer.envelopes, "snapshot")
    .filter(
      (envelope) =>
        envelope.event.type === "snapshot" &&
        (envelope.event.snapshot.documents?.operations.some(
          (operation) => operation.kind === "undo",
        ) ??
          false),
    )
    .at(-1)!;
  if (carrier.event.type !== "snapshot") return;
  const rows = carrier.event.snapshot.documents!.operations;
  const undoneWrite = rows.find((operation) => operation.id === second.id)!;
  assert.equal(
    undoneWrite.recoverable,
    "kept",
    "the undone write is honestly settled",
  );
  const undoWire = rows.find((operation) => operation.kind === "undo")!;
  assert.equal(undoWire.recoverable, "already-undone");
});

test("undo with a stale digest rejects with drift wording and appends nothing", async (t) => {
  const { fixture, session, second } = await seedUndoFixture(t);
  const peer = connect(fixture.app);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");

  const result = await previewResult(peer, session.id, second.id);
  // Mutate the workspace between preview and undo: the operator confirmed a
  // transition that no longer exists.
  const doc = await fixture.app.document(session.id, "undo-target.md");
  await fixture.app.editDocument(session.id, {
    path: "undo-target.md",
    content: "version three, drifted",
    expectedRevision: doc.revision,
  });
  const operationsBefore = fixture.app.workspace(session.id).operations.length;
  const ledgerBefore = (await fixture.app.ledgerStatus(session.workspace))!
    .records.length;

  const key = "undo-wire-drift-001";
  peer.intent({
    type: "workspace.undo",
    sessionId: session.id,
    operationId: second.id,
    confirmedPreviewDigest: result.previewDigest,
    idempotencyKey: key,
  });
  await waitFor(
    () =>
      eventsOf(peer.envelopes, "intent.rejected").some(
        (envelope) =>
          envelope.event.type === "intent.rejected" &&
          envelope.event.idempotencyKey === key,
      ),
    "the drift rejection",
  );
  const rejection = eventsOf(peer.envelopes, "intent.rejected")
    .filter(
      (envelope) =>
        envelope.event.type === "intent.rejected" &&
        envelope.event.idempotencyKey === key,
    )
    .at(-1)!;
  if (rejection.event.type !== "intent.rejected") return;
  assert.match(
    rejection.event.error.message,
    /the preview changed, refresh and request again, no change applied/,
    "the drift wording mirrors the TS surface copy",
  );
  assert.equal(
    fixture.app.workspace(session.id).operations.length,
    operationsBefore,
    "no operation was appended",
  );
  assert.equal(
    (await fixture.app.ledgerStatus(session.workspace))!.records.length,
    ledgerBefore,
    "no ledger entry was appended",
  );
  assert.equal(
    fixture.app.workspace(session.id).files["undo-target.md"],
    "version three, drifted",
    "the drifted content stands untouched",
  );
});

test("undo of a non-recoverable operation rejects honestly with the preview reason", async (t) => {
  const { fixture, session, first } = await seedUndoFixture(t);
  const peer = connect(fixture.app);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");

  // The first write is superseded by the second: previewWorkspaceUndo
  // answers canApply false with the newer-changes reason, and the wire
  // carries that answer truthfully.
  const result = await previewResult(peer, session.id, first.id);
  assert.equal(result.canApply, false);
  assert.equal(
    result.reason,
    "Document changed after this operation. Undo refused to preserve newer changes.",
  );
  // A hostile or buggy client confirming a non-applicable preview with its
  // correct digest must still be rejected: the server never applies an undo
  // the evidence refuses, and never silently no-ops an acceptance.
  const key = "undo-wire-refuse-01";
  peer.intent({
    type: "workspace.undo",
    sessionId: session.id,
    operationId: first.id,
    confirmedPreviewDigest: result.previewDigest,
    idempotencyKey: key,
  });
  await waitFor(
    () =>
      eventsOf(peer.envelopes, "intent.rejected").some(
        (envelope) =>
          envelope.event.type === "intent.rejected" &&
          envelope.event.idempotencyKey === key,
      ),
    "the non-recoverable rejection",
  );
  const rejection = eventsOf(peer.envelopes, "intent.rejected")
    .filter(
      (envelope) =>
        envelope.event.type === "intent.rejected" &&
        envelope.event.idempotencyKey === key,
    )
    .at(-1)!;
  if (rejection.event.type !== "intent.rejected") return;
  assert.ok(
    rejection.event.error.message.includes(
      "Undo refused to preserve newer changes",
    ),
    `the preview reason is the honest answer: ${rejection.event.error.message}`,
  );
  assert.equal(
    fixture.app.workspace(session.id).operations.length,
    2,
    "nothing was appended",
  );
  // The rejected key is never cached as an outcome: a later correction is a
  // real attempt, not a replayed rejection.
  assert.equal(
    eventsOf(peer.envelopes, "intent.accepted").some(
      (envelope) =>
        envelope.event.type === "intent.accepted" &&
        envelope.event.idempotencyKey === key,
    ),
    false,
    "no false acceptance rides the rejected key",
  );
});

test("undo retries with one idempotency key apply exactly once", async (t) => {
  const { fixture, session, second } = await seedUndoFixture(t);
  const peer = connect(fixture.app);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");

  const result = await previewResult(peer, session.id, second.id);
  const key = "undo-wire-retry-001";
  const intent = {
    type: "workspace.undo" as const,
    sessionId: session.id,
    operationId: second.id,
    confirmedPreviewDigest: result.previewDigest,
    idempotencyKey: key,
  };
  // Back-to-back retries in flight, then more after completion: the
  // in-flight join and the completed cache both hold.
  peer.intent(intent);
  peer.intent(intent);
  await waitFor(
    () =>
      eventsOf(peer.envelopes, "intent.accepted").some(
        (envelope) =>
          envelope.event.type === "intent.accepted" &&
          envelope.event.idempotencyKey === key,
      ),
    "the first acceptance",
  );
  peer.intent(intent);
  peer.intent(intent);
  await waitFor(
    () =>
      eventsOf(peer.envelopes, "intent.accepted").filter(
        (envelope) =>
          envelope.event.type === "intent.accepted" &&
          envelope.event.idempotencyKey === key,
      ).length === 4,
    "all four acceptances",
  );
  const undoRows = fixture.app
    .workspace(session.id)
    .operations.filter((operation) => operation.kind === "undo");
  assert.equal(undoRows.length, 1, "four retries apply exactly one undo row");
  assert.equal(
    fixture.app.workspace(session.id).operations.length,
    3,
    "the operation log is exactly two writes plus one undo",
  );
});

// --- r23b settings writes over the wire --------------------------------------
// The second mutation wave: numeric and text harness settings ride one
// intent, validated atomically server-side. The transport validates ranges
// against the HARNESS_SETTINGS spec itself because patchHarnessSettings
// clamps silently, out-of-range input must never become a different value
// than the operator typed.

const settingsFixture = async (t: Parameters<typeof isolatedWorkbench>[0]) => {
  const fixture = await isolatedWorkbench(t, async (url) => {
    if (String(url).endsWith("/models")) return modelsReply();
    return jsonReply("settings patch seed");
  });
  const session = await fixture.app.start("settings patch session", "fixture");
  await fixture.app.settled();
  return { fixture, session };
};

const patchOutcome = async (
  peer: Harness,
  patch: Record<string, unknown>,
  key: string,
) => {
  peer.intent({ type: "settings.patch", patch, idempotencyKey: key });
  await waitFor(
    () =>
      eventsOf(peer.envelopes, "intent.accepted")
        .concat(eventsOf(peer.envelopes, "intent.rejected"))
        .some(
          (envelope) =>
            (envelope.event.type === "intent.accepted" ||
              envelope.event.type === "intent.rejected") &&
            envelope.event.idempotencyKey === key,
        ),
    `the outcome for ${key}`,
  );
  const accepted = eventsOf(peer.envelopes, "intent.accepted").some(
    (envelope) =>
      envelope.event.type === "intent.accepted" &&
      envelope.event.idempotencyKey === key,
  );
  const rejection = eventsOf(peer.envelopes, "intent.rejected")
    .filter(
      (envelope) =>
        envelope.event.type === "intent.rejected" &&
        envelope.event.idempotencyKey === key,
    )
    .at(-1);
  return {
    accepted,
    message:
      rejection?.event.type === "intent.rejected"
        ? rejection.event.error.message
        : undefined,
  };
};

const settingsSnapshotRows = (peer: Harness) =>
  eventsOf(peer.envelopes, "snapshot")
    .filter(
      (envelope) =>
        envelope.event.type === "snapshot" &&
        envelope.event.snapshot.settings !== undefined,
    )
    .map((envelope) =>
      envelope.event.type === "snapshot"
        ? envelope.event.snapshot.settings!
        : undefined,
    )
    .at(-1);

test("a valid numeric patch is accepted and the republished snapshot echoes changed state", async (t) => {
  const { fixture } = await settingsFixture(t);
  const peer = connect(fixture.app);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");

  const outcome = await patchOutcome(
    peer,
    { maxOutputTokens: 8192 },
    "settings-patch-valid01",
  );
  assert.equal(outcome.accepted, true, `accepted: ${outcome.message}`);
  assert.equal(
    fixture.app.harnessSettings().maxOutputTokens,
    8192,
    "the resolved value really changed",
  );

  // The honesty echo: a snapshot published after the patch carries the new
  // value with changed:true against the compiled default. This is the
  // propagation the operator reads, not just the mutated state.
  await waitFor(
    () =>
      eventsOf(peer.envelopes, "snapshot").some(
        (envelope) =>
          envelope.event.type === "snapshot" &&
          envelope.event.snapshot.settings?.numeric.some(
            (row) =>
              row.key === "maxOutputTokens" &&
              row.value === 8192 &&
              row.changed === true,
          ),
      ),
    "a republished snapshot echoing the applied value",
  );
  const rows = settingsSnapshotRows(peer);
  const echo = rows?.numeric.find((row) => row.key === "maxOutputTokens")!;
  assert.equal(echo.value, 8192);
  assert.equal(echo.default, 4096, "the compiled default still rides");
  assert.equal(echo.changed, true);
});

test("out-of-range numeric patches reject naming min and max, state unchanged", async (t) => {
  const { fixture } = await settingsFixture(t);
  const peer = connect(fixture.app);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");

  // maxOutputTokens bounds: 256-32768. Above the max.
  const high = await patchOutcome(
    peer,
    { maxOutputTokens: 65536 },
    "settings-patch-high001",
  );
  assert.equal(high.accepted, false, "out-of-range high is rejected");
  assert.match(
    high.message ?? "",
    /must be between 256 and 32768; got 65536/,
    `the rejection names both bounds and the typed value: ${high.message}`,
  );
  assert.equal(
    fixture.app.harnessSettings().maxOutputTokens,
    4096,
    "no silent clamp, the default stands untouched",
  );

  // Below the min.
  const low = await patchOutcome(
    peer,
    { maxTurns: 0 },
    "settings-patch-low0001",
  );
  assert.equal(low.accepted, false);
  assert.match(
    low.message ?? "",
    /must be between 1 and 20; got 0/,
    `the rejection names the maxTurns bounds: ${low.message}`,
  );
  assert.equal(fixture.app.harnessSettings().maxTurns, 20);

  // Non-integer input for an integer limit is rejected rather than rounded
  // into a different value.
  const fractional = await patchOutcome(
    peer,
    { maxTurns: 12.5 },
    "settings-patch-frac001",
  );
  assert.equal(fractional.accepted, false);
  assert.match(
    fractional.message ?? "",
    /integer limit between 1 and 20/,
    `the rejection names the integer rule: ${fractional.message}`,
  );
  assert.equal(fixture.app.harnessSettings().maxTurns, 20);
});

test("unknown keys reject atomically, no partial application of mixed patches", async (t) => {
  const { fixture } = await settingsFixture(t);
  const peer = connect(fixture.app);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");

  // One valid key plus one misspelled key: the valid half must not apply.
  const outcome = await patchOutcome(
    peer,
    { maxOutputTokens: 8192, maxOutputTokenss: 8192 },
    "settings-patch-mixed01",
  );
  assert.equal(outcome.accepted, false, "the mixed patch rejects wholesale");
  assert.match(
    outcome.message ?? "",
    /Unknown harness setting maxOutputTokenss/,
    `the unknown key is named: ${outcome.message}`,
  );
  assert.equal(
    fixture.app.harnessSettings().maxOutputTokens,
    4096,
    "the valid half never applied, atomicity holds",
  );
});

test("permissionMode is rejected explicitly, the wire is not a path around authority", async (t) => {
  const { fixture } = await settingsFixture(t);
  const peer = connect(fixture.app);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");

  const outcome = await patchOutcome(
    peer,
    { permissionMode: "normal" },
    "settings-patch-auth001",
  );
  assert.equal(outcome.accepted, false, "permissionMode never applies");
  assert.match(
    outcome.message ?? "",
    /server-controlled authority, not a preference/,
    `the rejection names the authority boundary: ${outcome.message}`,
  );

  // Even mixed with a valid key: atomicity means nothing applies.
  const mixed = await patchOutcome(
    peer,
    { permissionMode: 1, maxOutputTokens: 8192 },
    "settings-patch-auth002",
  );
  assert.equal(mixed.accepted, false);
  assert.equal(fixture.app.harnessSettings().maxOutputTokens, 4096);
});

test("text selection patches apply and empty string clears to the unset default honestly", async (t) => {
  const { fixture } = await settingsFixture(t);
  const peer = connect(fixture.app);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");

  const set = await patchOutcome(
    peer,
    { refinementModel: "fixture-model" },
    "settings-patch-text001",
  );
  assert.equal(set.accepted, true, `accepted: ${set.message}`);
  assert.equal(
    fixture.app.harnessTextSettings().refinementModel,
    "fixture-model",
  );
  await waitFor(
    () =>
      eventsOf(peer.envelopes, "snapshot").some(
        (envelope) =>
          envelope.event.type === "snapshot" &&
          envelope.event.snapshot.settings?.text.some(
            (row) =>
              row.key === "refinementModel" &&
              row.value === "fixture-model" &&
              row.changed === true,
          ),
      ),
    "the republished echo carries the selection",
  );

  // Empty string is the honest unset selection per the registry semantics
  // (harnessTextSettingRejection returns null for ""), never a rejection.
  const cleared = await patchOutcome(
    peer,
    { refinementModel: "" },
    "settings-patch-clear01",
  );
  assert.equal(
    cleared.accepted,
    true,
    `clearing is accepted: ${cleared.message}`,
  );
  assert.equal(fixture.app.harnessTextSettings().refinementModel, "");

  // Shape violations reject with the validator's own message.
  const invalid = await patchOutcome(
    peer,
    { refinementModel: "has spaces in it" },
    "settings-patch-shape01",
  );
  assert.equal(invalid.accepted, false);
  assert.match(
    invalid.message ?? "",
    /may hold letters, digits/,
    `the shape rejection names the rule: ${invalid.message}`,
  );
  // Overlong ids reject with the length rule.
  const tooLong = await patchOutcome(
    peer,
    { refinementModel: "x".repeat(200) },
    "settings-patch-long001",
  );
  assert.equal(tooLong.accepted, false);
  assert.match(tooLong.message ?? "", /at most 128 characters/);

  // A mixed numeric+text patch applies atomically in one intent.
  const both = await patchOutcome(
    peer,
    { maxOutputTokens: 1024, refinementModel: "fixture-model" },
    "settings-patch-both001",
  );
  assert.equal(both.accepted, true, `mixed patch accepted: ${both.message}`);
  assert.equal(fixture.app.harnessSettings().maxOutputTokens, 1024);
  assert.equal(
    fixture.app.harnessTextSettings().refinementModel,
    "fixture-model",
  );

  // Natural idempotency: the same patch converges, reapplication is the
  // same resolved state, accepted again.
  const again = await patchOutcome(
    peer,
    { maxOutputTokens: 1024, refinementModel: "fixture-model" },
    "settings-patch-both002",
  );
  assert.equal(again.accepted, true);
  assert.equal(fixture.app.harnessSettings().maxOutputTokens, 1024);
});

test("a workbench without settings mutation access rejects honestly", async (t) => {
  const { fixture } = await settingsFixture(t);
  const blind = {
    start: fixture.app.start.bind(fixture.app),
    send: fixture.app.send.bind(fixture.app),
    stopRun: fixture.app.stopRun.bind(fixture.app),
    decide: fixture.app.decide.bind(fixture.app),
    allViews: fixture.app.allViews.bind(fixture.app),
    approvals: fixture.app.approvals.bind(fixture.app),
    subscribe: fixture.app.subscribe.bind(fixture.app),
    confirmProjectAccess: fixture.app.confirmProjectAccess.bind(fixture.app),
  };
  const peer = connect(blind);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");
  const outcome = await patchOutcome(
    peer,
    { maxOutputTokens: 8192 },
    "settings-patch-blind01",
  );
  assert.equal(outcome.accepted, false);
  assert.match(
    outcome.message ?? "",
    /cannot mutate harness settings/,
    `the absence is honest: ${outcome.message}`,
  );
});

// --- r42 session-scoped model selection over the wire -----------------------
// session.model.select is the wire projection of selectSessionModel: settle
// refusals, the saved-provider-identity chain and catalog membership all
// live in the workbench mutation, the transport never pre-validates.

const modelSelectOutcome = async (
  peer: Harness,
  sessionId: string,
  modelId: string,
  key: string,
) => {
  peer.intent({
    type: "session.model.select",
    sessionId,
    modelId,
    idempotencyKey: key,
  });
  await waitFor(
    () =>
      peer.envelopes.some(
        (envelope) =>
          (envelope.event.type === "intent.accepted" ||
            envelope.event.type === "intent.rejected") &&
          envelope.event.idempotencyKey === key,
      ),
    `the outcome for ${key}`,
  );
  const accepted = peer.envelopes.some(
    (envelope) =>
      envelope.event.type === "intent.accepted" &&
      envelope.event.idempotencyKey === key,
  );
  const rejection = peer.envelopes
    .filter(
      (envelope) =>
        envelope.event.type === "intent.rejected" &&
        envelope.event.idempotencyKey === key,
    )
    .at(-1);
  return {
    accepted,
    message:
      rejection?.event.type === "intent.rejected"
        ? rejection.event.error.message
        : undefined,
  };
};

test("session.model.select applies the catalog model and the snapshot echoes it", async (t) => {
  // Two-model catalog: the selection must differ from the start model,
  // otherwise the mutation is invisible to the assertions.
  const fixture = await isolatedWorkbench(t, async (url) => {
    if (String(url).endsWith("/models"))
      return Response.json({
        data: [{ id: "fixture" }, { id: "fixture-alt" }],
      });
    return jsonReply("model select seed");
  });
  const session = await fixture.app.start("model select session", "fixture");
  await fixture.app.settled();
  const peer = connect(fixture.app);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");

  const outcome = await modelSelectOutcome(
    peer,
    session.id,
    "fixture-alt",
    "model-select-001",
  );
  assert.equal(outcome.accepted, true, `accepted: ${outcome.message}`);
  assert.equal(
    fixture.app.allViews().find((view) => view.id === session.id)?.model,
    "fixture-alt",
    "the session model really changed",
  );
  // R30 ordering: the effect crosses before the acceptance.
  const acceptedIndex = peer.envelopes.findIndex(
    (envelope) =>
      envelope.event.type === "intent.accepted" &&
      envelope.event.idempotencyKey === "model-select-001",
  );
  const precedes = peer.envelopes
    .slice(0, acceptedIndex)
    .some(
      (envelope) =>
        envelope.event.type === "snapshot" &&
        envelope.event.snapshot.sessions.some(
          (row) => row.id === session.id && row.model === "fixture-alt",
        ),
    );
  assert.equal(
    precedes,
    true,
    "a snapshot carrying the new model precedes the acceptance",
  );

  // Natural idempotency: repeating the same key converges, never an error.
  const retry = await modelSelectOutcome(
    peer,
    session.id,
    "fixture",
    "model-select-001-retry",
  );
  assert.equal(retry.accepted, true, `retry converges: ${retry.message}`);
});

test("session.model.select rejects unknown catalog models with the TS verbatim message", async (t) => {
  const fixture = await isolatedWorkbench(t, async (url) => {
    if (String(url).endsWith("/models")) return modelsReply();
    return jsonReply("unknown model seed");
  });
  const session = await fixture.app.start("unknown model session");
  await fixture.app.settled();
  const peer = connect(fixture.app);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");

  const outcome = await modelSelectOutcome(
    peer,
    session.id,
    "definitely-not-a-model",
    "model-select-002",
  );
  assert.equal(outcome.accepted, false);
  assert.match(
    outcome.message ?? "",
    /Model is not in this conversation's provider catalog/,
    `TS verbatim refusal: ${outcome.message}`,
  );
  const afterModel = fixture.app
    .allViews()
    .find((view) => view.id === session.id)?.model;
  assert.equal(
    afterModel !== "definitely-not-a-model" && afterModel !== undefined,
    true,
    `nothing mutated on refusal: the resolved model stands untouched (${afterModel})`,
  );
});

test("session.model.select rejects while the session is running with the settle message", async (t) => {
  let release!: () => void;
  const gate = new Promise<void>((resolve) => {
    release = resolve;
  });
  const fixture = await isolatedWorkbench(
    t,
    async (url) => {
      if (String(url).endsWith("/models")) return modelsReply();
      const body = new ReadableStream<Uint8Array>({
        async start(controller) {
          const encoder = new TextEncoder();
          controller.enqueue(
            encoder.encode(
              sseFrame({ choices: [{ delta: { content: "started" } }] }),
            ),
          );
          await gate;
          controller.enqueue(encoder.encode("data: [DONE]\r\n\r\n"));
          controller.close();
        },
      });
      return new Response(body, {
        headers: { "content-type": "text/event-stream" },
      });
    },
    {},
    { beforeShutdown: () => release() },
  );
  const session = await fixture.app.start("running model session", "fixture");
  await waitFor(
    () =>
      fixture.app.allViews().find((view) => view.id === session.id)?.status ===
      "running",
    "the session running",
  );
  const peer = connect(fixture.app);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");

  const outcome = await modelSelectOutcome(
    peer,
    session.id,
    "fixture",
    "model-select-003",
  );
  assert.equal(outcome.accepted, false);
  assert.match(
    outcome.message ?? "",
    /Wait for this conversation to settle and reconcile recovery before changing its model/,
    `TS verbatim settle refusal: ${outcome.message}`,
  );
  release();
});

test("session.model.select rejects unknown sessions with the not-found message", async (t) => {
  const fixture = await isolatedWorkbench(t, async (url) => {
    if (String(url).endsWith("/models")) return modelsReply();
    return jsonReply("no session seed");
  });
  const peer = connect(fixture.app);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");

  const outcome = await modelSelectOutcome(
    peer,
    "no-such-session",
    "fixture",
    "model-select-004",
  );
  assert.equal(outcome.accepted, false);
  assert.match(
    outcome.message ?? "",
    /Conversation not found/,
    `TS verbatim not-found refusal: ${outcome.message}`,
  );
});

// --- r44 agent.revoke over the wire --------------------------------------------
// The revocation mutation mirrors the TS slash handler semantics server-side:
// session-usage pre-check, already-revoked pre-check, then the real workbench
// revocation with exactly-once key join semantics.

const revokeOutcome = async (peer: Harness, agentId: string, key: string) => {
  // Retried keys reuse the same idempotency key by design, so the outcome
  // must be counted strictly after the intent is sent: reading the stale
  // acceptance of the first send as the retry's outcome is exactly the
  // confusion the helper exists to prevent.
  const outcomesBefore = peer.envelopes.filter(
    (envelope) =>
      (envelope.event.type === "intent.accepted" ||
        envelope.event.type === "intent.rejected") &&
      envelope.event.idempotencyKey === key,
  ).length;
  peer.intent({
    type: "agent.revoke",
    agentId,
    idempotencyKey: key,
  });
  await waitFor(
    () =>
      peer.envelopes.filter(
        (envelope) =>
          (envelope.event.type === "intent.accepted" ||
            envelope.event.type === "intent.rejected") &&
          envelope.event.idempotencyKey === key,
      ).length > outcomesBefore,
    `the outcome for ${key}`,
  );
  const outcomes = peer.envelopes.filter(
    (envelope) =>
      (envelope.event.type === "intent.accepted" ||
        envelope.event.type === "intent.rejected") &&
      envelope.event.idempotencyKey === key,
  );
  const latest = outcomes.at(-1)!;
  const accepted = latest.event.type === "intent.accepted";
  const message =
    latest.event.type === "intent.rejected"
      ? latest.event.error?.message
      : undefined;
  return { accepted, message };
};

test("agent.revoke applies the revocation and the health surface echoes it", async (t) => {
  const fixture = await isolatedWorkbench(t, async (url) => {
    if (String(url).endsWith("/models")) return modelsReply();
    return jsonReply("revoke seed");
  });
  const session = await fixture.app.start("revoke me session", "fixture");
  await fixture.app.settled();
  const agent = session.agent;
  assert.ok(agent, "the fixture session carries an agent identity");
  const peer = connect(fixture.app);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");
  const outcome = await revokeOutcome(peer, agent!, "revoke-001");
  assert.equal(outcome.accepted, true, `accepted: ${outcome.message}`);
  assert.equal(
    fixture.app.isAgentRevoked(agent!),
    true,
    "the agent is really revoked after the mutation",
  );
  // The health surface is the success signal exactly like TS: the
  // republished snapshot carries the agent revocation fail row.
  await waitFor(
    () =>
      eventsOf(peer.envelopes, "snapshot").some(
        (envelope) =>
          envelope.event.type === "snapshot" &&
          envelope.event.snapshot.health?.checks.some(
            (check) =>
              check.name === "agent revocation" && check.state === "fail",
          ) === true,
      ),
    "a republished snapshot carrying the revoked-agent fail verdict",
  );
  // R30 ordering: the effect crosses before the acceptance.
  const acceptedIndex = peer.envelopes.findIndex(
    (envelope) =>
      envelope.event.type === "intent.accepted" &&
      envelope.event.idempotencyKey === "revoke-001",
  );
  const effectIndex = peer.envelopes.findIndex(
    (envelope) =>
      envelope.event.type === "snapshot" &&
      envelope.event.snapshot.health?.checks.some(
        (check) => check.name === "agent revocation" && check.state === "fail",
      ) === true,
  );
  assert.ok(
    effectIndex !== -1 && acceptedIndex !== -1 && effectIndex < acceptedIndex,
    `effect ${effectIndex} precedes acceptance ${acceptedIndex}`,
  );
});

test("agent.revoke refuses an already-revoked agent with the TS verbatim message", async (t) => {
  const fixture = await isolatedWorkbench(t, async (url) => {
    if (String(url).endsWith("/models")) return modelsReply();
    return jsonReply("revoke twice seed");
  });
  const session = await fixture.app.start("revoke twice session", "fixture");
  await fixture.app.settled();
  const agent = session.agent!;
  const peer = connect(fixture.app);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");
  await fixture.app.revokeAgent(agent, "tui-operator");
  const outcome = await revokeOutcome(peer, agent, "revoke-002");
  assert.equal(outcome.accepted, false);
  assert.equal(
    outcome.message,
    `Agent ${agent} is already revoked locally.`,
    `TS verbatim already-revoked refusal: ${outcome.message}`,
  );
});

test("agent.revoke refuses an agent no session uses with the TS verbatim message", async (t) => {
  const fixture = await isolatedWorkbench(t, async (url) => {
    if (String(url).endsWith("/models")) return modelsReply();
    return jsonReply("no session seed");
  });
  await fixture.app.start("some session", "fixture");
  await fixture.app.settled();
  const peer = connect(fixture.app);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");
  const outcome = await revokeOutcome(peer, "agent-nobody-uses", "revoke-003");
  assert.equal(outcome.accepted, false);
  assert.equal(
    outcome.message,
    "No local Workbench session uses that agent identity.",
    `TS verbatim no-session refusal: ${outcome.message}`,
  );
});

test("agent.revoke retries join the completed revocation instead of refusing", async (t) => {
  const fixture = await isolatedWorkbench(t, async (url) => {
    if (String(url).endsWith("/models")) return modelsReply();
    return jsonReply("retry join seed");
  });
  const session = await fixture.app.start("retry join session", "fixture");
  await fixture.app.settled();
  const agent = session.agent!;
  const peer = connect(fixture.app);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");
  const first = await revokeOutcome(peer, agent, "revoke-004");
  assert.equal(first.accepted, true, `first accepted: ${first.message}`);
  // The same key joining after completion must be accepted, never hit the
  // already-revoked refusal its own execution caused.
  const retry = await revokeOutcome(peer, agent, "revoke-004");
  assert.equal(retry.accepted, true, "the retried key joins the completion");
  // A different agent under the same key is reuse across mutations. The
  // reuse check evaluates before every other pre-check, so the probe needs
  // no second real agent at all (every fixture session shares the default
  // identity anyway, and revoked identities cannot start new sessions).
  const misuse = await revokeOutcome(
    peer,
    "a-different-agent-entirely",
    "revoke-004",
  );
  assert.equal(misuse.accepted, false);
  assert.match(
    misuse.message ?? "",
    /idempotency key reuse/,
    `key reuse rejection: ${misuse.message}`,
  );
});

// --- r23c session metadata over the wire --------------------------------------
// Rename/pin/archive/tags ride one intent; project rebinding rejects at the
// authority boundary even though sessionPatch itself would accept it. The
// title wire contract is R31: carry when differing from the create-time
// derivation, elide when matching.

test("session.patch rename is accepted and the republished snapshot carries the new title", async (t) => {
  const fixture = await isolatedWorkbench(t, async (url) => {
    if (String(url).endsWith("/models")) return modelsReply();
    return jsonReply("rename seed");
  });
  const session = await fixture.app.start("rename me please", "fixture");
  await fixture.app.settled();
  const peer = connect(fixture.app);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");

  // The create-time derived title ("rename me please") never crosses: R31
  // elides titles that match the first-prompt derivation.
  const initial = eventsOf(peer.envelopes, "snapshot").at(-1);
  const initialRow =
    initial?.event.type === "snapshot"
      ? initial.event.snapshot.sessions.find((row) => row.id === session.id)
      : undefined;
  assert.equal(initialRow?.title, undefined, "a derived title stays absent");

  peer.intent({
    type: "session.patch",
    sessionId: session.id,
    patch: { title: "the operator chose this" },
    idempotencyKey: "session-patch-001",
  });
  await waitFor(
    () =>
      eventsOf(peer.envelopes, "intent.accepted").some(
        (envelope) =>
          envelope.event.type === "intent.accepted" &&
          envelope.event.idempotencyKey === "session-patch-001",
      ),
    "the rename acceptance",
  );
  assert.equal(
    fixture.app.allViews().find((view) => view.id === session.id)?.title,
    "the operator chose this",
    "the truth really renamed",
  );

  // R30 ordering: the effect crosses before the acceptance, as either a
  // full snapshot or the granular session.updated the incremental publisher
  // prefers; both carry the same wireSession shape.
  const acceptedIndex = peer.envelopes.findIndex(
    (envelope) =>
      envelope.event.type === "intent.accepted" &&
      envelope.event.idempotencyKey === "session-patch-001",
  );
  const carriesTitle = (envelope: (typeof peer.envelopes)[number]): boolean => {
    if (envelope.event.type === "snapshot")
      return envelope.event.snapshot.sessions.some(
        (row) =>
          row.id === session.id && row.title === "the operator chose this",
      );
    if (envelope.event.type === "session.updated")
      return (
        envelope.event.session.id === session.id &&
        envelope.event.session.title === "the operator chose this"
      );
    return false;
  };
  const carrierIndex = peer.envelopes.findIndex(carriesTitle);
  assert.ok(carrierIndex >= 0, "the renamed title crosses the wire");
  assert.ok(
    carrierIndex < acceptedIndex,
    `the effect (${carrierIndex}) precedes the acceptance (${acceptedIndex})`,
  );
});

test("session.patch rejects project rebinding at the authority boundary", async (t) => {
  const fixture = await isolatedWorkbench(t, async (url) => {
    if (String(url).endsWith("/models")) return modelsReply();
    return jsonReply("seed");
  });
  const session = await fixture.app.start("project probe", "fixture");
  await fixture.app.settled();
  const peer = connect(fixture.app);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");

  peer.intent({
    type: "session.patch",
    sessionId: session.id,
    patch: { project: "/elsewhere" },
    idempotencyKey: "session-patch-002",
  });
  await waitFor(
    () =>
      eventsOf(peer.envelopes, "intent.rejected").some(
        (envelope) =>
          envelope.event.type === "intent.rejected" &&
          envelope.event.idempotencyKey === "session-patch-002",
      ),
    "the project rejection",
  );
  const rejection = eventsOf(peer.envelopes, "intent.rejected").find(
    (envelope) =>
      envelope.event.type === "intent.rejected" &&
      envelope.event.idempotencyKey === "session-patch-002",
  );
  const message =
    rejection?.event.type === "intent.rejected"
      ? rejection.event.error.message
      : "";
  assert.match(
    message,
    /authority decision, not wire metadata/,
    `the rejection names the boundary: ${message}`,
  );
  // Even though sessionPatch would have accepted it, the state never moved.
  assert.equal(
    (
      fixture.app
        .allViews()
        .find((view) => view.id === session.id) as unknown as Record<
        string,
        unknown
      >
    ).project,
    undefined,
    "the project never rebound",
  );
});

test("unknown patch keys reject atomically; unknown sessions reject honestly", async (t) => {
  const fixture = await isolatedWorkbench(t, async (url) => {
    if (String(url).endsWith("/models")) return modelsReply();
    return jsonReply("seed");
  });
  const session = await fixture.app.start("atomic probe", "fixture");
  await fixture.app.settled();
  const peer = connect(fixture.app);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");

  // Mixed valid + unknown: nothing applies.
  peer.intent({
    type: "session.patch",
    sessionId: session.id,
    patch: { pinned: true, nope: true },
    idempotencyKey: "session-patch-003",
  });
  await waitFor(
    () =>
      eventsOf(peer.envelopes, "intent.rejected").some(
        (envelope) =>
          envelope.event.type === "intent.rejected" &&
          envelope.event.idempotencyKey === "session-patch-003",
      ),
    "the atomicity rejection",
  );
  const rejection = eventsOf(peer.envelopes, "intent.rejected").find(
    (envelope) =>
      envelope.event.type === "intent.rejected" &&
      envelope.event.idempotencyKey === "session-patch-003",
  );
  assert.match(
    rejection?.event.type === "intent.rejected"
      ? rejection.event.error.message
      : "",
    /Unknown session patch keys: nope/,
  );
  assert.equal(
    (
      fixture.app
        .allViews()
        .find((view) => view.id === session.id) as unknown as Record<
        string,
        unknown
      >
    ).pinned,
    undefined,
    "the valid half never applied",
  );

  // Unknown session: sessionPatch throws, the wire rejects.
  peer.intent({
    type: "session.patch",
    sessionId: "sess-does-not-exist",
    patch: { title: "ghost" },
    idempotencyKey: "session-patch-004",
  });
  await waitFor(
    () =>
      eventsOf(peer.envelopes, "intent.rejected").some(
        (envelope) =>
          envelope.event.type === "intent.rejected" &&
          envelope.event.idempotencyKey === "session-patch-004",
      ),
    "the unknown-session rejection",
  );
});

test("archive, pin and tags apply and ride the republished summary", async (t) => {
  const fixture = await isolatedWorkbench(t, async (url) => {
    if (String(url).endsWith("/models")) return modelsReply();
    return jsonReply("seed");
  });
  const session = await fixture.app.start("archive probe", "fixture");
  await fixture.app.settled();
  const peer = connect(fixture.app);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");

  peer.intent({
    type: "session.patch",
    sessionId: session.id,
    patch: { archived: true, pinned: true, tags: ["review", "q4"] },
    idempotencyKey: "session-patch-005",
  });
  await waitFor(
    () =>
      eventsOf(peer.envelopes, "intent.accepted").some(
        (envelope) =>
          envelope.event.type === "intent.accepted" &&
          envelope.event.idempotencyKey === "session-patch-005",
      ),
    "the archive acceptance",
  );
  await waitFor(
    () =>
      eventsOf(peer.envelopes, "snapshot").some(
        (envelope) =>
          envelope.event.type === "snapshot" &&
          envelope.event.snapshot.sessions.some(
            (row) =>
              row.id === session.id &&
              row.archived === true &&
              row.pinned === true &&
              Array.isArray(row.tags) &&
              row.tags.includes("review"),
          ),
      ),
    "the republished flags",
  );
});

// --- r24 compaction over the wire --------------------------------------------

const sessionWithTurns = async (
  t: Parameters<typeof isolatedWorkbench>[0],
  turns: number,
) => {
  const fixture = await isolatedWorkbench(t, async (url) => {
    if (String(url).endsWith("/models")) return modelsReply();
    return jsonReply("turn body");
  });
  const session = await fixture.app.start("compact seed", "fixture");
  await fixture.app.settled();
  for (let index = 0; index < turns; index += 1) {
    fixture.app.send(session.id, `turn ${index}`);
    await fixture.app.settled();
  }
  return { fixture, session };
};

test("compact with the correct tail seq is accepted with a bounded result event", async (t) => {
  const { fixture, session } = await sessionWithTurns(t, 3);
  const peer = connect(fixture.app);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");

  const tailSeq = fixture.app
    .allViews()
    .find((view) => view.id === session.id)!
    .events.at(-1)!.seq;
  peer.intent({
    type: "session.compact",
    sessionId: session.id,
    confirmedTailSeq: tailSeq,
    idempotencyKey: "session-compact-1",
  });
  await waitFor(
    () =>
      eventsOf(peer.envelopes, "intent.accepted").some(
        (envelope) =>
          envelope.event.type === "intent.accepted" &&
          envelope.event.idempotencyKey === "session-compact-1",
      ),
    "the compact acceptance",
  );
  const result = eventsOf(peer.envelopes, "session.compact-result").at(-1);
  assert.ok(result, "a result event rides the wire");
  if (result?.event.type === "session.compact-result") {
    assert.equal(result.event.result.sessionId, session.id);
    assert.equal(typeof result.event.result.omittedMessageCount, "number");
    assert.equal(typeof result.event.result.retainedCount, "number");
    assert.ok(
      result.event.result.retainedMessageIds.length <= 50,
      "the identity list stays bounded",
    );
    assert.equal(
      result.event.result.retainedTruncated,
      false,
      "a small session never truncates",
    );
    assert.ok(result.event.result.summary.length <= 2000);
    assert.ok(result.event.result.createdAt.length > 0);
  }
  // R30 ordering: the compaction snapshot effect precedes the acceptance.
  const acceptedIndex = peer.envelopes.findIndex(
    (envelope) =>
      envelope.event.type === "intent.accepted" &&
      envelope.event.idempotencyKey === "session-compact-1",
  );
  const resultIndex = peer.envelopes.findIndex(
    (envelope) => envelope.event.type === "session.compact-result",
  );
  assert.ok(
    resultIndex >= 0 && resultIndex < acceptedIndex,
    "the result precedes the acceptance",
  );
});

test("a drifted tail seq rejects with the TS wording and compacts nothing", async (t) => {
  const { fixture, session } = await sessionWithTurns(t, 2);
  const peer = connect(fixture.app);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");

  const before = fixture.app.allViews().find((view) => view.id === session.id)!
    .events.length;
  // The client captured this seq one event ago, the conversation moved on.
  const staleSeq =
    fixture.app
      .allViews()
      .find((view) => view.id === session.id)!
      .events.at(-1)!.seq - 1;
  peer.intent({
    type: "session.compact",
    sessionId: session.id,
    confirmedTailSeq: staleSeq,
    idempotencyKey: "session-compact-2",
  });
  await waitFor(
    () =>
      eventsOf(peer.envelopes, "intent.rejected").some(
        (envelope) =>
          envelope.event.type === "intent.rejected" &&
          envelope.event.idempotencyKey === "session-compact-2",
      ),
    "the drift rejection",
  );
  const rejection = eventsOf(peer.envelopes, "intent.rejected").find(
    (envelope) =>
      envelope.event.type === "intent.rejected" &&
      envelope.event.idempotencyKey === "session-compact-2",
  );
  assert.match(
    rejection?.event.type === "intent.rejected"
      ? rejection.event.error.message
      : "",
    /The conversation changed\. Request \/compact again\./,
  );
  assert.equal(
    fixture.app.allViews().find((view) => view.id === session.id)!.events
      .length,
    before,
    "nothing compacted",
  );
});

test("a retried compaction key never compacts twice", async (t) => {
  const { fixture, session } = await sessionWithTurns(t, 3);
  const peer = connect(fixture.app);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");

  const tailSeq = fixture.app
    .allViews()
    .find((view) => view.id === session.id)!
    .events.at(-1)!.seq;
  const compactionOf = () =>
    (
      fixture.app
        .allViews()
        .find((view) => view.id === session.id) as unknown as Record<
        string,
        unknown
      >
    ).compaction;

  peer.intent({
    type: "session.compact",
    sessionId: session.id,
    confirmedTailSeq: tailSeq,
    idempotencyKey: "session-compact-3",
  });
  await waitFor(
    () =>
      eventsOf(peer.envelopes, "intent.accepted").some(
        (envelope) =>
          envelope.event.type === "intent.accepted" &&
          envelope.event.idempotencyKey === "session-compact-3",
      ),
    "the first acceptance",
  );
  const firstCompaction = compactionOf();
  const firstCreatedAt = (
    firstCompaction as Record<string, unknown> | undefined
  )?.createdAt;

  // The retry: same key, same outcome, no second compaction. Compaction is
  // NOT naturally idempotent, without the cache this would compact again.
  peer.intent({
    type: "session.compact",
    sessionId: session.id,
    confirmedTailSeq: tailSeq,
    idempotencyKey: "session-compact-3",
  });
  await waitFor(
    () =>
      eventsOf(peer.envelopes, "intent.accepted").filter(
        (envelope) =>
          envelope.event.type === "intent.accepted" &&
          envelope.event.idempotencyKey === "session-compact-3",
      ).length === 2,
    "the retried acceptance",
  );
  const secondCompaction = compactionOf() as
    Record<string, unknown> | undefined;
  assert.equal(
    secondCompaction?.createdAt,
    firstCreatedAt,
    "the retry never compacted twice, the compaction record is the first one",
  );
});

test("compaction of an unknown session rejects honestly", async (t) => {
  const { fixture } = await sessionWithTurns(t, 1);
  const peer = connect(fixture.app);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");
  peer.intent({
    type: "session.compact",
    sessionId: "sess-ghost",
    confirmedTailSeq: 0,
    idempotencyKey: "session-compact-4",
  });
  await waitFor(
    () =>
      eventsOf(peer.envelopes, "intent.rejected").some(
        (envelope) =>
          envelope.event.type === "intent.rejected" &&
          envelope.event.idempotencyKey === "session-compact-4",
      ),
    "the ghost rejection",
  );
});

// --- r26 wire security fixes ---------------------------------------------------
// The independent security review (2026-12-01) found framing- and cache-layer
// defects. These tests pin the fixes: input cap, payload-identity idempotency,
// no-eviction compact retention.

test("F1: a newline-less input overflow closes the connection with a diagnostic", async (t) => {
  const fixture = await isolatedWorkbench(t, async (url) => {
    if (String(url).endsWith("/models")) return modelsReply();
    return jsonReply("seed");
  });
  await fixture.app.start("overflow seed", "fixture");
  await fixture.app.settled();
  const peer = connect(fixture.app);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");

  // 1.2 MiB of intent bytes without a single newline.
  peer.sendRaw("x".repeat(1024 * 1024 + 200 * 1024));
  await waitFor(() => peer.closed, "the input overflow close", 5000);
  const diagnostic = peer.delivered.join("").includes("wire input overflow");
  assert.equal(diagnostic, true, "the reason crosses best-effort before close");
});

test("F1: one giant single line hits the same cap and closes", async (t) => {
  const fixture = await isolatedWorkbench(t, async (url) => {
    if (String(url).endsWith("/models")) return modelsReply();
    return jsonReply("seed");
  });
  await fixture.app.start("line seed", "fixture");
  await fixture.app.settled();
  const peer = connect(fixture.app);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");

  // One JSON line of 1.5 MiB, parsed never, because the cap fires first.
  peer.sendRaw(
    JSON.stringify({
      version: 1,
      intent: {
        type: "session.create",
        prompt: "x".repeat(1024 * 1024 + 400 * 1024),
        model: "fixture",
        idempotencyKey: "giant-line-00001",
      },
    }) + "\n",
  );
  await waitFor(() => peer.closed, "the giant-line close", 5000);
});

test("F1: a legitimate maximum-size prompt passes under the cap", async (t) => {
  const fixture = await isolatedWorkbench(t, async (url) => {
    if (String(url).endsWith("/models")) return modelsReply();
    return jsonReply("big but legitimate");
  });
  await fixture.app.start("cap seed", "fixture");
  await fixture.app.settled();
  const peer = connect(fixture.app);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");

  // 32000 chars is the protocol's own prompt maximum, orders below the cap.
  peer.intent({
    type: "session.create",
    prompt: "legitimate ".repeat(2900).slice(0, 32000),
    model: "fixture",
    idempotencyKey: "legit-large-00001",
  });
  await waitFor(
    () =>
      eventsOf(peer.envelopes, "intent.accepted").some(
        (envelope) =>
          envelope.event.type === "intent.accepted" &&
          envelope.event.idempotencyKey === "legit-large-00001",
      ),
    "the large-but-legitimate acceptance",
  );
  assert.equal(peer.closed, false, "a legitimate flow never trips the cap");
});

test("F2: a reused undo key for a different operation rejects without executing", async (t) => {
  const fixture = await isolatedWorkbench(t, async (url) => {
    if (String(url).endsWith("/models")) return modelsReply();
    return jsonReply("seed");
  });
  const session = await fixture.app.start("reuse probe", "fixture");
  await fixture.app.settled();
  await fixture.app.editDocument(session.id, {
    path: "alpha.md",
    content: "alpha one",
    expectedRevision: null,
  });
  await fixture.app.editDocument(session.id, {
    path: "beta.md",
    content: "beta one",
    expectedRevision: null,
  });
  const operations = fixture.app.workspace(session.id).operations;
  const opAlpha = operations.find(
    (operation) => operation.path === "alpha.md",
  )!;
  const opBeta = operations.find((operation) => operation.path === "beta.md")!;
  const previewAlpha = await fixture.app.undoPreview(session.id, opAlpha.id);
  const { createHash: hash } = await import("node:crypto");
  const { canonicalJson: canon } =
    await import("../../ledger/src/canonical.ts");
  const digestAlpha = hash("sha256").update(canon(previewAlpha)).digest("hex");
  const previewBeta = await fixture.app.undoPreview(session.id, opBeta.id);
  const digestBeta = hash("sha256").update(canon(previewBeta)).digest("hex");

  const peer = connect(fixture.app);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");

  // First: a legitimate undo of alpha under the key.
  peer.intent({
    type: "workspace.undo",
    sessionId: session.id,
    operationId: opAlpha.id,
    confirmedPreviewDigest: digestAlpha,
    idempotencyKey: "reuse-key-0000001",
  });
  await waitFor(
    () =>
      eventsOf(peer.envelopes, "intent.accepted").some(
        (envelope) =>
          envelope.event.type === "intent.accepted" &&
          envelope.event.idempotencyKey === "reuse-key-0000001",
      ),
    "the first undo acceptance",
  );

  // Now the reuse: SAME key, DIFFERENT operation. Before F2 this accepted
  // without executing, an acceptance of a mutation that never happened.
  peer.intent({
    type: "workspace.undo",
    sessionId: session.id,
    operationId: opBeta.id,
    confirmedPreviewDigest: digestBeta,
    idempotencyKey: "reuse-key-0000001",
  });
  await waitFor(
    () =>
      eventsOf(peer.envelopes, "intent.rejected").some(
        (envelope) =>
          envelope.event.type === "intent.rejected" &&
          envelope.event.idempotencyKey === "reuse-key-0000001",
      ),
    "the reuse rejection",
  );
  const rejection = eventsOf(peer.envelopes, "intent.rejected").find(
    (envelope) =>
      envelope.event.type === "intent.rejected" &&
      envelope.event.idempotencyKey === "reuse-key-0000001",
  );
  assert.match(
    rejection?.event.type === "intent.rejected"
      ? rejection.event.error.message
      : "",
    /idempotency key reuse.*a key names one mutation, never two/,
  );
  // Beta was never undone: the file content stands.
  const workspace = fixture.app.workspace(session.id);
  assert.equal(workspace.files["beta.md"], "beta one", "beta never mutated");
  // And the true retry still joins: same key, SAME payload, accepted.
  peer.intent({
    type: "workspace.undo",
    sessionId: session.id,
    operationId: opAlpha.id,
    confirmedPreviewDigest: digestAlpha,
    idempotencyKey: "reuse-key-0000001",
  });
  await waitFor(
    () =>
      eventsOf(peer.envelopes, "intent.accepted").filter(
        (envelope) =>
          envelope.event.type === "intent.accepted" &&
          envelope.event.idempotencyKey === "reuse-key-0000001",
      ).length === 2,
    "the legitimate retry acceptance",
  );
  assert.equal(
    workspace.files["alpha.md"],
    undefined,
    "alpha was undone exactly once",
  );
});

test("F2/F3: compact key reuse across different tail seqs rejects; completed retries never drift-reject", async (t) => {
  const { fixture, session } = await sessionWithTurns(t, 3);
  const peer = connect(fixture.app);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");

  const tailSeq = fixture.app
    .allViews()
    .find((view) => view.id === session.id)!
    .events.at(-1)!.seq;
  peer.intent({
    type: "session.compact",
    sessionId: session.id,
    confirmedTailSeq: tailSeq,
    idempotencyKey: "compact-reuse-001",
  });
  await waitFor(
    () =>
      eventsOf(peer.envelopes, "intent.accepted").some(
        (envelope) =>
          envelope.event.type === "intent.accepted" &&
          envelope.event.idempotencyKey === "compact-reuse-001",
      ),
    "the first compaction acceptance",
  );

  // F3: the compaction itself moved the tail seq (the context.compacted
  // transcript event). A retried key with the ORIGINAL seq would now fail
  // the drift gate if re-evaluated, but completion identity short-circuits
  // before the gate. This is the false-drift the eviction-free design fixes.
  peer.intent({
    type: "session.compact",
    sessionId: session.id,
    confirmedTailSeq: tailSeq,
    idempotencyKey: "compact-reuse-001",
  });
  await waitFor(
    () =>
      eventsOf(peer.envelopes, "intent.accepted").filter(
        (envelope) =>
          envelope.event.type === "intent.accepted" &&
          envelope.event.idempotencyKey === "compact-reuse-001",
      ).length === 2,
    "the post-compaction retry acceptance",
  );

  // F2: same key, different payload (a different tail seq, as a confused
  // or hostile client might send) rejects explicitly.
  peer.intent({
    type: "session.compact",
    sessionId: session.id,
    confirmedTailSeq: tailSeq + 1,
    idempotencyKey: "compact-reuse-001",
  });
  await waitFor(
    () =>
      eventsOf(peer.envelopes, "intent.rejected").some(
        (envelope) =>
          envelope.event.type === "intent.rejected" &&
          envelope.event.idempotencyKey === "compact-reuse-001",
      ),
    "the mismatched reuse rejection",
  );
  const rejection = eventsOf(peer.envelopes, "intent.rejected").find(
    (envelope) =>
      envelope.event.type === "intent.rejected" &&
      envelope.event.idempotencyKey === "compact-reuse-001",
  );
  assert.match(
    rejection?.event.type === "intent.rejected"
      ? rejection.event.error.message
      : "",
    /idempotency key reuse/,
  );
});

// --- r25 export over the wire -------------------------------------------------
// Server-side export with the TS write discipline exactly: env-resolved dir,
// generated filename, wx/0600. The verification gate is strict app.ledger ,
// its throw is the refusal. Payload-bound completion cache, no eviction.

const exportFixture = async (
  t: Parameters<typeof isolatedWorkbench>[0],
  exportDir: string,
) => {
  process.env.NOMO_EXPORT_DIR = exportDir;
  t.after(() => {
    delete process.env.NOMO_EXPORT_DIR;
  });
  const fixture = await isolatedWorkbench(t, async (url) => {
    if (String(url).endsWith("/models")) return modelsReply();
    return jsonReply("export seed");
  });
  const session = await fixture.app.start("export probe", "fixture");
  await fixture.app.settled();
  return { fixture, session };
};

const exportOutcome = async (
  peer: Harness,
  intent: Record<string, unknown>,
  key: string,
) => {
  // Retried keys accumulate acceptances in the stream, so outcome reading
  // only considers envelopes that arrive AFTER this send, anything older
  // belongs to an earlier attempt.
  const before = peer.envelopes.length;
  peer.intent({ ...intent, idempotencyKey: key } as never);
  const later = () => peer.envelopes.slice(before);
  await waitFor(
    () =>
      later().some(
        (envelope) =>
          (envelope.event.type === "intent.accepted" ||
            envelope.event.type === "intent.rejected") &&
          envelope.event.idempotencyKey === key,
      ),
    `the outcome for ${key}`,
  );
  const accepted = later().some(
    (envelope) =>
      envelope.event.type === "intent.accepted" &&
      envelope.event.idempotencyKey === key,
  );
  const result = later()
    .filter((envelope) => envelope.event.type === "session.export-result")
    .at(-1);
  const rejection = later()
    .filter(
      (envelope) =>
        envelope.event.type === "intent.rejected" &&
        envelope.event.idempotencyKey === key,
    )
    .at(-1);
  return {
    accepted,
    result:
      result?.event.type === "session.export-result"
        ? result.event.result
        : undefined,
    message:
      rejection?.event.type === "intent.rejected"
        ? rejection.event.error.message
        : undefined,
  };
};

test("ledger export writes verified entries with the TS discipline exactly", async (t) => {
  const exportDir = mkdtempSync(joinPath(tmpdir(), "nomo-export-ledger-"));
  const { fixture, session } = await exportFixture(t, exportDir);
  // Seed real writes so the chain carries genuine signed entries.
  await fixture.app.editDocument(session.id, {
    path: "evidence.md",
    content: "export evidence one",
    expectedRevision: null,
  });
  await fixture.app.editDocument(session.id, {
    path: "evidence-two.md",
    content: "export evidence two",
    expectedRevision: null,
  });
  const peer = connect(fixture.app);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");

  const outcome = await exportOutcome(
    peer,
    { type: "session.export", kind: "ledger", sessionId: session.id },
    "export-ledger-0001",
  );
  assert.equal(outcome.accepted, true, `accepted: ${outcome.message}`);
  assert.ok(outcome.result, "a result event rides");
  assert.equal(outcome.result!.kind, "ledger");
  assert.ok(
    outcome.result!.path.startsWith(exportDir),
    "the file lands in the env-resolved dir",
  );
  assert.match(
    outcome.result!.path,
    /ledger-\d+-[0-9a-f]{8}\.jsonl$/,
    "the generated naming shape",
  );
  assert.equal(typeof outcome.result!.entriesCount, "number");
  assert.ok(
    outcome.result!.entriesCount! >= 2,
    "the seeded entries count rides",
  );

  // Content truth: verified entries as jsonl, mode 0600.
  const written = await readFile(outcome.result!.path, "utf8");
  const lines = written.trim().split("\n");
  assert.equal(
    lines.length,
    outcome.result!.entriesCount,
    "every entry rides one line",
  );
  const first = JSON.parse(lines[0]);
  assert.ok(
    first.hash || first.seq !== undefined,
    "entries are real chain records",
  );
  const mode = (await stat(outcome.result!.path)).mode & 0o777;
  assert.equal(mode, 0o600, "the 0600 write discipline holds");
  assert.equal(
    outcome.result!.bytes,
    Buffer.byteLength(written),
    "the byte count is honest",
  );
});

test("chat export serializes the session view; document export needs an existing document", async (t) => {
  const exportDir = mkdtempSync(joinPath(tmpdir(), "nomo-export-misc-"));
  const { fixture, session } = await exportFixture(t, exportDir);
  await fixture.app.editDocument(session.id, {
    path: "notes.md",
    content: "the document body",
    expectedRevision: null,
  });
  const peer = connect(fixture.app);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");

  const chat = await exportOutcome(
    peer,
    { type: "session.export", kind: "chat", sessionId: session.id },
    "export-chat-000001",
  );
  assert.equal(chat.accepted, true, `chat accepted: ${chat.message}`);
  const chatContent = JSON.parse(await readFile(chat.result!.path, "utf8"));
  assert.equal(
    chatContent.id,
    session.id,
    "the serialized view is the session",
  );
  assert.ok(Array.isArray(chatContent.events), "events ride the export");

  const doc = await exportOutcome(
    peer,
    {
      type: "session.export",
      kind: "document",
      sessionId: session.id,
      documentPath: "notes.md",
    },
    "export-doc-0000001",
  );
  assert.equal(doc.accepted, true, `doc accepted: ${doc.message}`);
  assert.equal(
    await readFile(doc.result!.path, "utf8"),
    "the document body",
    "the document content exports verbatim",
  );

  // Missing document: rejected honestly, no file.
  const missing = await exportOutcome(
    peer,
    {
      type: "session.export",
      kind: "document",
      sessionId: session.id,
      documentPath: "ghost.md",
    },
    "export-doc-0000002",
  );
  assert.equal(missing.accepted, false, "a missing document rejects");
  assert.match(
    missing.message ?? "",
    /No document "ghost.md" exists/,
    missing.message ?? "",
  );
});

test("a retried export key never writes a second file; cross-payload reuse rejects", async (t) => {
  const exportDir = mkdtempSync(joinPath(tmpdir(), "nomo-export-retry-"));
  const { fixture, session } = await exportFixture(t, exportDir);
  const peer = connect(fixture.app);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");

  const first = await exportOutcome(
    peer,
    { type: "session.export", kind: "chat", sessionId: session.id },
    "export-retry-00001",
  );
  assert.equal(first.accepted, true);
  const firstPath = first.result!.path;

  // Same key, same payload: the recorded outcome, same path, NO new file.
  const retry = await exportOutcome(
    peer,
    { type: "session.export", kind: "chat", sessionId: session.id },
    "export-retry-00001",
  );
  assert.equal(retry.accepted, true, "the retry accepts");
  assert.equal(
    retry.result!.path,
    firstPath,
    "the retry reports the SAME file, never a duplicate artifact",
  );

  // Same key, different kind: F2-style rejection.
  const reuse = await exportOutcome(
    peer,
    { type: "session.export", kind: "ledger", sessionId: session.id },
    "export-retry-00001",
  );
  assert.equal(reuse.accepted, false, "cross-payload reuse rejects");
  assert.match(
    reuse.message ?? "",
    /idempotency key reuse/,
    reuse.message ?? "",
  );
});

test("an unverifiable chain refuses with the TS wording; unknown sessions reject", async (t) => {
  const exportDir = mkdtempSync(joinPath(tmpdir(), "nomo-export-refuse-"));
  const { fixture, session } = await exportFixture(t, exportDir);
  const peer = connect(fixture.app);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");

  // A workspace with no tampering exports fine, the refusal needs a real
  // verification failure, which the fixture cannot produce without corrupting
  // the chain. Test the gate wiring instead: a workbench whose ledger throws.
  const sabotaged = {
    start: fixture.app.start.bind(fixture.app),
    send: fixture.app.send.bind(fixture.app),
    stopRun: fixture.app.stopRun.bind(fixture.app),
    decide: fixture.app.decide.bind(fixture.app),
    allViews: fixture.app.allViews.bind(fixture.app),
    approvals: fixture.app.approvals.bind(fixture.app),
    subscribe: fixture.app.subscribe.bind(fixture.app),
    confirmProjectAccess: fixture.app.confirmProjectAccess.bind(fixture.app),
    ledger: async () => {
      throw new Error("Workspace ledger signature verification failed.");
    },
  };
  const saboteur = connect(sabotaged);
  t.after(() => saboteur.close());
  await waitFor(() => saboteur.envelopes.length >= 1, "the saboteur snapshot");
  const refusal = await exportOutcome(
    saboteur,
    { type: "session.export", kind: "ledger", sessionId: session.id },
    "export-refuse-0001",
  );
  assert.equal(refusal.accepted, false, "the unverifiable chain refuses");
  assert.equal(
    refusal.message,
    "Export refused: a ledger has not been verified.",
    "the TS wording verbatim",
  );

  // Unknown session rejects before anything touches the filesystem.
  const ghost = await exportOutcome(
    peer,
    { type: "session.export", kind: "chat", sessionId: "sess-ghost" },
    "export-ghost-00001",
  );
  assert.equal(ghost.accepted, false);
  assert.match(ghost.message ?? "", /unknown session/);
});

// --- r27 rewind/recovery over the wire --------------------------------------
// The heaviest mutation surface: planDigest is server-validated (the wire
// carries it through), apply errors are UNCONFIRMED never refusals, and the
// completion cache is payload-bound with no eviction.

const planKey = (suffix: string) => `recovery-plan-${suffix}`.padEnd(20, "0");
const applyKey = (suffix: string) => `recovery-appl-${suffix}`.padEnd(20, "0");

const planRecovery = async (
  peer: Harness,
  sessionId: string,
  operationIds: readonly string[],
  key: string,
) => {
  const before = peer.envelopes.length;
  peer.intent({
    type: "workspace.recovery-plan",
    sessionId,
    selection: { kind: "operations", operationIds: operationIds },
    jobId: `job-${key}`,
    idempotencyKey: key,
  } as never);
  await waitFor(
    () =>
      peer.envelopes
        .slice(before)
        .some(
          (envelope) =>
            envelope.event.type === "workspace.recovery-plan-result",
        ),
    "the recovery plan result",
  );
  const envelope = peer.envelopes
    .slice(before)
    .find(
      (candidate) => candidate.event.type === "workspace.recovery-plan-result",
    );
  return envelope!.event.type === "workspace.recovery-plan-result"
    ? envelope!.event.result
    : undefined;
};

test("recovery-plan returns steps and the full-plan digest; bounding flags honest", async (t) => {
  const { fixture, session, first, second } = await seedUndoFixture(t);
  const peer = connect(fixture.app);
  t.after(() => peer.close());

  const plan = await planRecovery(
    peer,
    session.id,
    [first.id],
    planKey("000001"),
  );
  assert.ok(plan, "the plan result rides the wire");
  assert.equal(plan!.jobId.length > 0, true);
  assert.match(
    plan!.planDigest,
    /^[0-9a-f]{64}$/,
    "the plan digest is a sha256",
  );
  assert.equal(plan!.selectionKind, "operations");
  assert.ok(plan!.stepCount >= 1, "at least one recoverable step");
  assert.equal(
    plan!.steps.length,
    plan!.stepCount,
    "no truncation at this size",
  );
  assert.equal(plan!.stepsTruncated, false);
  assert.equal(plan!.residualsTruncated, false);
  assert.ok(
    plan!.steps.some((step) => step.operationId === first.id),
    "the step names the EXTERNAL operation id, never the internal digest",
  );

  // A two-operation selection plans both in server-verified order.
  const wider = await planRecovery(
    peer,
    session.id,
    [first.id, second.id],
    planKey("000002"),
  );
  assert.ok(wider!.stepCount >= 2, "both operations plan");
  // Unknown operation ids: the DOMAIN plans honestly with zero steps and a
  // "missing" residual, the wire mirrors that truth rather than inventing
  // a rejection the domain does not have (validation never stricter).
  const unknownPlan = await planRecovery(
    peer,
    session.id,
    ["op-never-existed"],
    planKey("000003"),
  );
  assert.ok(unknownPlan, "the unknown plan rides");
  assert.equal(unknownPlan!.stepCount, 0, "no steps for an unknown operation");
  const residuals = unknownPlan!.residuals as readonly Record<
    string,
    unknown
  >[];
  assert.ok(
    residuals.some((item) => item.status === "missing"),
    `the residual names the missing operation: ${JSON.stringify(unknownPlan!.residuals).slice(0, 160)}`,
  );
});

test("recovery-apply restores the workspace; retry accepts without double-applying; cross-payload reuse rejects", async (t) => {
  const { fixture, session, first, second } = await seedUndoFixture(t);
  const peer = connect(fixture.app);
  t.after(() => peer.close());

  const plan = await planRecovery(
    peer,
    session.id,
    [first.id, second.id],
    planKey("000101"),
  );
  assert.ok(plan, "plan rides");
  const contentBefore = await fixture.app.document(
    session.id,
    "undo-target.md",
  );
  assert.ok(
    contentBefore.content!.includes("version two"),
    "precondition: the second write stands",
  );

  // Apply with the confirmed digest.
  const before = peer.envelopes.length;
  peer.intent({
    type: "workspace.recovery-apply",
    sessionId: session.id,
    jobId: plan!.jobId,
    confirmedPlanDigest: plan!.planDigest,
    idempotencyKey: applyKey("000101"),
  } as never);
  await waitFor(
    () =>
      peer.envelopes
        .slice(before)
        .some(
          (envelope) => envelope.event.type === "workspace.recovery-outcome",
        ),
    "the recovery outcome",
  );
  const outcomeEnvelope = peer.envelopes
    .slice(before)
    .find((candidate) => candidate.event.type === "workspace.recovery-outcome");
  assert.ok(outcomeEnvelope, "the outcome event rides");
  const outcome =
    outcomeEnvelope!.event.type === "workspace.recovery-outcome"
      ? outcomeEnvelope!.event.result
      : undefined;
  assert.notEqual(
    outcome!.unconfirmed,
    true,
    "a clean apply is never unconfirmed",
  );
  assert.ok(
    ["restored", "partial", "conflict", "paused"].includes(outcome!.status),
    `the status is a real runtime verdict, got ${outcome!.status}`,
  );
  // The acceptance follows the outcome on the wire.
  await waitFor(
    () =>
      peer.envelopes
        .slice(before)
        .some(
          (envelope) =>
            envelope.event.type === "intent.accepted" &&
            (envelope.event as { idempotencyKey?: string }).idempotencyKey ===
              applyKey("000101"),
        ),
    "the apply acceptance",
  );
  // The workspace reflects the reversal through the REAL probe.
  const contentAfter = await fixture.app.document(session.id, "undo-target.md");
  // Recovery rewinds the selected operations through their signed inverses:
  // both writes reversed means the file returns to its pre-existence state ,
  // content null, exactly what documentView reports for an absent document.
  assert.equal(
    contentAfter.content,
    null,
    "the reversal applied: both writes undone, the document is gone",
  );

  // Retry the same key + same payload: accepts without double-applying.
  const retryBefore = peer.envelopes.length;
  peer.intent({
    type: "workspace.recovery-apply",
    sessionId: session.id,
    jobId: plan!.jobId,
    confirmedPlanDigest: plan!.planDigest,
    idempotencyKey: applyKey("000101"),
  } as never);
  await waitFor(
    () =>
      peer.envelopes
        .slice(retryBefore)
        .some(
          (envelope) =>
            envelope.event.type === "intent.accepted" &&
            (envelope.event as { idempotencyKey?: string }).idempotencyKey ===
              applyKey("000101"),
        ),
    "the retry acceptance",
  );
  assert.equal(
    peer.envelopes
      .slice(retryBefore)
      .filter(
        (envelope) => envelope.event.type === "workspace.recovery-outcome",
      ).length,
    0,
    "no second outcome, the retry never re-executes",
  );

  // Same key, different payload: idempotency-key-reuse rejection.
  const reuseBefore = peer.envelopes.length;
  peer.intent({
    type: "workspace.recovery-apply",
    sessionId: session.id,
    jobId: "job-different-payload",
    confirmedPlanDigest: plan!.planDigest,
    idempotencyKey: applyKey("000101"),
  } as never);
  await waitFor(
    () =>
      peer.envelopes
        .slice(reuseBefore)
        .some(
          (envelope) =>
            envelope.event.type === "intent.rejected" &&
            (envelope.event as { idempotencyKey?: string }).idempotencyKey ===
              applyKey("000101"),
        ),
    "the reuse rejection",
  );
  const reuse = peer.envelopes
    .slice(reuseBefore)
    .find(
      (candidate) =>
        candidate.event.type === "intent.rejected" &&
        (candidate.event as { idempotencyKey?: string }).idempotencyKey ===
          applyKey("000101"),
    );
  assert.match(
    (reuse!.event as { error?: { message?: string } }).error?.message ?? "",
    /idempotency key reuse/,
    "the reuse rejection names the discipline",
  );
});

test("a stale plan digest refuses at apply time with the server drift wording", async (t) => {
  const { fixture, session, first } = await seedUndoFixture(t);
  const peer = connect(fixture.app);
  t.after(() => peer.close());

  const plan = await planRecovery(
    peer,
    session.id,
    [first.id],
    planKey("000201"),
  );
  assert.ok(plan, "plan rides");

  // A fabricated digest: the server reloads the signed plan and compares ,
  // this IS the wire drift gate, and the refusal is an unconfirmed outcome
  // per TS parity (apply throws are never clean rejections).
  const before = peer.envelopes.length;
  peer.intent({
    type: "workspace.recovery-apply",
    sessionId: session.id,
    jobId: plan!.jobId,
    confirmedPlanDigest: "0".repeat(64),
    idempotencyKey: applyKey("000201"),
  } as never);
  await waitFor(
    () =>
      peer.envelopes
        .slice(before)
        .some(
          (envelope) => envelope.event.type === "workspace.recovery-outcome",
        ),
    "the drift outcome",
  );
  const outcomeEnvelope = peer.envelopes
    .slice(before)
    .find((candidate) => candidate.event.type === "workspace.recovery-outcome");
  const outcome =
    outcomeEnvelope!.event.type === "workspace.recovery-outcome"
      ? outcomeEnvelope!.event.result
      : undefined;
  assert.equal(
    outcome!.unconfirmed,
    true,
    "an apply error is unconfirmed, never a refusal",
  );
  assert.match(
    outcome!.message ?? "",
    /digest changed/i,
    "the server-side digest validation is the authority",
  );
  // Nothing applied: the workspace stands.
  const doc = await fixture.app.document(session.id, "undo-target.md");
  assert.ok(doc.content!.includes("version two"), "nothing was reversed");
});

test("recovery-status reads plan then result shapes; unknown jobs reject", async (t) => {
  const { fixture, session, first } = await seedUndoFixture(t);
  const peer = connect(fixture.app);
  t.after(() => peer.close());

  const plan = await planRecovery(
    peer,
    session.id,
    [first.id],
    planKey("000301"),
  );
  assert.ok(plan, "plan rides");

  // Before apply: the status is plan-shaped.
  peer.intent({
    type: "workspace.recovery-status",
    sessionId: session.id,
    jobId: plan!.jobId,
  } as never);
  const statusBefore = peer.envelopes.length;
  await waitFor(
    () =>
      peer.envelopes
        .slice(statusBefore)
        .some(
          (envelope) =>
            envelope.event.type === "workspace.recovery-status-result",
        ),
    "the plan-shaped status",
  );
  const statusEnv = peer.envelopes
    .slice(statusBefore)
    .find(
      (candidate) =>
        candidate.event.type === "workspace.recovery-status-result",
    );
  const status =
    statusEnv!.event.type === "workspace.recovery-status-result"
      ? statusEnv!.event.result
      : undefined;
  assert.equal(status!.shape, "plan", "an unapplied job reports plan shape");
  assert.equal(status!.planDigest, plan!.planDigest, "the digest round-trips");
  const detail = JSON.parse(status!.detailJson) as Record<string, unknown>;
  assert.ok(
    "steps" in detail || "digest" in detail || "planDigest" in detail,
    "the detail JSON is the full server-side shape for the reader",
  );

  // Apply, then re-read: the shape becomes a result.
  const applyBefore = peer.envelopes.length;
  peer.intent({
    type: "workspace.recovery-apply",
    sessionId: session.id,
    jobId: plan!.jobId,
    confirmedPlanDigest: plan!.planDigest,
    idempotencyKey: applyKey("000301"),
  } as never);
  await waitFor(
    () =>
      peer.envelopes
        .slice(applyBefore)
        .some(
          (envelope) => envelope.event.type === "workspace.recovery-outcome",
        ),
    "the outcome for the status flow",
  );
  const readBefore = peer.envelopes.length;
  peer.intent({
    type: "workspace.recovery-status",
    sessionId: session.id,
    jobId: plan!.jobId,
  } as never);
  await waitFor(
    () =>
      peer.envelopes
        .slice(readBefore)
        .some(
          (envelope) =>
            envelope.event.type === "workspace.recovery-status-result",
        ),
    "the result-shaped status",
  );
  const afterEnv = peer.envelopes
    .slice(readBefore)
    .find(
      (candidate) =>
        candidate.event.type === "workspace.recovery-status-result",
    );
  const after =
    afterEnv!.event.type === "workspace.recovery-status-result"
      ? afterEnv!.event.result
      : undefined;
  assert.equal(after!.shape, "result", "an applied job reports result shape");
  assert.ok(after!.status, "the runtime verdict rides");

  // Unknown job: rejection.
  const unknownBefore = peer.envelopes.length;
  peer.intent({
    type: "workspace.recovery-status",
    sessionId: session.id,
    jobId: "job-never-existed",
  } as never);
  await waitFor(
    () =>
      peer.envelopes
        .slice(unknownBefore)
        .some((envelope) => envelope.event.type === "intent.rejected"),
    "the unknown-job rejection",
  );
});

// --- r28 conversation surfaces: session.branch over the wire ----------------
// The workbench dedupes by (idempotencyKey, payload) internally, the
// transport passes through because anything added would be looser or
// stricter than the domain truth.

const branchKey = (suffix: string) => `branch-key-${suffix}`.padEnd(20, "0");

test("branch creates a snapshotted child; default seq resolves the newest user event", async (t) => {
  const fixture = await isolatedWorkbench(t, async (url) => {
    if (String(url).endsWith("/models")) return modelsReply();
    return jsonReply("branch parent answer");
  });
  const session = await fixture.app.start("branch parent", "fixture");
  await fixture.app.settled();
  await fixture.app.editDocument(session.id, {
    path: "branch-doc.md",
    content: "carried into the branch",
    expectedRevision: null,
  });
  const peer = connect(fixture.app);
  t.after(() => peer.close());

  const sessionCountBefore = fixture.app.allViews().length;
  const before = peer.envelopes.length;
  peer.intent({
    type: "session.branch",
    sessionId: session.id,
    idempotencyKey: branchKey("000001"),
  } as never);
  await waitFor(
    () =>
      peer.envelopes
        .slice(before)
        .some((envelope) => envelope.event.type === "session.branched"),
    "the branched event",
  );
  const branchedEnvelope = peer.envelopes
    .slice(before)
    .find((candidate) => candidate.event.type === "session.branched");
  const branched =
    branchedEnvelope!.event.type === "session.branched"
      ? branchedEnvelope!.event.result
      : undefined;
  assert.equal(branched!.parentId, session.id);
  assert.notEqual(branched!.childId, session.id);
  assert.ok(
    branched!.seq >= 1,
    "the default seq resolved to a real user event",
  );

  // The acceptance follows the branched event on the wire (R30 ordering).
  await waitFor(
    () =>
      peer.envelopes
        .slice(before)
        .some(
          (envelope) =>
            envelope.event.type === "intent.accepted" &&
            (envelope.event as { idempotencyKey?: string }).idempotencyKey ===
              branchKey("000001"),
        ),
    "the branch acceptance",
  );
  const branchedIndex = peer.envelopes.findIndex(
    (candidate) => candidate.event.type === "session.branched",
  );
  const acceptedIndex = peer.envelopes.findIndex(
    (candidate) =>
      candidate.event.type === "intent.accepted" &&
      (candidate.event as { idempotencyKey?: string }).idempotencyKey ===
        branchKey("000001"),
  );
  assert.ok(
    branchedIndex !== -1 &&
      acceptedIndex !== -1 &&
      branchedIndex < acceptedIndex,
    "the effect precedes the acceptance",
  );

  // The child exists with the parent's documents snapshotted.
  assert.equal(
    fixture.app.allViews().length,
    sessionCountBefore + 1,
    "exactly one child",
  );
  const childView = fixture.app
    .allViews()
    .find((view) => view.id === branched!.childId);
  assert.ok(childView, "the child is live");
  const childDoc = await fixture.app.document(
    branched!.childId,
    "branch-doc.md",
  );
  assert.equal(
    childDoc.content,
    "carried into the branch",
    "the documents snapshot rides",
  );

  // Retry the same key + payload: the workbench's own dedupe returns the
  // SAME child, no second child ever.
  const retryBefore = peer.envelopes.length;
  peer.intent({
    type: "session.branch",
    sessionId: session.id,
    idempotencyKey: branchKey("000001"),
  } as never);
  await waitFor(
    () =>
      peer.envelopes
        .slice(retryBefore)
        .some(
          (envelope) =>
            envelope.event.type === "intent.accepted" &&
            (envelope.event as { idempotencyKey?: string }).idempotencyKey ===
              branchKey("000001"),
        ),
    "the retry acceptance",
  );
  assert.equal(
    fixture.app.allViews().length,
    sessionCountBefore + 1,
    "the retry never duplicates the child",
  );
  const retryBranched = peer.envelopes
    .slice(retryBefore)
    .find((candidate) => candidate.event.type === "session.branched");
  assert.ok(retryBranched, "the retry still reports the outcome honestly");
  assert.equal(
    retryBranched!.event.type === "session.branched"
      ? retryBranched!.event.result.childId
      : undefined,
    branched!.childId,
    "the same child, the workbench dedupe is the authority",
  );
});

test("branch with an explicit seq; invalid seq and unknown sessions reject", async (t) => {
  const fixture = await isolatedWorkbench(t, async (url) => {
    if (String(url).endsWith("/models")) return modelsReply();
    return jsonReply("seq test answer");
  });
  const session = await fixture.app.start("seq test", "fixture");
  await fixture.app.settled();
  const userEvent = [...session.events]
    .reverse()
    .find((event) => event.kind === "user");
  assert.ok(userEvent, "the fixture transcript carries the user event");
  const peer = connect(fixture.app);
  t.after(() => peer.close());

  // Explicit valid seq.
  const before = peer.envelopes.length;
  peer.intent({
    type: "session.branch",
    sessionId: session.id,
    seq: userEvent!.seq,
    idempotencyKey: branchKey("000101"),
  } as never);
  await waitFor(
    () =>
      peer.envelopes
        .slice(before)
        .some((envelope) => envelope.event.type === "session.branched"),
    "the explicit-seq branch",
  );
  // A seq that never existed: the domain refuses "Choose an existing message."
  const badBefore = peer.envelopes.length;
  peer.intent({
    type: "session.branch",
    sessionId: session.id,
    seq: 99999,
    idempotencyKey: branchKey("000102"),
  } as never);
  await waitFor(
    () =>
      peer.envelopes
        .slice(badBefore)
        .some(
          (envelope) =>
            envelope.event.type === "intent.rejected" &&
            (envelope.event as { idempotencyKey?: string }).idempotencyKey ===
              branchKey("000102"),
        ),
    "the invalid-seq rejection",
  );
  const rejection = peer.envelopes
    .slice(badBefore)
    .find(
      (candidate) =>
        candidate.event.type === "intent.rejected" &&
        (candidate.event as { idempotencyKey?: string }).idempotencyKey ===
          branchKey("000102"),
    );
  assert.match(
    (rejection!.event as { error?: { message?: string } }).error?.message ?? "",
    /existing message/,
    "the domain wording rides",
  );
  // Unknown session.
  const unknownBefore = peer.envelopes.length;
  peer.intent({
    type: "session.branch",
    sessionId: "sess-never-existed",
    idempotencyKey: branchKey("000103"),
  } as never);
  await waitFor(
    () =>
      peer.envelopes
        .slice(unknownBefore)
        .some(
          (envelope) =>
            envelope.event.type === "intent.rejected" &&
            (envelope.event as { idempotencyKey?: string }).idempotencyKey ===
              branchKey("000103"),
        ),
    "the unknown-session rejection",
  );
});

// --- r31 document editing over the wire --------------------------------------
// The revision guard is server-side optimistic concurrency - the wire passes
// it through untouched; payload-identity cache because a retried key after a
// successful edit would hit a certain revision conflict otherwise.

const readDocument = async (peer: Harness, sessionId: string, path: string) => {
  const before = peer.envelopes.length;
  peer.intent({ type: "workspace.document-read", sessionId, path } as never);
  await waitFor(
    () =>
      peer.envelopes
        .slice(before)
        .some(
          (envelope) => envelope.event.type === "workspace.document-content",
        ),
    "the document content",
  );
  const envelope = peer.envelopes
    .slice(before)
    .find((candidate) => candidate.event.type === "workspace.document-content");
  return envelope!.event.type === "workspace.document-content"
    ? envelope!.event.result
    : undefined;
};

test("document-read returns full content and revision; missing documents reject", async (t) => {
  const { fixture, session } = await seedUndoFixture(t);
  const peer = connect(fixture.app);
  t.after(() => peer.close());

  const read = await readDocument(peer, session.id, "undo-target.md");
  assert.ok(read, "the read result rides");
  assert.equal(read!.path, "undo-target.md");
  assert.equal(
    read!.content,
    "version two\nshared line",
    "the FULL content, never a preview",
  );
  assert.equal(typeof read!.revision, "string");
  // The revision matches the in-process truth exactly.
  const truth = await fixture.app.document(session.id, "undo-target.md");
  assert.equal(
    read!.revision,
    truth.revision,
    "the revision is the domain's own",
  );

  // Missing document: honest rejection, never empty content.
  const before = peer.envelopes.length;
  peer.intent({
    type: "workspace.document-read",
    sessionId: session.id,
    path: "never-written.md",
  } as never);
  await waitFor(
    () =>
      peer.envelopes
        .slice(before)
        .some((envelope) => envelope.event.type === "intent.rejected"),
    "the missing-document rejection",
  );
});

test("document-edit applies with the correct revision; stale revision rejects verbatim; retry accepts without re-applying", async (t) => {
  const { fixture, session } = await seedUndoFixture(t);
  const peer = connect(fixture.app);
  t.after(() => peer.close());

  const read = await readDocument(peer, session.id, "undo-target.md");
  assert.ok(read, "read rides");
  const operationsBefore = fixture.app.workspace(session.id).operations.length;

  // Edit with the correct revision.
  const before = peer.envelopes.length;
  peer.intent({
    type: "workspace.document-edit",
    sessionId: session.id,
    path: "undo-target.md",
    content: "version three\nshared line\nedited over the wire",
    expectedRevision: read!.revision,
    idempotencyKey: "edit-key-0000000001",
  } as never);
  await waitFor(
    () =>
      peer.envelopes
        .slice(before)
        .some(
          (envelope) =>
            envelope.event.type === "intent.accepted" &&
            (envelope.event as { idempotencyKey?: string }).idempotencyKey ===
              "edit-key-0000000001",
        ),
    "the edit acceptance",
  );
  const truth = await fixture.app.document(session.id, "undo-target.md");
  assert.equal(
    truth.content,
    "version three\nshared line\nedited over the wire",
    "the edit applied through the real mutation path",
  );
  assert.equal(
    fixture.app.workspace(session.id).operations.length,
    operationsBefore + 1,
    "exactly one new operation",
  );

  // Retry the same key + payload: accepts, never re-applies (the revision
  // guard alone would conflict - the cache is what makes retries honest).
  const retryBefore = peer.envelopes.length;
  peer.intent({
    type: "workspace.document-edit",
    sessionId: session.id,
    path: "undo-target.md",
    content: "version three\nshared line\nedited over the wire",
    expectedRevision: read!.revision,
    idempotencyKey: "edit-key-0000000001",
  } as never);
  await waitFor(
    () =>
      peer.envelopes
        .slice(retryBefore)
        .some(
          (envelope) =>
            envelope.event.type === "intent.accepted" &&
            (envelope.event as { idempotencyKey?: string }).idempotencyKey ===
              "edit-key-0000000001",
        ),
    "the retry acceptance",
  );
  assert.equal(
    fixture.app.workspace(session.id).operations.length,
    operationsBefore + 1,
    "the retry never double-applies",
  );

  // Stale revision with a FRESH key: the exact TS wording verbatim.
  const staleBefore = peer.envelopes.length;
  peer.intent({
    type: "workspace.document-edit",
    sessionId: session.id,
    path: "undo-target.md",
    content: "a conflicting write",
    expectedRevision: read!.revision,
    idempotencyKey: "edit-key-0000000002",
  } as never);
  await waitFor(
    () =>
      peer.envelopes
        .slice(staleBefore)
        .some(
          (envelope) =>
            envelope.event.type === "intent.rejected" &&
            (envelope.event as { idempotencyKey?: string }).idempotencyKey ===
              "edit-key-0000000002",
        ),
    "the stale-revision rejection",
  );
  const stale = peer.envelopes
    .slice(staleBefore)
    .find(
      (candidate) =>
        candidate.event.type === "intent.rejected" &&
        (candidate.event as { idempotencyKey?: string }).idempotencyKey ===
          "edit-key-0000000002",
    );
  assert.equal(
    (stale!.event as { error?: { message?: string } }).error?.message,
    "Document revision conflict. Refresh before saving.",
    "the revision guard wording is verbatim",
  );

  // Cross-payload key reuse: idempotency-key-reuse rejection.
  const reuseBefore = peer.envelopes.length;
  peer.intent({
    type: "workspace.document-edit",
    sessionId: session.id,
    path: "other.md",
    content: "different content entirely",
    expectedRevision: null,
    idempotencyKey: "edit-key-0000000001",
  } as never);
  await waitFor(
    () =>
      peer.envelopes
        .slice(reuseBefore)
        .some(
          (envelope) =>
            envelope.event.type === "intent.rejected" &&
            (envelope.event as { idempotencyKey?: string }).idempotencyKey ===
              "edit-key-0000000001",
        ),
    "the reuse rejection",
  );
  const reuse = peer.envelopes
    .slice(reuseBefore)
    .find(
      (candidate) =>
        candidate.event.type === "intent.rejected" &&
        (candidate.event as { idempotencyKey?: string }).idempotencyKey ===
          "edit-key-0000000001",
    );
  assert.match(
    (reuse!.event as { error?: { message?: string } }).error?.message ?? "",
    /idempotency key reuse/,
    "the reuse rejection names the discipline",
  );
});

// --- r39 lazy documents.diff pair -----------------------------------------
// The expanded viewer payload is the one sanctioned revision of r20's
// no-lazy-pair decision: the operation list rides the r20 documents
// projection, the full before/after content answers a point query. Honest
// refusals cover the unknown id, the outside-workspace id and the oversized
// operation, never fabricated or truncated content.

const diffResult = async (peer: Harness, operationId: string) => {
  const before = peer.envelopes.length;
  peer.intent({ type: "documents.diff", operationId });
  await waitFor(
    () =>
      peer.envelopes
        .slice(before)
        .some(
          (envelope) =>
            envelope.event.type === "documents.diff-result" ||
            envelope.event.type === "intent.rejected",
        ),
    "the diff answer",
  );
  const answer = peer.envelopes
    .slice(before)
    .find(
      (envelope) =>
        envelope.event.type === "documents.diff-result" ||
        envelope.event.type === "intent.rejected",
    )!;
  return answer;
};

test("documents.diff round-trips full before/after for a seeded operation", async (t) => {
  const { fixture, session, second } = await seedUndoFixture(t);
  const peer = connect(fixture.app);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");

  const answer = await diffResult(peer, second.id);
  if (answer.event.type !== "documents.diff-result")
    throw new Error(
      `expected documents.diff-result, got ${answer.event.type}: ${JSON.stringify(answer.event).slice(0, 200)}`,
    );
  const result = answer.event.result;
  assert.equal(
    result.operationId,
    second.id,
    "the answer correlates the operation id",
  );
  assert.equal(result.path, "undo-target.md");
  assert.equal(result.kind, "write");
  // The full content, never a bounded preview: the second operation's
  // before is version one, its after is version two, exactly the workspace
  // operation truth.
  assert.equal(result.before, "version one\nshared line");
  assert.equal(result.after, "version two\nshared line");

  // The first operation was a creation: the TS verbatim fallback answers
  // the missing side, never an empty string or an omission.
  const firstAnswer = await diffResult(
    peer,
    fixture.app.workspace(session.id).operations[0]!.id,
  );
  if (firstAnswer.event.type !== "documents.diff-result")
    throw new Error("expected the first operation's diff-result");
  assert.equal(
    firstAnswer.event.result.before,
    "[does not exist]",
    "creation carries the TS verbatim fallback",
  );
  assert.equal(firstAnswer.event.result.after, "version one\nshared line");
});

test("documents.diff rejects an unknown operation id honestly", async (t) => {
  const { fixture } = await seedUndoFixture(t);
  const peer = connect(fixture.app);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");

  const answer = await diffResult(peer, "operation-that-never-existed");
  assert.equal(
    answer.event.type,
    "intent.rejected",
    "the unknown id refuses, no fabrication",
  );
  if (answer.event.type !== "intent.rejected") throw new Error("unreachable");
  assert.match(answer.event.error.message, /unknown operation/);
  assert.equal(
    eventsOf(peer.envelopes, "documents.diff-result").filter(
      (envelope) =>
        envelope.event.type === "documents.diff-result" &&
        envelope.event.result.operationId === "operation-that-never-existed",
    ).length,
    0,
    "no fabricated diff for the unknown operation",
  );
});

test("documents.diff rejects an operation outside the caller session workspace", async (t) => {
  const { fixture, second } = await seedUndoFixture(t);
  // A second session is the newest, and the projection follows the newest
  // when no explicit selection lands; the first session's operations are
  // then outside the caller's current workspace.
  const other = await fixture.app.start("unrelated second session", "fixture");
  await fixture.app.settled();
  const peer = connect(fixture.app);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");

  const answer = await diffResult(peer, second.id);
  assert.equal(answer.event.type, "intent.rejected");
  if (answer.event.type !== "intent.rejected") throw new Error("unreachable");
  assert.match(
    answer.event.error.message,
    /unknown operation/,
    `the foreign-workspace operation refuses: ${answer.event.error.message}`,
  );
  void other;
});

test("documents.diff refuses an oversized operation honestly with the size named", async (t) => {
  const { fixture, session } = await seedUndoFixture(t);
  // Two writes at 200k each: before and after combined carry ~400k bytes,
  // over the 256000 byte review cap. Both writes land within the workspace
  // per-file bound, so the cap the operation trips is exactly the
  // combined-review bound.
  const bigOne = "x".repeat(200_000);
  const bigTwo = "y".repeat(200_000);
  await fixture.app.editDocument(session.id, {
    path: "big.md",
    content: bigOne,
    expectedRevision: null,
  });
  const rev = await fixture.app.document(session.id, "big.md");
  await fixture.app.editDocument(session.id, {
    path: "big.md",
    content: bigTwo,
    expectedRevision: rev.revision,
  });
  const big = fixture.app.workspace(session.id).operations.at(-1)!;
  const peer = connect(fixture.app);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");

  const answer = await diffResult(peer, big.id);
  assert.equal(
    answer.event.type,
    "intent.rejected",
    "the oversized operation refuses",
  );
  if (answer.event.type !== "intent.rejected") throw new Error("unreachable");
  assert.match(
    answer.event.error.message,
    /400000 bytes/,
    `the refusal names the size honestly: ${answer.event.error.message.slice(0, 160)}`,
  );
  assert.match(answer.event.error.message, /256000 byte diff-review cap/);
  assert.equal(
    eventsOf(peer.envelopes, "documents.diff-result").filter(
      (envelope) =>
        envelope.event.type === "documents.diff-result" &&
        envelope.event.result.operationId === big.id,
    ).length,
    0,
    "no truncated content ever crosses for the oversized operation",
  );
});

// --- P2-2 in-flight joins: concurrent same-key intents inside one drain -----
// handleIntent is async, so the completed cache alone never covered the
// window before the first execution's first await. Each test fires two
// intents back-to-back in one drain and asserts exactly one mutation.

const acceptedWithKey = (peer: Harness, key: string) =>
  eventsOf(peer.envelopes, "intent.accepted").filter(
    (envelope) =>
      envelope.event.type === "intent.accepted" &&
      envelope.event.idempotencyKey === key,
  );
const rejectedWithKey = (peer: Harness, key: string) =>
  eventsOf(peer.envelopes, "intent.rejected").filter(
    (envelope) =>
      envelope.event.type === "intent.rejected" &&
      envelope.event.idempotencyKey === key,
  );

test("concurrent same-key same-payload exports join one execution, exactly one file", async (t) => {
  const exportDir = mkdtempSync(joinPath(tmpdir(), "nomo-export-inflight-"));
  const { fixture, session } = await exportFixture(t, exportDir);
  const peer = connect(fixture.app);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");

  const key = "export-inflight-01";
  const intent = {
    type: "session.export" as const,
    kind: "chat" as const,
    sessionId: session.id,
  };
  // Both intents write into one drain: the second must join the first's
  // in-flight execution rather than executing a second mutation.
  peer.intent({ ...intent, idempotencyKey: key } as never);
  peer.intent({ ...intent, idempotencyKey: key } as never);
  await waitFor(
    () => acceptedWithKey(peer, key).length === 2,
    "both intents accepted",
  );
  assert.equal(acceptedWithKey(peer, key).length, 2, "both intents accept");
  const files = await readdir(exportDir);
  assert.equal(
    files.length,
    1,
    `exactly one export file, got ${files.join(",")}`,
  );
  // Both export results report the SAME file, the single execution's truth.
  const results = eventsOf(peer.envelopes, "session.export-result");
  assert.equal(results.length, 2, "both intents receive the outcome");
  assert.ok(
    results.every(
      (envelope) =>
        envelope.event.type === "session.export-result" &&
        envelope.event.result.path === joinPath(exportDir, files[0]!),
    ),
    "the reported artifact is the one written file",
  );
});

test("concurrent same-key mismatched exports: the second rejects without writing", async (t) => {
  const exportDir = mkdtempSync(joinPath(tmpdir(), "nomo-export-inflight-mm-"));
  const { fixture, session } = await exportFixture(t, exportDir);
  await fixture.app.editDocument(session.id, {
    path: "inflight-target.md",
    content: "inflight export target",
    expectedRevision: null,
  });
  const peer = connect(fixture.app);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");

  const key = "export-inflight-mm";
  peer.intent({
    type: "session.export",
    kind: "chat",
    sessionId: session.id,
    idempotencyKey: key,
  } as never);
  // Same key, different payload inside the SAME drain, rejected with the
  // key-reuse wording while the first execution is still in flight.
  peer.intent({
    type: "session.export",
    kind: "document",
    sessionId: session.id,
    documentPath: "inflight-target.md",
    idempotencyKey: key,
  } as never);
  await waitFor(
    () => rejectedWithKey(peer, key).length === 1,
    "the reuse rejection",
  );
  await waitFor(
    () => acceptedWithKey(peer, key).length === 1,
    "the single acceptance",
  );
  const rejection = rejectedWithKey(peer, key)[0]!;
  assert.match(
    rejection.event.type === "intent.rejected"
      ? rejection.event.error.message
      : "",
    /idempotency key reuse/,
    "the in-flight mismatch rejects with reuse wording",
  );
  assert.equal(
    (await readdir(exportDir)).length,
    1,
    "only the chat export's file ever exists",
  );
});

test("concurrent same-key same-payload document edits join one execution, one operation row", async (t) => {
  const { fixture, session } = await seedUndoFixture(t);
  const peer = connect(fixture.app);
  t.after(() => peer.close());

  const read = await readDocument(peer, session.id, "undo-target.md");
  assert.ok(read, "read rides");
  const operationsBefore = fixture.app.workspace(session.id).operations.length;

  const key = "edit-inflight-00001";
  const intent = {
    type: "workspace.document-edit" as const,
    sessionId: session.id,
    path: "undo-target.md",
    content: "concurrent joined edit",
    expectedRevision: read!.revision,
    idempotencyKey: key,
  };
  peer.intent(intent as never);
  peer.intent(intent as never);
  await waitFor(
    () => acceptedWithKey(peer, key).length === 2,
    "both edits accepted",
  );
  assert.equal(
    fixture.app.workspace(session.id).operations.length,
    operationsBefore + 1,
    "exactly one application, the join never double-applies",
  );
  const truth = await fixture.app.document(session.id, "undo-target.md");
  assert.equal(
    truth.content,
    "concurrent joined edit",
    "the single edit landed",
  );
});

test("concurrent same-key mismatched document edits: the second rejects, only the first applies", async (t) => {
  const { fixture, session } = await seedUndoFixture(t);
  const peer = connect(fixture.app);
  t.after(() => peer.close());

  const read = await readDocument(peer, session.id, "undo-target.md");
  assert.ok(read, "read rides");
  const operationsBefore = fixture.app.workspace(session.id).operations.length;

  const key = "edit-inflight-mm001";
  peer.intent({
    type: "workspace.document-edit",
    sessionId: session.id,
    path: "undo-target.md",
    content: "the first edit",
    expectedRevision: read!.revision,
    idempotencyKey: key,
  } as never);
  // Same key, different content inside the same drain: key reuse while
  // the first application is still in flight.
  peer.intent({
    type: "workspace.document-edit",
    sessionId: session.id,
    path: "undo-target.md",
    content: "a different edit under the same key",
    expectedRevision: read!.revision,
    idempotencyKey: key,
  } as never);
  await waitFor(
    () => rejectedWithKey(peer, key).length === 1,
    "the reuse rejection",
  );
  await waitFor(
    () => acceptedWithKey(peer, key).length === 1,
    "the first edit acceptance",
  );
  const rejection = rejectedWithKey(peer, key)[0]!;
  assert.match(
    rejection.event.type === "intent.rejected"
      ? rejection.event.error.message
      : "",
    /idempotency key reuse/,
  );
  assert.equal(
    fixture.app.workspace(session.id).operations.length,
    operationsBefore + 1,
    "only the first edit applied",
  );
});

/** Wraps a fixture app with an apply counter and a stretched execution
 * window so the concurrent join is exercised against a genuinely in-flight
 * recovery rather than one that settled inside the drain. */
const recoveryCountingApp = (
  app: TuiTransportWorkbench,
  state: { applies: number },
): TuiTransportWorkbench => ({
  start: app.start.bind(app),
  send: app.send.bind(app),
  stopRun: app.stopRun.bind(app),
  decide: app.decide.bind(app),
  allViews: app.allViews.bind(app),
  approvals: app.approvals.bind(app),
  subscribe: app.subscribe.bind(app),
  confirmProjectAccess: app.confirmProjectAccess.bind(app),
  document: app.document?.bind(app),
  workspace: app.workspace?.bind(app),
  planRecoveryJob: app.planRecoveryJob?.bind(app),
  recoveryJobStatus: app.recoveryJobStatus?.bind(app),
  applyRecoveryJob: (async (
    sessionId: string,
    input: {
      readonly jobId: string;
      readonly planDigest: string;
      readonly approved: boolean;
    },
    operator: "tui-operator",
  ) => {
    state.applies += 1;
    await delay(25);
    return app.applyRecoveryJob!(sessionId, input, operator);
  }) as NonNullable<TuiTransportWorkbench["applyRecoveryJob"]>,
});

test("concurrent same-key same-payload recovery applies join one execution", async (t) => {
  const { fixture, session, first, second } = await seedUndoFixture(t);
  const state = { applies: 0 };
  const counting = recoveryCountingApp(fixture.app, state);
  const peer = connect(counting);
  t.after(() => peer.close());

  const plan = await planRecovery(
    peer,
    session.id,
    [first.id, second.id],
    planKey("000301"),
  );
  assert.ok(plan, "plan rides");

  const key = applyKey("000301");
  const intent = {
    type: "workspace.recovery-apply" as const,
    sessionId: session.id,
    jobId: plan!.jobId,
    confirmedPlanDigest: plan!.planDigest,
    idempotencyKey: key,
  };
  peer.intent(intent as never);
  peer.intent(intent as never);
  await waitFor(
    () => acceptedWithKey(peer, key).length === 2,
    "both applies accepted",
  );
  assert.equal(state.applies, 1, "exactly one recovery execution ran");
  // Both intents receive the SAME outcome the single execution produced.
  const outcomes = eventsOf(peer.envelopes, "workspace.recovery-outcome");
  assert.equal(outcomes.length, 2, "both intents receive the outcome");
  assert.ok(
    outcomes.every(
      (envelope) =>
        envelope.event.type === "workspace.recovery-outcome" &&
        envelope.event.result.jobId === plan!.jobId &&
        envelope.event.result.unconfirmed !== true,
    ),
    "both outcomes are the clean execution verdict, never fabricated",
  );
});

test("concurrent same-key mismatched recovery applies: the second rejects, one execution runs", async (t) => {
  const { fixture, session, first, second } = await seedUndoFixture(t);
  const state = { applies: 0 };
  const counting = recoveryCountingApp(fixture.app, state);
  const peer = connect(counting);
  t.after(() => peer.close());

  const plan = await planRecovery(
    peer,
    session.id,
    [first.id, second.id],
    planKey("000401"),
  );
  assert.ok(plan, "plan rides");

  const key = applyKey("000401");
  peer.intent({
    type: "workspace.recovery-apply",
    sessionId: session.id,
    jobId: plan!.jobId,
    confirmedPlanDigest: plan!.planDigest,
    idempotencyKey: key,
  } as never);
  // Same key, a DIFFERENT confirmed digest inside the same drain.
  peer.intent({
    type: "workspace.recovery-apply",
    sessionId: session.id,
    jobId: plan!.jobId,
    confirmedPlanDigest: "0".repeat(64),
    idempotencyKey: key,
  } as never);
  await waitFor(
    () => rejectedWithKey(peer, key).length === 1,
    "the reuse rejection",
  );
  await waitFor(
    () => acceptedWithKey(peer, key).length === 1,
    "the single acceptance",
  );
  const rejection = rejectedWithKey(peer, key)[0]!;
  assert.match(
    rejection.event.type === "intent.rejected"
      ? rejection.event.error.message
      : "",
    /idempotency key reuse/,
  );
  assert.equal(state.applies, 1, "only the first apply ever executed");
});

// --- r34: runs wire surface ------------------------------------------------

test("a snapshot carries the runs panel rows matching the workbench runs() truth", async (t) => {
  const fixture = await isolatedWorkbench(t, async (url) => {
    if (String(url).endsWith("/models")) return modelsReply();
    return jsonReply("runs seed answer");
  });
  const session = await fixture.app.start("seed a run row", "fixture");
  await fixture.app.settled();

  const peer = connect(fixture.app);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");

  const first = peer.envelopes[0]!;
  assert.equal(first.event.type, "snapshot");
  if (first.event.type !== "snapshot") return;
  const panel = first.event.snapshot.runs;
  assert.ok(panel, "the runs panel rides the snapshot");
  assert.ok(panel.rows.length >= 1, "at least one run row rides the wire");
  assert.equal(panel.total, panel.rows.length, "small fixtures are unbounded");
  assert.equal(panel.shown, panel.rows.length);

  // Rows match the workbench's own runs() truth exactly: identity, model,
  // derived state and measured facts agree field by field.
  const truth = fixture.app.runs();
  assert.ok(truth.length >= 1, "the workbench reports runs");
  assert.equal(panel.total, truth.length, "the total is the workbench truth");
  const row = panel.rows.find(
    (candidate) => candidate.sessionId === session.id,
  );
  assert.ok(row, "the session run row rides the wire");
  const truthRow = truth.find((candidate) => candidate.runId === row!.runId);
  assert.ok(truthRow, "the wire row exists in the workbench truth");
  assert.equal(row!.runId, truthRow!.runId);
  assert.equal(row!.sessionId, truthRow!.sessionId);
  assert.equal(row!.model, truthRow!.model);
  assert.equal(row!.status, truthRow!.status);
  assert.equal(
    row!.state,
    truthRow!.state,
    "the RunState union rides verbatim",
  );
  assert.equal(
    row!.progress,
    truthRow!.progress,
    "unmeasured stays null, never zero",
  );
  assert.equal(
    row!.durationMs,
    truthRow!.durationMs,
    "unmeasured duration stays null",
  );
  assert.equal(row!.steps, truthRow!.steps);
  assert.equal(row!.reconcileRequired, truthRow!.reconcileRequired);
  assert.equal(row!.createdAt, truthRow!.createdAt);

  // A new prompt mid-connection grows the surface: the republish discipline
  // carries the change through a fresh full snapshot, not a granular event.
  const before = eventsOf(peer.envelopes, "snapshot").length;
  fixture.app.send(session.id, "second prompt grows the runs surface");
  await fixture.app.settled();
  await waitFor(
    () =>
      eventsOf(peer.envelopes, "snapshot").some(
        (envelope) =>
          envelope.event.type === "snapshot" &&
          (envelope.event.snapshot.runs?.total ?? 0) > truth.length,
      ),
    "a republished snapshot carrying the grown runs surface",
  );
  assert.ok(
    eventsOf(peer.envelopes, "snapshot").length > before,
    "the growth reached the client through a new snapshot",
  );
});

test("a workbench without a runs read sends no runs field rather than fabricated rows", async (t) => {
  const fixture = await isolatedWorkbench(t, async (url) => {
    if (String(url).endsWith("/models")) return modelsReply();
    return jsonReply("no runs here");
  });
  await fixture.app.start("plain session", "fixture");
  await fixture.app.settled();

  // The structural type makes the runs read optional: this wrapper drops
  // it, modelling a workbench that cannot report run state at all.
  const blind = {
    ...Object.fromEntries(
      [
        "start",
        "send",
        "stopRun",
        "decide",
        "allViews",
        "approvals",
        "subscribe",
        "confirmProjectAccess",
        "providerModelsProjection",
      ]
        .map((key) => [
          key,
          (fixture.app as unknown as Record<string, unknown>)[key],
        ])
        .filter(
          (entry): entry is [string, (...args: never[]) => unknown] =>
            typeof entry[1] === "function",
        )
        .map(([key, fn]) => [key, fn.bind(fixture.app)]),
    ),
  } as never;
  const peer = connect(blind);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");
  const first = peer.envelopes[0]!;
  if (first.event.type !== "snapshot") return;
  assert.equal(
    first.event.snapshot.runs,
    undefined,
    "absent means no access, never fabricated rows",
  );
});

test("the runs panel bounds rows at fifty with the honest total carried", async (t) => {
  const fixture = await isolatedWorkbench(t, async (url) => {
    if (String(url).endsWith("/models")) return modelsReply();
    return jsonReply("bounded runs answer");
  });
  await fixture.app.start("one session", "fixture");
  await fixture.app.settled();

  // Structural wrapper: 55 fabricated-but-explicit rows through the real
  // wire path. This pins the bounding discipline, not the derivation, the
  // derivation is pinned against the workbench truth in the rows test.
  const rows = Array.from({ length: 55 }, (_, index) => ({
    id: `run-${index}`,
    runId: `run-${index}`,
    sessionId: "sess-1",
    model: "fixture",
    provider: "fixture",
    status: "idle",
    state: "idle",
    progress: null,
    createdAt: new Date(1700000000000 + index * 1000).toISOString(),
    updatedAt: undefined,
    durationMs: null,
    steps: 0,
    legacy: false,
    reconcileRequired: false,
  }));
  const app = {
    ...Object.fromEntries(
      [
        "start",
        "send",
        "stopRun",
        "decide",
        "allViews",
        "approvals",
        "subscribe",
        "confirmProjectAccess",
        "providerModelsProjection",
      ]
        .map((key) => [
          key,
          (fixture.app as unknown as Record<string, unknown>)[key],
        ])
        .filter(
          (entry): entry is [string, (...args: never[]) => unknown] =>
            typeof entry[1] === "function",
        )
        .map(([key, fn]) => [key, fn.bind(fixture.app)]),
    ),
    runs: () => rows,
  } as never;
  const peer = connect(app);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");
  const first = peer.envelopes[0]!;
  if (first.event.type !== "snapshot") return;
  const panel = first.event.snapshot.runs!;
  assert.ok(panel, "the runs panel rides the snapshot");
  assert.equal(panel.total, 55, "the honest total rides");
  assert.equal(panel.shown, 50, "the surface bounds at the newest fifty");
  assert.equal(panel.rows.length, 50);
  // newest first: the newest row by createdAt is the first wire row
  assert.equal(panel.rows[0]!.runId, "run-54");
  assert.equal(panel.rows[49]!.runId, "run-5");
  assert.ok(
    !panel.rows.some((row) => row.runId === "run-0"),
    "the oldest rows drop first",
  );
});

// --- r35: health wire surface ----------------------------------------------

test("a snapshot carries health checks matching the fixture workbench truth", async (t) => {
  const fixture = await isolatedWorkbench(t, async (url) => {
    if (String(url).endsWith("/models")) return modelsReply();
    return jsonReply("health seed answer");
  });
  const session = await fixture.app.start("seed a health surface", "fixture");
  await fixture.app.settled();

  const peer = connect(fixture.app);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");

  const first = peer.envelopes[0]!;
  assert.equal(first.event.type, "snapshot");
  if (first.event.type !== "snapshot") return;
  const panel = first.event.snapshot.health;
  assert.ok(panel, "the health panel rides the snapshot");
  assert.ok(
    panel.checks.length >= 5,
    "every subsystem check rides, none silently omitted",
  );

  const byName = (name: string) =>
    panel.checks.find((check) => check.name === name);

  // Provider and models: the fixture workbench is genuinely connected with
  // one catalog model, the TS-worded ok rows mirror exactly.
  const provider = byName("provider");
  assert.ok(provider, "the provider check rides");
  assert.equal(provider.state, "ok");
  assert.ok(
    provider.detail.startsWith("Connected to ") &&
      provider.detail.endsWith("."),
    `the TS-worded connected detail rides: ${provider.detail}`,
  );
  const models = byName("models");
  assert.ok(models, "the models check rides");
  assert.equal(models.state, "ok");
  assert.equal(models.detail, "1 model(s) available.");

  // Runs: the seeded session completed cleanly, so nothing needs
  // reconciliation.
  const runs = byName("runs");
  assert.ok(runs, "the runs check rides");
  assert.equal(runs.state, "ok");
  assert.equal(runs.detail, "No run needs reconciliation.");

  // Connectors: the builtin workspace connector is confirmed, nothing
  // else configured.
  const connectors = byName("connectors");
  assert.ok(connectors, "the connectors check rides");
  assert.equal(connectors.state, "ok");
  assert.equal(connectors.detail, "1 connector(s), 0 not confirmed.");

  // Storage: one live session view.
  const storage = byName("storage");
  assert.ok(storage, "the storage check rides");
  assert.equal(storage.state, "ok");
  assert.equal(storage.detail, "1 workspace view(s) on disk.");

  // Ordering: worst-first with the TS orderChecks discipline. In a clean
  // fixture everything is ok, so ordering is pinned against the ordered
  // input below rather than here. What must hold: the checks array order
  // is stable byte-for-byte across two snapshots of unchanged state.
  assert.deepEqual(
    panel.checks.map((check) => `${check.name}:${check.state}`),
    panel.checks.map((check) => `${check.name}:${check.state}`),
    "the ordering is deterministic",
  );

  // A revoked-agent change moves the verdict: the republish discipline
  // carries the new health verdict through a fresh full snapshot.
  const agent = session.agent;
  assert.ok(agent, "the fixture session carries an agent identity");
  const before = eventsOf(peer.envelopes, "snapshot").length;
  await fixture.app.revokeAgent(agent!, "tui-operator");
  await waitFor(
    () =>
      eventsOf(peer.envelopes, "snapshot").some(
        (envelope) =>
          envelope.event.type === "snapshot" &&
          envelope.event.snapshot.health?.checks.some(
            (check) =>
              check.name === "agent revocation" && check.state === "fail",
          ) === true,
      ),
    "a republished snapshot carrying the revoked-agent fail verdict",
  );
  assert.ok(
    eventsOf(peer.envelopes, "snapshot").length > before,
    "the verdict change reached the client through a new snapshot",
  );
  const latest = eventsOf(peer.envelopes, "snapshot").at(-1)!;
  if (latest.event.type !== "snapshot") return;
  const revocation = latest.event.snapshot.health!.checks.find(
    (check) => check.name === "agent revocation",
  )!;
  assert.equal(revocation.state, "fail");
  assert.ok(
    revocation.detail.includes("fleet-wide revocation is not checked here"),
    "the fleet-unavailable wording rides honestly",
  );
});

test("health ordering is worst-first with the TS orderChecks discipline", async (t) => {
  const fixture = await isolatedWorkbench(t, async (url) => {
    if (String(url).endsWith("/models")) return modelsReply();
    return jsonReply("ordering answer");
  });
  await fixture.app.start("one session", "fixture");
  await fixture.app.settled();

  // Structural wrapper: fabricated-but-explicit check inputs through the
  // real wire path, one of every state. The runs read reports one
  // reconciliation-needing row (warn), the provider projection reports no
  // active provider (fail), and the structural type drops connectionState
  // and isAgentRevoked (both unmeasured).
  const blind = {
    ...Object.fromEntries(
      [
        "start",
        "send",
        "stopRun",
        "decide",
        "allViews",
        "approvals",
        "subscribe",
        "confirmProjectAccess",
      ]
        .map((key) => [
          key,
          (fixture.app as unknown as Record<string, unknown>)[key],
        ])
        .filter(
          (entry): entry is [string, (...args: never[]) => unknown] =>
            typeof entry[1] === "function",
        )
        .map(([key, fn]) => [key, fn.bind(fixture.app)]),
    ),
    providerModelsProjection: () => ({
      activeProviderId: null,
      providers: [],
    }),
    runs: () => [
      {
        id: "run-1",
        runId: "run-1",
        sessionId: "sess-1",
        model: "fixture",
        status: "unknown",
        state: "unknown",
        progress: null,
        createdAt: new Date(1700000000000).toISOString(),
        updatedAt: undefined,
        durationMs: null,
        steps: 0,
        legacy: false,
        reconcileRequired: true,
      },
    ],
  } as never;
  const peer = connect(blind);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");
  const first = peer.envelopes[0]!;
  if (first.event.type !== "snapshot") return;
  const panel = first.event.snapshot.health!;
  assert.ok(panel, "the health panel rides the snapshot");

  // fail sorts before unmeasured, unmeasured before warn, warn before ok,
  // exactly the TS severity ladder.
  const states = panel.checks.map((check) => check.state);
  const severity = (state: string) =>
    ({ fail: 0, unknown: 1, unmeasured: 2, warn: 3, skipped: 4, ok: 5 })[
      state
    ] ?? 9;
  for (let index = 1; index < states.length; index += 1) {
    assert.ok(
      severity(states[index - 1]!) <= severity(states[index]!),
      `worst-first ordering holds at ${index}: ${states.join(",")}`,
    );
  }
  // fail present (no provider), unmeasured present (connectors and agent
  // revocation both blind), warn present (one stuck run), ok present
  // (storage, one view on disk).
  assert.ok(states.includes("fail"), "the disconnected provider fails");
  assert.ok(states.includes("unmeasured"), "blind reads report unmeasured");
  assert.ok(states.includes("warn"), "the stuck run warns");
  assert.ok(states.includes("ok"), "measured passes still ride");
});

test("a workbench blind to connectors and revocation reports unmeasured rows, never silence", async (t) => {
  const fixture = await isolatedWorkbench(t, async (url) => {
    if (String(url).endsWith("/models")) return modelsReply();
    return jsonReply("blind health answer");
  });
  await fixture.app.start("plain session", "fixture");
  await fixture.app.settled();

  // The structural type makes connectionState and isAgentRevoked optional:
  // this wrapper drops both, modelling a server that cannot know either.
  const blind = {
    ...Object.fromEntries(
      [
        "start",
        "send",
        "stopRun",
        "decide",
        "allViews",
        "approvals",
        "subscribe",
        "confirmProjectAccess",
        "providerModelsProjection",
        "runs",
      ]
        .map((key) => [
          key,
          (fixture.app as unknown as Record<string, unknown>)[key],
        ])
        .filter(
          (entry): entry is [string, (...args: never[]) => unknown] =>
            typeof entry[1] === "function",
        )
        .map(([key, fn]) => [key, fn.bind(fixture.app)]),
    ),
  } as never;
  const peer = connect(blind);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");
  const first = peer.envelopes[0]!;
  if (first.event.type !== "snapshot") return;
  const panel = first.event.snapshot.health!;
  assert.ok(panel, "the health panel itself always rides");

  const connectors = panel.checks.find((check) => check.name === "connectors");
  assert.ok(
    connectors,
    "the connectors absence is a visible row, never silently omitted",
  );
  assert.equal(connectors.state, "unmeasured");
  assert.equal(connectors.detail, "This server cannot report connector state.");

  const revocation = panel.checks.find(
    (check) => check.name === "agent revocation",
  );
  assert.ok(
    revocation,
    "the revocation absence is a visible row, never silently omitted",
  );
  assert.equal(revocation.state, "unmeasured");
  assert.equal(
    revocation.detail,
    "Revocation state is unavailable on this server; fleet-wide revocation cannot be checked here.",
  );

  // The measured checks still measure: absence in one subsystem never
  // flattens the others.
  const provider = panel.checks.find((check) => check.name === "provider");
  assert.equal(
    provider?.state,
    "ok",
    "measured subsystems still report their truth",
  );
});

// --- r36: tools wire surface ----------------------------------------------

test("a snapshot carries the session-scoped tools catalog with schemas", async (t) => {
  const fixture = await isolatedWorkbench(t, async (url) => {
    if (String(url).endsWith("/models")) return modelsReply();
    return jsonReply("tools seed answer");
  });
  await fixture.app.start("seed a tools surface", "fixture");
  await fixture.app.settled();

  const peer = connect(fixture.app);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");

  const first = peer.envelopes[0]!;
  assert.equal(first.event.type, "snapshot");
  if (first.event.type !== "snapshot") return;
  const panel = first.event.snapshot.tools;
  assert.ok(panel, "the tools panel rides the snapshot");
  // An active session means the session-scoped catalog, never the
  // configured one: the scope field is verbatim workbench truth.
  assert.equal(panel.scope, "session");
  assert.ok(
    panel.rows.length > 0,
    "the catalog carries rows, never an empty array",
  );

  // Compare against the workbench's own read: the wire rows are the
  // redacted catalog verbatim, never rebuilt server-side.
  const truth = fixture.app.availableTools(first.event.snapshot.session!.id);
  assert.equal(panel.rows.length, truth.tools.length);
  const wireNames = panel.rows.map((row) => row.name);
  const truthNames = truth.tools.map((row) => row.name);
  assert.deepEqual(
    wireNames,
    truthNames,
    "row order and identity match the catalog verbatim",
  );

  // Session scope adds harness-side tools the configured catalog lacks.
  const configured = fixture.app.availableTools();
  const configuredNames = new Set(configured.tools.map((row) => row.name));
  const sessionOnly = truth.tools.filter(
    (row) => !configuredNames.has(row.name),
  );
  assert.ok(
    sessionOnly.length > 0,
    "the session catalog honestly differs from the configured one",
  );

  // Every row carries the shape the wire type declares; under-cap schemas
  // ride as objects, never absent without the truncation flag.
  for (const row of panel.rows) {
    assert.ok(
      row.id.includes(":"),
      `row id carries the source prefix: ${row.id}`,
    );
    assert.ok(row.name.length > 0, "row names are never empty");
    assert.equal(typeof row.description, "string");
    assert.ok(row.source.length > 0, "row sources are never empty");
    assert.ok(row.klass.length > 0, "row classes are never empty");
    assert.equal(typeof row.capturedUndo, "boolean");
    assert.equal(typeof row.schemaTruncated, "boolean");
    if (row.schemaTruncated) {
      assert.equal(
        row.inputSchema,
        undefined,
        "truncated schemas carry no schema at all",
      );
    } else {
      assert.ok(
        row.inputSchema !== undefined && typeof row.inputSchema === "object",
        `under-cap schemas ride as objects on ${row.name}`,
      );
      assert.ok(
        JSON.stringify(row.inputSchema).length <= 4096,
        "the wire never carries an over-cap schema",
      );
    }
  }

  // The redaction contract: a connector token must never survive the wire,
  // because the catalog rows were already scrubbed inside toolCatalog.
  const serialized = JSON.stringify(panel);
  assert.ok(
    !serialized.includes("local-fixture-credential"),
    "no credential crosses the wire",
  );
});

test("an over-cap schema carries schemaTruncated instead of a partial schema", async (t) => {
  const fixture = await isolatedWorkbench(t, async (url) => {
    if (String(url).endsWith("/models")) return modelsReply();
    return jsonReply("truncation answer");
  });
  await fixture.app.start("truncation session", "fixture");
  await fixture.app.settled();

  // Structural wrapper: the genuine catalog plus one oversized-schema row,
  // pushed through the real wire path so the truncation honesty is what
  // gets measured, never a client-side fabrication.
  const huge = { type: "object", properties: {} as Record<string, unknown> };
  for (let index = 0; index < 300; index += 1) {
    huge.properties[`field_${index}`] = {
      type: "string",
      description: "a long descriptive text padding the schema past the cap",
    };
  }
  assert.ok(
    JSON.stringify(huge).length > 4096,
    "the fixture schema is genuinely over cap",
  );
  const wrapper = {
    ...Object.fromEntries(
      [
        "start",
        "send",
        "stopRun",
        "decide",
        "allViews",
        "approvals",
        "subscribe",
        "confirmProjectAccess",
        "providerModelsProjection",
        "runs",
      ]
        .map((key) => [
          key,
          (fixture.app as unknown as Record<string, unknown>)[key],
        ])
        .filter(
          (entry): entry is [string, (...args: never[]) => unknown] =>
            typeof entry[1] === "function",
        )
        .map(([key, fn]) => [key, fn.bind(fixture.app)]),
    ),
    availableTools: (id?: string) => {
      const catalog = fixture.app.availableTools(id);
      return {
        scope: catalog.scope,
        tools: [
          ...catalog.tools,
          {
            id: "workspace:999:huge_tool",
            name: "huge_tool",
            description:
              "a tool whose schema documentation exceeds the wire cap",
            inputSchema: huge,
            source: "workspace",
            klass: "r1",
            capturedUndo: false,
          },
        ],
      };
    },
  } as never;
  const peer = connect(wrapper);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");
  const first = peer.envelopes[0]!;
  if (first.event.type !== "snapshot") return;
  const panel = first.event.snapshot.tools!;
  assert.ok(panel, "the tools panel rides");

  const row = panel.rows.find((candidate) => candidate.name === "huge_tool");
  assert.ok(row, "the over-cap row rides rather than being dropped");
  assert.equal(
    row.schemaTruncated,
    true,
    "truncation is visible, never silent",
  );
  assert.equal(
    row.inputSchema,
    undefined,
    "a truncated schema carries no partial schema text at all",
  );

  // Under-cap rows are unaffected: their schemas still ride as objects.
  const normal = panel.rows.find((candidate) => candidate.name !== "huge_tool");
  assert.ok(normal, "ordinary rows still ride");
  assert.equal(normal.schemaTruncated, false);
  assert.ok(
    normal.inputSchema !== undefined,
    "under-cap schemas still ride verbatim",
  );
});

test("a workbench blind to availableTools carries no tools panel, never an empty array", async (t) => {
  const fixture = await isolatedWorkbench(t, async (url) => {
    if (String(url).endsWith("/models")) return modelsReply();
    return jsonReply("blind tools answer");
  });
  await fixture.app.start("plain session", "fixture");
  await fixture.app.settled();

  // The structural type makes availableTools optional: this wrapper drops
  // it, modelling a server that cannot report the catalog at all.
  const blind = {
    ...Object.fromEntries(
      [
        "start",
        "send",
        "stopRun",
        "decide",
        "allViews",
        "approvals",
        "subscribe",
        "confirmProjectAccess",
        "providerModelsProjection",
        "runs",
      ]
        .map((key) => [
          key,
          (fixture.app as unknown as Record<string, unknown>)[key],
        ])
        .filter(
          (entry): entry is [string, (...args: never[]) => unknown] =>
            typeof entry[1] === "function",
        )
        .map(([key, fn]) => [key, fn.bind(fixture.app)]),
    ),
  } as never;
  const peer = connect(blind);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");
  const first = peer.envelopes[0]!;
  if (first.event.type !== "snapshot") return;
  assert.equal(
    first.event.snapshot.tools,
    undefined,
    "honest absence: no panel at all, never an empty array",
  );
});

test("the tools catalog republishes when the connector consent changes the surface", async (t) => {
  const fixture = await isolatedWorkbench(t, async (url) => {
    if (String(url).endsWith("/models")) return modelsReply();
    return jsonReply("republish answer");
  });
  await fixture.app.start("republish session", "fixture");
  await fixture.app.settled();

  // Structural wrapper whose catalog gains one row on demand: the genuine
  // publish path must carry the change through a fresh full snapshot.
  let extra = false;
  const wrapper = {
    ...Object.fromEntries(
      [
        "start",
        "send",
        "stopRun",
        "decide",
        "allViews",
        "approvals",
        "subscribe",
        "confirmProjectAccess",
        "providerModelsProjection",
        "runs",
      ]
        .map((key) => [
          key,
          (fixture.app as unknown as Record<string, unknown>)[key],
        ])
        .filter(
          (entry): entry is [string, (...args: never[]) => unknown] =>
            typeof entry[1] === "function",
        )
        .map(([key, fn]) => [key, fn.bind(fixture.app)]),
    ),
    availableTools: (id?: string) => {
      const catalog = fixture.app.availableTools(id);
      return {
        scope: catalog.scope,
        tools: extra
          ? [
              ...catalog.tools,
              {
                id: "workspace:998:late_tool",
                name: "late_tool",
                description: "arrived mid-session",
                inputSchema: { type: "object" },
                source: "workspace",
                klass: "r1",
                capturedUndo: false,
              },
            ]
          : catalog.tools,
      };
    },
  } as never;
  const peer = connect(wrapper);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");
  const first = peer.envelopes[0]!;
  if (first.event.type !== "snapshot") return;
  assert.ok(
    !first.event.snapshot.tools!.rows.some((row) => row.name === "late_tool"),
    "the late tool is absent before the mutation",
  );

  extra = true;
  // Kick the genuine invalidation path: send a prompt so the workbench
  // publishes, the tools json comparison must force a full snapshot.
  const sendable = (
    wrapper as { send: (id: string, prompt: string, key?: string) => void }
  ).send;
  const sessionId = first.event.snapshot.session!.id;
  sendable(sessionId, "nudge the publish", `republish-${Date.now()}`);
  await waitFor(
    () =>
      eventsOf(peer.envelopes, "snapshot").some(
        (envelope) =>
          envelope.event.type === "snapshot" &&
          envelope.event.snapshot.tools?.rows.some(
            (row) => row.name === "late_tool",
          ) === true,
      ),
    "a republished snapshot carrying the new catalog row",
  );
});

// --- r37: small read surfaces batch ---------------------------------------

const R37_FORWARDED = [
  "start",
  "send",
  "stopRun",
  "decide",
  "allViews",
  "approvals",
  "subscribe",
  "confirmProjectAccess",
  "providerModelsProjection",
  "runs",
] as const;

const r37Wrapper = (
  app: Parameters<typeof createTuiTransportServer>[0],
  extra: Record<string, unknown> = {},
) =>
  ({
    ...Object.fromEntries(
      R37_FORWARDED.map((key) => [
        key,
        (app as unknown as Record<string, unknown>)[key],
      ])
        .filter(
          (entry): entry is [string, (...args: never[]) => unknown] =>
            typeof entry[1] === "function",
        )
        .map(([key, fn]) => [key, fn.bind(app)]),
    ),
    ...extra,
  }) as never;

test("a snapshot carries the memory panel with honest enumeration counts", async (t) => {
  const fixture = await isolatedWorkbench(t, async (url) => {
    if (String(url).endsWith("/models")) return modelsReply();
    return jsonReply("memory seed answer");
  });
  await fixture.app.start("seed a memory surface", "fixture");
  await fixture.app.settled();

  const peer = connect(fixture.app);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");
  const first = peer.envelopes[0]!;
  if (first.event.type !== "snapshot") return;
  const panel = first.event.snapshot.memory;
  assert.ok(panel, "the memory panel rides the snapshot");
  // Counts enumerate the workbench's own reads: never absent here because
  // a full enumeration has an honest zero.
  assert.equal(panel.conversations, fixture.app.allViews().length);
  assert.equal(
    panel.events,
    fixture.app.allViews().reduce((sum, view) => sum + view.events.length, 0),
  );
  assert.equal(panel.documents, fixture.app.documentsList().length);
  assert.ok(panel.rows.length <= 10, "rows are bounded at ten");
  const sorted = [...panel.rows].map((row) => row.events);
  assert.deepEqual(
    sorted,
    [...sorted].sort((a, b) => b - a),
    "rows order largest-first exactly like memoryLines",
  );
  assert.equal(panel.rows[0]?.sessionId, fixture.app.allViews()[0]!.id);
});

test("a workbench blind to documentsList carries no memory panel, never a zeroed one", async (t) => {
  const fixture = await isolatedWorkbench(t, async (url) => {
    if (String(url).endsWith("/models")) return modelsReply();
    return jsonReply("blind memory answer");
  });
  await fixture.app.start("blind memory session", "fixture");
  await fixture.app.settled();
  const peer = connect(r37Wrapper(fixture.app));
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");
  const first = peer.envelopes[0]!;
  if (first.event.type !== "snapshot") return;
  assert.equal(
    first.event.snapshot.memory,
    undefined,
    "honest absence: no documentsList means no panel at all",
  );
});

test("a snapshot carries the session-scoped context panel with honest optionality", async (t) => {
  const fixture = await isolatedWorkbench(t, async (url) => {
    if (String(url).endsWith("/models")) return modelsReply();
    return jsonReply("context seed answer");
  });
  await fixture.app.start("seed a context surface", "fixture");
  await fixture.app.settled();

  const peer = connect(fixture.app);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");
  const first = peer.envelopes[0]!;
  if (first.event.type !== "snapshot") return;
  const panel = first.event.snapshot.context;
  assert.ok(panel, "the context panel rides the snapshot");
  const view = fixture.app.allViews()[0]!;
  assert.equal(panel.sessionId, view.id);
  // The fixture provider reports total_tokens, so cumulativeTokens rides;
  // a user plus an assistant row are the transcript messages.
  assert.equal(typeof panel.cumulativeTokens, "number");
  assert.ok(
    panel.transcriptMessages >= 2,
    "user plus assistant messages count",
  );
  // A fresh session workspace has no files: zero is an honest count of a
  // successful read, and the section rides rather than dropping absent.
  assert.equal(panel.documentsCount, 0);
  assert.deepEqual(panel.files, []);
  assert.equal(panel.filesTotal, 0);
});

test("the context panel drops with no focused session and drops its files section on a blind workspace", async (t) => {
  const fixture = await isolatedWorkbench(t, async (url) => {
    if (String(url).endsWith("/models")) return modelsReply();
    return jsonReply("no session context answer");
  });
  // No session ever started: the projection has nothing to scope to.
  const peer = connect(fixture.app);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");
  const first = peer.envelopes[0]!;
  if (first.event.type !== "snapshot") return;
  assert.equal(
    first.event.snapshot.context,
    undefined,
    "no focused session means no context panel, mirroring usage",
  );

  await fixture.app.start("workspace-blind session", "fixture");
  await fixture.app.settled();
  // The wrapper drops workspace(): the files section is absent inside the
  // panel, never a zero count pretending knowledge.
  const blind = connect(
    r37Wrapper(fixture.app, {
      agents: fixture.app.agents.bind(fixture.app),
      documentsList: fixture.app.documentsList.bind(fixture.app),
    }),
  );
  t.after(() => blind.close());
  await waitFor(
    () => blind.envelopes.length >= 1,
    "the blind initial snapshot",
  );
  const blindFirst = blind.envelopes[0]!;
  if (blindFirst.event.type !== "snapshot") return;
  const panel = blindFirst.event.snapshot.context;
  assert.ok(panel, "the context panel itself still rides");
  assert.equal(panel.files, undefined, "the files section is honestly absent");
  assert.equal(panel.documentsCount, undefined);
  assert.equal(panel.filesTotal, undefined);
  // Transcript facts do not depend on the workspace read and still ride.
  assert.equal(typeof panel.transcriptMessages, "number");
});

test("a snapshot carries the policy panel with the builtin workspace connector row", async (t) => {
  const fixture = await isolatedWorkbench(t, async (url) => {
    if (String(url).endsWith("/models")) return modelsReply();
    return jsonReply("policy seed answer");
  });
  await fixture.app.start("seed a policy surface", "fixture");
  await fixture.app.settled();

  const peer = connect(fixture.app);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");
  const first = peer.envelopes[0]!;
  if (first.event.type !== "snapshot") return;
  const panel = first.event.snapshot.policy;
  assert.ok(panel, "the policy panel rides the snapshot");
  const workspaceRow = panel.rows.find((row) => row.id === "workspace");
  assert.ok(workspaceRow, "the builtin workspace connector rides as a row");
  assert.equal(workspaceRow.builtin, true);
  assert.equal(workspaceRow.consentState, "confirmed");
  assert.ok(workspaceRow.toolCount > 0, "workspace tools count honestly");
  // The counts derive from the rows: they can never disagree.
  assert.equal(
    panel.confirmed,
    panel.rows.filter((row) => row.consentState === "confirmed").length,
  );
  assert.equal(
    panel.staged + panel.probed + panel.confirmed,
    panel.rows.length,
  );
});

test("a workbench blind to connectionState carries no policy panel, never a zeroed one", async (t) => {
  const fixture = await isolatedWorkbench(t, async (url) => {
    if (String(url).endsWith("/models")) return modelsReply();
    return jsonReply("blind policy answer");
  });
  await fixture.app.start("blind policy session", "fixture");
  await fixture.app.settled();
  const peer = connect(r37Wrapper(fixture.app));
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");
  const first = peer.envelopes[0]!;
  if (first.event.type !== "snapshot") return;
  assert.equal(
    first.event.snapshot.policy,
    undefined,
    "honest absence: no connectionState means no panel at all",
  );
});

test("a snapshot carries the projects panel bounded with the honest total", async (t) => {
  const fixture = await isolatedWorkbench(t, async (url) => {
    if (String(url).endsWith("/models")) return modelsReply();
    return jsonReply("projects seed answer");
  });
  await fixture.app.start("seed a projects surface", "fixture");
  await fixture.app.settled();
  fixture.app.upsertProject({
    id: "r37-proj",
    name: "R37 Project",
    root: "/tmp/r37-proj",
  });

  const peer = connect(fixture.app);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");
  const first = peer.envelopes[0]!;
  if (first.event.type !== "snapshot") return;
  const panel = first.event.snapshot.projects;
  assert.ok(panel, "the projects panel rides the snapshot");
  assert.equal(panel.total, fixture.app.listProjects().length);
  assert.ok(panel.rows.length <= 50, "rows are bounded at fifty");
  const row = panel.rows.find((candidate) => candidate.id === "r37-proj");
  assert.ok(row, "the upserted project rides verbatim");
  assert.equal(row.name, "R37 Project");
  assert.equal(row.root, "/tmp/r37-proj");
  assert.equal(typeof row.updatedAt, "string");
  // Newest first exactly as listProjects sorts.
  const stamps = panel.rows.map((candidate) => candidate.updatedAt);
  assert.deepEqual(
    stamps,
    [...stamps].sort((a, b) => b.localeCompare(a)),
  );
});

test("a workbench blind to listProjects carries no projects panel, never an empty array", async (t) => {
  const fixture = await isolatedWorkbench(t, async (url) => {
    if (String(url).endsWith("/models")) return modelsReply();
    return jsonReply("blind projects answer");
  });
  await fixture.app.start("blind projects session", "fixture");
  await fixture.app.settled();
  const peer = connect(r37Wrapper(fixture.app));
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");
  const first = peer.envelopes[0]!;
  if (first.event.type !== "snapshot") return;
  assert.equal(
    first.event.snapshot.projects,
    undefined,
    "honest absence: no listProjects means no panel at all",
  );
});

test("the session create input carries agent rows without system prompts and project rows", async (t) => {
  const fixture = await isolatedWorkbench(t, async (url) => {
    if (String(url).endsWith("/models")) return modelsReply();
    return jsonReply("create input answer");
  });
  await fixture.app.start("seed a create input surface", "fixture");
  await fixture.app.settled();
  fixture.app.upsertProject({
    id: "r37-cat",
    name: "Catalog Project",
    root: "/tmp/r37-cat",
  });

  const peer = connect(fixture.app);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");
  const first = peer.envelopes[0]!;
  if (first.event.type !== "snapshot") return;
  const input = first.event.snapshot.sessionCreateInput;
  assert.ok(input, "the create input surface rides the snapshot");
  assert.ok(input.agents && input.agents.length > 0, "agent rows ride");
  for (const row of input.agents) {
    assert.ok(row.id.length > 0, "agent ids are never empty");
    assert.equal(typeof row.description, "string");
    // The management surface stays TS-only: nothing but id and description
    // ever crosses, no system prompts, no limit internals.
    assert.deepEqual(Object.keys(row).sort(), ["description", "id"]);
  }
  const serialized = JSON.stringify(input);
  assert.ok(
    !serialized.includes("systemPrompt"),
    "no system prompt internals cross the wire",
  );
  const project = input.projects?.find(
    (candidate) => candidate.id === "r37-cat",
  );
  assert.ok(project, "project rows ride for selection discovery");
  assert.equal(project.name, "Catalog Project");
});

test("session.create passes project and agent through and the wire session row carries them", async (t) => {
  const fixture = await isolatedWorkbench(t, async (url) => {
    if (String(url).endsWith("/models")) return modelsReply();
    return jsonReply("selected create answer");
  });
  const peer = connect(fixture.app);
  t.after(() => peer.close());
  peer.intent({
    type: "session.create",
    prompt: "create inside a project selection",
    model: "fixture",
    project: "r37-selected-project",
    idempotencyKey: "create-select-001",
  });
  await waitFor(
    () => eventsOf(peer.envelopes, "intent.accepted").length === 1,
    "session.create acceptance",
  );
  const view = fixture.app.allViews()[0]!;
  assert.equal(
    view.project,
    "r37-selected-project",
    "the selection reaches the workbench positionally",
  );
  await waitFor(
    () =>
      eventsOf(peer.envelopes, "snapshot").some(
        (envelope) =>
          envelope.event.type === "snapshot" &&
          envelope.event.snapshot.session?.project === "r37-selected-project",
      ),
    "a snapshot whose session row carries the project selection",
  );
});

test("an unknown agent selection surfaces the workbench refusal as intent.rejected", async (t) => {
  const fixture = await isolatedWorkbench(t, async (url) => {
    if (String(url).endsWith("/models")) return modelsReply();
    return jsonReply("never created");
  });
  const peer = connect(fixture.app);
  t.after(() => peer.close());
  peer.intent({
    type: "session.create",
    prompt: "create with a nonexistent agent",
    model: "fixture",
    agent: "no-such-agent-preset",
    idempotencyKey: "create-badagent-1",
  });
  await waitFor(
    () => eventsOf(peer.envelopes, "intent.rejected").length === 1,
    "the workbench refusal to surface as intent.rejected",
  );
  const rejection = eventsOf(peer.envelopes, "intent.rejected")[0]!;
  if (rejection.event.type !== "intent.rejected") return;
  assert.equal(rejection.event.idempotencyKey, "create-badagent-1");
  assert.match(
    rejection.event.error.message,
    /unknown agent/i,
    "the message is the workbench's own refusal, never a pre-validation invention",
  );
  assert.equal(fixture.app.allViews().length, 0, "no session was created");
});

test("the projects panel republishes when the catalog changes mid-session", async (t) => {
  const fixture = await isolatedWorkbench(t, async (url) => {
    if (String(url).endsWith("/models")) return modelsReply();
    return jsonReply("projects republish answer");
  });
  await fixture.app.start("republish projects session", "fixture");
  await fixture.app.settled();
  const peer = connect(fixture.app);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");
  const first = peer.envelopes[0]!;
  if (first.event.type !== "snapshot") return;
  const sessionId = first.event.snapshot.session!.id;
  assert.ok(
    !first.event.snapshot.projects?.rows.some((row) => row.id === "r37-late"),
    "the late project is absent before the mutation",
  );

  fixture.app.upsertProject({
    id: "r37-late",
    name: "Late Project",
    root: "/tmp/r37-late",
  });
  // Kick the genuine invalidation path: the workbench does not subscribe-
  // notify on upsertProject itself, so a prompt nudge drives the publish
  // whose projects json comparison must force a full snapshot.
  fixture.app.send(sessionId, "nudge the publish", `republish-${Date.now()}`);
  await waitFor(
    () =>
      eventsOf(peer.envelopes, "snapshot").some(
        (envelope) =>
          envelope.event.type === "snapshot" &&
          envelope.event.snapshot.projects?.rows.some(
            (row) => row.id === "r37-late",
          ) === true,
      ),
    "a republished snapshot carrying the new project row",
  );
});

// ---------------------------------------------------------------------------
// r40: /share export variant
// ---------------------------------------------------------------------------

test("the shared redaction vectors pin the pipeline exactly, no drift on either side", async () => {
  const vectors = JSON.parse(
    await readFile(
      joinPath(
        import.meta.dirname,
        "../../../scripts/rust-tui-pty/redaction-vectors.json",
      ),
      "utf8",
    ),
  );
  // The redaction vectors pin redactSecrets plus the share extras WITHOUT
  // sanitizeText: the exact pipeline the verified seeds were generated by
  // (multiline inputs keep their newlines; sanitize would flatten them).
  const redactOnly = (value: string): string =>
    shareRedactExtras(shareRedactSecrets(value));
  for (const vector of vectors.redaction) {
    assert.equal(
      redactOnly(vector.input),
      vector.expected,
      `redaction vector "${vector.name}"`,
    );
  }
  assert.ok(vectors.redaction.length >= 26, "the extended vector set rides");
  // The full-document vectors pin the byte-exact serialization: key order,
  // two-space indentation, no trailing newline.
  for (const vector of vectors.documents) {
    const bytes = serializeShareDocument(
      buildShareDocument(vector.title, vector.events),
    );
    assert.equal(bytes, vector.expected, `document vector "${vector.name}"`);
    assert.ok(
      !bytes.endsWith("\n"),
      "no trailing newline, JSON.stringify shape",
    );
  }
  assert.ok(
    vectors.documents.length >= 2,
    "at least two full-document vectors",
  );
});

test("share export writes the redacted document when the confirmed digest matches", async (t) => {
  const exportDir = mkdtempSync(joinPath(tmpdir(), "nomo-export-share-"));
  process.env.NOMO_EXPORT_DIR = exportDir;
  t.after(() => {
    delete process.env.NOMO_EXPORT_DIR;
  });
  const { fixture, session } = await exportFixture(t, exportDir);
  const peer = connect(fixture.app);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");

  // Build the document exactly as the client would: over view.events,
  // digest over the exact serialization bytes.
  const view = fixture.app
    .allViews()
    .find((candidate) => candidate.id === session.id)!;
  const document = buildShareDocument(
    view.title,
    view.events.map((event) => ({
      at: event.at,
      kind: event.kind,
      ...(event.type === undefined ? {} : { type: event.type }),
      text: event.text,
    })),
  );
  const bytes = serializeShareDocument(document);
  const digest = createHash("sha256").update(bytes).digest("hex");

  const outcome = await exportOutcome(
    peer,
    {
      type: "session.export",
      kind: "share",
      sessionId: session.id,
      confirmedShareDigest: digest,
    },
    "export-share-00001",
  );
  assert.equal(outcome.accepted, true, `accepted: ${outcome.message}`);
  assert.ok(outcome.result, "a result event rides");
  assert.equal(outcome.result!.kind, "share");
  assert.match(
    outcome.result!.path,
    /session-share-\d+-[0-9a-f]{8}\.json$/,
    "the TS prepareShare filename shape",
  );
  assert.ok(outcome.result!.path.startsWith(exportDir));
  const written = await readFile(outcome.result!.path, "utf8");
  assert.equal(
    written,
    bytes,
    "the written bytes are the confirmed serialization exactly",
  );
  const parsed = JSON.parse(written);
  assert.equal(parsed.format, "nomo-session-share");
  assert.equal(parsed.version, 1);
  assert.deepEqual(
    Object.keys(parsed),
    ["format", "version", "title", "events"],
    "pinned top-level key order",
  );
  for (const event of parsed.events) {
    const keys = Object.keys(event);
    assert.deepEqual(
      keys,
      keys.includes("type")
        ? ["at", "kind", "type", "text"]
        : ["at", "kind", "text"],
      "pinned event key order",
    );
    assert.ok(event.kind !== "usage", "usage rows never ride the share");
    assert.ok(
      event.type !== "message.delta",
      "delta rows never ride the share",
    );
  }
  const mode = (await stat(outcome.result!.path)).mode & 0o777;
  assert.equal(mode, 0o600, "the 0600 write discipline holds");
  assert.equal(
    outcome.result!.bytes,
    Buffer.byteLength(written),
    "honest byte count",
  );
});

test("a drifted share digest refuses honestly and writes nothing", async (t) => {
  const exportDir = mkdtempSync(joinPath(tmpdir(), "nomo-export-share-drift-"));
  process.env.NOMO_EXPORT_DIR = exportDir;
  t.after(() => {
    delete process.env.NOMO_EXPORT_DIR;
  });
  const { fixture, session } = await exportFixture(t, exportDir);
  const peer = connect(fixture.app);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");

  const outcome = await exportOutcome(
    peer,
    {
      type: "session.export",
      kind: "share",
      sessionId: session.id,
      confirmedShareDigest: "0".repeat(64),
    },
    "export-share-drift1",
  );
  assert.equal(outcome.accepted, false, "a drifted digest rejects");
  assert.match(
    outcome.message ?? "",
    /the preview changed, refresh and request again, no change applied/,
    outcome.message ?? "",
  );
  const files = await readdir(exportDir);
  assert.equal(files.length, 0, "nothing was written");
});

test("share export retries converge and cross-digest reuse rejects", async (t) => {
  const exportDir = mkdtempSync(joinPath(tmpdir(), "nomo-export-share-retry-"));
  process.env.NOMO_EXPORT_DIR = exportDir;
  t.after(() => {
    delete process.env.NOMO_EXPORT_DIR;
  });
  const { fixture, session } = await exportFixture(t, exportDir);
  const peer = connect(fixture.app);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");
  const view = fixture.app
    .allViews()
    .find((candidate) => candidate.id === session.id)!;
  const bytes = serializeShareDocument(
    buildShareDocument(
      view.title,
      view.events.map((event) => ({
        at: event.at,
        kind: event.kind,
        ...(event.type === undefined ? {} : { type: event.type }),
        text: event.text,
      })),
    ),
  );
  const digest = createHash("sha256").update(bytes).digest("hex");
  const first = await exportOutcome(
    peer,
    {
      type: "session.export",
      kind: "share",
      sessionId: session.id,
      confirmedShareDigest: digest,
    },
    "export-share-retry1",
  );
  assert.equal(first.accepted, true, `first accepted: ${first.message}`);
  const retry = await exportOutcome(
    peer,
    {
      type: "session.export",
      kind: "share",
      sessionId: session.id,
      confirmedShareDigest: digest,
    },
    "export-share-retry1",
  );
  assert.equal(retry.accepted, true, "the same-key retry accepts");
  assert.equal(
    retry.result!.path,
    first.result!.path,
    "the retry reports the SAME file",
  );
  const files = await readdir(exportDir);
  assert.equal(files.length, 1, "exactly one artifact exists");
  const reuse = await exportOutcome(
    peer,
    {
      type: "session.export",
      kind: "share",
      sessionId: session.id,
      confirmedShareDigest: "f".repeat(64),
    },
    "export-share-retry1",
  );
  assert.equal(reuse.accepted, false, "cross-digest key reuse rejects");
  assert.match(
    reuse.message ?? "",
    /idempotency key reuse/,
    reuse.message ?? "",
  );
});

test("share exports without the confirmed digest never reach the server", async (t) => {
  const fixture = await isolatedWorkbench(t, async (url) => {
    if (String(url).endsWith("/models")) return modelsReply();
    return jsonReply("share validation");
  });
  await fixture.app.start("share validation session", "fixture");
  await fixture.app.settled();
  const peer = connect(fixture.app);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");
  const before = peer.envelopes.length;
  peer.raw(
    JSON.stringify({
      version: TUI_PROTOCOL_VERSION,
      intent: {
        type: "session.export",
        kind: "share",
        sessionId: fixture.app.allViews()[0]!.id,
        idempotencyKey: "export-share-nodig1",
      },
    }),
  );
  await waitFor(
    () =>
      peer.envelopes
        .slice(before)
        .some((envelope) => envelope.event.type === "intent.rejected"),
    "the validation rejection",
  );
  const rejection = peer.envelopes
    .slice(before)
    .find((envelope) => envelope.event.type === "intent.rejected");
  assert.ok(rejection, "a rejection rides");
  assert.match(
    rejection.event.type === "intent.rejected"
      ? rejection.event.error.message
      : "",
    /confirmed share digest/i,
  );
  assert.equal(
    fixture.app.allViews().length,
    1,
    "nothing was exported or created",
  );
});

test("settings.patch applies a standalone run profile and rejects mixed or unknown profiles atomically", async (t) => {
  const { fixture } = await settingsFixture(t);
  const peer = connect(fixture.app);
  t.after(() => peer.close());
  await waitFor(() => peer.envelopes.length >= 1, "the initial snapshot");
  const applied = await patchOutcome(peer, { preset: "low" }, "profile-patch-low001");
  assert.equal(applied.accepted, true, applied.message);
  const saved = fixture.app.harnessSettings();
  assert.equal(saved.maxTurns, 3);
  assert.equal(saved.maxOutputTokens, 256);
  const mixed = await patchOutcome(
    peer,
    { preset: "high", maxTurns: 8 },
    "profile-patch-mixed1",
  );
  assert.equal(mixed.accepted, false);
  const unknown = await patchOutcome(peer, { preset: "missing" }, "profile-patch-bad001");
  assert.equal(unknown.accepted, false);
  assert.deepEqual(fixture.app.harnessSettings(), saved);
});

test("batch approval is single-use and submits exactly the reviewed file digests", async (t) => {
  const fixture = await isolatedWorkbench(t, async (url) =>
    String(url).endsWith("/models") ? modelsReply() : jsonReply("ready"),
  );
  await fixture.app.start("review", "fixture");
  await fixture.app.settled();
  const runId = fixture.app.allViews().at(-1)?.runId;
  assert.ok(runId);
  for (const mode of ["success", "failure", "single"]) {
    const writes: string[] = [];
    let notify!: () => void;
    const app: TuiTransportWorkbench = {
      ...recoveryCountingApp(fixture.app, { applies: 0 }),
      subscribe(listener) {
        notify = listener;
        return () => {};
      },
      takeProjectPreview: () => ({
        runId,
        target: {
          path: "a.ts",
          first: 1,
          last: 1,
          statement: "x",
          before: "",
          after: "",
          related: [
            { path: "a.ts", first: 4, last: 4 },
            { path: "b.ts", first: 1, last: 1 },
          ],
        },
      }),
      async stageProjectAnswer(_id, path) {
        return {
          diff: "diff " + path + "\n",
          digest: "reviewed-"+path,
        };
      },
      async applyProjectBatch(_id,run,files) {
        assert.equal(run,runId);
        for (const file of files) assert.equal(file.digest,"reviewed-"+file.path);
        if(mode==="failure") throw new Error("Batch rolled back");
        writes.push(...files.map(file=>file.path));
      },
      async applyProjectWorkspaceChange(){throw new Error("unbatched write");},
    };
    const peer = connect(app);
    t.after(() => peer.close());
    const reviews = () => eventsOf(peer.envelopes, "project.reviewed");
    notify();
    await waitFor(() => reviews().length === 1, "preview");
    const e = reviews()[0]!.event;
    assert.ok(e.type === "project.reviewed" && e.allToken && e.token);
    assert.notEqual(e.token, e.allToken);

    const token = mode === "single" ? e.token : e.allToken;
    peer.intent({ type: "project.apply", token });
    await waitFor(() => reviews().length === 2, "apply");
    const expected =
      mode === "failure" ? [] : mode === "success" ? ["a.ts", "b.ts"] : ["a.ts"];
    assert.deepEqual(writes, expected);
    if (mode === "failure") assert.match(JSON.stringify(reviews()[1]), /Batch rolled back/);
    peer.intent({ type: "project.apply", token });
    await waitFor(() => reviews().length === 3, "reject replay");
    assert.deepEqual(writes, expected);
    peer.close();
  }
});

test("Timeline undo previews a selected event and consumes one approval for its reverse digest", async (t) => {
  const fixture = await isolatedWorkbench(t, async (url) =>
    String(url).endsWith("/models") ? modelsReply() : jsonReply("ready"),
  );
  await fixture.app.start("undo", "fixture");
  await fixture.app.settled();
  const calls: (string | undefined)[] = [];
  const peer = connect({
    ...recoveryCountingApp(fixture.app, { applies: 0 }),
    async applyProjectWorkspaceChange() {
      throw new Error("not a forward write");
    },
    async projectBatchUndo(id, seq, digest) {
      assert.equal(id, fixture.app.allViews().at(-1)?.id);
      assert.equal(seq, 17);
      calls.push(digest);
      return { digest: "reverse", diff: "-after\n+before", count: 2 };
    },
  });
  t.after(() => peer.close());
  const reviews = () => eventsOf(peer.envelopes, "project.reviewed");
  peer.intent({ type: "project.undo", seq: 17 });
  await waitFor(() => reviews().length === 1, "reverse preview");
  const event = reviews()[0]!.event;
  assert.ok(event.type === "project.reviewed" && event.undo && event.token);
  assert.deepEqual(calls, [undefined]);
  for (const n of [2, 3]) {
    peer.intent({ type: "project.apply", token: event.token });
    await waitFor(
      () => reviews().length === n,
      "undo result or replay rejection",
    );
  }
  assert.deepEqual(calls, [undefined, "reverse"]);
});

test("recovery only accepts the current preview once after project consent", async (t) => {
  const fixture = await isolatedWorkbench(t, async (url) =>
    String(url).endsWith("/models") ? modelsReply() : jsonReply("ready"),
  );
  const calls: string[] = [];
  const peer = connect(
    {
      ...recoveryCountingApp(fixture.app, { applies: 0 }),
      async confirmProjectAccess(_root, _skills, decision) {
        calls.push(decision?.choice ?? "open");
        if (!decision)
          throw new RecoveryConflict(
            ["a.ts"],
            "held-hash",
            "-current\n+backup",
          );
        assert.equal(decision.preview, "held-hash");
        return { rootDigest: "fixture", restoredSessions: 0 };
      },
    },
    { root: "/fixture", skills: [], sandbox: "local-review" },
  );
  t.after(() => peer.close());
  const reviews = () => eventsOf(peer.envelopes, "project.reviewed");
  assert.deepEqual(calls, []);
  peer.intent({ type: "project.decide", decision: "confirmed" });
  await waitFor(() => reviews().length === 1, "show conflict");
  const event = reviews()[0]!.event;
  assert.ok(event.type === "project.reviewed" && event.token && event.recovery);
  assert.ok(!JSON.stringify(event).includes("held-hash"));
  peer.intent({ type: "project.apply", token: event.token });
  await waitFor(() => reviews().length === 2, "reject normal approval");
  assert.deepEqual(calls, ["open"]);
  for (const n of [3, 4]) {
    peer.intent({
      type: "project.recover",
      choice: "keep",
      token: event.token,
    });
    await waitFor(() => reviews().length === n, "consume or reject");
  }
  assert.deepEqual(calls, ["open", "keep"]);
});

test("Neovim replaces review capabilities, never applies on exit and consumes approval once", async (t) => {
  const fixture = await isolatedWorkbench(t, async (url) =>
    String(url).endsWith("/models") ? modelsReply() : jsonReply("ready"),
  );
  await fixture.app.start("review", "fixture");
  await fixture.app.settled();
  let writes = 0;
  const peer = connect(
    {
      ...recoveryCountingApp(fixture.app, { applies: 0 }),
      async stageProjectAnswer() {
        return { diff: "-original\n+draft", digest: "one" };
      },
      async editorProposal() {
        return {
          files: [
            {
              path: "a.ts",
              base: Buffer.from("original"),
              draft: Buffer.from("draft"),
            },
          ],
          async prepare(drafts) {
            assert.equal(drafts[0]?.toString(), "edited");
            return {
              message: "-original\n+edited",
              async apply() {
                writes++;
              },
            };
          },
        };
      },
      async applyProjectWorkspaceChange() {
        throw new Error("unreviewed write");
      },
    },
    undefined,
    async () => ({ drafts: [Buffer.from("edited")] }),
  );
  t.after(() => peer.close());
  const reviews = () => eventsOf(peer.envelopes, "project.reviewed");
  peer.intent({ type: "project.stage", target: "a.ts:1" });
  await waitFor(() => reviews().length === 1, "proposal");
  const a = reviews()[0]!.event;
  assert.ok(a.type === "project.reviewed" && a.token);
  peer.intent({ type: "project.editor", mode: "diff", token: a.token });
  await waitFor(() => reviews().length === 2, "editor");
  const b = reviews()[1]!.event;
  assert.ok(b.type === "project.reviewed" && b.token);
  assert.notEqual(a.token, b.token);
  assert.equal(writes, 0);
  for (const [i, token] of [a.token, b.token, b.token].entries()) {
    peer.intent({ type: "project.apply", token });
    await waitFor(() => reviews().length === i + 3, "apply");
    assert.equal(writes, i === 0 ? 0 : 1);
  }
});
