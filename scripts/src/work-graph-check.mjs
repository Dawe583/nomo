#!/usr/bin/env node
/**
 * Work-graph structural validation (Q1).
 *
 * Checks the canonical graph for duplicate node ids, dependencies that name no
 * node, and nodes marked done without evidence. Since the issue-146 schema
 * extension it also validates task-scoped parallel child assignments: a parent
 * node may carry `parallel.authorization` (a user-scoped concurrency bound) and
 * `parallel.assignments` (first-class child work records). The validator
 * rejects unbounded concurrency, unordered write-path overlaps, and invalid
 * assignment records. Prints only counts; evidence may quote command output
 * but never belongs in this summary.
 *
 *   node scripts/src/work-graph-check.mjs [graph.json]
 *
 * Exit codes: 0 = all counts zero; 1 = a structural violation; 2 = usage or
 * file error.
 */
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

const usage = "usage: node scripts/src/work-graph-check.mjs [graph.json]";

const ASSIGNMENT_STATUSES = new Set(["ready", "active", "done", "blocked", "reverted", "cancelled"]);
// Concurrent-eligible statuses: work in these states may write at any time, so
// two such assignments may never share an unordered write path.
const CONCURRENT = new Set(["ready", "active"]);

const REQUIRED_ASSIGNMENT_FIELDS = [
  "id",
  "status",
  "owner",
  "goal",
  "inputs",
  "allowedPaths",
  "actions",
  "dependsOn",
  "expectedOutput",
  "verifier",
  "resourceLimit",
  "stopCondition",
];

function asArray(value) {
  return Array.isArray(value) ? value : [];
}

// The record contract says these fields are arrays of strings. A string
// where the schema says array would silently empty the overlap and ordering
// checks, so a malformed shape is an invalid assignment, never an empty list.
function isStringArray(value) {
  return Array.isArray(value) && value.every((entry) => typeof entry === "string");
}

// Conservative, sound overlap test: two write paths overlap when one is a
// prefix of the other at a path boundary, after normalizing trailing slashes
// and glob tails. Glob semantics beyond that are intentionally not decided
// here; exact equality and prefix containment catch every collision the
// schema can actually express.
function pathsOverlap(a, b) {
  const clean = (p) => String(p).replace(/\*+$/, "").replace(/\/+$/, "");
  const pa = clean(a);
  const pb = clean(b);
  if (!pa || !pb) return false;
  return pa === pb || pa.startsWith(pb + "/") || pb.startsWith(pa + "/");
}

function assignmentsOf(node) {
  return asArray(node?.parallel?.assignments).filter((a) => a && typeof a === "object");
}

