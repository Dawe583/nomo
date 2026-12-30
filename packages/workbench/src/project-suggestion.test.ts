import test from "node:test";
import assert from "node:assert/strict";
import { editRequest, projectLocator, feedbackStatement, replacementForExcerpt } from "./project-suggestion.ts";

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
  const code = "export function retryDelay(attempt) {\n  return 100 * attempt\n}\n";
  const task = "Fix retryDelay in retry.mjs. Change the linear delay to exponential backoff so attempt 0 returns 100 and attempt 2 returns 400. Only edit the return line. Leave the cap for a follow-up.";
  const search = projectLocator(task);
  search.add("retry.mjs",code);
  assert.equal(search.best()?.first,2);
});

test("composer anchors the exact row, rejects stale matches and confines bare answers", () => {
  const task = [
    "Review the proposed project diff. Preserve unrelated edits.",
    "--- a/retry.mjs", "+++ b/retry.mjs", "@@ -2,1 +2,1 @@",
    "-  return n", "+  return n * 2", "Requested change: Cap at 10",
  ].join("\n");
  const search = projectLocator(task);
  search.add("retry.test.mjs", "function retry() {\n  return n\n}");
  search.add("retry.mjs", "function retry() {\n  return changed\n  return n\n}");
  assert.throws(() => search.best(), /Cannot match/);
  search.add("retry.mjs", "function retry() {\n  return n\n}");
  const target = search.best()!;
  assert.equal(target.path, "retry.mjs");
  assert.equal(target.first, 2);
  assert.match(editRequest(task, target)[1]!.content, /Previous: return n \* 2/);
  assert.equal(feedbackStatement(task, target, "return Math.min(n * 2, 10);"), "return Math.min(n * 2, 10);");
  assert.equal(feedbackStatement(task, target, "return n;\nrun()"), undefined);
  assert.equal(feedbackStatement("fix", target, "return n;"), undefined);
  assert.equal(replacementForExcerpt(target, "function retry() {\n  return n + 1\n}"), "  return n + 1");
  assert.throws(() => replacementForExcerpt(target, "  return n\n  return n + 1"), /repeats/);
});
