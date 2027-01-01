import test from "node:test";
import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { join } from "node:path";
import { tmpdir } from "node:os";

import { ApprovalBroker, HoldQueue } from "../../policy/src/index.ts";
import { holdHandle } from "./hold.ts";

function manualClock() {
  const timers: Array<{ readonly callback: () => void; fired: boolean }> = [];
  let created = 0;
  return {
    clock: {
      setTimeout: (callback: () => void, _ms: number): unknown => {
        created += 1;
        const timer = { callback, fired: false };
        timers.push(timer);
        return timer;
      },
      clearTimeout: (_handle: unknown): void => {},
    },
    created: () => created,
    tick: (): void => {
      for (const timer of timers.splice(0)) {
        if (!timer.fired) timer.callback();
      }
    },
  };
}

async function parkedHold() {
  const dir = await mkdtemp(join(tmpdir(), "nomo-sdk-hold-"));
  const queue = new HoldQueue();
  const call = {
    tool: "orders_delete",
    klass: "write",
    blastRadius: 1,
    args: { where: "id = 1" },
    ruleIndex: 0,
    rationale: "fixture",
    notify: [],
  };
  const resolution = queue.hold(call, 60);
  void resolution;
  const broker = new ApprovalBroker({ stateDir: dir });
  const held = queue.list()[0];
  assert.ok(held !== undefined);
  broker.register(queue, {
    tool: held.tool,
    connector: "orders",
    workspace: "test",
    klass: held.klass,
    blastRadius: held.blastRadius,
  });
  return { broker, holdId: held.id, dir };
}

test("one handle runs one polling loop no matter how many times it is thenable-chained", async (t) => {
  const { broker, holdId, dir } = await parkedHold();
  t.after(async () => { await rm(dir, { recursive: true, force: true }); });
  const { clock, created, tick } = manualClock();
  const handle = holdHandle(broker, holdId, { clock, pollMs: 10 });

  let observed = 0;
  const watcher = (): void => { observed += 1; };
  void handle.then(watcher);
  void handle.then(watcher);
  void handle.then(watcher);
  await new Promise((resolve) => { setImmediate(resolve); });
  const afterAttach = created();
  tick();
  tick();
  // One loop: one timer per poll cycle, regardless of the three then chains.
  assert.equal(afterAttach, 1, `expected 1 timer after attach, saw ${afterAttach}`);
  assert.equal(created(), 3, `expected one timer per tick for a single loop, saw ${created()}`);

  broker.decide(holdId, { kind: "approved", by: "tester" });
  tick();
  await handle;
  assert.equal(observed, 3);
});

test("poll timers are unref'd so an undecided hold cannot keep the process alive", async (t) => {
  const { broker, holdId, dir } = await parkedHold();
  t.after(async () => { await rm(dir, { recursive: true, force: true }); });
  let unrefCalls = 0;
  const clock = {
    setTimeout: (callback: () => void, _ms: number): unknown => {
      void callback;
      return { unref: () => { unrefCalls += 1; } };
    },
    clearTimeout: (_handle: unknown): void => {},
  };
  const handle = holdHandle(broker, holdId, { clock, pollMs: 10 });
  void handle.then(() => {});
  await new Promise((resolve) => { setImmediate(resolve); });
  assert.equal(unrefCalls, 1, "the poll timer must be unref'd");
});