export function checkWorkGraph(graph) {
  const nodes = asArray(graph?.nodes).filter((n) => n && typeof n === "object");
  const counts = new Map();
  for (const node of nodes) counts.set(node.id, (counts.get(node.id) ?? 0) + 1);
  const allAssignments = [];
  for (const node of nodes) {
    for (const assignment of assignmentsOf(node)) {
      allAssignments.push({ parent: node, assignment });
      counts.set(assignment.id, (counts.get(assignment.id) ?? 0) + 1);
    }
  }
  const ids = new Set([
    ...nodes.map((node) => node.id),
    ...allAssignments.map(({ assignment }) => assignment.id),
  ]);
  const duplicates = [...counts.values()].filter((count) => count > 1).length;
  const dangling =
    nodes.reduce(
      (sum, node) => sum + asArray(node.dependsOn).filter((id) => !ids.has(id)).length,
      0,
    ) +
    allAssignments.reduce(
      (sum, { assignment }) => sum + asArray(assignment.dependsOn).filter((id) => !ids.has(id)).length,
      0,
    );
  const doneWithoutEvidence =
    nodes.filter(
      (node) => node.status === "done" && (!Array.isArray(node.evidence) || node.evidence.length === 0),
    ).length +
    allAssignments.filter(
      ({ assignment }) =>
        assignment.status === "done" &&
        (!Array.isArray(assignment.acceptanceEvidence) || assignment.acceptanceEvidence.length === 0),
    ).length;

  // Issue 146: task-scoped parallel child assignments.
  let unboundedConcurrency = 0;
  let writeOverlaps = 0;
  let invalidAssignments = 0;
  for (const node of nodes) {
    const assignments = assignmentsOf(node);
    if (assignments.length === 0) continue;
    const authorization = node.parallel?.authorization;
    const maxConcurrent = authorization?.maxConcurrentChildren;
    const bounded =
      authorization &&
      typeof authorization === "object" &&
      typeof authorization.authorizedBy === "string" &&
      authorization.authorizedBy.length > 0 &&
      Number.isSafeInteger(maxConcurrent) &&
      maxConcurrent >= 1;
    if (!bounded) {
      // Assignments exist with no valid user-scoped bound: nothing limits the
      // concurrency at all, which is exactly the unbounded case.
      unboundedConcurrency += 1;
    } else {
      const activeCount = assignments.filter((a) => a.status === "active").length;
      if (activeCount > maxConcurrent) unboundedConcurrency += 1;
    }
    for (const assignment of assignments) {
      const missing = REQUIRED_ASSIGNMENT_FIELDS.filter((field) => !(field in assignment));
      const badStatus = typeof assignment.status === "string" && !ASSIGNMENT_STATUSES.has(assignment.status);
      const noOwner = assignment.status === "active" && (typeof assignment.owner !== "string" || !assignment.owner);
      const outsideNamespace = typeof assignment.id === "string" && !assignment.id.startsWith(`${node.id}/`);
      const badPaths = !isStringArray(assignment.allowedPaths) || !isStringArray(assignment.dependsOn);
      if (missing.length > 0 || badStatus || noOwner || outsideNamespace || badPaths) invalidAssignments += 1;
    }
  }
  // Ordering violations: an active assignment must never depend on
  // unfinished work - it is already writing, so the sequencing its
  // dependency promises is broken right now. A ready assignment with
  // unfinished dependencies is merely queued, not a violation. Without
  // this rule the dependency that licenses a write-path overlap below is
  // decorative - both writers could be live at once.
  const statusById = new Map();
  for (const node of nodes) statusById.set(node.id, node.status);
  for (const { assignment } of allAssignments) statusById.set(assignment.id, assignment.status);
  const unfinishedDependency = (entry) =>
    asArray(entry.dependsOn).some((id) => {
      const status = statusById.get(id);
      return status !== undefined && status !== "done";
    });
  let orderingViolations = 0;
  for (const { assignment } of allAssignments) {
    if (assignment.status === "active" && unfinishedDependency(assignment)) {
      orderingViolations += 1;
    }
  }

  // Write-path uniqueness across every pair of concurrent-eligible assignments
  // in the graph, unordered pairs only: an overlap ordered by a dependency in
  // either direction is evidence-based sequencing, not a collision.
  const concurrent = allAssignments.filter(({ assignment }) => CONCURRENT.has(assignment.status));
  for (let i = 0; i < concurrent.length; i += 1) {
    for (let j = i + 1; j < concurrent.length; j++) {
      const a = concurrent[i].assignment;
      const b = concurrent[j].assignment;
      if (a.id === b.id) continue;
      const ordered =
        asArray(a.dependsOn).includes(b.id) || asArray(b.dependsOn).includes(a.id);
      if (ordered) continue;
      // Malformed entries are counted invalid above; they must not throw
      // here or hide a real collision between the well-formed entries.
      const collision = asArray(a.allowedPaths)
        .filter((pa) => typeof pa === "string")
        .some((pa) =>
          asArray(b.allowedPaths)
            .filter((pb) => typeof pb === "string")
            .some((pb) => pathsOverlap(pa, pb)),
        );
      if (collision) writeOverlaps += 1;
    }
  }
  return { duplicates, dangling, doneWithoutEvidence, unboundedConcurrency, writeOverlaps, invalidAssignments, orderingViolations };
}

export function main(argv) {
  if (argv.length > 1) {
    console.error(usage);
    return 2;
  }
  const path = argv[0] ?? ".nomo/work-state.json";
  let graph;
  try {
    graph = JSON.parse(readFileSync(path, "utf8"));
  } catch {
    console.error(`work-graph-check: graph could not be read as JSON: ${path}`);
    return 2;
  }
  const result = checkWorkGraph(graph);
  console.log(
    `graph-check: duplicate ids ${result.duplicates} / dangling deps ${result.dangling} / done without evidence ${result.doneWithoutEvidence} / unbounded concurrency ${result.unboundedConcurrency} / write overlaps ${result.writeOverlaps} / invalid assignments ${result.invalidAssignments} / ordering violations ${result.orderingViolations}`,
  );
  return Object.values(result).every((count) => count === 0) ? 0 : 1;
}

if (process.argv[1] === fileURLToPath(import.meta.url)) process.exitCode = main(process.argv.slice(2));
