import test from "node:test";
import assert from "node:assert/strict";

import { isolatedWorkbench } from "./test-fixture.ts";

// Integration timing: Workbench settles runs through real async provider I/O,
// so these tests await a condition with short real-loop polls instead of a
// fixed one-shot sleep.

const delay = (ms: number) => new Promise<void>(resolve => setTimeout(resolve, ms));

const sse = (events: readonly Record<string, unknown>[]) =>
  new Response(
    events
      .map(event => `event: ${String(event.type)}\ndata: ${JSON.stringify(event)}\n\n`)
      .join(""),
    { headers: { "content-type": "text/event-stream" } },
  );

const textTurn = [
  {
    type: "message_start",
    message: { content: [], usage: { input_tokens: 1, output_tokens: 0 } },
  },
  { type: "content_block_start", index: 0, content_block: { type: "text", text: "" } },
  { type: "content_block_delta", index: 0, delta: { type: "text_delta", text: "done" } },
  { type: "content_block_stop", index: 0 },
  { type: "message_delta", delta: { stop_reason: "end_turn" }, usage: { output_tokens: 1 } },
  { type: "message_stop" },
] as const;

function anthropicFixture(options?: {
  readonly holdMessages?: boolean;
  readonly onMessageBody?: (body: Record<string, unknown>) => void;
  readonly turns?: readonly (readonly Record<string, unknown>[])[];
}) {
  const state = {
    bodies: [] as Array<Record<string, unknown>>,
    messageRequests: 0,
    release: undefined as undefined | (() => void),
  };
  const fetcher: typeof fetch = async (input, init) => {
    const url = String(input instanceof Request ? input.url : input);
    if (url.startsWith("https://api.anthropic.com/v1/models")) {
      return Response.json({
        data: [
          { id: "claude-sonnet-5-5", type: "model" },
          { id: "claude-haiku-5-5", type: "model" },
          { id: "claude-haiku-4-5", type: "model" },
          { id: "fixture-model", type: "model" },
        ],
        has_more: false,
        last_id: "fixture-model",
      });
    }
    if (url === "https://api.anthropic.com/v1/messages") {
      state.messageRequests++;
      const body = JSON.parse(String(init?.body)) as Record<string, unknown>;
      state.bodies.push(body);
      options?.onMessageBody?.(body);
      if (options?.holdMessages && state.messageRequests === 1) {
        await new Promise<void>(resolve => {
          state.release = resolve;
        });
      }
      return sse(options?.turns?.[state.messageRequests - 1] ?? textTurn);
    }
    throw new Error(`unexpected provider URL ${url}`);
  };
  return { fetcher, state };
}

async function settle(app: { get(id: string): { status?: string } | undefined }, id: string) {
  for (let attempt = 0; attempt < 200; attempt++) {
    if (app.get(id)?.status !== "running") return;
    await delay(5);
  }
  throw new Error("the fixture session did not settle");
}

test("workbench stores reasoning at start, sends it to the conversation and the compaction summary, and restores it", async (t) => {
  const provider = anthropicFixture();
  const fixture = await isolatedWorkbench(t, provider.fetcher, {}, {
    configure: false,
    prefix: "nomo-reasoning-control-",
  });
  await fixture.app.configure({
    baseUrl: "https://api.anthropic.com/v1",
    apiKey: "fixture-secret",
    kind: "anthropic",
  });

  const session = await fixture.app.start(
    "hello",
    "claude-sonnet-5-5",
    undefined,
    undefined,
    undefined,
    false,
    undefined,
    undefined,
    undefined,
    { mode: "enabled" },
  );
  assert.deepEqual(session.reasoning, { mode: "enabled" });
  await settle(fixture.app, session.id);
  assert.deepEqual(provider.state.bodies[0]?.thinking, {
    type: "adaptive",
    display: "summarized",
  });

  const reopened = fixture.restart();
  assert.deepEqual(reopened.get(session.id)?.reasoning, { mode: "enabled" });
});

