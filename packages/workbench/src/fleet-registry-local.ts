/**
 * Milestone B (ADR 0001, section 4 decision 1 "Local" and breakdown item B2):
 * local durable fleet registry in the Workbench data directory.
 *
 * - Single-host store: it is the authority for this host only and never
 *   reports fleet-wide success. Hosted storage (B11) is out of scope and
 *   pending David's approval; it would implement the same `FleetRegistry`.
 * - One JSON snapshot file, written atomically (temporary file, fsync,
 *   rename) with owner-only permissions. Every mutation is persisted before
 *   it resolves; if persisting fails, the in-memory state is rolled back and
 *   the error propagates (fail closed).
 * - A missing file is an empty registry. An unreadable, malformed or
 *   inconsistent file throws on open; it is never treated as "nothing
 *   revoked".
 * - Only registry metadata is written. Records reject unknown keys, so no
 *   token value can be stored.
 * - Import of existing local revocations (Workbench snapshot `revokedAgents`
 *   and signed `agent_revoke` evidence) is idempotent. The registry is an
 *   operational index; the signed ledger stays the evidence root.
 */

import {
  closeSync,
  existsSync,
  fsyncSync,
  lstatSync,
  mkdirSync,
  openSync,
  readFileSync,
  renameSync,
  writeFileSync,
} from "node:fs";
import { join } from "node:path";
import {
  isFleetAgentId,
  isFleetIdentifier,
  isFleetTimestamp,
  type FleetAgentRecord,
  type FleetNodeRecord,
  type FleetRevocationRecord,
} from "./fleet-identity.ts";
import { InMemoryFleetRegistry, type FleetRegistry } from "./fleet-registry.ts";

export const LOCAL_FLEET_REGISTRY_FILE = "fleet-registry.json";

export type LocalRevocationImport = Readonly<{
  tenantId: string;
  workspaceId: string;
  /** Operator principal recorded as owner of agents created by the import. */
  owner: string;
  /** `revokedAgents` from the saved Workbench snapshot. */
  snapshotRevokedAgents: readonly unknown[];
  /** Signed evidence chains keyed by workspace, as the Workbench stores them. */
  evidence: Readonly<Record<string, readonly unknown[]>>;
  /** Timestamp recorded for agents created by the import. */
  importedAt: string;
}>;

export type LocalRevocationImportResult = Readonly<{
  /** Agents newly marked revoked by this import. */
  imported: readonly string[];
  /** Agents already revoked before this import. */
  alreadyRevoked: readonly string[];
  /** Entries that were not valid agent ids and were skipped. */
  skipped: number;
}>;

export class LocalFleetRegistry implements FleetRegistry {
  readonly path: string;
  #inner: InMemoryFleetRegistry;
  #queue: Promise<unknown> = Promise.resolve();

  private constructor(path: string, inner: InMemoryFleetRegistry) {
    this.path = path;
    this.#inner = inner;
  }

  /** Open (or start) the registry file inside `directory`. */
  static async open(directory: string): Promise<LocalFleetRegistry> {
    if (typeof directory !== "string" || directory.length === 0)
      throw new TypeError("Invalid fleet registry directory");
    mkdirSync(directory, { recursive: true, mode: 0o700 });
    const path = join(directory, LOCAL_FLEET_REGISTRY_FILE);
    if (!existsSync(path)) return new LocalFleetRegistry(path, new InMemoryFleetRegistry());
    const stat = lstatSync(path);
    if (!stat.isFile()) throw new Error("Fleet registry path is not a regular file");
    let parsed: unknown;
    try {
      parsed = JSON.parse(readFileSync(path, "utf8"));
    } catch {
      throw new Error("Fleet registry file is unreadable");
    }
    return new LocalFleetRegistry(path, await InMemoryFleetRegistry.fromSnapshot(parsed));
  }

