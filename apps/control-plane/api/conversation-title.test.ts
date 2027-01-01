import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { conversationTitle } from "../../../packages/workbench/src/index.ts";

test("a conversation is named after the message, not the permission mode", () => {
  const source = readFileSync(
    new URL("../ui/src/permission-mode.tsx", import.meta.url),
    "utf8",
  );
  const body = source.slice(source.indexOf("export function modePrefix"), source.indexOf("const MODES"));
  const prefixes = [...body.matchAll(/"([^"]+\\n\\n)"/g)].map((m) => m[1]!.replaceAll("\\n", "\n"));
  assert.equal(prefixes.length, 4);
  for (const prefix of prefixes)
    assert.equal(conversationTitle(prefix + "Ukaž příklad"), "Ukaž příklad");
  assert.equal(conversationTitle("Read-only files are listed?"), "Read-only files are listed?");
});
