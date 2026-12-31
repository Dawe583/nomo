import test, { type TestContext } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { StyleSearch, STYLE_REVERT_MIN } from "./style-search.ts";
import { isolatedWorkbench } from "./test-fixture.ts";

function seeded(seed: number) {
  return () => (seed = (seed * 16807) % 2147483647) / 2147483647;
}
function store(t: TestContext) {
  const directory = mkdtempSync(join(tmpdir(), "nomo-style-"));
  t.after(() => rmSync(directory, { recursive: true, force: true }));
  return new StyleSearch(directory, seeded(7));
}

/** Simulated user: corrects unless the good instruction is applied. */
function talk(search: StyleSearch, count: number, fails: (text: string, index: number) => boolean) {
  for (let index = 0; index < count; index++) {
    const id = `s${index}-${Math.random()}`;
    search.record(id, !fails(search.instruction(id, true), index));
  }
}

test("nothing is applied or scored until the exact set is approved", (t) => {
  const search = store(t);
  search.add("Answer in Czech.");
  assert.equal(search.instruction("a", true), "");
  assert.throws(() => search.start("sha256:" + "0".repeat(64)), /not the instructions shown/);
  search.start(search.status().digest);
  assert.throws(() => search.add("Be brief."), /style off/);
  assert.equal(search.instruction("old", false), "", "a running conversation stays out");
});

test("a better instruction is proposed, applied only on approval, and reverted if it gets worse", (t) => {
  const search = store(t);
  search.add("Answer in Czech.");
  search.start(search.status().digest);
  talk(search, 200, (text, index) => (text ? index % 10 === 0 : index % 10 < 6));
  const proposed = search.status();
  assert.match(proposed.notice, /v1 is ahead/);
  assert.equal(search.instruction("n", true), "", "a winner is not applied by itself");
  assert.throws(() => search.use("sha256:" + "0".repeat(64)));
  search.use(proposed.digest);
  assert.equal(search.instruction("n", true), "Answer in Czech.");
  talk(search, STYLE_REVERT_MIN, () => true);
  assert.match(search.status().notice, /removed/);
  assert.equal(search.instruction("m", true), "");
});

test("identical results end without a winner or change nothing", (t) => {
  const search = store(t);
  search.add("Be brief.");
  search.start(search.status().digest);
  talk(search, 200, () => false);
  assert.match(search.status().notice, /No instruction clearly beat none|Comparing/);
  assert.equal(search.instruction("x", false), "");
});

test("the workbench puts the drawn instruction in the prompt and scores the follow-up", async (t) => {
  const prompts: string[] = [];
  const { app } = await isolatedWorkbench(t, async (url, init) => {
    if (String(url).endsWith("/models")) return Response.json({ data: [{ id: "fixture" }] });
    const body = JSON.parse(String(init?.body));
    prompts.push(JSON.stringify(body.messages));
    return Response.json({ choices: [{ message: { role: "assistant", content: "Done" }, finish_reason: "stop" }] });
  });
  app.harnessStyle("add", "ZZSTYLE answer in one line.");
  app.harnessStyle("start", app.harnessStyle("status").digest);
  const ids: string[] = [];
  for (let index = 0; index < 12; index++) {
    const session = await app.start(`Task ${index}`, "fixture");
    await app.settled();
    ids.push(session.id);
  }
  const drawn = prompts.filter((prompt) => prompt.includes("ZZSTYLE")).length;
  assert.ok(drawn > 0 && drawn < 12, `both arms are tried, got ${drawn}`);
  app.send(ids[0]!, "No, that is wrong.");
  await app.settled();
  app.send(ids[1]!, "Thanks, another one");
  await app.settled();
  const lines = app.harnessStyle("status").lines.join(" ");
  assert.match(lines, /of 1 not corrected|of 2 not corrected/);
  assert.equal(
    app.get(ids[0]!)!.events.some((event) => event.text.includes("ZZSTYLE")),
    false,
    "the instruction is not stored in the conversation",
  );
});
