import assert from "node:assert/strict";
import { readdir, readFile } from "node:fs/promises";
import { join } from "node:path";
import test from "node:test";
import { format } from "node:util";

import {
  OTHER_RESOURCE,
  READ,
  assertAbsent,
  form,
  opaque,
} from "./oauth-conformance-fixture.ts";
import { startMcpFixture } from "./oauth-mcp-conformance-fixture.ts";

async function filesUnder(directory: string): Promise<string[]> {
  const entries = await readdir(directory, { recursive: true, withFileTypes: true });
  return entries
    .filter((entry) => entry.isFile())
    .map((entry) => join(entry.parentPath, entry.name));
}

test("MCP does not forward OAuth credentials or cookie headers to an HTTP upstream", async (t) => {
  const logs: string[] = [];
  for (const method of ["log", "info", "warn", "error", "debug"] as const) {
    t.mock.method(console, method, (...args: unknown[]) => {
      logs.push(format(...args));
    });
  }
  for (const stream of [process.stdout, process.stderr]) {
    const original = stream.write;
    t.mock.method(stream, "write", ((chunk: unknown, ...args: unknown[]) => {
      logs.push(String(chunk));
      return Reflect.apply(original, stream, [chunk, ...args]);
    }) as typeof stream.write);
  }

  const f = await startMcpFixture(t, { httpUpstream: true });
  const issued = await f.issue({ scope: READ });
  const cookie = opaque();
  const headers = {
    cookie: `session=${cookie}`,
    "x-upstream-authorization": `Bearer ${issued.token}`,
  };

  const listed = await f.post("tools/list", issued.token, { headers });
  const listText = await listed.text();
  assert.equal(listed.status, 200);

  const called = await f.post("tools/call", issued.token, { headers, name: READ });
  const callText = await called.text();
  assert.equal(called.status, 200);
  const result = JSON.parse(callText) as {
    result?: { isError?: boolean; content?: Array<{ text?: string }> };
  };
  assert.notEqual(result.result?.isError, true);
  assert.equal(result.result?.content?.[0]?.text, "hello");

  // The authorized call reached the HTTP upstream, so absence checks below
  // inspect real forwarded traffic.
  assert.equal(f.toolCalls().length, 1);
  assert.ok(f.requests.some((request) => request.method === "POST"));
  for (const request of f.requests) {
    assert.equal(request.headers.authorization, undefined);
    assert.equal(request.headers.cookie, undefined);
    assert.equal(request.headers["x-upstream-authorization"], undefined);
  }

  const beforeRejected = f.requests.length;
  const wrong = await f.issue({ resource: OTHER_RESOURCE, scope: READ });
  const wrongResponse = await f.call(wrong.token);
  const wrongText = await wrongResponse.text();
  assert.equal(wrongResponse.status, 401);

  const revoked = await form(f.as, "revoke", { token: issued.token });
  assert.equal(revoked.status, 200);
  await revoked.text();
  const revokedResponse = await f.call(issued.token);
  const revokedText = await revokedResponse.text();
  assert.equal(revokedResponse.status, 401);
  assert.equal(f.requests.length, beforeRejected);

  await f.mcp.close();
  const upstreamText = JSON.stringify(f.requests);
  const responses = [
    listText,
    callText,
    wrongText,
    revokedText,
    wrongResponse.headers.get("www-authenticate") ?? "",
    revokedResponse.headers.get("www-authenticate") ?? "",
  ].join("\n");
  const storedFiles = await filesUnder(f.directory);
  assert.ok(
    storedFiles.some((file) => file.startsWith(join(f.directory, "ledger"))),
    "the allowed call must leave a ledger record",
  );
  const stored: string[] = [];
  for (const file of storedFiles) stored.push((await readFile(file)).toString("utf8"));

  t.mock.restoreAll();
  for (const secret of [
    issued.token,
    issued.code,
    issued.verifier,
    wrong.token,
    cookie,
  ]) {
    assertAbsent(upstreamText, secret, "HTTP upstream requests");
    assertAbsent(responses, secret, "MCP responses");
    assertAbsent(stored.join("\n"), secret, "proxy storage");
    assertAbsent([...logs, ...f.errors].join("\n"), secret, "logs");
  }
});
