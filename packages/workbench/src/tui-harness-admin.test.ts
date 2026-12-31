import test from "node:test";
import assert from "node:assert/strict";
import { PassThrough } from "node:stream";
import { isolatedWorkbench } from "./test-fixture.ts";
import { createTuiTransportServer } from "./tui-transport-server.ts";
import { harnessItems, TUI_HARNESS_MAX_LINES } from "./tui-harness-admin.ts";

test("the terminal lists a proposal in full and approves only its exact digest", async (t) => {
  const { app } = await isolatedWorkbench(t, async (url) =>
    String(url).endsWith("/models")
      ? Response.json({ data: [{ id: "fixture" }] })
      : Response.json({ choices: [{ message: { role: "assistant", content: "Done" }, finish_reason: "stop" }] }),
  );
  const session = await app.start("From now on use metric units.", "fixture");
  await app.settled();
  const input = new PassThrough();
  const output = new PassThrough();
  let wire = "";
  output.on("data", (chunk) => (wire += chunk));
  const server = createTuiTransportServer(app, { input, output });
  t.after(() => server.close());
  let count = 0;
  const send = async (verb: string, digest?: string) => {
    const key = `harness-test-${++count}`;
    wire = "";
    input.write(
      JSON.stringify({
        version: 1,
        intent: { type: "harness.admin", sessionId: session.id, verb, digest, idempotencyKey: key },
      }) + "\n",
    );
    for (let i = 0; i < 200 && !/intent\.(accepted|rejected)/.test(wire); i++)
      await new Promise((resolve) => setTimeout(resolve, 10));
    return wire;
  };

  const listed = await send("list");
  assert.match(listed, /intent\.accepted/);
  assert.match(listed, /use metric units/);
  const [pending] = await app.pendingApprovalsFor(session.id);
  assert.match(await send("approve", "0".repeat(64)), /intent\.rejected/);
  assert.equal((await app.harnessEntries(session.workspace)).length, 0);
  assert.match(await send("approve", pending!.digest), /Approved\. The lesson applies/);
  assert.equal((await app.harnessEntries(session.workspace)).length, 1);
});

test("control characters are neutralised and an oversized proposal is marked", () => {
  const item = (content: string) => ({
    digest: "a".repeat(64),
    summary: "s",
    proposal: { edits: [{ action: "create", kind: "memory", content }] },
  });
  const [clean] = harnessItems([item("a\u001b[31mb\u202ec")]);
  assert.ok(clean!.complete);
  assert.ok(!/[\u001b\u202e]/.test(clean!.lines.join("")));
  const [long] = harnessItems([item("x\n".repeat(TUI_HARNESS_MAX_LINES + 1))]);
  assert.equal(long!.complete, false);
});
