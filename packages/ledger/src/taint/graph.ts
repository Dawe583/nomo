import { LEDGER_READ_MAX_ENTRIES } from "../read-limits.ts";
import type { JsonlEntry } from "../store.ts";

export type CallDigest = string;

export type TaintNode = {
  readonly digest: CallDigest;
  readonly seq: number;
  readonly tool: string;
  readonly klass: string;
  readonly decision: string;
  readonly at: string;
  readonly revision?: string;
};

export type TaintEdge = {
  readonly from: CallDigest;
  readonly to: CallDigest;
  readonly kind: "resource" | "data";
  readonly via: string;
  /** R07 binding class; historical serialized edges predate it. */
  readonly bindingType?: "confirmed-data" | "observed-resource" | "conservative-potential";
};

export type TaintGraph = {
  readonly nodes: Map<CallDigest, TaintNode>;
  readonly edges: readonly TaintEdge[];
};
export const TAINT_GRAPH_MAX_EDGES = 100_000;

export const DATA_EDGE_HONESTY_NOTE =
  "Data edges require outputDigest on the producing ledger entry. Entries without outputDigest produce resource edges only.";

export function buildGraph(entries: readonly JsonlEntry[]): TaintGraph {
  const nodes = new Map<CallDigest, TaintNode>();
  if (entries.length > LEDGER_READ_MAX_ENTRIES)
    throw new Error(`taint graph input exceeds the ${LEDGER_READ_MAX_ENTRIES} entry read limit`);
  const edges: TaintEdge[] = [];
  const edgeKeys = new Set<string>();
  const lastByResource = new Map<string, CallDigest>();
  const producerByOutput = new Map<string, CallDigest[]>();

  for (const entry of entries) {
    const body = entryBody(entry);
    const digest = requiredString(entry.hash, "entry hash", entry.seq);
    const node: TaintNode = {
      digest,
      seq: entry.seq,
      tool: requiredString(body.tool, "tool", entry.seq),
      klass: requiredString(body.klass, "klass", entry.seq),
      decision: requiredString(body.decision, "decision", entry.seq),
      at: requiredString(body.at, "at", entry.seq),
      revision: stringValue(body.revision),
    };
    nodes.set(digest, node);

    // A receipt-named input is strong evidence only when exactly one earlier
    // producer can have minted the digest. Identical outputs are not rare:
    // empty result sets, error documents and reused constants all collapse to
    // one digest, so a second producer must widen the edge to conservative
    // potential rather than let the newest producer launder the older one's
    // taint away.
    const explicitInputs = explicitInputDigests(body);
    for (const inputDigest of explicitInputs) {
      const producers = producerByOutput.get(inputDigest) ?? [];
      const bindingType = producers.length === 1 ? "confirmed-data" : "conservative-potential";
      for (const from of producers)
        addEdge(edges, edgeKeys, from, digest, "data", inputDigest, bindingType);
    }

    // Strings inside the call arguments are clues, not receipts. They can
    // point at an output digest, but they can also be the same bytes for an
    // unrelated reason, so they never upgrade to confirmed data evidence.
    for (const inputDigest of argumentInputDigests(body)) {
      if (explicitInputs.has(inputDigest)) continue;
      for (const from of producerByOutput.get(inputDigest) ?? [])
        addEdge(edges, edgeKeys, from, digest, "data", inputDigest, "conservative-potential");
    }

    // Second pass: connect resource evidence at the confidence the key can
    // carry. A structured object/table selector is an observed resource key;
    // a bare target or a whole-argument digest is only a conservative hint.
    const resourceKeysList = resourceKeys(body, node.tool);
    for (const resource of resourceKeysList) {
      const from = lastByResource.get(resource.key);
      if (from !== undefined) {
        addEdge(edges, edgeKeys, from, digest, "resource", resource.key, resource.bindingType);
      }
      lastByResource.set(resource.key, digest);
    }

    // Third pass: remember every producer of this output digest. Keeping only
    // the newest one would let a later identical output eclipse the producer
    // whose bytes were actually consumed, which is precisely the laundering
    // case the graph is meant to expose.
    const outputDigest = stringValue(body.outputDigest);
    if (outputDigest !== undefined) {
      const producers = producerByOutput.get(outputDigest) ?? [];
      producers.push(digest);
      producerByOutput.set(outputDigest, producers);
    }
  }

  return { nodes, edges };
}

function entryBody(entry: JsonlEntry): Record<string, unknown> {
  if (typeof entry.body !== "object" || entry.body === null) {
    throw new Error(`ledger entry ${entry.seq} has invalid body: ${JSON.stringify(entry.body)}.`);
  }
  return entry.body as Record<string, unknown>;
}

