import test from "node:test";
import assert from "node:assert/strict";
import { measureProgress, progressText } from "./harness-progress.ts";

const talk = (day: string, reply: string) => [
  { kind: "user", text: "Write a note", at: `${day}T10:00:00Z` },
  { kind: "assistant", text: "Done", at: `${day}T10:00:01Z` },
  { kind: "user", text: reply, at: `${day}T10:00:02Z` },
];

test("corrections and refusals are split at the first approved lesson", () => {
  const progress = measureProgress(
    [talk("2026-01-01", "No, always answer in Czech."), talk("2026-01-03", "Thanks, another one please")],
    [[
      { body: { decision: "hold:denied", at: "2026-01-01T11:00:00Z" } },
      { body: { decision: "proposal:activated", at: "2026-01-02T00:00:00Z" } },
      { body: { decision: "hold:approved", at: "2026-01-03T11:00:00Z" } },
      { body: { decision: "execute:completed", at: "2026-01-03T11:00:01Z" } },
    ]],
  );
  assert.deepEqual(progress.before, { replies: 1, corrected: 1, calls: 1, refused: 1 });
  assert.deepEqual(progress.after, { replies: 1, corrected: 0, calls: 1, refused: 0 });
  const text = progressText(progress);
  assert.match(text, /too few to compare/);
  assert.ok(text.length <= 500);
});

test("without an approved lesson there is nothing to compare", () => {
  assert.match(progressText(measureProgress([], [])), /nothing to compare/);
});