test("reasoning is part of start idempotency and unsupported requests create no session", async (t) => {
  const provider = anthropicFixture();
  const fixture = await isolatedWorkbench(t, provider.fetcher, {}, {
    configure: false,
    prefix: "nomo-reasoning-idempotency-",
  });
  await fixture.app.configure({
    baseUrl: "https://api.anthropic.com/v1",
    apiKey: "fixture-secret",
    kind: "anthropic",
  });
  const start = (reasoning: { mode: "provider-default" | "enabled" | "disabled" }, key: string) =>
    fixture.app.start(
      "same prompt",
      "claude-sonnet-5-5",
      key,
      undefined,
      undefined,
      false,
      undefined,
      undefined,
      undefined,
      reasoning,
    );

  const first = await start({ mode: "enabled" }, "same-key");
  const replay = await start({ mode: "enabled" }, "same-key");
  assert.equal(replay.id, first.id);
  await assert.rejects(
    start({ mode: "provider-default" }, "same-key"),
    /Idempotency key belongs to another request/,
  );
  assert.equal(provider.state.messageRequests, 1, "the replay and conflict did not start another turn");
  await settle(fixture.app, first.id);

  await assert.rejects(
    fixture.app.start(
      "malformed reasoning",
      "claude-sonnet-5-5",
      "malformed-key",
      undefined,
      undefined,
      false,
      undefined,
      undefined,
      undefined,
      { mode: "adaptive" } as never,
    ),
    /exactly mode/,
  );
  assert.equal(provider.state.messageRequests, 1, "malformed direct workbench input is rejected before any provider turn");

  await assert.rejects(
    fixture.app.start(
      "unsupported",
      "fixture-model",
      "unsupported-key",
      undefined,
      undefined,
      false,
      undefined,
      undefined,
      undefined,
      { mode: "enabled" },
    ),
    /Reasoning control is unknown for fixture-model/,
  );
  const providerDefault = await fixture.app.start(
    "unsupported",
    "fixture-model",
    "unsupported-key",
  );
  assert.equal(providerDefault.model, "fixture-model", "the refused key remains available");
});


test("provider-default reasoning still matches pre-reasoning start idempotency records", async (t) => {
  const provider = anthropicFixture();
  const fixture = await isolatedWorkbench(t, provider.fetcher, {}, {
    configure: false,
    prefix: "nomo-reasoning-legacy-idempotency-",
  });
  await fixture.app.configure({
    baseUrl: "https://api.anthropic.com/v1",
    apiKey: "fixture-secret",
    kind: "anthropic",
  });
  const original = await fixture.app.start("hello", "claude-haiku-5-5");
  await settle(fixture.app, original.id);
  assert.equal(provider.state.messageRequests, 1);

  const key = "legacy-start-key";
  const legacyDigest = JSON.stringify([
    "start",
    "hello",
    "claude-haiku-5-5",
    null,
    null,
    false,
    [],
    null,
  ]);
  (fixture.app as unknown as {
    requests: Record<string, { digest: string; sessionId: string }>;
  }).requests[key] = { digest: legacyDigest, sessionId: original.id };

  const implicitReplay = await fixture.app.start("hello", "claude-haiku-5-5", key);
  assert.equal(implicitReplay.id, original.id);
  const explicitReplay = await fixture.app.start(
    "hello",
    "claude-haiku-5-5",
    key,
    undefined,
    undefined,
    false,
    undefined,
    undefined,
    undefined,
    { mode: "provider-default" },
  );
  assert.equal(explicitReplay.id, original.id);
  assert.equal(
    provider.state.messageRequests,
    1,
    "both omitted and explicit provider-default replay the legacy request without a new provider turn",
  );
});

