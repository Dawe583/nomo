/**
 * Focused fixtures for the issue-146 task-scoped parallel child assignments:
 * a valid two-worker task, an ordered overlap control, and the invalid
 * overlap, unbounded-concurrency, missing-authorization and malformed-record
 * cases the validator must reject.
 */
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { checkWorkGraph } from "./work-graph-check.mjs";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const fixture = (name) =>
  JSON.parse(readFileSync(join(root, "fixtures", "work-graph", name), "utf8"));

const zero = {
  duplicates: 0,
  dangling: 0,
  doneWithoutEvidence: 0,
  unboundedConcurrency: 0,
  writeOverlaps: 0,
  invalidAssignments: 0,
  orderingViolations: 0,
};

test("a valid two-worker task passes every parallel check", () => {
  assert.deepEqual(checkWorkGraph(fixture("valid-two-worker.json")), zero);
});

test("an overlap ordered by a dependency is evidence-based sequencing, not a collision", () => {
  assert.deepEqual(checkWorkGraph(fixture("valid-ordered-overlap.json")), zero);
});

test("an unordered write-path overlap between concurrent assignments is rejected", () => {
  const result = checkWorkGraph(fixture("invalid-overlap.json"));
  assert.equal(result.writeOverlaps, 1);
  assert.equal(result.unboundedConcurrency, 0);
  assert.equal(result.invalidAssignments, 0);
});

test("active children beyond the authorized bound are rejected as unbounded", () => {
  const result = checkWorkGraph(fixture("invalid-unbounded.json"));
  assert.equal(result.unboundedConcurrency, 1);
  assert.equal(result.writeOverlaps, 0);
});

test("assignments without any authorization object are unbounded by definition", () => {
  const result = checkWorkGraph(fixture("invalid-no-authorization.json"));
  assert.equal(result.unboundedConcurrency, 1);
});

test("missing required fields and unknown statuses are invalid records", () => {
  const result = checkWorkGraph(fixture("invalid-assignment-fields.json"));
  assert.equal(result.invalidAssignments, 1);
});

test("assignment ids collide with node ids in the duplicate check", () => {
  const graph = fixture("valid-two-worker.json");
  graph.nodes[0].parallel.assignments[0].id = "task-two-worker";
  assert.equal(checkWorkGraph(graph).duplicates, 1);
});

test("assignment ids outside the parent namespace are invalid", () => {
  const graph = fixture("valid-two-worker.json");
  graph.nodes[0].parallel.assignments[0].id = "foreign-namespace/worker";
  assert.equal(checkWorkGraph(graph).invalidAssignments, 1);
});

test("a dangling assignment dependency is counted exactly like a node dependency", () => {
  const graph = fixture("valid-two-worker.json");
  graph.nodes[0].parallel.assignments[0].dependsOn = ["no-such-worker"];
  assert.equal(checkWorkGraph(graph).dangling, 1);
});

test("a done assignment without acceptance evidence is counted exactly like a node", () => {
  const graph = fixture("valid-two-worker.json");
  const worker = graph.nodes[0].parallel.assignments[0];
  worker.status = "done";
  worker.acceptanceEvidence = [];
  assert.equal(checkWorkGraph(graph).doneWithoutEvidence, 1);
  worker.acceptanceEvidence = ["cargo test observed 12/12"];
  assert.equal(checkWorkGraph(graph).doneWithoutEvidence, 0);
});

test("an active assignment depending on unfinished work is an ordering violation", () => {
  const graph = fixture("valid-two-worker.json");
  const [a, b] = graph.nodes[0].parallel.assignments;
  // Both active, b ordered behind a: the write-path overlap this licenses is
  // fine only because a finishes first - so an active b with a unfinished is
  // the exact violation the rule exists for.
  b.status = "active";
  a.allowedPaths = ["packages/shared/**"];
  b.allowedPaths = ["packages/shared/**"];
  b.dependsOn = ["task-two-worker/worker-alpha"];
  const result = checkWorkGraph(graph);
  assert.equal(result.orderingViolations, 1);
  assert.equal(result.writeOverlaps, 0);
  // Once the dependency finishes, the same shape is exactly the licensed one.
  a.status = "done";
  a.acceptanceEvidence = ["alpha tests green"];
  const settled = checkWorkGraph(graph);
  assert.equal(settled.orderingViolations, 0);
});

test("a ready assignment depending on unfinished work is merely queued", () => {
  const graph = fixture("valid-two-worker.json");
  const [, b] = graph.nodes[0].parallel.assignments;
  b.dependsOn = ["task-two-worker/worker-alpha"];
  assert.equal(checkWorkGraph(graph).orderingViolations, 0);
});

test("an active assignment without an owner is invalid", () => {
  const graph = fixture("valid-two-worker.json");
  graph.nodes[0].parallel.assignments[0].owner = "";
  assert.equal(checkWorkGraph(graph).invalidAssignments, 1);
});

test("prefix containment counts as overlap but sibling directories do not", () => {
  const graph = fixture("valid-two-worker.json");
  const [a, b] = graph.nodes[0].parallel.assignments;
  b.status = "active";
  a.allowedPaths = ["packages/alpha/**"];
  b.allowedPaths = ["packages/alpha/deeper/**"];
  assert.equal(checkWorkGraph(graph).writeOverlaps, 1);
  a.allowedPaths = ["packages/alpha-one/**"];
  b.allowedPaths = ["packages/alpha-two/**"];
  assert.equal(checkWorkGraph(graph).writeOverlaps, 0);
});

test("the real canonical graph carries no parallel violations", () => {
  const graph = JSON.parse(readFileSync(join(root, ".nomo", "work-state.json"), "utf8"));
  const result = checkWorkGraph(graph);
  assert.equal(result.unboundedConcurrency, 0);
  assert.equal(result.writeOverlaps, 0);
  assert.equal(result.invalidAssignments, 0);
});

test("malformed allowedPaths cannot evade the overlap check", () => {
  // A string where the schema says array used to read as an empty list, so
  // two concurrent assignments naming the same path passed both the overlap
  // and the field check. The shape is now an invalid record.
  const graph = JSON.parse(JSON.stringify(fixture("valid-two-worker.json")));
  const [alpha, beta] = graph.nodes[0].parallel.assignments;
  alpha.allowedPaths = "packages/shared";
  beta.allowedPaths = "packages/shared";
  const result = checkWorkGraph(graph);
  assert.equal(result.invalidAssignments, 2);
  assert.equal(result.writeOverlaps, 0);
});

test("non-string path entries are invalid and never throw", () => {
  const graph = JSON.parse(JSON.stringify(fixture("valid-two-worker.json")));
  const [alpha, beta] = graph.nodes[0].parallel.assignments;
  alpha.allowedPaths = [42, "packages/alpha"];
  beta.allowedPaths = ["packages/beta"];
  const result = checkWorkGraph(graph);
  assert.equal(result.invalidAssignments, 1);
  assert.equal(result.writeOverlaps, 0);
});
