import assert from "node:assert/strict";
import test from "node:test";
import { mkdtemp, readFile, rm, stat, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import {
  LOCAL_FLEET_REGISTRY_FILE,
  LocalFleetRegistry,
} from "./fleet-registry-local.ts";
import { InMemoryFleetRegistry } from "./fleet-registry.ts";
import type { FleetAgentRecord } from "./fleet-identity.ts";

const agent = (over: Partial<FleetAgentRecord> = {}): FleetAgentRecord => ({
  tenantId: "tenant-1",
  workspaceId: "workspace-1",
  agentId: "agent-1",
  owner: "local-operator",
  status: "active",
  registeredAt: "2026-12-30T15:00:00.000Z",
  ...over,
});

async function tempDir(): Promise<string> {
  return mkdtemp(join(tmpdir(), "nomo-fleet-registry-"));
}

test("registry survives restart with agents, nodes and revocations", async () => {
  const dir = await tempDir();
  try {
    const first = await LocalFleetRegistry.open(dir);
    await first.registerAgent(agent());
    await first.appendRevocation({
      tenantId: "tenant-1",
      workspaceId: "workspace-1",
      generation: 1,
      level: "agent",
      agentId: "agent-1",
      requestedBy: "local-operator",
      ledger: { workspace: "workspace-1", seq: 7, hash: "c".repeat(64) },
      inventory: ["node-a"],
    });
    const second = await LocalFleetRegistry.open(dir);
    assert.equal((await second.getAgent("tenant-1", "workspace-1", "agent-1"))?.status, "revoked");
    assert.equal(await second.currentGeneration("tenant-1", "workspace-1"), 1);
    await assert.rejects(second.appendRevocation({
      tenantId: "tenant-1",
      workspaceId: "workspace-1",
      generation: 1,
      level: "agent",
      agentId: "agent-1",
      requestedBy: "local-operator",
      ledger: { workspace: "workspace-1", seq: 8, hash: "c".repeat(64) },
      inventory: [],
    }), RangeError);
    const mode = (await stat(join(dir, LOCAL_FLEET_REGISTRY_FILE))).mode & 0o777;
    assert.equal(mode, 0o600);
  } finally {
    await rm(dir, { recursive: true, force: true });
  }
});

test("import restores snapshot and evidence revocations idempotently, including sessionless agents", async () => {
  const dir = await tempDir();
  try {
    const registry = await LocalFleetRegistry.open(dir);
    await registry.registerAgent(agent({ agentId: "agent-known" }));
    const input = {
      tenantId: "tenant-1",
      workspaceId: "workspace-1",
      owner: "local-operator",
      snapshotRevokedAgents: ["agent-known", "agent-sessionless", "Bad Id"],
      evidence: {
        "workspace-1": [
          { body: { tool: "agent_revoke", revokedAgentId: "agent-evidence" } },
          { body: { tool: "write" } },
        ],
      },
      importedAt: "2026-12-30T15:30:00.000Z",
    };
    const first = await registry.importLocalRevocations(input);
    assert.deepEqual(first.imported, ["agent-evidence", "agent-known", "agent-sessionless"]);
    assert.equal(first.skipped, 1);

    const again = await registry.importLocalRevocations(input);
    assert.deepEqual(again.imported, []);
    assert.deepEqual(again.alreadyRevoked, ["agent-evidence", "agent-known", "agent-sessionless"]);

    const reopened = await LocalFleetRegistry.open(dir);
    for (const id of ["agent-evidence", "agent-known", "agent-sessionless"])
      assert.equal((await reopened.getAgent("tenant-1", "workspace-1", id))?.status, "revoked", id);
    assert.equal(
      (await reopened.getAgent("tenant-1", "workspace-1", "agent-known"))?.registeredAt,
      "2026-12-30T15:00:00.000Z",
    );
    // Imported local revocations do not invent registry generations.
    assert.equal(await reopened.currentGeneration("tenant-1", "workspace-1"), 0);

    const text = await readFile(join(dir, LOCAL_FLEET_REGISTRY_FILE), "utf8");
    assert.doesNotMatch(text, /token/i);
  } finally {
    await rm(dir, { recursive: true, force: true });
  }
});

test("a damaged registry file fails closed instead of opening empty", async () => {
  const dir = await tempDir();
  try {
    const path = join(dir, LOCAL_FLEET_REGISTRY_FILE);
    await writeFile(path, "{not json");
    await assert.rejects(LocalFleetRegistry.open(dir), /unreadable/);
    await writeFile(path, JSON.stringify({ version: 1, agents: [], nodes: [] }));
    await assert.rejects(LocalFleetRegistry.open(dir), /snapshot/);
    await writeFile(
      path,
      JSON.stringify({
        version: 1,
        agents: [],
        nodes: [],
        revocations: [
          {
            tenantId: "tenant-1",
            workspaceId: "workspace-1",
            generation: 2,
            level: "fleet",
            requestedBy: "local-operator",
            ledger: { workspace: "workspace-1", seq: 1, hash: "d".repeat(64) },
            inventory: [],
          },
        ],
      }),
    );
    await assert.rejects(LocalFleetRegistry.open(dir), RangeError);
  } finally {
    await rm(dir, { recursive: true, force: true });
  }
});

test("snapshot restore rejects duplicate agents and keeps imported revocations", async () => {
  const memory = new InMemoryFleetRegistry();
  await memory.registerAgent(agent({ status: "revoked" }));
  const restored = await InMemoryFleetRegistry.fromSnapshot(
    JSON.parse(JSON.stringify(memory.exportSnapshot())),
  );
  assert.equal((await restored.getAgent("tenant-1", "workspace-1", "agent-1"))?.status, "revoked");
  const snap = memory.exportSnapshot();
  await assert.rejects(
    InMemoryFleetRegistry.fromSnapshot({ ...snap, agents: [agent(), agent()] }),
    /Duplicate/,
  );
});

test("snapshot restore refuses an agent stored active after the log revoked it", async () => {
  const memory = new InMemoryFleetRegistry();
  await memory.registerAgent(agent());
  await memory.appendRevocation({
    tenantId: "tenant-1",
    workspaceId: "workspace-1",
    generation: 1,
    level: "agent",
    agentId: "agent-1",
    requestedBy: "local-operator",
    ledger: { workspace: "workspace-1", seq: 1, hash: "e".repeat(64) },
    inventory: [],
  });
  const snap = JSON.parse(JSON.stringify(memory.exportSnapshot()));
  snap.agents[0].status = "active";
  await assert.rejects(InMemoryFleetRegistry.fromSnapshot(snap), /disagrees/);
});
