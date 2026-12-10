/**
 * The Workbench-local half of the approval contract.
 *
 * A held call is approved by a human and then rechecked against the state that
 * is true immediately before dispatch: the current policy, stop/revocation,
 * expiry, the canonical arguments and the agent-run grant. The proxy has its
 * own tests for the same rule; this file proves the Workbench path writes a
 * truthful signed refusal instead of claiming the operator denied the call.
 */
import test, { type TestContext } from "node:test";
import assert from "node:assert/strict";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { Workbench } from "./index.ts";
import { SUBAGENT_RESULT_TOOL } from "./delegate-tools.ts";
import { assertIsolated, isolatedWorkbench } from "./test-fixture.ts";

const HOLD_POLICY = `version: 1
rules:
  - match: {}
    decision: hold
    seconds: 60
    notify: [cli]
    rationale: review every workspace write
`;

const DENY_POLICY = `version: 1
rules:
  - match: {}
    decision: deny
    rationale: policy tightened while the hold was pending
`;

const profile = {
  id: "policy-review",
  name: "Policy review",
  systemPrompt: "Write only through the reviewed tool.",
  allowedTools: ["void_workspace_write"],
  policyProfile: "operator",
  maxTurns: 2,
  maxContextTokens: 8192,
};

const models = () => Response.json({ data: [{ id: "fixture" }] });
const done = () =>
  Response.json({
    choices: [{ message: { role: "assistant", content: "Done" }, finish_reason: "stop" }],
  });

function writeCallFetcher() {
  let turn = 0;
  const fetcher: typeof fetch = async (url, init) => {
    if (String(url).endsWith("/models")) return models();
    if (++turn > 1) return done();
    const body = JSON.parse(String(init?.body)) as {
      tools: Array<{ function: { name: string; description: string } }>;
    };
    const write = body.tools.find((item) =>
      item.function.description.startsWith("void_workspace_write:"),
    );
    assert.ok(write, "the profile's write tool must be in the catalog");
    return Response.json({
      choices: [{
        message: {
          role: "assistant",
          content: null,
          tool_calls: [{
            id: "write-1",
            type: "function",
            function: {
              name: write.function.name,
              arguments: JSON.stringify({ path: "note", content: "requested" }),
            },
          }],
        },
        finish_reason: "tool_calls",
      }],
    });
  };
  return fetcher;
}

// The hold is created by the real provider-driven run loop, so the test polls
// the exposed `pending()` state rather than trying to fake the run's clock.
// The repo's TS lib target predates `Promise.withResolvers`.
const delay = (ms: number) =>
  new Promise<void>((resolve) => {
    setTimeout(resolve, ms);
  });

async function fixture(t: TestContext) {
  const directory = await mkdtemp(join(tmpdir(), "nomo-approval-recheck-"));
  const policyPath = join(directory, "operator.yaml");
  await writeFile(policyPath, HOLD_POLICY);
  const env = {
    NOMO_DATA_DIR: join(directory, "data"),
    NOMO_POLICY_PATH: policyPath,
    NOMO_PERMISSION_MODE: "normal",
  };
  const app = new Workbench(env, writeCallFetcher());
  assertIsolated(env.NOMO_DATA_DIR, env);
  await app.configure({ baseUrl: "https://fixture.test/v1", apiKey: "fixture" });
  app.upsertAgent(profile);
  t.after(async () => {
    await app.shutdown();
    await rm(directory, { recursive: true, force: true });
  });
  return { app, policyPath };
}

async function holdFor(app: Workbench, sessionId: string) {
  const deadline = Date.now() + 10_000;
  while (Date.now() < deadline) {
    const hold = app.pending().find((item) => item.holdId.startsWith(`${sessionId}:`));
    if (hold) return hold;
    await delay(5);
  }
  throw new Error("the call never reached a pending hold");
}

async function approvedWrite(t: TestContext, policyWhileHeld: string) {
  const { app, policyPath } = await fixture(t);
  const session = await app.start(
    "Write the reviewed note",
    "fixture",
    undefined,
    undefined,
    profile.id,
  );
  const hold = await holdFor(app, session.id);
  await writeFile(policyPath, policyWhileHeld);
  assert.equal(
    app.decide(hold.holdId, { kind: "approved", by: "test-operator" }),
    true,
    "the operator approves the hold",
  );
  await app.settled();
  return { app, session };
}

function bodies(app: Workbench, sessionId: string) {
  return app.ledger(app.get(sessionId)!.workspace).then((chain) =>
    (chain?.entries ?? []).map((entry) => entry.body as Record<string, unknown>),
  );
}

