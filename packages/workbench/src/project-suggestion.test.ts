import test from "node:test";
import assert from "node:assert/strict";
import { editRequest, projectLocator } from "./project-suggestion.ts";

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
