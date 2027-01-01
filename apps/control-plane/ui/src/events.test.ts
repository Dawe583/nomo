import { test } from "node:test";
import assert from "node:assert/strict";
import { lastUserMessage, transcriptEvents, usageSummary } from "./events.ts";
test("stream fragments render once and reconcile with authoritative completion", () => {
  const deltas = [
    { seq: 1, type: "message.delta", payload: { text: "Hello " }, at: "a" },
    { seq: 2, type: "message.delta", payload: { text: "world" }, at: "b" },
  ];
  assert.equal(transcriptEvents(deltas)[0].text, "Hello world");
  const final = {
    seq: 3,
    type: "message.completed",
    kind: "assistant",
    text: "Hello world!",
    at: "c",
  };
  assert.deepEqual(transcriptEvents([...deltas, final]), [final]);
  assert.deepEqual(
    transcriptEvents([{ type: "run.status" }, { type: "usage.reported" }]),
    [],
  );
});

test("reasoning deltas aggregate as reasoning, never as answer text", () => {
  const final = {
    seq: 4,
    type: "message.completed",
    kind: "assistant",
    text: "Answer.",
    at: "d",
  };
  const events = transcriptEvents([
    { seq: 1, type: "reasoning.delta", payload: { text: "Think " }, at: "a" },
    { seq: 2, type: "reasoning.delta", payload: { text: "first." }, at: "b" },
    { seq: 3, type: "message.delta", payload: { text: "Answer." }, at: "c" },
    final,
  ]);
  assert.equal(events.length, 2);
  assert.equal(events[0].type, "reasoning.delta");
  assert.equal(events[0].text, "Think first.");
  assert.equal(events[0].payload.reasoning, true);
  assert.deepEqual(events[1], final);
  assert.equal(events.some((event) => event.text === "Think first.Answer."), false);
});

test("interleaved reasoning and answer fragments keep their stream order", () => {
  const interleaved = [
    { seq: 1, type: "reasoning.delta", payload: { text: "Think one " }, at: "a" },
    { seq: 2, type: "message.delta", payload: { text: "Answer one " }, at: "b" },
    { seq: 3, type: "reasoning.delta", payload: { text: "Think two " }, at: "c" },
    { seq: 4, type: "message.delta", payload: { text: "Answer two" }, at: "d" },
  ];
  assert.deepEqual(
    transcriptEvents(interleaved).map((event) => `${event.type ?? "answer"}:${event.text}`),
    [
      "reasoning.delta:Think one ",
      "answer:Answer one ",
      "reasoning.delta:Think two ",
      "answer:Answer two",
    ],
  );
  const final = {
    seq: 5,
    type: "message.completed",
    kind: "assistant",
    text: "Answer one Answer two",
    at: "e",
  };
  const completed = transcriptEvents([...interleaved, final]);
  assert.deepEqual(
    completed.map((event) => `${event.type ?? "answer"}:${event.text}`),
    [
      "reasoning.delta:Think one ",
      "reasoning.delta:Think two ",
      "message.completed:Answer one Answer two",
    ],
  );
});
test("tool start and result share one card without losing arguments", () => {
  const events = transcriptEvents([
    {
      id: "start",
      seq: 1,
      type: "tool.started",
      kind: "tool",
      payload: { callId: "a", tool: "write", arguments: { path: "plan.md" } },
    },
    {
      id: "end",
      seq: 2,
      type: "tool.result",
      kind: "tool",
      payload: { callId: "a", result: { isError: false, content: [] } },
    },
  ]);
  assert.equal(events.length, 1);
  assert.equal(events[0].id, "start");
  assert.equal(events[0].payload.status, "completed");
  assert.deepEqual(events[0].payload.arguments, { path: "plan.md" });
});

test("usage summary reports provider values and preserves unknowns", () => {
  assert.deepEqual(usageSummary([]), {
    inputTokens: null,
    outputTokens: null,
    totalTokens: null,
    cost: null,
  });
  assert.deepEqual(
    usageSummary([
      {
        type: "usage.reported",
        payload: {
          prompt_tokens: 120,
          completion_tokens: 30,
          total_tokens: 150,
        },
      },
    ]),
    { inputTokens: 120, outputTokens: 30, totalTokens: 150, cost: null },
  );
  assert.equal(
    usageSummary([{ type: "usage.reported", payload: { total_tokens: "150" } }])
      .totalTokens,
    null,
  );
});

test("last user message selects the latest completed prompt", () => {
  const first = { seq: 1, kind: "user", text: "first" };
  const last = {
    seq: 3,
    kind: "user",
    text: "last",
    type: "message.completed",
  };
  assert.equal(
    lastUserMessage([
      first,
      { seq: 2, kind: "assistant", text: "reply" },
      last,
    ]),
    last,
  );
  assert.equal(
    lastUserMessage([{ type: "message.delta", kind: "user" }]),
    undefined,
  );
});