test("a policy change during a hold refuses dispatch and records a truthful refusal", async (t) => {
  const { app, session } = await approvedWrite(t, DENY_POLICY);

  assert.deepEqual(app.workspace(session.id).files, {}, "the refused write must not happen");
  const records = await bodies(app, session.id);
  const refusal = records.find((body) => body.decision === "hold:refused-after-approval");
  assert.ok(refusal, "the signed chain must record the post-approval refusal");
  assert.equal(refusal.refusal, "policy-changed");
  assert.equal(refusal.approvedBy, "test-operator");
  assert.equal(
    typeof refusal.currentPolicyDigest,
    "string",
    "the record names the policy in force at dispatch",
  );
  assert.notEqual(refusal.currentPolicyDigest, (refusal.attribution as Record<string, unknown>).policyDigest);
  assert.equal(
    records.some((body) => body.decision === "hold:approved"),
    false,
    "a refused dispatch must not be recorded as an approval",
  );
});

test("an unchanged policy approves and dispatches the write", async (t) => {
  const { app, session } = await approvedWrite(t, HOLD_POLICY);

  assert.deepEqual(
    Object.keys(app.workspace(session.id).files),
    ["note"],
    "the approved write reaches the workspace",
  );
  const records = await bodies(app, session.id);
  assert.equal(
    records.some((body) => body.decision === "hold:approved"),
    true,
    "the signed chain records the approval",
  );
  assert.equal(
    records.some((body) => body.decision === "hold:refused-after-approval"),
    false,
    "nothing refused an unchanged policy",
  );
});

test("an approval at the exact expiry instant refuses dispatch", async (t) => {
  const { app } = await fixture(t);
  const realNow = Date.now;
  const base = realNow();
  let now = base;
  Date.now = () => now;
  try {
    const session = await app.start(
      "Write the reviewed note",
      "fixture",
      undefined,
      undefined,
      profile.id,
    );
    const hold = await holdFor(app, session.id);
    assert.equal(
      app.decide(hold.holdId, { kind: "approved", by: "test-operator" }),
      true,
    );
    // Equality is the boundary the loop exits on; the recheck must refuse it.
    now = hold.expiresAt;
    await app.settled();

    assert.deepEqual(app.workspace(session.id).files, {});
    const records = await bodies(app, session.id);
    const refusal = records.find(
      (body) => body.decision === "hold:refused-after-approval",
    );
    assert.ok(refusal, "the equality-boundary approval is refused");
    assert.equal(refusal.refusal, "expired");
    assert.equal(
      records.some((body) => body.decision === "hold:approved"),
      false,
      "a refused dispatch is never recorded as an approval",
    );
  } finally {
    Date.now = realNow;
  }
});

test("an expired hold records hold:expired, not an operator denial", async (t) => {
  const { app } = await fixture(t);
  const realNow = Date.now;
  const base = realNow();
  let now = base;
  Date.now = () => now;
  try {
    const session = await app.start(
      "Write the reviewed note",
      "fixture",
      undefined,
      undefined,
      profile.id,
    );
    const hold = await holdFor(app, session.id);
    now = hold.expiresAt;
    await app.settled();

    const records = await bodies(app, session.id);
    assert.equal(
      records.some((body) => body.decision === "hold:expired"),
      true,
      "the timeout is recorded as an expiry",
    );
    assert.equal(
      records.some((body) => body.decision === "hold:denied"),
      false,
      "nobody denied the call",
    );
    assert.deepEqual(app.workspace(session.id).files, {});
  } finally {
    Date.now = realNow;
  }
});

test("a stopped hold records hold:cancelled with no claimed approver", async (t) => {
  const { app } = await fixture(t);
  const session = await app.start(
    "Write the reviewed note",
    "fixture",
    undefined,
    undefined,
    profile.id,
  );
  const hold = await holdFor(app, session.id);
  app.stopRun(session.id);
  await app.settled();

  const records = await bodies(app, session.id);
  const cancelled = records.find((body) => body.decision === "hold:cancelled");
  assert.ok(cancelled, "a stop is recorded as a cancellation");
  assert.equal(
    "approvedBy" in cancelled,
    false,
    "cancellation is not a human approval",
  );
  assert.equal(
    records.some((body) => body.decision === "hold:denied"),
    false,
    "a stop is not an operator denial",
  );
  assert.deepEqual(app.workspace(session.id).files, {});
});

test("an operator denial followed by a stop stays a denial with no approvedBy", async (t) => {
  const { app } = await fixture(t);
  const session = await app.start(
    "Write the reviewed note",
    "fixture",
    undefined,
    undefined,
    profile.id,
  );
  const hold = await holdFor(app, session.id);
  assert.equal(
    app.decide(hold.holdId, {
      kind: "denied",
      by: "test-operator",
      reason: "too broad",
    }),
    true,
  );
  // Stop before the wait loop observes the decision: the terminal human
  // decision is still the denial, not a cancellation.
  app.stopRun(session.id);
  await app.settled();

  const records = await bodies(app, session.id);
  const denial = records.find((body) => body.decision === "hold:denied");
  assert.ok(denial, "the operator's denial is the recorded decision");
  assert.equal(denial.approvalReason, "too broad");
  assert.equal(
    "approvedBy" in denial,
    false,
    "a denial is not an approval and must not name an approver",
  );
  assert.equal(
    records.some((body) => body.decision === "hold:cancelled"),
    false,
    "a stop after the human decision does not rewrite it",
  );
  assert.deepEqual(app.workspace(session.id).files, {});
});

