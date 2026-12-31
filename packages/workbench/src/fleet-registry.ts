/**
 * Milestone B groundwork (ADR 0001, sections 4, 5.2 and breakdown item B1):
 * fleet registry interface and an in-memory reference implementation.
 *
 * The registry is the durable record of agents, enforcement nodes and
 * revocations. Revocations are append-only: the interface offers append and
 * read, never update or delete. Each workspace has its own generation
 * sequence; the next revocation must carry exactly the next generation, so
 * duplicates, gaps and reordering are refused.
 *
 * Storage backends sit behind `FleetRegistry`. The local durable store (B2)
 * and any hosted store (B11, pending David's approval) implement the same
 * interface. This in-memory implementation is for tests and is not durable.
 *
 * Isolation: every read is keyed by tenant and, where applicable, workspace.
 */

import {
  isFleetIdentifier,
  parseFleetAgentRecord,
  parseFleetNodeRecord,
  parseFleetRevocationRecord,
  type FleetAgentRecord,
  type FleetNodeRecord,
  type FleetRevocationRecord,
} from "./fleet-identity.ts";

export interface FleetRegistry {
  /** Register an agent. Re-registering an identical record is a no-op. */
  registerAgent(record: FleetAgentRecord): Promise<void>;
  getAgent(
    tenantId: string,
    workspaceId: string,
    agentId: string,
  ): Promise<FleetAgentRecord | undefined>;
  listAgents(tenantId: string, workspaceId: string): Promise<FleetAgentRecord[]>;

  /** Record an enrolled node or an update to its inventory fields. */
  putNode(record: FleetNodeRecord): Promise<void>;
  getNode(tenantId: string, nodeId: string): Promise<FleetNodeRecord | undefined>;
  listNodes(tenantId: string): Promise<FleetNodeRecord[]>;

  /** Append a revocation. Append-only: there is no update or delete. */
  appendRevocation(record: FleetRevocationRecord): Promise<FleetRevocationRecord>;
  /** Revocations for a workspace with generation > `afterGeneration`, ascending. */
  listRevocations(
    tenantId: string,
    workspaceId: string,
    afterGeneration?: number,
  ): Promise<FleetRevocationRecord[]>;
  /** Highest generation recorded for a workspace, or 0 if none. */
  currentGeneration(tenantId: string, workspaceId: string): Promise<number>;
}

export type FleetRegistrySnapshot = Readonly<{
  version: 1;
  agents: readonly FleetAgentRecord[];
  nodes: readonly FleetNodeRecord[];
  revocations: readonly FleetRevocationRecord[];
}>;

function key(...parts: string[]): string {
  return JSON.stringify(parts);
}

function byId<T>(pick: (item: T) => string) {
  return (a: T, b: T) => (pick(a) < pick(b) ? -1 : pick(a) > pick(b) ? 1 : 0);
}

export class InMemoryFleetRegistry implements FleetRegistry {
  readonly #agents = new Map<string, FleetAgentRecord>();
  readonly #nodes = new Map<string, FleetNodeRecord>();
  readonly #revocations = new Map<string, FleetRevocationRecord[]>();

