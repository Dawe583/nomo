import test, { type TestContext } from "node:test";
import assert from "node:assert/strict";
import { correctionText } from "./chat-corrections.ts";
import { isolatedWorkbench } from "./test-fixture.ts";

test("corrections and standing instructions match, ordinary requests do not", () => {
  for (const yes of [
    "No, always answer in Czech.",
    "From now on use metric units",
    "Ne, piš to česky.",
    "Od teď vždycky odpovídej česky",
    "That's wrong, the port is 8080",
  ])
    assert.ok(correctionText(yes, true), yes);
  for (const no of [
    "Write me a haiku about autumn",
    "Is this never going to finish?",
    "Nebo to udělej jinak",
    "Refactor the parser and add tests",
  ])
    assert.equal(correctionText(no, true), null, no);
  assert.equal(correctionText("No, I mean the other file", false), null);
});

async function fixture(t: TestContext, env: Record<string, string> = {}) {
  const prompts: string[] = [];
  const fetcher = async (url: unknown, init?: RequestInit) => {
    if (String(url).endsWith("/models"))
      return Response.json({ data: [{ id: "fixture" }] });
    const body = JSON.parse(String(init?.body));
    prompts.push(
      body.messages
        .filter((m: { role: string }) => m.role === "system")
        .map((m: { content: string }) => m.content)
        .join("\n"),
    );
    return Response.json({
      choices: [{ message: { role: "assistant", content: "Done" }, finish_reason: "stop" }],
    });
  };
  const { app } = await isolatedWorkbench(t, fetcher as typeof fetch, env);
  return { app, prompts };
}

test("a chat correction waits for approval, then reaches every conversation", async (t) => {
  const { app, prompts } = await fixture(t);
  const session = await app.start("Write a haiku", "fixture");
  await app.settled();
  app.send(session.id, "No, always answer in Czech.");
  await app.settled();
  const [first] = await app.pendingApprovalsFor(session.id);
  assert.match(first!.proposal.edits[0]!.content!, /always answer in Czech/);

  prompts.length = 0;
  app.send(session.id, "Another one about rain");
  await app.settled();
  await app.start("Tell me about rivers", "fixture");
  await app.settled();
  assert.ok(!prompts.join("\n").includes("always answer in Czech"), "nothing applies before approval");

  // A second correction does not strand the first.
  app.send(session.id, "From now on use metric units.");
  await app.settled();
  for (const pending of await app.pendingApprovalsFor(session.id))
    await app.approveHarnessProposal(session.id, pending.digest);

  prompts.length = 0;
  await app.start("Tell me about mountains", "fixture");
  await app.settled();
  assert.match(prompts[0]!, /always answer in Czech/);
  assert.match(prompts[0]!, /use metric units/);
});

test("correction capture can be turned off", async (t) => {
  const { app } = await fixture(t, { NOMO_LEARN_FROM_CORRECTIONS: "0" });
  const session = await app.start("Write a haiku", "fixture");
  await app.settled();
  app.send(session.id, "No, always answer in Czech.");
  await app.settled();
  assert.equal((await app.pendingApprovalsFor(session.id)).length, 0);
});

test("a rollback removes a shared lesson everywhere", async (t) => {
  const { app, prompts } = await fixture(t);
  const session = await app.start("From now on use metric units.", "fixture");
  await app.settled();
  const [pending] = await app.pendingApprovalsFor(session.id);
  await app.approveHarnessProposal(session.id, pending!.digest);
  await app.rollbackHarnessProposal(session.id, pending!.digest);
  prompts.length = 0;
  await app.start("Tell me about mountains", "fixture");
  await app.settled();
  assert.ok(!prompts[0]!.includes("use metric units"));
});
