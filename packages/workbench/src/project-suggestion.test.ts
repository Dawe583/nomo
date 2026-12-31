import test from "node:test";
import assert from "node:assert/strict";
import {
  batchReplacement,
  editRequest,
  projectLocator,
  feedbackStatement,
  replacementForExcerpt,
} from "./project-suggestion.ts";

test("local review finds an exit-code assignment from a Czech prompt", () => {
  const task = "Oprav návratový kód pro --help, má být 0 místo 2.";
  const search = projectLocator(task);
  search.add(
    "src/main.js",
    [
      "function main(argv) {",
      '  console.error("Usage: example --help");',
      "  process.exitCode = 2;",
      "}",
    ].join("\n"),
  );
  const hit = search.best();
  assert.ok(hit);
  assert.equal(hit.path, "src/main.js");
  assert.equal(hit.first, 3);
  assert.equal(hit.last, 3);
  assert.match(JSON.stringify(editRequest(task, hit)), /NEW_VALUE/);
});

test("numeric coincidence alone never selects a file", () => {
  const search = projectLocator("Zkrať názvy Git větví ze 32 na 24 znaků.");
  search.add("src/limits.rs", "const RETRIES: usize = 32;");
  assert.equal(search.best(), undefined);
});

test("tied candidates require clarification even after a weaker hit", () => {
  const search = projectLocator('Replace "Old label" with "New label"');
  for (const path of ["a.ts", "b.ts", "b.test.ts"])
    search.add(path, 'const label = "Old label";');
  assert.throws(() => search.best(), /match equally/);
});

test("only explicit scope links literal changes across files", () => {
  for (const scope of ["", " everywhere"]) {
    const search = projectLocator(
      'Replace "Old label" with "New label"' + scope,
    );
    search.add("src/ui.ts", 'const label = "Old label";');
    search.add("src/ui.test.ts", 'check("Old label");');
    const hit = search.best();
    assert.equal(hit?.path, "src/ui.ts");
    assert.equal(hit?.related?.length ?? 0, scope ? 1 : 0);
    if (scope)
      assert.equal(hit?.related?.[0]?.replacement, 'check("New label");');
  }
});

test("return-line reviews preserve the enclosing JavaScript function across composer feedback", () => {
  const code =
    "export function retryDelay(attempt) {\n  return 100 * attempt\n}\n";
  const task =
    "Fix retryDelay in retry.mjs. Change the linear delay to exponential backoff so attempt 0 returns 100 and attempt 2 returns 400. Only edit the return line. Leave the cap for a follow-up.";
  const search = projectLocator(task);
  search.add("retry.mjs", code);
  assert.equal(search.best()?.first, 2);
});

test("composer anchors the exact row, rejects stale matches and confines bare answers", () => {
  const task = [
    "Review the proposed project diff. Preserve unrelated edits.",
    "--- a/retry.mjs",
    "+++ b/retry.mjs",
    "@@ -2,1 +2,1 @@",
    "-  return n",
    "+  return n * 2",
    "Requested change: Cap at 10",
  ].join("\n");
  const search = projectLocator(task);
  search.add("retry.test.mjs", "function retry() {\n  return n\n}");
  search.add(
    "retry.mjs",
    "function retry() {\n  return changed\n  return n\n}",
  );
  assert.throws(() => search.best(), /Cannot match/);
  search.add("retry.mjs", "function retry() {\n  return n\n}");
  const target = search.best()!;
  assert.equal(target.path, "retry.mjs");
  assert.equal(target.first, 2);
  assert.match(
    editRequest(task, target)[1]!.content,
    /Previous: return n \* 2/,
  );
  assert.equal(
    feedbackStatement(task, target, "return Math.min(n * 2, 10);"),
    "return Math.min(n * 2, 10);",
  );
  assert.equal(feedbackStatement(task, target, "return n;\nrun()"), undefined);
  assert.equal(feedbackStatement("fix", target, "return n;"), undefined);
  assert.equal(
    replacementForExcerpt(target, "function retry() {\n  return n + 1\n}"),
    "  return n + 1",
  );
  assert.throws(
    () => replacementForExcerpt(target, "  return n\n  return n + 1"),
    /repeats/,
  );
});

const review = "Review the proposed project diff. Preserve unrelated edits.\n";
const a =
  "--- a/a.ts\n+++ b/a.ts\n@@ -2,2 +2,3 @@\n-old1\n-old2\n+one\n+\n+three\n";
const b = "--- a/b.ts\n+++ b/b.ts\n@@ -1,2 +1,1 @@\n-left\n-right\n+both\n";
const request = "Requested change: Correct both files.";

