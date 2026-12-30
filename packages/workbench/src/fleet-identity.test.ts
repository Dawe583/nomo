import assert from "node:assert/strict";
import test from "node:test";
import {
  isFleetAgentId,
  parseFleetAgentRecord,
  parseFleetNodeRecord,
  parseFleetRevocationRecord,
} from "./fleet-identity.ts";

const agent = {
  tenantId: "tenant-1",
  workspaceId: "workspace-1",
  agentId: "demo-support-bot",
  owner: "local-operator",
  status: "active",
  registeredAt: "2026-12-30T15:00:00.000Z",
};

const node = {
  tenantId: "tenant-1",
  nodeId: "node-a",
  publicKey: "MCowBQYDK2VwAyEA",
  workspaces: ["workspace-2", "workspace-1"],
  enrolledAt: "2026-12-30T15:00:00.000Z",
  lastSeenGeneration: 0,
  lastHeartbeatAt: "2026-12-30T15:00:00.000Z",
};

const revocation = {
  tenantId: "tenant-1",
  workspaceId: "workspace-1",
  generation: 1,
  level: "agent",
  agentId: "demo-support-bot",
  requestedBy: "local-operator",
  ledger: { workspace: "workspace-1", seq: 42, hash: "a".repeat(64) },
  inventory: ["node-b", "node-a"],
};

test("agent ids follow the contract pattern", () => {
  assert.equal(isFleetAgentId("demo-support-bot"), true);
  for (const bad of ["", "Demo", "-lead", "a b", "a".repeat(65), 3])
    assert.equal(isFleetAgentId(bad), false, String(bad));
});

test("agent records match ADR 5.2 and reject unknown keys", () => {
  const parsed = parseFleetAgentRecord({ ...agent });
  assert.deepEqual(parsed, agent);
  assert.equal(Object.isFrozen(parsed), true);
  assert.throws(() => parseFleetAgentRecord({ ...agent, token: "x" }), TypeError);
  assert.throws(() => parseFleetAgentRecord({ ...agent, status: "enrolled" }), TypeError);
  assert.throws(() => parseFleetAgentRecord({ ...agent, registeredAt: 1_000 }), TypeError);
  assert.throws(() => parseFleetAgentRecord({ ...agent, registeredAt: "yesterday" }), TypeError);
  const { owner: _owner, ...missing } = agent;
  assert.throws(() => parseFleetAgentRecord(missing), TypeError);
});

test("node records validate, sort workspaces and keep optional retirement", () => {
  const parsed = parseFleetNodeRecord({ ...node });
  assert.deepEqual(parsed.workspaces, ["workspace-1", "workspace-2"]);
  assert.equal("retiredAt" in parsed, false);
  const retired = parseFleetNodeRecord({ ...node, retiredAt: "2026-12-30T16:00:00.000Z" });
  assert.equal(retired.retiredAt, "2026-12-30T16:00:00.000Z");
  assert.throws(() => parseFleetNodeRecord({ ...node, workspaces: [] }), TypeError);
  assert.throws(() => parseFleetNodeRecord({ ...node, workspaces: ["w", "w"] }), TypeError);
  assert.throws(() => parseFleetNodeRecord({ ...node, privateKey: "x" }), TypeError);
  assert.throws(() => parseFleetNodeRecord({ ...node, lastSeenGeneration: -1 }), TypeError);
});

test("revocation records keep run, agent and fleet levels distinct", () => {
  const parsed = parseFleetRevocationRecord({ ...revocation });
  assert.deepEqual(parsed.inventory, ["node-a", "node-b"]);
  assert.equal(Object.isFrozen(parsed.ledger), true);

  const run = parseFleetRevocationRecord({ ...revocation, level: "run", runId: "run-1" });
  assert.equal(run.runId, "run-1");
  const fleet = parseFleetRevocationRecord({
    ...revocation,
    level: "fleet",
    agentId: undefined,
  });
  assert.equal("agentId" in fleet, false);

  assert.throws(() => parseFleetRevocationRecord({ ...revocation, level: "run" }), TypeError);
  assert.throws(() => parseFleetRevocationRecord({ ...revocation, runId: "run-1" }), TypeError);
  assert.throws(
    () => parseFleetRevocationRecord({ ...revocation, level: "fleet" }),
    TypeError,
  );
  assert.throws(() => parseFleetRevocationRecord({ ...revocation, generation: 0 }), TypeError);
  assert.throws(() => parseFleetRevocationRecord({ ...revocation, generation: 1.5 }), TypeError);
  assert.throws(
    () => parseFleetRevocationRecord({ ...revocation, ledger: { ...revocation.ledger, hash: "zz" } }),
    TypeError,
  );
  assert.throws(() => parseFleetRevocationRecord({ ...revocation, tokenDigest: "x" }), TypeError);
  assert.throws(() => parseFleetRevocationRecord({ ...revocation, reason: "x".repeat(501) }), TypeError);
  assert.throws(() => parseFleetRevocationRecord({ ...revocation, inventory: ["n", "n"] }), TypeError);
});
