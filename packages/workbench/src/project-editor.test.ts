import { test } from "node:test";
import assert from "node:assert/strict";
import { parseTuiIntent } from "./tui-protocol.ts";
import { editedProposal } from "./project-workspace.ts";
test("editor requests carry a review capability or a Timeline number only", () => {
  const token = "12345678-1234-1234-1234-123456789012";
  for (const scope of [{ token }, { seq: 3 }]) {
    const command = { type: "project.editor", mode: "diff", ...scope };
    assert.deepEqual(parseTuiIntent(command), command);
  }
  for (const invalid of [
    { seq: -1 },
    { token, seq: 4 },
    { path: "/tmp/file" },
    { token: "bad" },
  ])
    assert.throws(() =>
      parseTuiIntent({ type: "project.editor", mode: "edit", ...invalid }),
    );
});
test("manual drafts are rehashed, unchanged files skipped and binary text rejected", () => {
  const original = Buffer.from("one\r\ntwo\r\n");
  assert.equal(
    editedProposal("root", "file.ts", original, original),
    undefined,
  );
  const a = editedProposal(
    "root",
    "file.ts",
    original,
    Buffer.from("new\r\ntwo\r\n"),
  )!;
  assert.match(a.diff, /\+new/);
  const b = editedProposal(
    "root",
    "file.ts",
    original,
    Buffer.from("other\n"),
  )!;
  assert.notEqual(a.edit.digest, b.edit.digest);
  assert.throws(() =>
    editedProposal("root", "file.ts", original, Buffer.from([0])),
  );
});
