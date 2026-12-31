import { test } from "node:test";
import assert from "node:assert/strict";
import { plainAction } from "./approval-text.ts";

const record = (status: string) => ({ status, call: { tool: "fs.file.delete" } });
const cs = (value: string) => value;

test("approval headline follows the locale and states what already happened", () => {
  assert.equal(plainAction(record("pending")), "Run fs.file.delete");
  assert.equal(plainAction(record("pending"), cs), "Spustit fs.file.delete");
  assert.equal(plainAction(record("approved")), "Approved fs.file.delete");
  assert.equal(plainAction(record("denied"), cs), "NOMO zamítlo fs.file.delete");
});