function addEdge(
  edges: TaintEdge[],
  edgeKeys: Set<string>,
  from: CallDigest,
  to: CallDigest,
  kind: TaintEdge["kind"],
  via: string,
  bindingType: TaintEdge["bindingType"],
): void {
  if (from === to) return;
  const key = `${from}\0${to}\0${kind}\0${via}\0${bindingType}`;
  if (edgeKeys.has(key)) return;
  if (edges.length >= TAINT_GRAPH_MAX_EDGES)
    throw new Error(`taint graph exceeds the ${TAINT_GRAPH_MAX_EDGES} edge limit; refusing to report a truncated dependency graph`);
  edgeKeys.add(key);
  edges.push({ from, to, kind, via, bindingType });
}
function requiredString(value: unknown, name: string, seq: number): string {
  if (typeof value !== "string" || value === "") throw new Error(`ledger entry ${seq} has no ${name}: ${JSON.stringify(value)}.`);
  return value;
}

function stringValue(value: unknown): string | undefined {
  return typeof value === "string" && value !== "" ? value : undefined;
}

function sourceArgs(body: Record<string, unknown>): Record<string, unknown> {
  return typeof body.args === "object" && body.args !== null
    ? body.args as Record<string, unknown>
    : body;
}

type ResourceKey = {
  readonly key: string;
  readonly bindingType: "observed-resource" | "conservative-potential";
};

function resourceKeys(body: Record<string, unknown>, tool: string): ResourceKey[] {
  const args = sourceArgs(body);
  const keys: ResourceKey[] = [];
  const bucket = firstString(args, ["bucket", "Bucket", "bucketName"]);
  const key = firstString(args, ["key", "Key", "objectKey"]);
  if (bucket !== undefined && key !== undefined)
    keys.push({ key: `${JSON.stringify(tool)}:bucket=${JSON.stringify(bucket)}:key=${JSON.stringify(key)}`, bindingType: "observed-resource" });

  const table = firstString(args, ["table", "tableName", "relation"]);
  const rowDigest = firstString(args, ["rowPredicateDigest", "predicateDigest", "whereDigest", "queryDigest"]);
  if (table !== undefined && rowDigest !== undefined)
    keys.push({ key: `${JSON.stringify(tool)}:table=${JSON.stringify(table)}:predicate=${JSON.stringify(rowDigest)}`, bindingType: "observed-resource" });

  const explicitIdentity = firstString(args, ["resourceKey", "resourceId", "identity"]);
  if (explicitIdentity !== undefined) {
    keys.push({ key: `${JSON.stringify(tool)}:identity=${JSON.stringify(explicitIdentity)}`, bindingType: "observed-resource" });
  } else {
    const genericIdentity = firstString(args, ["target", "id"]);
    if (genericIdentity !== undefined)
      keys.push({ key: `${JSON.stringify(tool)}:identity=${JSON.stringify(genericIdentity)}`, bindingType: "conservative-potential" });
  }

  if (keys.length === 0) {
    const argsDigest = stringValue(body.argsDigest);
    if (argsDigest !== undefined)
      keys.push({ key: `${JSON.stringify(tool)}:argsDigest=${JSON.stringify(argsDigest)}`, bindingType: "conservative-potential" });
  }

  return keys;
}

function firstString(source: Record<string, unknown>, names: readonly string[]): string | undefined {
  for (const name of names) {
    const value = stringValue(source[name]);
    if (value !== undefined) return value;
  }
  return undefined;
}

function explicitInputDigests(body: Record<string, unknown>): Set<string> {
  const found = new Set<string>();
  collectNamedDigests(body.inputDigest, found);
  collectNamedDigests(body.inputDigests, found);
  return found;
}

function argumentInputDigests(body: Record<string, unknown>): Set<string> {
  const found = new Set<string>();
  // Only the arguments are evidence of what the call consumed. Scanning the
  // whole body when no arguments object exists makes the producer's own
  // outputDigest look like an input and manufactures a dependency whenever
  // two outputs happen to be identical.
  if (typeof body.args === "object" && body.args !== null)
    collectStrings(body.args, found);
  return found;
}

function collectNamedDigests(value: unknown, found: Set<string>): void {
  if (Array.isArray(value)) {
    for (const item of value) collectNamedDigests(item, found);
    return;
  }
  const digest = stringValue(value);
  if (digest !== undefined) found.add(digest);
}

function collectStrings(value: unknown, found: Set<string>): void {
  if (typeof value === "string") {
    if (value !== "") found.add(value);
    return;
  }
  if (Array.isArray(value)) {
    for (const item of value) collectStrings(item, found);
    return;
  }
  if (typeof value === "object" && value !== null) {
    for (const item of Object.values(value)) collectStrings(item, found);
  }
}
