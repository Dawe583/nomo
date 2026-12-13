import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test, { type TestContext } from "node:test";
import { setImmediate } from "node:timers/promises";
import { PROJECT_CHANGES_TOOL } from "../project-workspace.ts";
import { isolatedWorkbench } from "../test-fixture.ts";
import type { AgentRunEvent, AgentRunner } from "./agent-runner.ts";
import { HOST_CLI_LIMITS } from "./host-cli.ts";

function latch() {
  let release!: () => void;
  const wait = new Promise<void>((resolve) => { release = resolve; });
  return { release, wait };
}

async function start(t: TestContext, host: boolean, runner: AgentRunner, release: () => void) {
  const { app } = await isolatedWorkbench(t, async () => assert.fail("unexpected provider"), {
    NOMO_PERMISSION_MODE: "normal",
  }, { configure: false, agentRunners: host ? [] : [runner], beforeShutdown: release });
  if (host) {
    app.registerHostRunner(runner);
    const preview = await app.prepareHostRun({
      sourceId: "fixture", host: "fixture", task: "Return one result",
      cwdDigest: "sha256:" + "0".repeat(64),
    });
    const session = await app.startHostRun({ consentId: preview.id, consentDigest: preview.consentDigest });
    return { app, session };
  }
  app.upsertAgent({
    id: "reader", name: "Reader", systemPrompt: "Read the confirmed project copy only.",
    allowedTools: [PROJECT_CHANGES_TOOL.name], policyProfile: "default",
    maxTurns: 2, maxContextTokens: 8192,
  });
  const dir = await mkdtemp(join(tmpdir(), "nomo-cancel-order-"));
  t.after(() => rm(dir, { recursive: true, force: true }));
  execFileSync("git", ["init", "--quiet"], { cwd: dir, stdio: "ignore" });
  await app.confirmProjectAccess(dir, []);
  const preview = await app.prepareAgentRun({
    runnerId: "fixture", task: "Return one result", profileId: "reader", runnerProfileId: "safe",
  });
  const session = await app.startAgentRun({ consentId: preview.id, consentDigest: preview.consentDigest });
  return { app, session };
}

for (const kind of ["host", "agent"] as const) {
  for (const [result, terminal, expected, beforeHandle] of [
    ["unknown", "completed", "unknown"],
    ["unknown", "cancelled", "cancelled"],
    ["confirmed", "completed", "cancelled"],
    ["unanswered", "completed", "unknown"],
    ["unanswered", "cancelled", "cancelled"],
    ["unknown", "completed", "unknown", true],
    ["confirmed", "completed", "cancelled", true],
  ] as const) {
    const when = beforeHandle ? "before handle" : "during stream";
    test(`${kind}: repeated Stop ${when}, ${result} reply and ${terminal} terminal`, async (t) => {
      const host = kind === "host";
      const online = latch(), finish = latch(), drained = latch(), ack = latch();
      const handle = latch();
      let calls = 0;
      const runner: AgentRunner = {
        describe: () => ({
          id: host ? "host-fixture" : "fixture", displayName: "Fixture", provider: "fixture",
          endpoint: "https://fixture.invalid/v1", dataTransfer: "remote",
          dataSent: ["task", "system-prompt"], profiles: ["safe"], execution: "local",
          toolAccess: host ? "unmediated" : "mediated",
          workspaceMode: host ? "opaque" : "approved-copy", cancellation: "may-be-unknown",
        }),
        async start() {
          if (beforeHandle) {
            online.release();
            await handle.wait;
          }
          const events: AsyncIterable<AgentRunEvent> = (async function* () {
            online.release();
            await finish.wait;
            yield { type: "terminal", runId: "test-run", sequence: 1, status: terminal };
            drained.release();
          })();
          return { id: "test-run", events, async respondToTool() { assert.fail("unexpected tool"); } };
        },
        async cancel() {
          calls++;
          finish.release();
          if (result === "unanswered") return new Promise<never>(() => {});
          await ack.wait;
          return result;
        },
      };
      const { app, session } = await start(t, host, runner, () => {
        handle.release(); finish.release(); ack.release();
      });
      await online.wait;
      if (result === "unanswered") t.mock.timers.enable({ apis: ["setTimeout"] });
      app.stopRun(session.id);
      app.stopRun(session.id);
      if (beforeHandle) {
        assert.equal(app.get(session.id)?.status, "unknown");
        handle.release();
        ack.release();
      }
      await drained.wait;
      // During streaming the iterator can finish before the adapter replies.
      await setImmediate();
      if (result === "unanswered") {
        t.mock.timers.tick(HOST_CLI_LIMITS.cancelGraceMs - 1);
        await setImmediate();
      }
      if (!beforeHandle) assert.equal(app.get(session.id)?.status, "running");
      if (result === "unanswered") t.mock.timers.tick(1);
      else ack.release();
      await app.settled();
      assert.equal(app.running(), false);

      const ledger = await app.ledger(session.workspace);
      assert.equal(ledger?.result.ok, true);
      const decisions = ledger?.entries.map((entry) => {
        const body = entry.body as Record<string, unknown>;
        return [body.tool, body.decision];
      });
      const view = app.get(session.id)!;
      const status = view.events.filter((e) => e.type === "run.status").at(-1)?.payload?.["status"];
      assert.deepEqual({ calls, final: view.status, status, decisions }, {
        calls: 1, final: expected, status: expected,
        decisions: [
          [`${kind}_runner.start`, "allow"],
          [`${kind}_runner.cancel`, beforeHandle || result === "unanswered" ? "unknown" : result],
          ...(beforeHandle && !host && result === "confirmed" ? [["agent_runner.cancel", "confirmed"]] : []),
          [`${kind}_runner.terminal`, expected],
        ],
      });
    });
  }
}
