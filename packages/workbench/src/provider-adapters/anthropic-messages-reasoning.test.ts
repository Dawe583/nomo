import test from "node:test";
import assert from "node:assert/strict";

import { defaultHarnessSettings } from "../harness-settings.ts";
import { AnthropicMessagesAdapter } from "./anthropic-messages.ts";

/**
 * Anthropic `thinking` blocks are the only place this transport emits
 * provider-native reasoning. These tests pin the three properties that keep
 * reasoning honest: it is surfaced only when the provider sends it, it is
 * redacted like answer text, and it never becomes the answer or a tool call.
 */
const secret = "fixture-secret";

const sse = (events: readonly Record<string, unknown>[]) =>
  new Response(
    events
      .map(
        (event) =>
          `event: ${String(event.type)}\ndata: ${JSON.stringify(event)}\n\n`,
      )
      .join(""),
    { headers: { "content-type": "text/event-stream" } },
  );

const adapterFor = (events: readonly Record<string, unknown>[]) =>
  new AnthropicMessagesAdapter({
    send: async () => {
      throw new Error("a streaming turn must not use the JSON send path");
    },
    stream: async () => sse(events),
    redact: (text) => text.split(secret).join("[redacted]"),
    apiKey: secret,
    resolveSettings: () => defaultHarnessSettings(),
  });

const start = {
  type: "message_start",
  message: { content: [], usage: { input_tokens: 4, output_tokens: 0 } },
};

test("Anthropic thinking deltas surface as reasoning and never as answer text", async () => {
  const order: string[] = [];
  const answers: string[] = [];
  const reasoning: string[] = [];
  const result = await adapterFor([
    start,
    { type: "content_block_start", index: 0, content_block: { type: "thinking", thinking: "" } },
    // The secret is split across two deltas: the hold-back buffer has to
    // redact it instead of printing the halves.
    { type: "content_block_delta", index: 0, delta: { type: "thinking_delta", thinking: "Let me think: fixture-se" } },
    { type: "content_block_delta", index: 0, delta: { type: "thinking_delta", thinking: "cret done" } },
    { type: "content_block_delta", index: 0, delta: { type: "signature_delta", signature: "signed" } },
    { type: "content_block_stop", index: 0 },
    { type: "content_block_start", index: 1, content_block: { type: "text", text: "" } },
    { type: "content_block_delta", index: 1, delta: { type: "text_delta", text: "Answer." } },
    { type: "content_block_stop", index: 1 },
    { type: "message_delta", delta: { stop_reason: "end_turn" }, usage: { output_tokens: 3 } },
    { type: "message_stop" },
  ]).complete(
    "claude-fixture",
    [{ role: "user", content: "Think, then answer." }],
    [],
    new AbortController().signal,
    (text) => {
      order.push("answer");
      answers.push(text);
    },
    (text) => {
      order.push("reasoning");
      reasoning.push(text);
    },
  );

  assert.equal(answers.join(""), "Answer.");
  assert.equal(reasoning.join(""), "Let me think: [redacted] done");
  assert.deepEqual(order, ["reasoning", "reasoning", "answer"]);
  assert.equal(result.message.content, "Answer.");
  assert.equal(result.message.tool_calls, undefined);
  assert.deepEqual(result.usage, { prompt_tokens: 4, completion_tokens: 3, total_tokens: 7 });

  assert.deepEqual(result.message.providerContent?.anthropicMessages, [
    {
      type: "thinking",
      thinking: "Let me think: fixture-secret done",
      signature: "signed",
    },
    { type: "text", text: "Answer." },
  ]);
});