test("reasoning patch validates the model and refuses changes while a run is active", async (t) => {
  const provider = anthropicFixture({ holdMessages: true });
  const fixture = await isolatedWorkbench(t, provider.fetcher, {}, {
    configure: false,
    prefix: "nomo-reasoning-patch-",
    beforeShutdown: () => provider.state.release?.(),
  });
  await fixture.app.configure({
    baseUrl: "https://api.anthropic.com/v1",
    apiKey: "fixture-secret",
    kind: "anthropic",
  });
  const session = await fixture.app.start("hello", "claude-haiku-5-5");
  for (let attempt = 0; attempt < 200 && provider.state.messageRequests === 0; attempt++)
    await delay(5);
  assert.equal(provider.state.messageRequests, 1, "the first turn is in flight");

  assert.throws(
    () => fixture.app.patchSession(session.id, { reasoning: { mode: "disabled" } }),
    /after the active run settles/,
  );
  provider.state.release?.();
  await settle(fixture.app, session.id);

  assert.throws(
    () => fixture.app.patchSession(session.id, { reasoning: { mode: "enabled", effort: "high" } as never }),
    /exactly mode/,
  );
  const patched = fixture.app.patchSession(session.id, {
    reasoning: { mode: "disabled" },
  });
  assert.deepEqual(patched.reasoning, { mode: "disabled" });

  await fixture.app.send(session.id, "again");
  await settle(fixture.app, session.id);
  assert.deepEqual(provider.state.bodies.at(-1)?.thinking, { type: "disabled" });
});

test("reasoning patch uses the typed Anthropic session transport and manifest endpoint", async (t) => {
  const provider = anthropicFixture();
  const fixture = await isolatedWorkbench(t, provider.fetcher, {}, {
    configure: false,
    prefix: "nomo-reasoning-typed-patch-",
  });
  await fixture.app.configure({
    providerId: "anthropic",
    transport: "anthropic-messages",
    baseUrl: "https://api.anthropic.com",
    auth: { kind: "api-key", apiKey: "fixture-secret" },
    model: "claude-haiku-4-5",
  });

  const session = await fixture.app.start("hello", "claude-haiku-4-5");
  await settle(fixture.app, session.id);
  const patched = fixture.app.patchSession(session.id, {
    reasoning: { mode: "disabled" },
  });
  assert.deepEqual(patched.reasoning, { mode: "disabled" });

  fixture.app.send(session.id, "again");
  await settle(fixture.app, session.id);
  assert.deepEqual(provider.state.bodies.at(-1)?.thinking, { type: "disabled" });
});

test("Anthropic thinking and tool-use continuity survive the workbench loop and restart", async (t) => {
  const toolArguments = {};
  const toolTurn = [
    {
      type: "message_start",
      message: { content: [], usage: { input_tokens: 1, output_tokens: 0 } },
    },
    { type: "content_block_start", index: 0, content_block: { type: "thinking", thinking: "" } },
    { type: "content_block_delta", index: 0, delta: { type: "thinking_delta", thinking: "Record the plan." } },
    { type: "content_block_delta", index: 0, delta: { type: "signature_delta", signature: "sig-nature" } },
    { type: "content_block_stop", index: 0 },
    {
      type: "content_block_start",
      index: 1,
      content_block: { type: "tool_use", id: "toolu_reasoning", name: "tool_0", input: {} },
    },
    {
      type: "content_block_delta",
      index: 1,
      delta: { type: "input_json_delta", partial_json: JSON.stringify(toolArguments) },
    },
    { type: "content_block_stop", index: 1 },
    { type: "message_delta", delta: { stop_reason: "tool_use" }, usage: { output_tokens: 8 } },
    { type: "message_stop" },
  ];
  const provider = anthropicFixture({ turns: [toolTurn] });
  const fixture = await isolatedWorkbench(t, provider.fetcher, {}, {
    configure: false,
    prefix: "nomo-reasoning-replay-",
  });
  await fixture.app.configure({
    baseUrl: "https://api.anthropic.com/v1",
    apiKey: "fixture-secret",
    kind: "anthropic",
  });

  const session = await fixture.app.start(
    "list the managed documents",
    "claude-sonnet-5-5",
    undefined,
    undefined,
    undefined,
    false,
    undefined,
    undefined,
    undefined,
    { mode: "enabled" },
  );
  await settle(fixture.app, session.id);
  assert.equal(
    provider.state.messageRequests,
    2,
    JSON.stringify({
      status: fixture.app.get(session.id)?.status,
      events: fixture.app.get(session.id)?.events?.map((event) => ({
        kind: event.kind,
        type: event.type,
        text: event.text,
      })),
    }),
  );

  const expectedAssistantContent = [
    { type: "thinking", thinking: "Record the plan.", signature: "sig-nature" },
    { type: "tool_use", id: "toolu_reasoning", name: "tool_0", input: toolArguments },
  ];
  const assistantContent = (bodyIndex: number) => {
    const messages = provider.state.bodies[bodyIndex]?.messages;
    assert.ok(Array.isArray(messages));
    const assistant = messages.find(
      (message) => typeof message === "object" && message !== null &&
        (message as { role?: unknown }).role === "assistant" &&
        Array.isArray((message as { content?: unknown }).content),
    ) as { content?: unknown } | undefined;
    return assistant?.content;
  };
  assert.deepEqual(assistantContent(1), expectedAssistantContent);

  const reopened = fixture.restart();
  await reopened.send(session.id, "continue after restart");
  await settle(reopened, session.id);
  assert.equal(provider.state.messageRequests, 3);
  assert.deepEqual(
    assistantContent(2),
    expectedAssistantContent,
    "the restarted workbench must replay the exact signed thinking and tool-use blocks, not a reconstruction",
  );
});

