/**
 * Milestone B groundwork (ADR 0001, section 5.2 and breakdown item B1):
 * fleet registry record types and validation.
 *
 * Follows the proposed records in
 * `docs/adr/0001-fleet-identity-revocation.md` (PR #163, status Proposed):
 * agents, enforcement nodes and append-only revocation records carrying a
 * generation that strictly increases per workspace.
 *
 * - Pure validation only: no I/O, no persistence, no token material.
 * - Metadata only by construction: unknown keys are rejected, so a bearer
 *   token or secret has nowhere to be stored.
 * - The signed ledger stays the trust root. A revocation record references the
 *   ledger entry that is its evidence (`ledger`); the record is not evidence
 *   on its own.
 * - Timestamps are ISO-8601 strings as in the ADR proposal. Ordering of
 *   revocations uses generations, never timestamps (ADR section 10).
 */

export type FleetAgentStatus = "active" | "revoked";

/** Revocation levels stay separate operations (Milestone B). */
export type FleetRevocationLevel = "run" | "agent" | "fleet";

export type FleetAgentRecord = Readonly<{
  tenantId: string;
  workspaceId: string;
  agentId: string;
  /** Operator principal that answers for the agent. */
  owner: string;
  status: FleetAgentStatus;
  registeredAt: string;
}>;

export type FleetNodeRecord = Readonly<{
  tenantId: string;
  nodeId: string;
  /** SPKI public key, used to verify acknowledgements. */
  publicKey: string;
  workspaces: readonly string[];
  enrolledAt: string;
  /** Explicit retirement removes the node from future inventories. */
  retiredAt?: string;
  lastSeenGeneration: number;
  lastHeartbeatAt: string;
}>;

export type FleetLedgerRef = Readonly<{
  workspace: string;
  seq: number;
  hash: string;
}>;

export type FleetRevocationRecord = Readonly<{
  tenantId: string;
  workspaceId: string;
  /** Strictly increasing per workspace. */
  generation: number;
  level: FleetRevocationLevel;
  agentId?: string;
  runId?: string;
  /** Verified operator principal. */
  requestedBy: string;
  /** Bounded operator text, never a secret. */
  reason?: string;
  ledger: FleetLedgerRef;
  /** nodeIds required to acknowledge this generation. */
  inventory: readonly string[];
}>;

const AGENT_ID_PATTERN = /^[a-z0-9][a-z0-9._-]{0,63}$/;
const MAX_ID_LENGTH = 160;
const MAX_REASON_LENGTH = 500;
const MAX_PUBLIC_KEY_LENGTH = 1024;
const HASH_PATTERN = /^[A-Fa-f0-9]{64}$/;

export function isFleetAgentId(value: unknown): value is string {
  return typeof value === "string" && AGENT_ID_PATTERN.test(value);
}

export function isFleetIdentifier(value: unknown): value is string {
  return (
    typeof value === "string" &&
    value.length > 0 &&
    value.length <= MAX_ID_LENGTH &&
    value.trim() === value &&
    !/[\u0000-\u001f\u007f]/.test(value)
  );
}

export function isFleetTimestamp(value: unknown): value is string {
  if (typeof value !== "string" || value.length > 40) return false;
  const ms = Date.parse(value);
  return Number.isFinite(ms) && new Date(ms).toISOString() === value;
}

function isGeneration(value: unknown): value is number {
  return typeof value === "number" && Number.isSafeInteger(value) && value >= 0;
}