test("Anthropic reasoning alone is neither an answer nor a tool call", async () => {
  const reasoning: string[] = [];
  const answers: string[] = [];
  const result = await adapterFor([
    start,
    { type: "content_block_start", index: 0, content_block: { type: "thinking", thinking: "" } },
    { type: "content_block_delta", index: 0, delta: { type: "thinking_delta", thinking: "Only thinking." } },
    { type: "content_block_delta", index: 0, delta: { type: "signature_delta", signature: "signed-alone" } },
    { type: "content_block_stop", index: 0 },
    { type: "message_delta", delta: { stop_reason: "end_turn" }, usage: { output_tokens: 2 } },
    { type: "message_stop" },
  ]).complete(
    "claude-fixture",
    [{ role: "user", content: "Think." }],
    [],
    new AbortController().signal,
    (text) => {
      answers.push(text);
    },
    (text) => {
      reasoning.push(text);
    },
  );

  assert.deepEqual(reasoning, ["Only thinking."]);
  assert.deepEqual(answers, []);
  assert.equal(result.message.content, "");
  assert.equal(result.message.tool_calls, undefined);
});

test("Anthropic rejects unsigned or repeatedly signed thinking before it can be replayed", async () => {
  const complete = (events: readonly Record<string, unknown>[]) => adapterFor(events).complete(
    "claude-fixture",
    [{ role: "user", content: "Think." }],
    [],
    new AbortController().signal,
    () => {},
    () => {},
  );
  const textClose = [
    { type: "content_block_start", index: 1, content_block: { type: "text", text: "" } },
    { type: "content_block_delta", index: 1, delta: { type: "text_delta", text: "Answer." } },
    { type: "content_block_stop", index: 1 },
    { type: "message_delta", delta: { stop_reason: "end_turn" }, usage: { output_tokens: 1 } },
    { type: "message_stop" },
  ];

  await assert.rejects(
    complete([
      start,
      { type: "content_block_start", index: 0, content_block: { type: "thinking", thinking: "" } },
      { type: "content_block_delta", index: 0, delta: { type: "thinking_delta", thinking: "Unsigned." } },
      { type: "content_block_stop", index: 0 },
      ...textClose,
    ]),
    /Anthropic stream failed before completion/,
  );
  await assert.rejects(
    complete([
      start,
      { type: "content_block_start", index: 0, content_block: { type: "thinking", thinking: "" } },
      { type: "content_block_delta", index: 0, delta: { type: "thinking_delta", thinking: "Repeated signature." } },
      { type: "content_block_delta", index: 0, delta: { type: "signature_delta", signature: "first" } },
      { type: "content_block_delta", index: 0, delta: { type: "signature_delta", signature: "second" } },
      { type: "content_block_stop", index: 0 },
      ...textClose,
    ]),
    /Anthropic stream failed before completion/,
  );
});

test("An Anthropic stream without a thinking block never calls onReasoning", async () => {
  const reasoning: string[] = [];
  const answers: string[] = [];
  const result = await adapterFor([
    start,
    { type: "content_block_start", index: 0, content_block: { type: "redacted_thinking", data: "provider-redacted" } },
    { type: "content_block_stop", index: 0 },
    { type: "content_block_start", index: 1, content_block: { type: "text", text: "" } },
    { type: "content_block_delta", index: 1, delta: { type: "text_delta", text: "Answer." } },
    { type: "content_block_stop", index: 1 },
    { type: "message_delta", delta: { stop_reason: "end_turn" }, usage: { output_tokens: 1 } },
    { type: "message_stop" },
  ]).complete(
    "claude-fixture",
    [{ role: "user", content: "Answer." }],
    [],
    new AbortController().signal,
    (text) => {
      answers.push(text);
    },
    (text) => {
      reasoning.push(text);
    },
  );

  assert.deepEqual(reasoning, []);
  assert.equal(answers.join(""), "Answer.");
  assert.equal(result.message.content, "Answer.");
  assert.deepEqual(result.message.providerContent?.anthropicMessages, [
    { type: "redacted_thinking", data: "provider-redacted" },
    { type: "text", text: "Answer." },
  ]);
});

