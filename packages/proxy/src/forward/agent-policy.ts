/**
 * NOMO's agent policy inside the proxy decision path.
 *
 * The proxy stays an enforcement boundary and nothing else. This module is the
 * seam that lets the per-agent policy join the decision the proxy already
 * makes: `checkPolicy` runs the grant gate, then `policy/agents.yaml`, then
 * the class policy, and the strictest answer wins. The result is mapped back
 * onto the `PolicyDecision` the proxy already speaks, so holds, ledger
 * records and error bodies keep working unchanged.
 * Contract: docs/nomo/CONTRACT.md, section 6.
 *
 * Two things are deliberately not decided here. The identity is whatever the
 * verified Workbench grant carried for this call, never an agent id from the
 * request body. The target and the scope are derived by the connector that
 * owns the tool; a connector that cannot derive them yields an invalid
 * request, which is a deny. Guessing a scope would turn a delete into a read
 * and let it through, so an unresolved one fails closed instead.
 */

import {
  checkPolicy,
  HOLD_CEILING_SECONDS,
  POLICY_CHECK_CONTRACT,
  type GrantedIdentity,
  type LoadedAgentPolicy,
  type PolicyCheckResult,
  type Scope,
} from "../../../agent-policy/src/index.ts";
import type { EvaluationResult } from "../../../registry/src/index.ts";
import type {
  LoadedPolicy,
  PolicyCall,
  PolicyDecision,
} from "../../../policy/src/index.ts";

import type { InterceptedCall } from "./tools.ts";

export type AgentPolicyGate = {
  /** `policy/agents.yaml`: who may act, on what, with which scope. */
  readonly agentPolicy: LoadedAgentPolicy;
  /** The class policy (`policy/default.yaml`): how dangerous the act is. */
  readonly classPolicy: LoadedPolicy;
  readonly requestId: () => string;
  /**
   * The identity the Workbench local agent grant verified for this call, or
   * null when it is missing, expired or revoked. Null is a deny.
   */
  readonly identity: (call: InterceptedCall) => GrantedIdentity | null;
  /**
   * The resource the call acts on, as the connector derives it, for example
   * `fs:sandbox/notes/faq.md`. Null means the connector could not name it and
   * the request is invalid.
   */
  readonly target: (call: InterceptedCall) => string | null;
  /** What the agent asks to be allowed to do. Null is invalid, never a guess. */
  readonly scope: (call: InterceptedCall) => Scope | null;
};

export type AgentPolicyVerdict = {
  /** What the proxy already understands. */
  readonly decision: PolicyDecision;
  /** The full NOMO result, so a host can read the trace and the digests. */
  readonly result: PolicyCheckResult;
  /**
   * True when the answer came from the grant or from the engine rather than
   * from a rule file. Observe posture may forward a rule-file non-allow and
   * may never forward this: a trial mode that runs stopped agents is not a
   * trial. See docs/nomo/CONTRACT.md section 6.
   */
  readonly identityBound: boolean;
};

/** A hold with no stated seconds still waits; it never resolves into an allow. */
const DEFAULT_HOLD_SECONDS = 60;

function rationaleFor(result: PolicyCheckResult): string {
  return `${result.layer} ${result.ruleId}: ${result.reason}`;
}

/**
 * Class-policy rule ids are `void:rule[<index>]` (the package kept the old
 * name), and that index is the one the ledger already records for a class
 * decision. Agent-policy rule ids are names with no index in the class
 * policy, and built-in `nomo:*` outcomes name no rule, so those carry no
 * index: the decision omits `ruleIndex`, ledger attribution then binds the
 * policy digest without claiming a rule, and the named id travels in the
 * rationale. Writing -1 would make the ledger reader reject the record.
 */
function classRuleIndex(result: PolicyCheckResult): number | undefined {
  if (result.layer !== "class-policy") return undefined;
  const match = /^void:rule\[(\d+)\]$/.exec(result.ruleId);
  return match === null ? undefined : Number(match[1]);
}

function toDecision(result: PolicyCheckResult): PolicyDecision {
  const rationale = rationaleFor(result);
  const ruleIndex = classRuleIndex(result);
  if (result.decision === "allow")
    return {
      kind: "allow",
      ...(ruleIndex === undefined ? {} : { ruleIndex }),
      rationale,
    };
  if (result.decision === "deny")
    return {
      kind: "deny",
      // The deny shape requires an index; -1 is the proxy's existing "no rule"
      // marker (see the unmatched branch in interceptCall). Attribution drops it.
      ruleIndex: ruleIndex ?? -1,
      rationale,
    };
  const seconds = Math.min(
    HOLD_CEILING_SECONDS,
    Math.max(1, result.holdSeconds ?? DEFAULT_HOLD_SECONDS),
  );
  return {
    kind: "hold",
    ruleIndex: ruleIndex ?? -1,
    seconds,
    notify: ["cli"],
    rationale,
  };
}

function safe<T>(read: () => T, fallback: T): T {
  try {
    return read();
  } catch {
    return fallback;
  }
}

export function evaluateWithAgentPolicy(
  gate: AgentPolicyGate,
  policyCall: PolicyCall,
  classification: EvaluationResult,
  call: InterceptedCall,
): AgentPolicyVerdict {
  // A resolver that throws is a resolver that could not answer. Each one
  // falls to its closed value rather than out of the decision.
  const identity = safe(() => gate.identity(call), null);
  const target = safe(() => gate.target(call), null);
  const scope = safe(() => gate.scope(call), null);
  const result = checkPolicy(
    {
      contract: POLICY_CHECK_CONTRACT,
      requestId: safe(() => gate.requestId(), "nomo-request"),
      identity,
      tool: policyCall.tool,
      connector: policyCall.connector,
      args: call.args,
      // An unresolved target or scope is handed to the engine as the empty
      // value rather than a substituted one, so its own validator is what
      // rejects the request. The proxy does not get a second opinion on what
      // "invalid" means.
      target: target ?? "",
      scope: scope ?? ("" as Scope),
    },
    {
      agentPolicy: gate.agentPolicy,
      classPolicy: gate.classPolicy,
      // The proxy already classified this call, with probe facts merged. That
      // classification is the one the ledger records, so the agent policy
      // must judge the same one rather than recomputing it from no facts.
      classify: () => classification,
      blastRadius: policyCall.blastRadius,
    },
  );
  return {
    decision: toDecision(result),
    result,
    identityBound: result.layer === "grant" || result.layer === "engine",
  };
}