function isObject(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function onlyKeys(
  value: Record<string, unknown>,
  required: readonly string[],
  optional: readonly string[] = [],
): boolean {
  const keys = Object.keys(value);
  return (
    required.every((key) => keys.includes(key)) &&
    keys.every((key) => required.includes(key) || optional.includes(key))
  );
}

function fail(what: string): never {
  throw new TypeError(`Invalid fleet ${what} record`);
}

export function parseFleetAgentRecord(value: unknown): FleetAgentRecord {
  if (
    !isObject(value) ||
    !onlyKeys(value, [
      "tenantId",
      "workspaceId",
      "agentId",
      "owner",
      "status",
      "registeredAt",
    ]) ||
    !isFleetIdentifier(value.tenantId) ||
    !isFleetIdentifier(value.workspaceId) ||
    !isFleetAgentId(value.agentId) ||
    !isFleetIdentifier(value.owner) ||
    (value.status !== "active" && value.status !== "revoked") ||
    !isFleetTimestamp(value.registeredAt)
  ) {
    fail("agent");
  }
  return Object.freeze({
    tenantId: value.tenantId as string,
    workspaceId: value.workspaceId as string,
    agentId: value.agentId as string,
    owner: value.owner as string,
    status: value.status as FleetAgentStatus,
    registeredAt: value.registeredAt as string,
  });
}

function identifierList(value: unknown): readonly string[] | null {
  if (!Array.isArray(value)) return null;
  const out: string[] = [];
  for (const item of value) {
    if (!isFleetIdentifier(item)) return null;
    out.push(item);
  }
  if (new Set(out).size !== out.length) return null;
  return Object.freeze(out.sort());
}

export function parseFleetNodeRecord(value: unknown): FleetNodeRecord {
  if (
    !isObject(value) ||
    !onlyKeys(
      value,
      [
        "tenantId",
        "nodeId",
        "publicKey",
        "workspaces",
        "enrolledAt",
        "lastSeenGeneration",
        "lastHeartbeatAt",
      ],
      ["retiredAt"],
    ) ||
    !isFleetIdentifier(value.tenantId) ||
    !isFleetIdentifier(value.nodeId) ||
    !isFleetIdentifier(value.publicKey) ||
    (value.publicKey as string).length > MAX_PUBLIC_KEY_LENGTH ||
    !isFleetTimestamp(value.enrolledAt) ||
    !isGeneration(value.lastSeenGeneration) ||
    !isFleetTimestamp(value.lastHeartbeatAt) ||
    (value.retiredAt !== undefined && !isFleetTimestamp(value.retiredAt))
  ) {
    fail("node");
  }
  const workspaces = identifierList(value.workspaces);
  if (workspaces === null || workspaces.length === 0) fail("node");
  const record: {
    tenantId: string;
    nodeId: string;
    publicKey: string;
    workspaces: readonly string[];
    enrolledAt: string;
    retiredAt?: string;
    lastSeenGeneration: number;
    lastHeartbeatAt: string;
  } = {
    tenantId: value.tenantId as string,
    nodeId: value.nodeId as string,
    publicKey: value.publicKey as string,
    workspaces,
    enrolledAt: value.enrolledAt as string,
    lastSeenGeneration: value.lastSeenGeneration as number,
    lastHeartbeatAt: value.lastHeartbeatAt as string,
  };
  if (value.retiredAt !== undefined) record.retiredAt = value.retiredAt as string;
  return Object.freeze(record);
}

function parseLedgerRef(value: unknown): FleetLedgerRef | null {
  if (
    !isObject(value) ||
    !onlyKeys(value, ["workspace", "seq", "hash"]) ||
    !isFleetIdentifier(value.workspace) ||
    !isGeneration(value.seq) ||
    typeof value.hash !== "string" ||
    !HASH_PATTERN.test(value.hash)
  ) {
    return null;
  }
  return Object.freeze({
    workspace: value.workspace as string,
    seq: value.seq as number,
    hash: value.hash,
  });
}

export function parseFleetRevocationRecord(value: unknown): FleetRevocationRecord {
  if (
    !isObject(value) ||
    !onlyKeys(
      value,
      [
        "tenantId",
        "workspaceId",
        "generation",
        "level",
        "requestedBy",
        "ledger",
        "inventory",
      ],
      ["agentId", "runId", "reason"],
    ) ||
    !isFleetIdentifier(value.tenantId) ||
    !isFleetIdentifier(value.workspaceId) ||
    !isGeneration(value.generation) ||
    (value.generation as number) < 1 ||
    !isFleetIdentifier(value.requestedBy)
  ) {
    fail("revocation");
  }
  const level = value.level;
  if (level !== "run" && level !== "agent" && level !== "fleet") fail("revocation");
  // Level decides which subject fields are required; a mismatch is rejected
  // rather than guessed, so run, agent and fleet revokes never blur.
  if (level === "run" && !(isFleetAgentId(value.agentId) && isFleetIdentifier(value.runId)))
    fail("revocation");
  if (level === "agent" && !(isFleetAgentId(value.agentId) && value.runId === undefined))
    fail("revocation");
  if (level === "fleet" && (value.agentId !== undefined || value.runId !== undefined))
    fail("revocation");
  if (
    value.reason !== undefined &&
    (typeof value.reason !== "string" ||
      value.reason.length > MAX_REASON_LENGTH ||
      /[\u0000-\u001f\u007f]/.test(value.reason))
  ) {
    fail("revocation");
  }
  const ledger = parseLedgerRef(value.ledger);
  const inventory = identifierList(value.inventory);
  if (ledger === null || inventory === null) fail("revocation");

  const record: {
    tenantId: string;
    workspaceId: string;
    generation: number;
    level: FleetRevocationLevel;
    agentId?: string;
    runId?: string;
    requestedBy: string;
    reason?: string;
    ledger: FleetLedgerRef;
    inventory: readonly string[];
  } = {
    tenantId: value.tenantId as string,
    workspaceId: value.workspaceId as string,
    generation: value.generation as number,
    level,
    requestedBy: value.requestedBy as string,
    ledger,
    inventory,
  };
  if (value.agentId !== undefined) record.agentId = value.agentId as string;
  if (value.runId !== undefined) record.runId = value.runId as string;
  if (value.reason !== undefined) record.reason = value.reason as string;
  return Object.freeze(record);
}