test("a five-argument Anthropic call keeps its previous streaming behaviour", async () => {
  const answers: string[] = [];
  const result = await adapterFor([
    start,
    { type: "content_block_start", index: 0, content_block: { type: "thinking", thinking: "" } },
    { type: "content_block_delta", index: 0, delta: { type: "thinking_delta", thinking: "ignored without a reasoning sink" } },
    { type: "content_block_delta", index: 0, delta: { type: "signature_delta", signature: "signed-five-arg" } },
    { type: "content_block_stop", index: 0 },
    { type: "content_block_start", index: 1, content_block: { type: "text", text: "" } },
    { type: "content_block_delta", index: 1, delta: { type: "text_delta", text: "Answer." } },
    { type: "content_block_stop", index: 1 },
    { type: "message_delta", delta: { stop_reason: "end_turn" }, usage: { output_tokens: 1 } },
    { type: "message_stop" },
  ]).complete(
    "claude-fixture",
    [{ role: "user", content: "Answer." }],
    [],
    new AbortController().signal,
    (text) => {
      answers.push(text);
    },
  );

  assert.equal(answers.join(""), "Answer.");
  assert.equal(result.message.content, "Answer.");
});

test("Anthropic reasoning control maps only validated source-backed modes into the request", async () => {
  const bodies: Array<Record<string, unknown>> = [];
  const adapter = new AnthropicMessagesAdapter({
    send: async () => {
      throw new Error("a streaming turn must not use the JSON send path");
    },
    stream: async (body) => {
      bodies.push(body as Record<string, unknown>);
      return sse([
        start,
        { type: "content_block_start", index: 0, content_block: { type: "text", text: "" } },
        { type: "content_block_delta", index: 0, delta: { type: "text_delta", text: "Answer." } },
        { type: "content_block_stop", index: 0 },
        { type: "message_delta", delta: { stop_reason: "end_turn" }, usage: { output_tokens: 1 } },
        { type: "message_stop" },
      ]);
    },
    redact: (text) => text,
    apiKey: secret,
    resolveSettings: () => defaultHarnessSettings(),
  });
  const turn = (
    model: string,
    reasoning?: { readonly mode: "provider-default" | "enabled" | "disabled" },
  ) => adapter.complete(
    model,
    [{ role: "user", content: "Answer." }],
    [],
    new AbortController().signal,
    () => {},
    undefined,
    reasoning ? { reasoning } : undefined,
  );

  await turn("claude-sonnet-5-5", { mode: "provider-default" });
  assert.equal(bodies[0]?.thinking, undefined);

  await turn("claude-sonnet-5-5", { mode: "enabled" });
  assert.deepEqual(bodies[1]?.thinking, { type: "adaptive", display: "summarized" });

  await turn("claude-haiku-5-5", { mode: "disabled" });
  assert.deepEqual(bodies[2]?.thinking, { type: "disabled" });

  await assert.rejects(
    turn("claude-unlisted-fixture", { mode: "enabled" }),
    (error: unknown) => {
      assert.ok(error instanceof Error);
      assert.match(error.message, /Reasoning control is unknown for claude-unlisted-fixture/);
      assert.match(error.message, /provider-default is the only safe state/);
      return true;
    },
  );
  assert.equal(bodies.length, 3, "an unsupported request never reaches the provider");
});

