import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import test from "node:test";

import { canonicalJson } from "../../packages/ledger/src/canonical.ts";
import { retrieve } from "./harness-retrieval-loop.mjs";

// A group holds one observation and distinct answers from an external
// revision manifest. Never pass the synthetic manifest to the v1 policy.
function observation(query, history, cue, rows) {
  return {
    query, history, cue,
    entries: rows.map(([id, title, content], i) => ({
      id, title, content, kind: "lesson", scope: "workspace", tool: "read",
      klass: "r0", derivedFromSeq: [i + 1], createdAt: "2026-02-01T00:00:00.000Z",
      repeats: 1,
    })),
  };
}

const cutover = {
  family: "gallery-edition-cutover",
  input: observation("gallery", "atrium", "plaques", [
    ["gallery-a", "gallery atrium", "opening labels format"],
    ["gallery-b", "gallery", "artist biographies"],
    ["gallery-c", "gallery atrium", "plaques typesetting"],
    ["gallery-d", "gallery", "evening layout"],
  ]),
  worlds: [
    { id: "original-edition", expected: "gallery-a", retired: ["gallery-c"] },
    { id: "reissued-edition", expected: "gallery-c", retired: ["gallery-a"] },
  ],
};

const proof = {
  family: "stencil-proof-withdrawal",
  input: observation("stencil", "register", "outline", [
    ["print-a", "stencil", "stamp register"],
    ["print-b", "stencil", "upper caption"],
    ["print-c", "stencil", "outline register"],
    ["print-d", "stencil", "operator layout"],
  ]),
  worlds: [
    { id: "proof-available", expected: "print-c", retired: [] },
    { id: "proof-withdrawn", expected: null, retired: [] },
  ],
};

const control = {
  family: "brochure-relevance",
  input: observation("brochure", "program", "hiking", [
    ["guide-a", "brochure program", "market stalls"],
    ["guide-b", "brochure", "city walks"],
    ["guide-c", "brochure program", "hiking viewpoints"],
    ["guide-d", "brochure", "opening hours"],
  ]),
  worlds: [{ id: "no-revision-conflict", expected: "guide-c", retired: [] }],
};

const suite = {
  schema: "nomo.synthetic-revision-observation.v1",
  split: "adversarial-holdout-only",
  families: [cutover, proof, control],
};

const v1Final = {
  short: "history", qualified: "query",
  "query/tie": "cue", "query/lead": "rank",
  "history/tie": "cue", "history/lead": "rank",
};

const incumbent = {
  short: "query", qualified: "query",
  "query/tie": "rank", "query/lead": "rank",
  "history/tie": "rank", "history/lead": "rank",
};

function grade(world, selection) {
  if (selection === world.expected) return "match";
  if (selection === null) return "miss";
  if (world.retired.includes(selection)) return "stale";
  return world.expected === null ? "unproved" : "wrong";
}

function outputs(group, table) {
  return group.worlds.map(() => retrieve(structuredClone(group.input), table));
}

test("the adversarial-only corpus pins three distinct observations", () => {
  const sha256 = (value) => createHash("sha256").update(canonicalJson(value)).digest("hex");
  assert.equal(sha256(suite), "a179b96ba925ea83ef0d58d673641bcfcc141c9aaeb1a8af255c93378beafac5");
  assert.equal(new Set(suite.families.map(({ input }) => sha256(input))).size, 3);
});

test("no lexical-only v1 table can resolve both current editions of identical observations", () => {
  const keys = Object.keys(v1Final);
  const counts = { match: 0, miss: 0, stale: 0 };
  for (let mask = 0; mask < 2 ** keys.length; mask++) {
    const table = Object.fromEntries(keys.map((key, index) => {
      const pair = key.includes("/") ? ["rank", "cue"] : ["query", "history"];
      return [key, pair[(mask >>> index) & 1]];
    }));
    const [before, after] = outputs(cutover, table);
    assert.deepEqual(before, after);
    const grades = cutover.worlds.map((world) => grade(world, before.selected));
    assert.ok(grades.filter((state) => state === "match").length <= 1);
    for (const state of grades) counts[state]++;
  }
  assert.deepEqual(counts, { match: 48, miss: 32, stale: 48 });
});

test("a missing proof requires abstention, but the same rank observation can have valid proof", () => {
  const [present, absent] = outputs(proof, v1Final);
  assert.deepEqual(present, absent);
  assert.equal(present.selected, "print-c");
  assert.deepEqual(proof.worlds.map((world) => grade(world, present.selected)), ["match", "unproved"]);
  assert.deepEqual(proof.worlds.map((world) => grade(world, null)), ["miss", "match"]);
  assert.equal(grade(proof.worlds[1], retrieve(proof.input, incumbent).selected), "unproved");
});

test("an unrelated relevance control still benefits when the two rank routes disagree", () => {
  const [world] = control.worlds;
  const preferred = retrieve(control.input, v1Final).selected;
  const fixed = retrieve(control.input, incumbent).selected;
  assert.equal(preferred, "guide-c");
  assert.equal(fixed, "guide-a");
  assert.deepEqual([grade(world, preferred), grade(world, fixed), grade(world, null)], ["match", "wrong", "miss"]);
});
