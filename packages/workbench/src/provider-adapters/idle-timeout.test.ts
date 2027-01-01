import assert from "node:assert/strict";
import { createServer } from "node:http";
import test from "node:test";
import { CompatibleProvider } from "../provider.ts";

async function server(t: test.TestContext, chunks: string[], gapMs: number, end: "finish" | "hang" | "drop") {
  const app = createServer((_request, reply) => {
    reply.writeHead(200, { "content-type": "text/event-stream" });
    reply.flushHeaders();
    let index = 0;
    const next = () => {
      if (index < chunks.length) {
        reply.write(chunks[index++]);
        setTimeout(next, gapMs);
      } else if (end === "finish") reply.end();
      else if (end === "drop") reply.socket?.destroy();
    };
    setTimeout(next, gapMs);
  });
  await new Promise<void>((resolve) => app.listen(0, "127.0.0.1", resolve));
  t.after(() => {
    app.closeAllConnections();
    app.close();
  });
  const { port } = app.address() as { port: number };
  return new CompatibleProvider(
    { baseUrl: `http://127.0.0.1:${port}/v1`, apiKey: "fixture-secret" },
    fetch,
    { providerRequestTimeoutMs: 1000 },
  );
}

const delta = (content: string) => `data: ${JSON.stringify({ choices: [{ delta: { content } }] })}\n\n`;
const stop = `data: ${JSON.stringify({ choices: [{ delta: {}, finish_reason: "stop" }] })}\n\ndata: [DONE]\n\n`;
const ask = (provider: CompatibleProvider) =>
  provider.complete("m", [{ role: "user", content: "go" }], [], new AbortController().signal, () => {});

test("a reply that keeps arriving may outlast the timeout", async (t) => {
  const reply = await ask(await server(t, [delta("a"), delta("b"), delta("c"), delta("d"), stop], 300, "finish"));
  assert.equal(reply.message.content, "abcd");
});

test("silence past the timeout ends the request", async (t) => {
  await assert.rejects(ask(await server(t, [delta("a")], 10, "hang")), /Provider request timed out\./);
});

test("a dropped connection says so", async (t) => {
  await assert.rejects(ask(await server(t, [delta("a")], 50, "drop")), /connection was lost before the reply finished/);
});
