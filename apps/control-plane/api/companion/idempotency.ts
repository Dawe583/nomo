import { createHash } from "node:crypto";
import { join } from "node:path";
import { CompanionStoreError, companionDirectory, readStoreFile, writeStoreFile } from "./store.ts";

/**
 * Idempotency for companion mutations.
 *
 * A revoked device credential cannot authenticate to replay an envelope
 * response. The revoke effect itself keeps its original timestamp, and a host
 * retry can repair the durable operation record after the device is retired.
 *
 * `device.pair` records the key and request digest so a replay cannot mint a
 * second device or reuse the key for another body, but it never replays the
 * response. A pairing receipt carries the one-time plaintext device token;
 * persisting that token for response replay would trade a replay window for
 * credential material at rest. A caller that loses a pairing response must pair
 * again, and the workspace's eight-device cap bounds what that costs. The
 * handshake says so in `pendingBehaviors` rather than advertising a limit it
 * does not honour.
 */
export type CompanionIdempotencyRecord = {
  /** Bound to the exact request, so a key reused for a different body is refused
   * rather than silently resolving to the first call's effect. */
  readonly requestDigest: string;
  readonly operationId: string;
  readonly recordedAt: number;
};

export type CompanionIdempotencyStore = Record<string, CompanionIdempotencyRecord>;

export type CompanionIdempotencyScope = {
  readonly deviceId: string;
  readonly workspaceId: string;
  readonly operation: string;
};

const recordKeys = ["requestDigest", "operationId", "recordedAt"] as const;
const keyPattern = /^[A-Za-z0-9_.:-]{1,160}$/;
const retentionMs = 24 * 60 * 60 * 1000;
const maxRecords = 500;

/** Client keys are scoped to the protocol identity tuple, so one device or
 * operation cannot reserve another caller's key. The digest keeps raw keys
 * out of filenames and the stored map. */
export function companionIdempotencyRecordKey(scope: CompanionIdempotencyScope, clientKey: string): string {
  return createHash("sha256")
    .update(JSON.stringify([scope.deviceId, scope.workspaceId, scope.operation, clientKey]), "utf8")
    .digest("hex");
}

function idempotencyFile(env: Readonly<NodeJS.ProcessEnv>): string {
  return join(companionDirectory(env), "idempotency.json");
}

function parseStore(value: unknown): CompanionIdempotencyStore {
  if (value === null) return {};
  if (typeof value !== "object" || Array.isArray(value)) {
    throw new CompanionStoreError("corrupt_store", "companion idempotency store is not a keyed record map");
  }
  const store: CompanionIdempotencyStore = {};
  for (const [key, entry] of Object.entries(value as Record<string, unknown>)) {
    const record = typeof entry === "object" && entry !== null && !Array.isArray(entry) ? entry as Record<string, unknown> : null;
    if (
      !keyPattern.test(key) ||
      record === null ||
      Object.keys(record).length !== recordKeys.length ||
      Object.keys(record).some((name) => !recordKeys.includes(name as typeof recordKeys[number])) ||
      typeof record.requestDigest !== "string" ||
      typeof record.operationId !== "string" ||
      !keyPattern.test(record.operationId) ||
      typeof record.recordedAt !== "number" ||
      !Number.isFinite(record.recordedAt)
    ) {
      throw new CompanionStoreError("corrupt_store", "companion idempotency record is not the stored shape");
    }
    store[key] = record as unknown as CompanionIdempotencyRecord;
  }
  return store;
}

function load(env: Readonly<NodeJS.ProcessEnv>): CompanionIdempotencyStore {
  return parseStore(readStoreFile(idempotencyFile(env)));
}

function prune(store: CompanionIdempotencyStore, now: number): CompanionIdempotencyStore {
  // Retention is a correctness bound: evicting a live key could dispatch a
  // captured mutation again. At capacity, callers must refuse new mutations.
  const live = Object.entries(store).filter(([, record]) => record.recordedAt + retentionMs > now);
  return Object.fromEntries(live) as CompanionIdempotencyStore;
}

/** The record a retry should reuse. Expired keys are new, a different digest
 * conflicts, and a full live store refuses a new mutation. */
export function readIdempotency(
  env: Readonly<NodeJS.ProcessEnv>,
  scope: CompanionIdempotencyScope,
  clientKey: string,
  requestDigest: string,
  now: number = Date.now(),
): { readonly state: "new" } | { readonly state: "replay"; readonly operationId: string } | { readonly state: "conflict" } | { readonly state: "full" } {
  if (!keyPattern.test(scope.deviceId) || !keyPattern.test(scope.workspaceId) || !keyPattern.test(scope.operation) || !keyPattern.test(clientKey)) {
    throw new CompanionStoreError("invalid_idempotency_key", "companion idempotency key is out of bounds");
  }
  const store = prune(load(env), now);
  const key = companionIdempotencyRecordKey(scope, clientKey);
  const record = store[key];
  if (record === undefined) return Object.keys(store).length >= maxRecords ? { state: "full" } : { state: "new" };
  if (record.requestDigest !== requestDigest) return { state: "conflict" };
  return { state: "replay", operationId: record.operationId };
}

export function recordIdempotency(
  env: Readonly<NodeJS.ProcessEnv>,
  scope: CompanionIdempotencyScope,
  clientKey: string,
  record: CompanionIdempotencyRecord,
): void {
  if (!keyPattern.test(scope.deviceId) || !keyPattern.test(scope.workspaceId) || !keyPattern.test(scope.operation) || !keyPattern.test(clientKey)) {
    throw new CompanionStoreError("invalid_idempotency_key", "companion idempotency key is out of bounds");
  }
  const now = record.recordedAt;
  const store = prune(load(env), now);
  const key = companionIdempotencyRecordKey(scope, clientKey);
  store[key] = record;
  writeStoreFile(idempotencyFile(env), store);
}
