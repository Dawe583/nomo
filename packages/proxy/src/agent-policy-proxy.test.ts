import { generateKeyPairSync } from "node:crypto";
import test, { describe } from "node:test";
import assert from "node:assert/strict";
import { mkdtemp, readFile, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { keyProviderFromPkcs8 } from "../../ledger/src/sign.ts";
import type { GrantedIdentity, Scope } from "../../agent-policy/src/index.ts";

import { PolicyStartupError, runProxy } from "./bin.ts";
import type { ProxyOptions } from "./bin.ts";
import type { UpstreamProcess } from "./transport/stdio.ts";

const AGENT_POLICY = `version: 1
agents:
  - id: demo-support-bot
    owner: test
rules:
  - id: support-bot-writes-drafts
    match:
      agent: demo-support-bot
      tool: fs.file.write
      target_prefix: fs:sandbox/drafts/
      scope: write
    decision: allow
  - id: default-deny
    match: {}
    decision: deny
`;

const identity: GrantedIdentity = {
  agentId: "demo-support-bot",
  runId: "run-1",
  workspaceId: "test",
  toolScope: ["fs.file.write"],
};

type Run = {
  readonly upstreamTools: string[];
  readonly output: Array<Record<string, unknown>>;
  readonly errors: string[];
  readonly ledger: Array<Record<string, unknown>>;
};

async function run(
  extra: Partial<ProxyOptions>,
  tools: readonly string[],
  classDecision: "allow" | "deny" = "allow",
): Promise<Run> {
  const dir = await mkdtemp(join(tmpdir(), "nomo-agent-policy-"));
  const policyPath = join(dir, "policy.yml");
  await writeFile(
    policyPath,
    `version: 1\nrules:\n  - match: {}\n    decision: ${classDecision}\n`,
  );
  const agentPolicyPath = join(dir, "agents.yaml");
  await writeFile(agentPolicyPath, AGENT_POLICY);
  const ledgerDir = join(dir, "ledger");
  const upstreamTools: string[] = [];
  const output: Array<Record<string, unknown>> = [];
  const errors: string[] = [];
  const lines = tools.map((name, index) =>
    JSON.stringify({
      jsonrpc: "2.0",
      id: index + 1,
      method: "tools/call",
      params: { name, arguments: { path: "drafts/a.md" } },
    }),
  );
  await runProxy({
    keyProvider: keyProviderFromPkcs8(
      generateKeyPairSync("ed25519").privateKey.export({
        format: "der",
        type: "pkcs8",
      }),
    ),
    upstreamCommand: ["fake"],
    policyPath,
    posture: "fail-closed",
    ledgerDir,
    workspace: "test",
    input: (async function* () {
      for (const line of lines) yield line;
    })(),
    output(line) {
      output.push(JSON.parse(line) as Record<string, unknown>);
    },
    error(line) {
      errors.push(line);
    },
    upstreamSpawn(events) {
      const upstream: UpstreamProcess = {
        send(line) {
          const message = JSON.parse(line) as {
            id?: number;
            method?: string;
            params?: { name?: string };
          };
          if (message.method === "initialize") {
            events.onMessage(
              JSON.stringify({
                jsonrpc: "2.0",
                id: message.id,
                result: {
                  protocolVersion: "2025-11-25",
                  capabilities: { tools: {} },
                  serverInfo: { name: "fake", version: "1" },
                },
              }),
            );
          } else if (message.method === "tools/call") {
            upstreamTools.push(message.params?.name ?? "");
            events.onMessage(
              JSON.stringify({
                jsonrpc: "2.0",
                id: message.id,
                result: { called: message.params?.name },
              }),
            );
          }
        },
        close() {},
        onStderr() {
          return () => {};
        },
      };
      return upstream;
    },
    // Every case configures the agent policy unless it passes
    // agentPolicyPath: undefined explicitly.
    ...( "agentPolicyPath" in extra ? {} : { agentPolicyPath }),
    ...extra,
  });
  let ledger: Array<Record<string, unknown>> = [];
  try {
    ledger = (await readFile(join(ledgerDir, "test.jsonl"), "utf8"))
      .split("\n")
      .filter((line) => line !== "")
      .map((line) => (JSON.parse(line) as { body: Record<string, unknown> }).body);
  } catch {
    ledger = [];
  }
  return { upstreamTools, output, errors, ledger };
}

const granted: Partial<ProxyOptions> = {
  agentIdentity: () => identity,
  agentTarget: () => "fs:sandbox/drafts/a.md",
  agentScope: () => "write" as Scope,
};

describe("proxy write path with the agent policy", () => {
  test("without agentPolicyPath the class policy alone decides, as before", async () => {
    const result = await run({ agentPolicyPath: undefined }, ["fs.file.write"]);
    assert.deepEqual(result.upstreamTools, ["fs.file.write"]);
  });

  test("a granted agent allowed by agents.yaml is forwarded", async () => {
    const result = await run(granted, ["fs.file.write"]);
    assert.deepEqual(result.upstreamTools, ["fs.file.write"]);
    assert.equal(result.output.length, 1);
    assert.ok("result" in result.output[0]!);
  });

  test("a write with no grant is denied before the upstream sees it", async () => {
    const result = await run({ ...granted, agentIdentity: () => null }, [
      "fs.file.write",
    ]);
    assert.deepEqual(result.upstreamTools, []);
    const error = result.output[0] as { error: { message: string } };
    assert.match(error.error.message, /nomo:no-grant/);
    assert.ok(result.ledger.some((entry) => entry.decision === "deny"));
    // The named rule has no class-policy index, so no record may carry one
    // the ledger reader would reject.
    for (const entry of result.ledger) {
      const attribution = entry.attribution as
        | { rule?: { index: number } }
        | undefined;
      if (attribution?.rule !== undefined)
        assert.ok(attribution.rule.index >= 0);
    }
  });

  test("a configured agent policy with no resolvers denies every write", async () => {
    const result = await run({}, ["fs.file.write"]);
    assert.deepEqual(result.upstreamTools, []);
    const error = result.output[0] as { error: { message: string } };
    // The request is validated before the grant, so with no scope resolver
    // the deny names the invalid request. Either way it is denied.
    assert.match(error.error.message, /nomo:invalid-request/);
  });

  test("a write the agent policy does not grant is denied even when the class policy allows", async () => {
    const result = await run(
      { ...granted, agentTarget: () => "fs:sandbox/notes/a.md" },
      ["fs.file.write"],
    );
    assert.deepEqual(result.upstreamTools, []);
    const error = result.output[0] as { error: { message: string } };
    assert.match(error.error.message, /default-deny/);
  });

  test("the class policy still denies a write the agent policy allows", async () => {
    const result = await run(granted, ["fs.file.write"], "deny");
    assert.deepEqual(result.upstreamTools, []);
  });

  test("observe posture never forwards a grant denial", async () => {
    const result = await run(
      { ...granted, agentIdentity: () => null, posture: "observe" },
      ["fs.file.write"],
    );
    assert.deepEqual(result.upstreamTools, []);
    assert.match(result.errors.join("\n"), /nomo:no-grant is identity-bound/);
  });

  test("observe posture still forwards an agent-policy deny, and says so", async () => {
    const result = await run(
      {
        ...granted,
        agentTarget: () => "fs:sandbox/notes/a.md",
        posture: "observe",
      },
      ["fs.file.write"],
    );
    assert.deepEqual(result.upstreamTools, ["fs.file.write"]);
    assert.match(result.errors.join("\n"), /observe: deny verdict/);
  });

  test("an invalid agent policy refuses startup", async () => {
    const dir = await mkdtemp(join(tmpdir(), "nomo-agent-policy-bad-"));
    const bad = join(dir, "agents.yaml");
    await writeFile(bad, "version: 1\nrules: []\n");
    await assert.rejects(
      run({ ...granted, agentPolicyPath: bad }, ["fs.file.write"]),
      (error: unknown) =>
        error instanceof PolicyStartupError &&
        /agent policy .* is invalid/.test(error.message),
    );
  });

  test("a missing agent policy file refuses startup", async () => {
    await assert.rejects(
      run(
        { ...granted, agentPolicyPath: "/nonexistent/agents.yaml" },
        ["fs.file.write"],
      ),
      (error: unknown) =>
        error instanceof PolicyStartupError &&
        /could not be read/.test(error.message),
    );
  });
});
