import test from "node:test";
import assert from "node:assert/strict";
import { rankEntries, scoreEntry, termIdf } from "./harness-ranking.ts";
import { screenTerms } from "./harness-query-screen.ts";
import type { HarnessEntry } from "./learned-harness.ts";

const missing = Array.from({ length: 240 }, (_, n) => "column" + n);
const terms = new Map([
  ...missing, "🟠beta", "řádek", "𠀀文", "\udc00u77", "文", "title", "id42", "tool", "z".repeat(12_000),
].map((s, i) => [s, i % 2 ? 0.5 : 1]));
const entries: HarnessEntry[] = Array.from({ length: 16 }, (_, n) => ({
  id: "id42_" + n, title: "Title " + n, tool: "tool", klass: "r1", kind: "lesson",
  scope: "workspace", derivedFromSeq: [1], repeats: 1, createdAt: "2026-10-07T00:00:00.000Z",
  content: n === 5 ? "z".repeat(12_000) : "🟠BETA ŘÁDEK 𠀀文 \udc00u77",
}));
const options = { perKindLimit: 16, contentChars: 20_000 };

test("Rust screen drops impossible terms but never a matching UTF-16 substring", () => {
  const fields = entries.map((item) => ({
    title: item.title.toLowerCase(), content: item.content.toLowerCase(), identifier: item.id,
  }));
  const screened = screenTerms(fields, terms);
  assert.ok(screened.size < terms.size / 2);
  for (const [term, weight] of terms)
    if (fields.some((f) => f.title.includes(term) || f.content.includes(term) || f.identifier.includes(term)))
      assert.equal(screened.get(term), weight);
});

test("screened scores match exact search after edits with unchanged entry IDs", () => {
  for (const content of ["column10 column27", "column19", "column10 column27"]) {
    const changed = entries.map((e, n) => n === 2 ? { ...e, content } : e);
    for (const query of [terms, new Map([...terms].reverse())]) {
      const exact = termIdf(changed, query);
      const reference = changed.map((entry) => ({ entry, score: scoreEntry(entry, query, exact) }))
        .filter((row) => row.score > 0)
        .sort((a, b) => b.score - a.score || (a.entry.id < b.entry.id ? -1 : 1));
      assert.deepEqual(rankEntries(changed, query, options), reference);
    }
  }
});

test("small, dense and oversized retrievals stay on the original route", () => {
  const fields = entries.map(() => ({ title: "tool", content: "", identifier: "" }));
  assert.equal(screenTerms(fields.slice(0, 3), terms), terms);
  const dense = fields.map((f) => ({ ...f, content: missing.join(" ") }));
  assert.equal(screenTerms(dense, terms), terms);
  const huge = fields.map((f) => ({ ...f, content: "q".repeat(4096) }));
  assert.equal(screenTerms(huge, terms), terms);
});

test("an unavailable Wasm instance leaves the exact search intact", (t) => {
  const wasm = (globalThis as typeof globalThis & { WebAssembly: { Instance: () => void } }).WebAssembly;
  const unavailable = t.mock.method(wasm, "Instance", function () { throw new Error("disabled"); });
  const fields = entries.map(() => ({ title: "migration", content: "", identifier: "" }));
  assert.equal(screenTerms(fields, terms), terms);
  assert.equal(unavailable.mock.callCount(), 1);
});