test("a stop inside the locked ledger window refuses the managed write", async (t) => {
  let turn = 0;
  const fetcher: typeof fetch = async (url, init) => {
    if (String(url).endsWith("/models")) return models();
    if (++turn > 1) return done();
    const body = JSON.parse(String(init?.body)) as {
      tools: Array<{ function: { name: string; description: string } }>;
    };
    const write = body.tools.find((item) =>
      item.function.description.startsWith("void_workspace_write:"),
    );
    assert.ok(write, "the write tool must be in the catalog");
    return Response.json({
      choices: [{
        message: {
          role: "assistant",
          content: null,
          tool_calls: [{
            id: "write-lock",
            type: "function",
            function: {
              name: write.function.name,
              arguments: JSON.stringify({ path: "note", content: "locked" }),
            },
          }],
        },
        finish_reason: "tool_calls",
      }],
    });
  };
  const { app } = await isolatedWorkbench(
    t,
    fetcher,
    { NOMO_PERMISSION_MODE: "normal" },
    { prefix: "nomo-stop-lock-" },
  );
  let sessionId: string | undefined;
  let abortOnLedger = true;
  const originalLedger = app.ledger.bind(app);
  // The seam is the ledger call inside the locked callback: once the tool
  // request event exists, the next ledger call is the callback's, and the
  // stop lands after the outer guard but before the write.
  app.ledger = async (workspace: string) => {
    const proof = await originalLedger(workspace);
    const started =
      sessionId !== undefined &&
      app.get(sessionId)?.events.some(
        (event) =>
          event.type === "tool.started" &&
          (event.payload as { tool?: string } | undefined)?.tool ===
            "void_workspace_write",
      );
    if (abortOnLedger && started && sessionId !== undefined) {
      abortOnLedger = false;
      app.stopRun(sessionId);
    }
    return proof;
  };
  const session = await app.start("Write through the lock", "fixture");
  sessionId = session.id;
  await app.settled();

  assert.equal(abortOnLedger, false, "the stop fired inside the ledger window");
  assert.deepEqual(
    app.workspace(session.id).files,
    {},
    "the write never reached the workspace",
  );
});

test("a stop during the subagent result read commits no outcome", async (t) => {
  let turn = 0;
  const fetcher: typeof fetch = async (url, init) => {
    if (String(url).endsWith("/models")) return models();
    if (++turn > 1) return done();
    const body = JSON.parse(String(init?.body)) as {
      tools: Array<{ function: { name: string; description: string } }>;
    };
    const read = body.tools.find((item) =>
      item.function.description.startsWith(`${SUBAGENT_RESULT_TOOL.name}:`),
    );
    assert.ok(read, "the subagent-result tool must be in the catalog");
    return Response.json({
      choices: [{
        message: {
          role: "assistant",
          content: null,
          tool_calls: [{
            id: "read-child",
            type: "function",
            function: {
              name: read.function.name,
              // The tool schema requires a 36-character session id.
              arguments: JSON.stringify({
                childId: "01234567-89ab-cdef-0123-456789abcdef",
              }),
            },
          }],
        },
        finish_reason: "tool_calls",
      }],
    });
  };
  const { app } = await isolatedWorkbench(
    t,
    fetcher,
    { NOMO_PERMISSION_MODE: "normal" },
    { prefix: "nomo-stop-subagent-read-" },
  );
  let stopped = false;
  // The seam is the read itself: it stops the run exactly once, after the
  // ledger-window guard and before the commit.
  app.subagentResult = async (parentId: string) => {
    if (!stopped) {
      stopped = true;
      app.stopRun(parentId);
    }
    return undefined;
  };
  const session = await app.start("Read the child result", "fixture");
  await app.settled();

  assert.equal(stopped, true, "the stop fired during the read");
  const chain = await app.ledger(session.workspace);
  const records = (chain?.entries ?? []).map(
    (entry) => entry.body as Record<string, unknown>,
  );
  assert.equal(
    records.some(
      (body) =>
        body.tool === SUBAGENT_RESULT_TOOL.name &&
        (body.decision === "execute:completed" ||
          body.decision === "execute:failed"),
    ),
    false,
    "neither outcome is committed after the stop during the read",
  );
});
