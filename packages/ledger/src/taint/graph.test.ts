import test, { describe } from "node:test";
import assert from "node:assert/strict";

import { buildGraph, DATA_EDGE_HONESTY_NOTE } from "./graph.ts";
import { exportTaint } from "./capture.ts";
import type { JsonlEntry } from "../store.ts";

function entry(seq: number, body: Record<string, unknown>): JsonlEntry {
  const hash = seq.toString(16).padStart(64, "0");
  return {
    workspace: "taint-test",
    seq,
    body: {
      workspace: "taint-test",
      at: `2026-09-0${seq}T00:00:00.000Z`,
      klass: "r1",
      decision: "allow:resolved",
      argsDigest: `${seq + 1}`.repeat(64).slice(0, 64),
      ...body,
    },
    prev_hash: (seq - 1).toString(16).padStart(64, "0"),
    hash,
    key_id: "test-key",
    alg: "ed25519",
    signature: "ed25519:test",
  };
}

describe("buildGraph", () => {
  test("links two deletes on the same bucket and key", () => {
    const entries = [
      entry(1, { tool: "s3.object.delete", args: { bucket: "docs", key: "a.txt" } }),
      entry(2, { tool: "s3.object.delete", args: { bucket: "docs", key: "a.txt" } }),
    ];

    const graph = buildGraph(entries);

    assert.equal(graph.nodes.size, 2);
    assert.deepEqual(graph.edges, [
      {
        from: entries[0]!.hash,
        to: entries[1]!.hash,
        kind: "resource",
        via: "\"s3.object.delete\":bucket=\"docs\":key=\"a.txt\"",
        bindingType: "observed-resource",
      },
    ]);
  });

  test("does not link different object keys", () => {
    const graph = buildGraph([
      entry(1, { tool: "s3.object.delete", args: { bucket: "docs", key: "a.txt" } }),
      entry(2, { tool: "s3.object.delete", args: { bucket: "docs", key: "b.txt" } }),
    ]);

    assert.deepEqual(graph.edges, []);
  });

  test("delimiter-shaped resource fields cannot overwrite another resource's provenance", () => {
    const entries = [
      entry(1, { tool: "s3.object.delete", args: { bucket: "docs:key=a.txt", key: "crafted" } }),
      entry(2, { tool: "s3.object.delete", args: { bucket: "docs", key: "a.txt:key=crafted" } }),
      entry(3, { tool: "s3.object.delete", args: { bucket: "docs:key=a.txt", key: "crafted" } }),
    ];

    const graph = buildGraph(entries);

    assert.deepEqual(
      graph.edges.map((edge) => [edge.from, edge.to]),
      [[entries[0]!.hash, entries[2]!.hash]],
    );
  });

  test("skips data edges without outputDigest and exports the honesty note", () => {
    const graph = buildGraph([
      entry(1, { tool: "postgres.row.select", args: { table: "orders", rowPredicateDigest: "where-1" } }),
      entry(2, { tool: "stripe.payout.create", args: { source: "where-1" } }),
    ]);

    assert.equal(graph.edges.some((edge) => edge.kind === "data"), false);
    assert.equal(exportTaint(graph).includes(DATA_EDGE_HONESTY_NOTE), true);
  });

  test("an argument string matching outputDigest is conservative, not confirmed", () => {
    const graph = buildGraph([
      entry(1, { tool: "postgres.row.select", args: { table: "orders", rowPredicateDigest: "where-1" }, outputDigest: "result-1" }),
      entry(2, { tool: "stripe.payout.create", args: { source: "result-1" } }),
    ]);

    assert.equal(
      graph.edges.some((edge) =>
        edge.kind === "data" && edge.via === "result-1" && edge.bindingType === "conservative-potential"
      ),
      true,
    );
    assert.equal(graph.edges.some((edge) => edge.bindingType === "confirmed-data"), false);
  });

  test("a unique explicitly receipted input is confirmed data evidence", () => {
    const graph = buildGraph([
      entry(1, { tool: "postgres.row.select", args: {}, outputDigest: "result-1" }),
      entry(2, { tool: "stripe.payout.create", args: {}, inputDigest: "result-1" }),
    ]);

    assert.deepEqual(
      graph.edges.filter((edge) => edge.kind === "data").map((edge) => edge.bindingType),
      ["confirmed-data"],
    );
  });

  test("identical output digests keep every producer as conservative evidence", () => {
    const entries = [
      entry(1, { tool: "tenant.a.export", args: {}, outputDigest: "shared" }),
      entry(2, { tool: "tenant.b.export", args: {}, outputDigest: "shared" }),
      entry(3, { tool: "tenant.c.write", args: {}, inputDigest: "shared" }),
    ];
    const graph = buildGraph(entries);
    const dataEdges = graph.edges.filter((edge) => edge.kind === "data");

    assert.deepEqual(
      dataEdges.map((edge) => [edge.from, edge.to, edge.bindingType]),
      [
        [entries[0]!.hash, entries[2]!.hash, "conservative-potential"],
        [entries[1]!.hash, entries[2]!.hash, "conservative-potential"],
      ],
    );
    assert.equal(dataEdges.some((edge) => edge.from === entries[0]!.hash && edge.to === entries[1]!.hash), false);
  });

  test("whole-argument equality is conservative resource evidence", () => {
    const graph = buildGraph([
      entry(1, { tool: "custom.call", args: {}, argsDigest: "same-arguments" }),
      entry(2, { tool: "custom.call", args: {}, argsDigest: "same-arguments" }),
    ]);

    assert.deepEqual(graph.edges.map((edge) => edge.bindingType), ["conservative-potential"]);
  });

  test("repeated shared outputs fail closed instead of amplifying into an unbounded graph", () => {
    const entries = Array.from({ length: 450 }, (_, index) =>
      entry(index + 1, {
        tool: "repeat.output",
        args: {},
        inputDigest: "shared-output",
        outputDigest: "shared-output",
      }),
    );

    assert.throws(() => buildGraph(entries), /edge limit/);
  });
});