test("separated literal matches keep intervening code out of the model prompt", () => {
  const search = projectLocator(
    'Replace "Old label" with "New label" everywhere',
  );
  search.add("ui.ts", 'a("Old label");\nkeep();\nb("Old label");');
  const target = search.best()!;
  assert.deepEqual([target.first, target.last], [1, 1]);
  assert.equal(target.expected, 'a("New label");');
  assert.equal(target.related?.[0]?.first, 3);
  assert.equal(target.related?.[0]?.replacement, 'b("New label");');
  assert.doesNotMatch(
    editRequest('Replace "Old label" with "New label" everywhere', target)[0]!
      .content,
    /keep\(\)/,
  );
});

test("feedback matches complete ranges in diff order and maps only numbered outputs", () => {
  const task = "Keep the API.\n\n" + review + a + b + request;
  const search = projectLocator(task);
  search.add("b.ts", "left\r\nright\r\n");
  search.add("a.ts", "start\nold1\nwrong\nend");
  assert.throws(() => search.best(), /Cannot match/);
  search.add("a.ts", "start\nold1\nold2\nend");
  const target = search.best()!;
  assert.deepEqual([target.path, target.first, target.last], ["a.ts", 2, 3]);
  const peer = target.related![0]!;
  assert.equal(peer.path, "b.ts");
  const prompt = editRequest(task, target)[1]!.content;
  assert.match(prompt, /Keep the API/);
  assert.match(prompt, /one\n\nthree/);
  assert.match(prompt, /file2\nboth/);
  const x = "```file1\nx1\nx2\n```";
  const y = "```file2\ny\n```";
  const answer = x + "\n" + y;
  assert.equal(batchReplacement(target, target, answer), "x1\nx2");
  assert.equal(batchReplacement(target, peer, answer), "y");
  for (const bad of [
    x,
    y + "\n" + x,
    x + "\n" + x,
    answer + "\n" + y,
    answer + "\n```js\nz\n```",
  ])
    assert.throws(() => batchReplacement(target, target, bad), /numbered/);
  assert.throws(
    () => batchReplacement(target, { ...peer, last: 5 }, answer),
    /numbered/,
  );
});

test("composer rejects partial diffs, duplicate files, mismatched paths and oversized batches", () => {
  for (const diff of [
    a + a,
    a.replace("b/a.ts", "b/c.ts"),
    a.replace("-2,2", "-2,3"),
    a.replace("+2,3", "+2,99"),
    Array.from({ length: 9 }, (_, i) => a.replaceAll("a.ts", i + ".ts")).join(
      "",
    ),
  ])
    assert.throws(
      () => projectLocator(review + diff + request),
      /Cannot match/,
    );
});

test("each file keeps its own revision and correct old or applied line count", () => {
  const search = projectLocator(review + a + b + request);
  search.add("b.ts", "left\nright\n", "pending-base");
  search.add("a.ts", "start\none\n\nthree\nend", "applied");
  const target = search.best()!;
  assert.equal(target.revision, "applied");
  assert.equal(target.last, 4);
  assert.equal(target.related?.[0]?.revision, "pending-base");
  assert.equal(target.related?.[0]?.last, 2);
});

test("disjoint blocks bind one complete side and track shifted line numbers", () => {
  const change = a + "@@ -5,1 +6,1 @@\n-tail\n+last\n";
  const task = review + change + request;
  const original = projectLocator(task);
  original.add("a.ts", "start\nold1\nold2\ngap\ntail");
  const target = original.best()!;
  assert.equal(target.related?.[0]?.first, 5);
  assert.doesNotMatch(editRequest(task, target)[1]!.content, /gap/);
  const applied = projectLocator(task);
  applied.add("a.ts", "start\none\n\nthree\ngap\ntail", "revision");
  assert.throws(() => applied.best(), /Cannot match/);
  applied.add("a.ts", "start\none\n\nthree\ngap\nlast", "revision");
  assert.equal(applied.best()!.related?.[0]?.first, 6);
  for (const invalid of ["-3,1 +4,1", "-5,1 +5,1"])
    assert.throws(
      () => projectLocator(task.replace("-5,1 +6,1", invalid)),
      /Cannot match/,
    );
});
test("Qwen output envelope preserves the selected binding, indentation and JSON data", () => {
  const target = {
    path: "price.mjs",
    first: 1,
    last: 1,
    before: "",
    after: "",
    statement: "  export const price = 42;",
  };
  const block = JSON.stringify({ output: "export const price = 49;" }, null, 2);
  assert.equal(
    replacementForExcerpt(target, block),
    "  export const price = 49;",
  );
  assert.throws(
    () => replacementForExcerpt(target, block.replace("price", "other")),
    /Ambiguous/,
  );
  assert.equal(
    replacementForExcerpt({ ...target, path: "fixture.json" }, block),
    block,
  );
});
