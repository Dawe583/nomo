import test, { describe } from "node:test";
import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { ApprovalBroker, loadPending, savePending, type ApprovalNotification } from "./approvals.ts";
import { HoldQueue, holdErrorMessage } from "./hold.ts";
import type { PolicyCall } from "./decide.ts";

const POLICY_DIGEST = "a".repeat(64);
const ARGS_DIGEST = "d".repeat(64);

describe("ApprovalBroker", () => {
  test("register records the pending hold and notifies the configured channel", () => {
    const notifications: ApprovalNotification[] = [];
    const queue = new HoldQueue();
    const call = policyCall();
    void queue.hold(heldCall(), 60);
    const broker = new ApprovalBroker({
      channels: {
        cli: { notify(approval) { notifications.push(approval); } },
      },
    });

    const record = broker.register(queue, call);

    assert.equal(record.holdId, "h0001");
    assert.equal(record.status, "pending");
    assert.equal(record.call.tool, call.tool);
    assert.deepEqual(record.notify, ["cli"]);
    assert.equal(notifications.length, 1);
    assert.equal(notifications[0]?.holdId, record.holdId);
  });

  test("decide routes approval to the hold queue", async () => {
    const queue = new HoldQueue();
    const promise = queue.hold(heldCall(), 60);
    const broker = new ApprovalBroker();
    const record = broker.register(queue, policyCall());

    assert.equal(broker.decide(record.holdId, { kind: "approved", by: "ada" }), true);
    const resolution = await promise;

    assert.equal(resolution.outcome.kind, "released");
    assert.deepEqual(resolution.outcome, { kind: "released", release: { kind: "approved" } });
    assert.equal(broker.get(record.holdId)?.status, "approved");
    assert.equal(broker.get(record.holdId)?.by, "ada");
  });

  test("decide routes denial to the hold queue", async () => {
    const queue = new HoldQueue();
    const promise = queue.hold(heldCall(), 60);
    const broker = new ApprovalBroker();
    const record = broker.register(queue, policyCall());

    assert.equal(broker.decide(record.holdId, { kind: "denied", by: "bea", reason: "too broad" }), true);
    const resolution = await promise;

    assert.equal(resolution.outcome.kind, "released");
    assert.deepEqual(resolution.outcome, { kind: "released", release: { kind: "denied", by: "bea" } });
    assert.equal(broker.get(record.holdId)?.status, "denied");
    assert.equal(broker.get(record.holdId)?.reason, "too broad");
  });

  test("expire resolves due holds as expired without sleeping", async () => {
    const queue = new HoldQueue();
    const promise = queue.hold(heldCall(), 60);
    const broker = new ApprovalBroker();
    const record = broker.register(queue, policyCall());

    const expired = broker.expire(record.expiresAt);
    const resolution = await promise;

    assert.equal(expired.length, 1);
    assert.equal(expired[0]?.status, "expired");
    assert.equal(resolution.outcome.kind, "expired");
    assert.equal(broker.get(record.holdId)?.status, "expired");
  });

  test("denied approvals produce the readable hold error", async () => {
    const queue = new HoldQueue();
    const promise = queue.hold(heldCall(), 60);
    const broker = new ApprovalBroker();
    const record = broker.register(queue, policyCall());

    broker.decide(record.holdId, { kind: "denied", by: "casey" });
    const resolution = await promise;
    const body = holdErrorMessage(resolution.call, resolution.outcome, "hold");

    assert.match(body.message, /was denied by a human/);
    assert.match(body.message, /Do not retry the same call/);
    assert.equal(body.data.result, "denied");
  });

  test("decision evidence text is bounded and control-free at the shared layer", () => {
    const queue = new HoldQueue();
    void queue.hold(heldCall(), 60);
    const broker = new ApprovalBroker();
    const record = broker.register(queue, policyCall());

    assert.throws(
      () => broker.decide(record.holdId, { kind: "approved", by: "a".repeat(161) }),
      /at most 160 characters/,
    );
    assert.throws(
      () => broker.decide(record.holdId, { kind: "approved", by: "ada\x1b[31m" }),
      /without control text/,
    );
    assert.throws(
      () => broker.decide(record.holdId, { kind: "denied", by: "ada", reason: "r".repeat(2001) }),
      /at most 2000 characters/,
    );
    assert.throws(
      () => broker.decide(record.holdId, { kind: "denied", by: "ada", reason: "ok\x07bell" }),
      /control text/,
    );
    // Prose whitespace in a reason is legitimate evidence formatting.
    assert.equal(
      broker.decide(record.holdId, { kind: "denied", by: "ada", reason: "line one\nline two\ttabbed" }),
      true,
    );
  });

  test("register binds the policy digest and persists it with the pending record", async () => {
    const dir = await mkdtemp(join(tmpdir(), "nomo-approvals-digest-"));
    const broker = new ApprovalBroker({ stateDir: dir });
    try {
      const queue = new HoldQueue();
      void queue.hold(heldCall(), 60);
      const record = broker.register(queue, policyCall(), POLICY_DIGEST, ARGS_DIGEST);

      assert.equal(record.policyDigest, POLICY_DIGEST);
      assert.equal(record.argsDigest, ARGS_DIGEST);
      const pending = loadPending(dir)[0];
      assert.equal(pending?.policyDigest, POLICY_DIGEST);
      assert.equal(pending?.argsDigest, ARGS_DIGEST);
    } finally {
      broker.close();
      await rm(dir, { recursive: true, force: true });
    }
  });

  test("a legacy record without a policy digest is tolerated as unknown", async () => {
    const dir = await mkdtemp(join(tmpdir(), "nomo-approvals-legacy-"));
    const broker = new ApprovalBroker({ stateDir: dir });
    try {
      const queue = new HoldQueue();
      void queue.hold(heldCall(), 60);
      const record = broker.register(queue, policyCall());

      assert.equal("policyDigest" in record, false);
      assert.equal("argsDigest" in record, false);
      const pending = loadPending(dir)[0];
      assert.ok(pending);
      assert.equal("policyDigest" in pending, false);
      assert.equal("argsDigest" in pending, false);
    } finally {
      broker.close();
      await rm(dir, { recursive: true, force: true });
    }
  });

  test("a malformed policy digest is refused on register and on load", async () => {
    const dir = await mkdtemp(join(tmpdir(), "nomo-approvals-bad-digest-"));
    const broker = new ApprovalBroker({ stateDir: dir });
    try {
      const queue = new HoldQueue();
      void queue.hold(heldCall(), 60);
      assert.throws(
        () => broker.register(queue, policyCall(), `sha256:${POLICY_DIGEST}`),
        /64 lowercase hex characters/,
      );
      assert.throws(
        () => broker.register(queue, policyCall(), POLICY_DIGEST, "sha256:" + ARGS_DIGEST),
        /64 lowercase hex characters/,
      );
      savePending(dir, [{
        holdId: "h0001",
        decisionToken: "token",
        call: policyCall(),
        expiresAt: Date.now() + 60_000,
        status: "pending",
        notify: ["cli"],
        policyDigest: "not-a-digest",
      }]);
      assert.throws(() => loadPending(dir), /policyDigest must be 64 lowercase hex characters/);
      savePending(dir, [{
        holdId: "h0001",
        decisionToken: "token",
        call: policyCall(),
        expiresAt: Date.now() + 60_000,
        status: "pending",
        notify: ["cli"],
        argsDigest: "not-a-digest",
      }]);
      assert.throws(() => loadPending(dir), /argsDigest must be 64 lowercase hex characters/);
    } finally {
      broker.close();
      await rm(dir, { recursive: true, force: true });
    }
  });

  test("a hold is decided once, and a digest-bound hold keeps that atomicity", async () => {
    const queue = new HoldQueue();
    const promise = queue.hold(heldCall(), 60);
    const broker = new ApprovalBroker();
    const record = broker.register(queue, policyCall(), POLICY_DIGEST, ARGS_DIGEST);

    assert.equal(broker.decide(record.holdId, { kind: "approved", by: "ada" }), true);
    assert.equal(broker.decide(record.holdId, { kind: "denied", by: "bea" }), false);
    assert.equal((await promise).outcome.kind, "released");
    assert.equal(broker.get(record.holdId)?.status, "approved");
  });
});

function policyCall(): PolicyCall {
  return {
    tool: "aws.s3.bucket.delete",
    connector: "aws",
    workspace: "test",
    klass: "r3",
    blastRadius: 3,
  };
}

function heldCall(): Parameters<HoldQueue["hold"]>[0] {
  return {
    tool: "aws.s3.bucket.delete",
    klass: "r3",
    blastRadius: 3,
    ruleIndex: 0,
    rationale: "approval required",
    args: { n: 3 },
    notify: ["cli"],
  };
}