test("automatic compaction waits for a user boundary when the active tool chain carries signed thinking", async (t) => {
  const toolArguments = {};
  const toolTurn = [
    {
      type: "message_start",
      message: { content: [], usage: { input_tokens: 1, output_tokens: 0 } },
    },
    { type: "content_block_start", index: 0, content_block: { type: "thinking", thinking: "" } },
    { type: "content_block_delta", index: 0, delta: { type: "thinking_delta", thinking: "Record the plan." } },
    { type: "content_block_delta", index: 0, delta: { type: "signature_delta", signature: "sig-nature" } },
    { type: "content_block_stop", index: 0 },
    {
      type: "content_block_start",
      index: 1,
      content_block: { type: "tool_use", id: "toolu_reasoning", name: "tool_0", input: {} },
    },
    {
      type: "content_block_delta",
      index: 1,
      delta: { type: "input_json_delta", partial_json: JSON.stringify(toolArguments) },
    },
    { type: "content_block_stop", index: 1 },
    { type: "message_delta", delta: { stop_reason: "tool_use" }, usage: { output_tokens: 8 } },
    { type: "message_stop" },
  ];
  const provider = anthropicFixture({ turns: [textTurn, toolTurn] });
  const fixture = await isolatedWorkbench(t, provider.fetcher, {}, {
    configure: false,
    prefix: "nomo-reasoning-compaction-",
  });
  await fixture.app.configure({
    baseUrl: "https://api.anthropic.com/v1",
    apiKey: "fixture-secret",
    kind: "anthropic",
  });

  const session = await fixture.app.start(
    "hello",
    "claude-sonnet-5-5",
    undefined,
    undefined,
    undefined,
    false,
    undefined,
    undefined,
    undefined,
    { mode: "enabled" },
  );
  await settle(fixture.app, session.id);
  assert.equal(provider.state.messageRequests, 1);
  fixture.app.patchHarnessSettings({ autoCompactMessages: 5 });

  fixture.app.send(session.id, "list the managed documents");
  await settle(fixture.app, session.id);
  assert.equal(
    provider.state.messageRequests,
    3,
    JSON.stringify({
      status: fixture.app.get(session.id)?.status,
      events: fixture.app.get(session.id)?.events?.map((event) => ({
        kind: event.kind,
        type: event.type,
        text: event.text,
      })),
    }),
  );

  const continuationMessages = provider.state.bodies[2]?.messages;
  assert.ok(Array.isArray(continuationMessages));
  assert.equal(
    JSON.stringify(continuationMessages).includes("NOMO context summary"),
    false,
    "the active signed tool-use chain must not survive a rewritten prefix",
  );
  const replayedAssistant = continuationMessages.find(
    (message) => typeof message === "object" && message !== null &&
      (message as { role?: unknown }).role === "assistant" &&
      Array.isArray((message as { content?: unknown }).content),
  ) as { content?: unknown } | undefined;
  assert.deepEqual(replayedAssistant?.content, [
    { type: "thinking", thinking: "Record the plan.", signature: "sig-nature" },
    { type: "tool_use", id: "toolu_reasoning", name: "tool_0", input: toolArguments },
  ]);
  assert.equal(
    (fixture.app.get(session.id)?.events ?? []).filter((event) => event.type === "context.compacted").length,
    0,
    "the deferred compaction is not recorded as a completed compaction",
  );
});