  #persist(inner: InMemoryFleetRegistry): void {
    const temporary = `${this.path}.${process.pid}.tmp`;
    const fd = openSync(temporary, "w", 0o600);
    try {
      writeFileSync(fd, JSON.stringify(inner.exportSnapshot()));
      fsyncSync(fd);
    } finally {
      closeSync(fd);
    }
    renameSync(temporary, this.path);
  }

  /** Serialize mutations; persist before publishing the new state. */
  #mutate<T>(change: (inner: InMemoryFleetRegistry) => Promise<T>): Promise<T> {
    const run = this.#queue.then(async () => {
      const next = await InMemoryFleetRegistry.fromSnapshot(this.#inner.exportSnapshot());
      const result = await change(next);
      this.#persist(next);
      this.#inner = next;
      return result;
    });
    this.#queue = run.catch(() => undefined);
    return run;
  }

  registerAgent(record: FleetAgentRecord): Promise<void> {
    return this.#mutate((inner) => inner.registerAgent(record));
  }

  getAgent(tenantId: string, workspaceId: string, agentId: string) {
    return this.#inner.getAgent(tenantId, workspaceId, agentId);
  }

  listAgents(tenantId: string, workspaceId: string) {
    return this.#inner.listAgents(tenantId, workspaceId);
  }

  putNode(record: FleetNodeRecord): Promise<void> {
    return this.#mutate((inner) => inner.putNode(record));
  }

  getNode(tenantId: string, nodeId: string) {
    return this.#inner.getNode(tenantId, nodeId);
  }

  listNodes(tenantId: string) {
    return this.#inner.listNodes(tenantId);
  }

  appendRevocation(record: FleetRevocationRecord): Promise<FleetRevocationRecord> {
    return this.#mutate((inner) => inner.appendRevocation(record));
  }

  listRevocations(tenantId: string, workspaceId: string, afterGeneration?: number) {
    return this.#inner.listRevocations(tenantId, workspaceId, afterGeneration);
  }

  currentGeneration(tenantId: string, workspaceId: string) {
    return this.#inner.currentGeneration(tenantId, workspaceId);
  }

  /**
   * Import revocations the local Workbench already holds. Agents named in the
   * snapshot or in signed `agent_revoke` evidence become revoked; unknown
   * agents are registered as revoked. No revocation generation is assigned:
   * generations belong to registry-issued revocations, and imported local
   * revocations predate the registry. Running the import again changes
   * nothing.
   */
  importLocalRevocations(input: LocalRevocationImport): Promise<LocalRevocationImportResult> {
    return this.#mutate(async (inner) => {
      if (
        !input ||
        !isFleetIdentifier(input.tenantId) ||
        !isFleetIdentifier(input.workspaceId) ||
        !isFleetIdentifier(input.owner) ||
        !isFleetTimestamp(input.importedAt)
      ) {
        throw new TypeError("Invalid local revocation import");
      }
      const candidates: unknown[] = Array.isArray(input.snapshotRevokedAgents)
        ? [...input.snapshotRevokedAgents]
        : [];
      if (input.evidence && typeof input.evidence === "object") {
        for (const entries of Object.values(input.evidence)) {
          if (!Array.isArray(entries)) continue;
          for (const entry of entries) {
            const body = (entry as { body?: unknown } | null)?.body;
            if (typeof body !== "object" || body === null) continue;
            const b = body as Record<string, unknown>;
            if (b.tool === "agent_revoke" && typeof b.revokedAgentId === "string")
              candidates.push(b.revokedAgentId);
          }
        }
      }
      const imported: string[] = [];
      const alreadyRevoked: string[] = [];
      let skipped = 0;
      for (const candidate of new Set(candidates)) {
        if (!isFleetAgentId(candidate)) {
          skipped += 1;
          continue;
        }
        const existing = await inner.getAgent(input.tenantId, input.workspaceId, candidate);
        if (existing?.status === "revoked") {
          alreadyRevoked.push(candidate);
          continue;
        }
        await inner.registerAgent({
          tenantId: input.tenantId,
          workspaceId: input.workspaceId,
          agentId: candidate,
          owner: existing?.owner ?? input.owner,
          status: "revoked",
          registeredAt: existing?.registeredAt ?? input.importedAt,
        });
        imported.push(candidate);
      }
      return Object.freeze({
        imported: Object.freeze(imported.sort()),
        alreadyRevoked: Object.freeze(alreadyRevoked.sort()),
        skipped,
      });
    });
  }
}