  /** Copy of all records, for durable stores that persist the registry. */
  exportSnapshot(): FleetRegistrySnapshot {
    const revocations = [...this.#revocations.values()]
      .flat()
      .sort(
        (a, b) =>
          key(a.tenantId, a.workspaceId).localeCompare(key(b.tenantId, b.workspaceId)) ||
          a.generation - b.generation,
      );
    return Object.freeze({
      version: 1 as const,
      agents: Object.freeze([...this.#agents.values()].sort(byId((a) => key(a.tenantId, a.workspaceId, a.agentId)))),
      nodes: Object.freeze([...this.#nodes.values()].sort(byId((n) => key(n.tenantId, n.nodeId)))),
      revocations: Object.freeze(revocations),
    });
  }

  /**
   * Rebuild a registry from a snapshot, re-validating every record and
   * replaying revocations in stored order so generation rules are enforced
   * again. Any inconsistency throws; a damaged snapshot is never read as
   * "nothing revoked".
   */
  static async fromSnapshot(value: unknown): Promise<InMemoryFleetRegistry> {
    if (
      typeof value !== "object" ||
      value === null ||
      Array.isArray(value) ||
      (value as Record<string, unknown>).version !== 1
    ) {
      throw new TypeError("Invalid fleet registry snapshot");
    }
    const snap = value as Record<string, unknown>;
    const keys = Object.keys(snap);
    if (
      keys.length !== 4 ||
      !keys.every((k) => ["version", "agents", "nodes", "revocations"].includes(k)) ||
      !Array.isArray(snap.agents) ||
      !Array.isArray(snap.nodes) ||
      !Array.isArray(snap.revocations)
    ) {
      throw new TypeError("Invalid fleet registry snapshot");
    }
    const registry = new InMemoryFleetRegistry();
    const storedStatus = new Map<string, string>();
    for (const agent of snap.agents) {
      const parsed = parseFleetAgentRecord(agent);
      const k = key(parsed.tenantId, parsed.workspaceId, parsed.agentId);
      if (registry.#agents.has(k)) throw new TypeError("Duplicate fleet agent in snapshot");
      // Status is restored as stored; revocation replay below must agree.
      registry.#agents.set(k, parsed);
      storedStatus.set(k, parsed.status);
    }
    for (const node of snap.nodes) {
      const parsed = parseFleetNodeRecord(node);
      const k = key(parsed.tenantId, parsed.nodeId);
      if (registry.#nodes.has(k)) throw new TypeError("Duplicate fleet node in snapshot");
      registry.#nodes.set(k, parsed);
    }
    const revokedByLog = new Set<string>();
    for (const revocation of snap.revocations) {
      const parsed = parseFleetRevocationRecord(revocation);
      await registry.appendRevocation(parsed);
      if (parsed.level === "agent")
        revokedByLog.add(key(parsed.tenantId, parsed.workspaceId, parsed.agentId!));
      if (parsed.level === "fleet") {
        for (const [ak, agent] of registry.#agents)
          if (agent.tenantId === parsed.tenantId && agent.workspaceId === parsed.workspaceId)
            revokedByLog.add(ak);
      }
    }
    // The stored status must agree with the log: an agent the log revokes
    // cannot be stored as active (the status was rolled back).
    for (const k of revokedByLog) {
      if (storedStatus.get(k) !== "revoked")
        throw new TypeError("Fleet registry snapshot disagrees with its revocation log");
    }
    return registry;
  }

  async registerAgent(record: FleetAgentRecord): Promise<void> {
    const parsed = parseFleetAgentRecord(record);
    const k = key(parsed.tenantId, parsed.workspaceId, parsed.agentId);
    const existing = this.#agents.get(k);
    if (existing) {
      if (
        existing.owner !== parsed.owner ||
        existing.registeredAt !== parsed.registeredAt
      ) {
        throw new TypeError("Fleet agent registration is immutable");
      }
      // Revocation is permanent (ADR section 5.3; reinstate is an open question).
      if (existing.status === "revoked" && parsed.status !== "revoked")
        throw new TypeError("Revoked fleet agent cannot be reinstated");
    }
    this.#agents.set(k, parsed);
  }

  async getAgent(
    tenantId: string,
    workspaceId: string,
    agentId: string,
  ): Promise<FleetAgentRecord | undefined> {
    return this.#agents.get(key(tenantId, workspaceId, agentId));
  }

  async listAgents(tenantId: string, workspaceId: string): Promise<FleetAgentRecord[]> {
    return [...this.#agents.values()]
      .filter((a) => a.tenantId === tenantId && a.workspaceId === workspaceId)
      .sort(byId((a) => a.agentId));
  }

  async putNode(record: FleetNodeRecord): Promise<void> {
    const parsed = parseFleetNodeRecord(record);
    const k = key(parsed.tenantId, parsed.nodeId);
    const existing = this.#nodes.get(k);
    if (existing) {
      if (
        existing.publicKey !== parsed.publicKey ||
        existing.enrolledAt !== parsed.enrolledAt
      ) {
        throw new TypeError("Fleet node enrollment is immutable");
      }
      if (existing.retiredAt !== undefined && parsed.retiredAt !== existing.retiredAt)
        throw new TypeError("Fleet node retirement is final");
      if (parsed.lastSeenGeneration < existing.lastSeenGeneration)
        throw new TypeError("Fleet node generation cannot decrease");
    }
    this.#nodes.set(k, parsed);
  }

  async getNode(tenantId: string, nodeId: string): Promise<FleetNodeRecord | undefined> {
    return this.#nodes.get(key(tenantId, nodeId));
  }

  async listNodes(tenantId: string): Promise<FleetNodeRecord[]> {
    return [...this.#nodes.values()]
      .filter((n) => n.tenantId === tenantId)
      .sort(byId((n) => n.nodeId));
  }

  async appendRevocation(
    record: FleetRevocationRecord,
  ): Promise<FleetRevocationRecord> {
    const parsed = parseFleetRevocationRecord(record);
    const k = key(parsed.tenantId, parsed.workspaceId);
    const log = this.#revocations.get(k) ?? [];
    const expected = log.length === 0 ? 1 : log[log.length - 1]!.generation + 1;
    if (parsed.generation !== expected) {
      throw new RangeError(
        `Fleet revocation generation must be ${expected} for this workspace, got ${parsed.generation}`,
      );
    }
    if (parsed.level !== "fleet") {
      const agent = this.#agents.get(
        key(parsed.tenantId, parsed.workspaceId, parsed.agentId!),
      );
      if (!agent) throw new TypeError("Fleet revocation references an unregistered agent");
    }
    log.push(parsed);
    this.#revocations.set(k, log);
    if (parsed.level === "agent") {
      const ak = key(parsed.tenantId, parsed.workspaceId, parsed.agentId!);
      const agent = this.#agents.get(ak)!;
      this.#agents.set(ak, Object.freeze({ ...agent, status: "revoked" as const }));
    } else if (parsed.level === "fleet") {
      // Fleet scope (workspace vs tenant) is an open ADR question (section 14,
      // item 6). Generation is per workspace, so a fleet revoke marks every
      // registered agent in that workspace revoked.
      for (const [ak, agent] of this.#agents) {
        if (agent.tenantId === parsed.tenantId && agent.workspaceId === parsed.workspaceId)
          this.#agents.set(ak, Object.freeze({ ...agent, status: "revoked" as const }));
      }
    }
    return parsed;
  }

  async listRevocations(
    tenantId: string,
    workspaceId: string,
    afterGeneration = 0,
  ): Promise<FleetRevocationRecord[]> {
    if (
      !isFleetIdentifier(tenantId) ||
      !isFleetIdentifier(workspaceId) ||
      typeof afterGeneration !== "number" ||
      !Number.isSafeInteger(afterGeneration) ||
      afterGeneration < 0
    ) {
      throw new TypeError("Invalid fleet revocation query");
    }
    return (this.#revocations.get(key(tenantId, workspaceId)) ?? []).filter(
      (r) => r.generation > afterGeneration,
    );
  }

  async currentGeneration(tenantId: string, workspaceId: string): Promise<number> {
    const log = this.#revocations.get(key(tenantId, workspaceId)) ?? [];
    return log.length === 0 ? 0 : log[log.length - 1]!.generation;
  }
}
