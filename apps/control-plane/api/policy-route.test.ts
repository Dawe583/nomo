import test from "node:test";
import assert from "node:assert/strict";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { loadPolicy, policyDigest } from "../../../packages/policy/src/index.ts";
import { listenControlPlane } from "./server.ts";

const POLICY = [
  "version: 1",
  "rules:",
  "  - match:",
  "      class: r0",
  "    decision: allow",
  "    rationale: reversible",
  "  - match: {}",
  "    decision: hold",
  "    seconds: 300",
  "    notify: [cli]",
  "",
].join("\n");

async function withPolicyServer<T>(
  policyPath: string | undefined,
  run: (origin: string) => Promise<T>,
): Promise<T> {
  const dir = await mkdtemp(join(tmpdir(), "nomo-api-policy-"));
  const ledgerPath = join(dir, "ledger.jsonl");
  await writeFile(ledgerPath, "");
  const handle = await listenControlPlane({
    ledgerPath,
    webRoot: join(import.meta.dirname, "../web"),
    env: {
      VOID_DATA_DIR: join(dir, "data"),
      ...(policyPath === undefined ? {} : { NOMO_POLICY_PATH: policyPath }),
    },
  });
  try {
    return await run("http://127.0.0.1:" + handle.port);
  } finally {
    await handle.close();
    await rm(dir, { recursive: true, force: true });
  }
}

async function policyFile(text: string): Promise<string> {
  const dir = await mkdtemp(join(tmpdir(), "nomo-api-policy-file-"));
  const path = join(dir, "operator.yaml");
  await writeFile(path, text);
  return path;
}

test("GET /api/policy returns the active policy rules and the ledger digest", async () => {
  const path = await policyFile(POLICY);
  await withPolicyServer(path, async (origin) => {
    const response = await fetch(origin + "/api/policy");
    assert.equal(response.status, 200);
    const body = (await response.json()) as Record<string, unknown>;
    const loaded = loadPolicy(POLICY);
    assert.ok(loaded.ok);
    assert.equal(body.loaded, true);
    assert.equal(body.version, 1);
    assert.equal(body.source, path);
    assert.equal(body.digest, policyDigest(loaded.policy));
    assert.deepEqual(body.rules, [
      {
        index: 0,
        match: { class: "r0" },
        decision: "allow",
        rationale: "reversible",
      },
      {
        index: 1,
        match: {},
        decision: "hold",
        seconds: 300,
        notify: ["cli"],
      },
    ]);
  });
});

test("GET /api/policy reports a broken policy as not loaded, with the loader error", async () => {
  const path = await policyFile("version: 1\nrules: []\n");
  await withPolicyServer(path, async (origin) => {
    const response = await fetch(origin + "/api/policy");
    assert.equal(response.status, 200);
    const body = (await response.json()) as Record<string, unknown>;
    assert.equal(body.loaded, false);
    assert.equal(typeof body.error, "string");
    assert.equal(body.rules, undefined);
    assert.equal(body.digest, undefined);
  });
});

test("GET /api/policy reports a missing policy file as not loaded", async () => {
  await withPolicyServer("/nonexistent/nomo-policy.yaml", async (origin) => {
    const body = (await (await fetch(origin + "/api/policy")).json()) as Record<
      string,
      unknown
    >;
    assert.equal(body.loaded, false);
    assert.match(String(body.error), /could not be read/);
  });
});

test("GET /api/policy without a configured policy says so", async () => {
  await withPolicyServer(undefined, async (origin) => {
    const body = (await (await fetch(origin + "/api/policy")).json()) as Record<
      string,
      unknown
    >;
    assert.equal(body.loaded, false);
    assert.match(String(body.error), /NOMO_POLICY_PATH/);
  });
});

test("GET /api/policy?profile=default returns the built-in policy", async () => {
  await withPolicyServer(undefined, async (origin) => {
    const body = (await (await fetch(origin + "/api/policy?profile=default")).json()) as Record<
      string,
      unknown
    >;
    assert.equal(body.loaded, true);
    assert.equal(body.source, "builtin");
    assert.equal(body.profile, "default");
  });
});

test("GET /api/policy refuses a profile that is a path", async () => {
  await withPolicyServer(undefined, async (origin) => {
    const body = (await (
      await fetch(origin + "/api/policy?profile=..%2F..%2Fetc%2Fpasswd")
    ).json()) as Record<string, unknown>;
    assert.equal(body.loaded, false);
    assert.match(String(body.error), /bare name/);
  });
});

test("/api/policy answers only GET", async () => {
  const path = await policyFile(POLICY);
  await withPolicyServer(path, async (origin) => {
    for (const method of ["POST", "PUT", "PATCH", "DELETE"]) {
      const response = await fetch(origin + "/api/policy", { method });
      assert.equal(response.status, 405, method);
    }
  });
});