test("Anthropic provider content replays signed blocks only within their valid continuity scope", async () => {
  const bodies: Array<Record<string, unknown>> = [];
  const adapter = new AnthropicMessagesAdapter({
    send: async () => {
      throw new Error("a streaming turn must not use the JSON send path");
    },
    stream: async (body) => {
      bodies.push(body as Record<string, unknown>);
      const first = bodies.length === 1;
      return sse(first
        ? [
            start,
            { type: "content_block_start", index: 0, content_block: { type: "thinking", thinking: "" } },
            { type: "content_block_delta", index: 0, delta: { type: "thinking_delta", thinking: "Use the file tool." } },
            { type: "content_block_delta", index: 0, delta: { type: "signature_delta", signature: "sig-nature" } },
            { type: "content_block_stop", index: 0 },
            {
              type: "content_block_start",
              index: 1,
              content_block: { type: "tool_use", id: "toolu_1", name: "read_file", input: {} },
            },
            { type: "content_block_delta", index: 1, delta: { type: "input_json_delta", partial_json: "{\"path\":\"a.ts\"}" } },
            { type: "content_block_stop", index: 1 },
            { type: "message_delta", delta: { stop_reason: "tool_use" }, usage: { output_tokens: 8 } },
            { type: "message_stop" },
          ]
        : [
            start,
            { type: "content_block_start", index: 0, content_block: { type: "text", text: "" } },
            { type: "content_block_delta", index: 0, delta: { type: "text_delta", text: "Done." } },
            { type: "content_block_stop", index: 0 },
            { type: "message_delta", delta: { stop_reason: "end_turn" }, usage: { output_tokens: 2 } },
            { type: "message_stop" },
          ]);
    },
    redact: (text) => text,
    apiKey: secret,
    resolveSettings: () => defaultHarnessSettings(),
  });

  const first = await adapter.complete(
    "claude-sonnet-5-5",
    [{ role: "user", content: "Read the file." }],
    [],
    new AbortController().signal,
    () => {},
    () => {},
    { reasoning: { mode: "enabled" } },
  );
  const preserved = first.message.providerContent?.anthropicMessages;
  assert.deepEqual(preserved, [
    { type: "thinking", thinking: "Use the file tool.", signature: "sig-nature" },
    { type: "tool_use", id: "toolu_1", name: "read_file", input: { path: "a.ts" } },
  ]);

  await adapter.complete(
    "claude-sonnet-5-5",
    [
      { role: "user", content: "Read the file." },
      first.message,
      { role: "tool", tool_call_id: "toolu_1", content: "file contents" },
    ],
    [],
    new AbortController().signal,
    () => {},
    undefined,
    { reasoning: { mode: "enabled" } },
  );

  const messages = bodies[1]?.messages as Array<{ role?: string; content?: unknown }>;
  assert.deepEqual(messages[1], {
    role: "assistant",
    content: preserved,
  });
  assert.deepEqual(messages[2], {
    role: "user",
    content: [{ type: "tool_result", tool_use_id: "toolu_1", content: "file contents" }],
  });

  await adapter.complete(
    "claude-sonnet-5-5",
    [
      { role: "user", content: "Read the file." },
      first.message,
      { role: "tool", tool_call_id: "toolu_1", content: "file contents" },
      { role: "user", content: "Now summarize it." },
    ],
    [],
    new AbortController().signal,
    () => {},
    undefined,
    { reasoning: { mode: "enabled" } },
  );
  const samePrefixMessages = bodies[2]?.messages as Array<{ role?: string; content?: unknown }>;
  assert.deepEqual(
    samePrefixMessages[1],
    { role: "assistant", content: preserved },
    "a completed turn keeps exact signed thinking while its signing prefix is unchanged",
  );

  await adapter.complete(
    "claude-sonnet-5-5",
    [
      { role: "system", content: "a changed retrieval digest" },
      { role: "user", content: "Read the file." },
      first.message,
      { role: "tool", tool_call_id: "toolu_1", content: "file contents" },
      { role: "user", content: "Now summarize it." },
    ],
    [],
    new AbortController().signal,
    () => {},
    undefined,
    { reasoning: { mode: "enabled" } },
  );
  const changedPrefixMessages = bodies[3]?.messages as Array<{ role?: string; content?: unknown }>;
  assert.deepEqual(
    changedPrefixMessages[1],
    {
      role: "assistant",
      content: [{ type: "tool_use", id: "toolu_1", name: "read_file", input: { path: "a.ts" } }],
    },
    "a completed turn strips signed thinking after its system/tool prefix changes instead of provoking Anthropic's prefix check",
  );

  await adapter.complete(
    "claude-sonnet-5-5",
    [
      { role: "user", content: "Read the edited file." },
      first.message,
      { role: "tool", tool_call_id: "toolu_1", content: "file contents" },
      { role: "user", content: "Now summarize it." },
    ],
    [],
    new AbortController().signal,
    () => {},
    undefined,
    { reasoning: { mode: "enabled" } },
  );
  const editedMessagePrefix = bodies[4]?.messages as Array<{ role?: string; content?: unknown }>;
  assert.deepEqual(
    editedMessagePrefix[1],
    {
      role: "assistant",
      content: [{ type: "tool_use", id: "toolu_1", name: "read_file", input: { path: "a.ts" } }],
    },
    "an earlier edited user turn also invalidates the signed block even when system and tools are unchanged",
  );
});
