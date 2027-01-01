import test from "node:test";
import assert from "node:assert/strict";
import { isolatedWorkbench } from "./test-fixture.ts";
import { tuiSessionSummary } from "./tui-protocol.ts";

test("effort and model changes reach the next turn of the same session", async t => {
  const calls: { model: string; reasoning_effort?: string }[] = [];
  const { app } = await isolatedWorkbench(t, async (url, init) => {
    if (String(url).endsWith("/models"))
      return Response.json({ data: [{ id: "fixture" }, { id: "other" }] });
    calls.push(JSON.parse(String(init?.body)));
    return Response.json({ choices: [{ message: { role: "assistant", content: "ok" }, finish_reason: "stop" }] });
  });
  const { id } = await app.start("Hello", "fixture");
  await app.settled();
  assert.throws(() => app.patchSession(id, { effort: "invalid" }));
  app.patchSession(id, { effort: "high" });
  assert.equal(tuiSessionSummary(app.get(id)!).effort, "high");
  app.send(id, "Continue");
  assert.throws(() => app.patchSession(id, { effort: "low" }));
  await app.settled();
  assert.equal(calls.at(-1)?.reasoning_effort, "high");
  await app.selectSessionModel(id, "other");
  app.send(id, "New model");
  await app.settled();
  assert.equal(calls.at(-1)?.model, "other");
  assert.equal(calls.at(-1)?.reasoning_effort, undefined);
  assert.equal(app.get(id)?.status, "idle");
});
