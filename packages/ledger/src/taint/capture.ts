import { join } from "node:path";

import { assertJsonEvidenceLexemes } from "../canonical.ts";
import { sanitizeWorkspace } from "../hardening.ts";
import { LEDGER_READ_MAX_ENTRIES } from "../read-limits.ts";
import { readLedgerEntries, verifyChain, type PublicKeyLookup } from "../verify.ts";
import { buildGraph, DATA_EDGE_HONESTY_NOTE, TAINT_GRAPH_MAX_EDGES, type TaintEdge, type TaintGraph, type TaintNode } from "./graph.ts";

export type ExportedTaint = {
  readonly version: "void.taint.v1";
  readonly honesty: {
    readonly dataEdges: typeof DATA_EDGE_HONESTY_NOTE;
  };
  readonly nodes: readonly TaintNode[];
  readonly edges: readonly TaintEdge[];
};

export type TaintFromLedgerOptions = {
  /**
   * A pinned public key upgrades the read from hash-chain inspection to
   * authenticated evidence. Callers that omit it receive only the weaker
   * inspection result and must not present it as signed evidence.
   */
  readonly publicKey?: PublicKeyLookup;
};

export async function taintFromLedger(
  dir: string,
  workspace: string,
  options: TaintFromLedgerOptions = {},
): Promise<TaintGraph> {
  const ledgerPath = join(dir, `${sanitizeWorkspace(workspace)}.jsonl`);
  // Read once and graph exactly the bytes that were verified. Reading first
  // for verification and again for construction would let a replaced file
  // turn one chain's proof into another chain's dependency graph.
  const entries = await readLedgerEntries(ledgerPath);
  const verified = await verifyChain(entries, { publicKey: options.publicKey });
  if (!verified.ok) throw new Error(`ledger chain invalid: ${verified.reason}`);
  const foreign = entries.find((entry) => entry.workspace !== workspace);
  if (foreign !== undefined)
    throw new Error(`ledger entry ${foreign.seq} belongs to workspace ${JSON.stringify(foreign.workspace)}, not ${JSON.stringify(workspace)}`);
  return buildGraph(entries);
}

export function exportTaint(graph: TaintGraph): string {
  const exported: ExportedTaint = {
    version: "void.taint.v1",
    honesty: { dataEdges: DATA_EDGE_HONESTY_NOTE },
    nodes: [...graph.nodes.values()].sort((left, right) => left.seq - right.seq),
    edges: [...graph.edges].sort(compareEdges),
  };
  return JSON.stringify(exported);
}

export function verifyTaint(json: string): TaintGraph {
  assertJsonEvidenceLexemes(json, "taint export");
  const parsed = JSON.parse(json) as unknown;
  if (typeof parsed !== "object" || parsed === null) throw new Error(`taint export is not an object: ${JSON.stringify(parsed)}.`);
  const value = parsed as Partial<ExportedTaint>;
  if (value.version !== "void.taint.v1") throw new Error(`taint export has invalid version ${JSON.stringify(value.version)}.`);
  if (value.honesty?.dataEdges !== DATA_EDGE_HONESTY_NOTE) throw new Error(`taint export has invalid honesty note ${JSON.stringify(value.honesty?.dataEdges)}.`);
  if (!Array.isArray(value.nodes) || value.nodes.length > LEDGER_READ_MAX_ENTRIES) throw new Error(`taint export has invalid nodes: ${JSON.stringify(value.nodes)}.`);
  if (!Array.isArray(value.edges) || value.edges.length > TAINT_GRAPH_MAX_EDGES) throw new Error(`taint export has invalid edges: ${JSON.stringify(value.edges)}.`);

  const nodes = new Map<string, TaintNode>();
  for (const node of value.nodes) {
    const parsedNode = parseNode(node);
    if (nodes.has(parsedNode.digest)) throw new Error(`taint export duplicates node ${parsedNode.digest}`);
    nodes.set(parsedNode.digest, parsedNode);
  }

  const edges = value.edges.map((edge) => parseEdge(edge, nodes));
  return { nodes, edges };
}



function parseNode(value: unknown): TaintNode {
  if (typeof value !== "object" || value === null) throw new Error(`taint export node is not an object: ${JSON.stringify(value)}.`);
  const node = value as Partial<TaintNode>;
  return {
    digest: requiredString(node.digest, "node digest"),
    seq: requiredInteger(node.seq, "node seq"),
    tool: requiredString(node.tool, "node tool"),
    klass: requiredString(node.klass, "node klass"),
    decision: requiredString(node.decision, "node decision"),
    at: requiredString(node.at, "node at"),
    revision: optionalString(node.revision, "node revision"),
  };
}

function optionalString(value: unknown, name: string): string | undefined {
  if (value === undefined) return undefined;
  if (typeof value !== "string") throw new Error(`taint export has invalid ${name}: ${JSON.stringify(value)}.`);
  return value;
}

function parseEdge(value: unknown, nodes: ReadonlyMap<string, TaintNode>): TaintEdge {
  if (typeof value !== "object" || value === null) throw new Error(`taint export edge is not an object: ${JSON.stringify(value)}.`);
  const edge = value as Partial<TaintEdge>;
  const from = requiredString(edge.from, "edge from");
  const to = requiredString(edge.to, "edge to");
  if (!nodes.has(from)) throw new Error(`taint export edge references unknown from node ${from}`);
  if (!nodes.has(to)) throw new Error(`taint export edge references unknown to node ${to}`);
  const kind = edge.kind;
  if (kind !== "resource" && kind !== "data") throw new Error(`taint export edge has invalid kind ${JSON.stringify(kind)}.`);
  const bindingType = edge.bindingType;
  if (
    bindingType !== undefined &&
    bindingType !== "confirmed-data" &&
    bindingType !== "observed-resource" &&
    bindingType !== "conservative-potential"
  )
    throw new Error(`taint export edge has invalid bindingType ${JSON.stringify(bindingType)}.`);
  if (bindingType === "confirmed-data" && kind !== "data")
    throw new Error("taint export edge claims confirmed data on a non-data edge.");
  if (bindingType === "observed-resource" && kind !== "resource")
    throw new Error("taint export edge claims observed resource evidence on a non-resource edge.");
  const source = nodes.get(from)!;
  const target = nodes.get(to)!;
  if (source.seq >= target.seq)
    throw new Error(`taint export edge from seq ${source.seq} to seq ${target.seq} does not follow causal order.`);
  return { from, to, kind, via: requiredString(edge.via, "edge via"), bindingType };
}

function requiredString(value: unknown, name: string): string {
  if (typeof value !== "string" || value === "") throw new Error(`taint export has invalid ${name}: ${JSON.stringify(value)}.`);
  return value;
}

function requiredInteger(value: unknown, name: string): number {
  if (typeof value !== "number" || !Number.isInteger(value) || value < 1) throw new Error(`taint export has invalid ${name}: ${JSON.stringify(value)}.`);
  return value;
}

function compareEdges(left: TaintEdge, right: TaintEdge): number {
  return (
    compare(left.from, right.from) ||
    compare(left.to, right.to) ||
    compare(left.kind, right.kind) ||
    compare(left.via, right.via) ||
    compareBindingType(left.bindingType, right.bindingType)
  );
}

/** Deterministic total order; edges predating bindingType sort last. */
function compareBindingType(
  left: TaintEdge["bindingType"],
  right: TaintEdge["bindingType"],
): number {
  if (left === right) return 0;
  if (left === undefined) return 1;
  if (right === undefined) return -1;
  return compare(left, right);
}

function compare(left: string, right: string): number {
  return left < right ? -1 : left > right ? 1 : 0;
}
