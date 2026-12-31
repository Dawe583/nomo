import test from "node:test";
import assert from "node:assert/strict";
import { CompatibleProvider } from "./provider.ts";

const rows = [
  { id: "big-pickle", type: "chat", api: { "chat-completions": {} } },
  { id: "claude-only", type: "chat", api: { messages: {} } },
  { id: "embed", type: "embedding" },
  { id: "deepseek", type: "chat", api: { "chat-completions": {} } },
];

test("OpenCode lists only chat models it can call, free ones last, with a session id", async () => {
  const sessions: (string | null)[] = [];
  const provider = new CompatibleProvider(
    { baseUrl: "https://opencode.ai/zen/v1", apiKey: "fixture" },
    async (_url, init) => {
      sessions.push(new Headers(init?.headers).get("x-opencode-session"));
      return Response.json({ data: rows });
    },
  );
  assert.deepEqual((await provider.models()).map((model) => model.id), ["deepseek", "big-pickle"]);
  await provider.models();
  assert.match(sessions[0] ?? "", /^nomo-/);
  assert.equal(sessions[0], sessions[1]);
});

test("other providers get no OpenCode header", async () => {
  const provider = new CompatibleProvider(
    { baseUrl: "https://provider.test/v1", apiKey: "fixture" },
    async (_url, init) => {
      assert.equal(new Headers(init?.headers).get("x-opencode-session"), null);
      return Response.json({ data: [{ id: "m", type: "chat" }] });
    },
  );
  assert.equal((await provider.models()).length, 1);
});

for (const [base, status, expected] of [
  ["https://opencode.ai/zen/v1", 402, /balance is empty/],
  ["https://opencode.ai/zen/go/v1", 403, /no Go subscription/],
] as const) {
  test(`OpenCode HTTP ${status} says what to do`, async () => {
    const provider = new CompatibleProvider(
      { baseUrl: base, apiKey: "fixture" },
      async () => new Response("secret upstream body", { status }),
    );
    await assert.rejects(provider.models(), expected);
  });
}
