import test, { describe } from "node:test";
import assert from "node:assert/strict";

import { loadAgentPolicy } from "../../../agent-policy/src/index.ts";
import type { GrantedIdentity, Scope } from "../../../agent-policy/src/index.ts";
import { loadPolicy } from "../../../policy/src/index.ts";
import type { EvaluationResult } from "../../../registry/src/index.ts";

import { evaluateWithAgentPolicy, type AgentPolicyGate } from "./agent-policy.ts";
import type { InterceptedCall } from "./tools.ts";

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
    rationale: drafts are reversible
  - id: support-bot-deletes-need-a-human
    match:
      agent: demo-support-bot
      scope: delete
    decision: hold
    seconds: 120
  - id: default-deny
    match: {}
    decision: deny
`;

const CLASS_ALLOW = "version: 1\nrules:\n  - match: {}\n    decision: allow\n";
const CLASS_DENY =
  "version: 1\nrules:\n  - match: {}\n    decision: deny\n    rationale: class says no\n";

const call: InterceptedCall = {
  tool: "fs.file.write",
  connector: "fs",
  args: { path: "drafts/a.md" },
};

const identity: GrantedIdentity = {
  agentId: "demo-support-bot",
  runId: "run-1",
  workspaceId: "test",
  toolScope: ["fs.file.write"],
};

const classifiedR1: EvaluationResult = {
  outcome: "classified",
  entryId: "fs.file.write",
  caseIndex: 0,
  tone: "r1",
  reason: "matched",
};

function gate(
  overrides: Partial<AgentPolicyGate> & {
    readonly agentText?: string;
    readonly classText?: string;
  } = {},
): AgentPolicyGate {
  const { agentText, classText, ...rest } = overrides;
  return {
    agentPolicy: loadAgentPolicy(agentText ?? AGENT_POLICY),
    classPolicy: loadPolicy(classText ?? CLASS_ALLOW),
    requestId: () => "req-1",
    identity: () => identity,
    target: () => "fs:sandbox/drafts/a.md",
    scope: () => "write" as Scope,
    ...rest,
  };
}

const policyCall = {
  tool: call.tool,
  connector: call.connector,
  workspace: "test",
  klass: "r1" as const,
  blastRadius: undefined,
};

describe("evaluateWithAgentPolicy", () => {
  test("a granted, declared agent writing inside its prefix is allowed", () => {
    const verdict = evaluateWithAgentPolicy(gate(), policyCall, classifiedR1, call);
    assert.equal(verdict.result.decision, "allow");
    assert.equal(verdict.decision.kind, "allow");
    assert.equal(verdict.identityBound, false);
    assert.deepEqual(
      verdict.result.trace.map((step) => step.layer),
      ["grant", "agent-policy", "class-policy"],
    );
  });

  test("no grant is an identity-bound deny", () => {
    const verdict = evaluateWithAgentPolicy(
      gate({ identity: () => null }),
      policyCall,
      classifiedR1,
      call,
    );
    assert.equal(verdict.result.ruleId, "nomo:no-grant");
    assert.equal(verdict.decision.kind, "deny");
    assert.equal(verdict.identityBound, true);
  });

  test("a tool outside the grant scope is denied", () => {
    const verdict = evaluateWithAgentPolicy(
      gate({ identity: () => ({ ...identity, toolScope: ["notes.read"] }) }),
      policyCall,
      classifiedR1,
      call,
    );
    assert.equal(verdict.result.ruleId, "nomo:outside-grant");
    assert.equal(verdict.decision.kind, "deny");
  });

  test("an agent the policy does not declare is denied", () => {
    const verdict = evaluateWithAgentPolicy(
      gate({ identity: () => ({ ...identity, agentId: "stranger" }) }),
      policyCall,
      classifiedR1,
      call,
    );
    assert.equal(verdict.result.ruleId, "nomo:unknown-agent");
    assert.equal(verdict.decision.kind, "deny");
  });

  test("an unresolved target or scope is an invalid request, never a guess", () => {
    for (const overrides of [{ target: () => null }, { scope: () => null }]) {
      const verdict = evaluateWithAgentPolicy(
        gate(overrides),
        policyCall,
        classifiedR1,
        call,
      );
      assert.equal(verdict.result.ruleId, "nomo:invalid-request");
      assert.equal(verdict.decision.kind, "deny");
      assert.equal(verdict.identityBound, true);
    }
  });

  test("a resolver that throws fails closed", () => {
    const verdict = evaluateWithAgentPolicy(
      gate({
        identity: () => {
          throw new Error("grant store unavailable");
        },
      }),
      policyCall,
      classifiedR1,
      call,
    );
    assert.equal(verdict.result.ruleId, "nomo:no-grant");
    assert.equal(verdict.decision.kind, "deny");
  });

  test("a write outside the allowed prefix falls to the terminal deny", () => {
    const verdict = evaluateWithAgentPolicy(
      gate({ target: () => "fs:sandbox/notes/a.md" }),
      policyCall,
      classifiedR1,
      call,
    );
    assert.equal(verdict.result.ruleId, "default-deny");
    assert.equal(verdict.result.layer, "agent-policy");
    assert.equal(verdict.decision.kind, "deny");
    // A named agent rule has no class-policy index to record.
    assert.equal(
      verdict.decision.kind === "deny" ? verdict.decision.ruleIndex : undefined,
      -1,
    );
    assert.match(verdict.decision.rationale ?? "", /default-deny/);
  });

  test("the class policy still wins when it is stricter", () => {
    const verdict = evaluateWithAgentPolicy(
      gate({ classText: CLASS_DENY }),
      policyCall,
      classifiedR1,
      call,
    );
    assert.equal(verdict.result.layer, "class-policy");
    assert.equal(verdict.decision.kind, "deny");
    assert.equal(
      verdict.decision.kind === "deny" ? verdict.decision.ruleIndex : undefined,
      0,
    );
  });

  test("an agent hold maps to a hold with its seconds", () => {
    const verdict = evaluateWithAgentPolicy(
      gate({ scope: () => "delete" }),
      policyCall,
      classifiedR1,
      call,
    );
    assert.equal(verdict.result.ruleId, "support-bot-deletes-need-a-human");
    assert.equal(verdict.decision.kind, "hold");
    if (verdict.decision.kind === "hold") assert.equal(verdict.decision.seconds, 120);
  });

  test("the classification handed in is the one judged", () => {
    // The drafts rule lists no class, so it covers r1. Restrict it to r0 and
    // the same call, classified r1 by the proxy, must no longer match.
    const r0Only = AGENT_POLICY.replace(
      "      scope: write\n",
      "      scope: write\n      class: r0\n",
    );
    assert.notEqual(r0Only, AGENT_POLICY);
    const verdict = evaluateWithAgentPolicy(
      gate({ agentText: r0Only }),
      policyCall,
      classifiedR1,
      call,
    );
    assert.equal(verdict.result.ruleId, "default-deny");
  });

  test("an invalid agent policy denies with an engine error", () => {
    const verdict = evaluateWithAgentPolicy(
      gate({ agentText: "version: 1\nrules: []\n" }),
      policyCall,
      classifiedR1,
      call,
    );
    assert.equal(verdict.result.ruleId, "nomo:engine-error");
    assert.equal(verdict.decision.kind, "deny");
    assert.equal(verdict.identityBound, true);
  });
});
