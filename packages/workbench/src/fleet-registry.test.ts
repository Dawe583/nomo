import assert from "node:assert/strict";
import test from "node:test";
import { InMemoryFleetRegistry } from "./fleet-registry.ts";
import type { FleetAgentRecord, FleetRevocationRecord } from "./fleet-identity.ts";

const agent = (over: Partial<FleetAgentRecord> = {}): FleetAgentRecord => ({
  tenantId: "tenant-1",
  workspaceId: "workspace-1",
  agentId: "agent-1",
  owner: "local-operator",
  status: "active",
  registeredAt: "2026-12-30T15:00:00.000Z",
  ...over,
});

const revocation = (
  generation: number,
  over: Partial<FleetRevocationRecord> = {},
): FleetRevocationRecord => ({
  tenantId: "tenant-1",
  workspaceId: "workspace-1",
  generation,
  level: "agent",
  agentId: "agent-1",
  requestedBy: "local-operator",
  ledger: { workspace: "workspace-1", seq: generation, hash: "b".repeat(64) },
  inventory: ["node-a"],
  ...over,
});

async function seeded(): Promise<InMemoryFleetRegistry> {
  const registry = new InMemoryFleetRegistry();
  await registry.registerAgent(agent());
  await registry.registerAgent(agent({ agentId: "agent-2" }));
  return registry;
}

test("generations strictly increase per workspace", async () => {
  const registry = await seeded();
  assert.equal(await registry.currentGeneration("tenant-1", "workspace-1"), 0);
  await registry.appendRevocation(revocation(1));
  await registry.appendRevocation(revocation(2, { agentId: "agent-2" }));
  assert.equal(await registry.currentGeneration("tenant-1", "workspace-1"), 2);
  assert.deepEqual(
    (await registry.listRevocations("tenant-1", "workspace-1")).map((r) => r.generation),
    [1, 2],
  );
  assert.deepEqual(
    (await registry.listRevocations("tenant-1", "workspace-1", 1)).map((r) => r.generation),
    [2],
  );
});

test("duplicate, skipped and reordered generations are refused", async () => {
  const registry = await seeded();
  await registry.appendRevocation(revocation(1));
  await assert.rejects(registry.appendRevocation(revocation(1)), RangeError);
  await assert.rejects(registry.appendRevocation(revocation(3)), RangeError);
  await registry.appendRevocation(revocation(2, { agentId: "agent-2" }));
  await assert.rejects(registry.appendRevocation(revocation(2)), RangeError);
  assert.equal((await registry.listRevocations("tenant-1", "workspace-1")).length, 2);
});

test("generation sequences are independent per workspace and tenant", async () => {
  const registry = await seeded();
  await registry.registerAgent(agent({ workspaceId: "workspace-2" }));
  await registry.registerAgent(agent({ tenantId: "tenant-2" }));
  await registry.appendRevocation(revocation(1));
  await registry.appendRevocation(revocation(1, { workspaceId: "workspace-2" }));
  await registry.appendRevocation(revocation(1, { tenantId: "tenant-2" }));
  assert.equal(await registry.currentGeneration("tenant-1", "workspace-2"), 1);
  assert.equal(await registry.currentGeneration("tenant-2", "workspace-1"), 1);
});

test("reads are isolated by tenant and workspace", async () => {
  const registry = await seeded();
  await registry.registerAgent(agent({ tenantId: "tenant-2" }));
  await registry.appendRevocation(revocation(1));
  assert.equal(await registry.getAgent("tenant-3", "workspace-1", "agent-1"), undefined);
  assert.equal(await registry.getAgent("tenant-1", "workspace-9", "agent-1"), undefined);
  assert.deepEqual(await registry.listAgents("tenant-3", "workspace-1"), []);
  assert.deepEqual(await registry.listRevocations("tenant-2", "workspace-1"), []);
  assert.deepEqual(
    (await registry.listAgents("tenant-1", "workspace-1")).map((a) => a.agentId),
    ["agent-1", "agent-2"],
  );
});

test("agent revocation is recorded and permanent; run revocation leaves the agent active", async () => {
  const registry = await seeded();
  await registry.appendRevocation(revocation(1, { level: "run", runId: "run-1" }));
  assert.equal((await registry.getAgent("tenant-1", "workspace-1", "agent-1"))?.status, "active");
  await registry.appendRevocation(revocation(2));
  assert.equal((await registry.getAgent("tenant-1", "workspace-1", "agent-1"))?.status, "revoked");
  await assert.rejects(registry.registerAgent(agent({ status: "active" })), TypeError);
  await assert.rejects(
    registry.appendRevocation(revocation(3, { agentId: "ghost-agent" })),
    TypeError,
  );
});

test("fleet revocation marks every agent in the workspace revoked", async () => {
  const registry = await seeded();
  await registry.registerAgent(agent({ workspaceId: "workspace-2" }));
  await registry.appendRevocation(
    revocation(1, { level: "fleet", agentId: undefined }),
  );
  const statuses = (await registry.listAgents("tenant-1", "workspace-1")).map((a) => a.status);
  assert.deepEqual(statuses, ["revoked", "revoked"]);
  assert.equal(
    (await registry.getAgent("tenant-1", "workspace-2", "agent-1"))?.status,
    "active",
  );
});

test("registration is immutable and node retirement is final", async () => {
  const registry = await seeded();
  await registry.registerAgent(agent());
  await assert.rejects(registry.registerAgent(agent({ owner: "someone-else" })), TypeError);

  const node = {
    tenantId: "tenant-1",
    nodeId: "node-a",
    publicKey: "MCowBQYDK2VwAyEA",
    workspaces: ["workspace-1"],
    enrolledAt: "2026-12-30T15:00:00.000Z",
    lastSeenGeneration: 0,
    lastHeartbeatAt: "2026-12-30T15:00:00.000Z",
  };
  await registry.putNode(node);
  await registry.putNode({ ...node, lastSeenGeneration: 2 });
  await assert.rejects(registry.putNode({ ...node, lastSeenGeneration: 1 }), TypeError);
  await registry.putNode({ ...node, lastSeenGeneration: 2, retiredAt: "2026-12-30T16:00:00.000Z" });
  await assert.rejects(registry.putNode({ ...node, lastSeenGeneration: 2 }), TypeError);
  await assert.rejects(registry.putNode({ ...node, publicKey: "other" }), TypeError);
  assert.equal(await registry.getNode("tenant-2", "node-a"), undefined);
  assert.equal((await registry.listNodes("tenant-1")).length, 1);
});
