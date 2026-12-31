import test from "node:test";
import assert from "node:assert/strict";
import { PassThrough } from "node:stream";
import { isolatedWorkbench } from "./test-fixture.ts";
import { createTuiTransportServer } from "./tui-transport-server.ts";

async function connect(t: test.TestContext, providerId: string, apiKey: string, status = 200) {
  const seen: { url: string; auth: string }[] = [];
  const { app } = await isolatedWorkbench(
    t,
    async (url, init) => {
      const headers = new Headers(init?.headers);
      seen.push({ url: String(url), auth: headers.get("authorization") ?? headers.get("x-api-key") ?? "" });
      return status === 200
        ? Response.json({ data: [{ id: "model-a" }, { id: "gpt-5.5" }], has_more: false })
        : Response.json({ error: { message: `bad key ${apiKey}` } }, { status });
    },
    {},
    { configure: false, prefix: "nomo-connect-" },
  );
  const input = new PassThrough();
  const output = new PassThrough();
  let wire = "";
  output.on("data", (chunk) => (wire += chunk));
  const server = createTuiTransportServer(app, { input, output });
  t.after(() => server.close());
  input.write(
    JSON.stringify({
      version: 1,
      intent: { type: "provider.connect", providerId, apiKey, idempotencyKey: "connect-test-1" },
    }) + "\n",
  );
  for (let i = 0; i < 200 && !/intent\.(accepted|rejected)/.test(wire); i++)
    await new Promise((resolve) => setTimeout(resolve, 10));
  return { app, wire, seen };
}

for (const [id, origin] of [
  ["opencode-zen", "https://opencode.ai/zen/v1"],
  ["opencode-go", "https://opencode.ai/zen/go/v1"],
  ["anthropic", "https://api.anthropic.com/v1"],
  ["openai", "https://api.openai.com/v1"],
] as const) {
  test(`${id} connects with its key and never echoes it`, async (t) => {
    const { app, wire, seen } = await connect(t, id, "sk-fixture-secret");
    assert.match(wire, /intent\.accepted/);
    assert.doesNotMatch(wire, /sk-fixture-secret/);
    assert.ok(seen.some((call) => call.url.startsWith(origin) && call.auth.includes("sk-fixture-secret")));
    assert.equal((await app.providerState()).connected, true);
  });
}

test("a refused key is reported without the key and nothing is saved", async (t) => {
  const { app, wire } = await connect(t, "openai", "sk-fixture-secret", 401);
  assert.match(wire, /intent\.rejected/);
  assert.doesNotMatch(wire, /sk-fixture-secret/);
  assert.equal((await app.providerState()).connected, false);
});
