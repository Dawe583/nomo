import type { EvaluationResult } from "../../../registry/src/index.ts";
import {
  UNCLASSIFIED_CLASS,
  type PolicyCall,
  type PolicyDecision,
} from "../../../policy/src/index.ts";
import {
  holdErrorMessage,
  type HeldCall,
  type HoldResolution,
} from "../../../policy/src/index.ts";

import type { JsonRpcError, JsonRpcResult } from "../rpc.ts";
import type { ProbeProvider, ProbeProviderResult } from "../blast.ts";
import { buildAttribution, type LedgerAttribution } from "../../../ledger/src/attribution.ts";
import { legacyArgsDigest } from "./legacy-binding.ts";

export type { JsonRpcError, JsonRpcResult } from "../rpc.ts";

export type InterceptedCall = {
  readonly tool: string;
  readonly args: Readonly<Record<string, unknown>>;
  readonly connector: string;
  readonly workspace?: string;
};

export class LegacyCaptureRefusalError extends Error {
  readonly rationale: string;

  constructor(rationale: string) {
    if (rationale.trim() === "") throw new Error("legacy capture refusal rationale is required");
    super(rationale);
    this.name = "LegacyCaptureRefusalError";
    this.rationale = rationale;
  }
}

export type CallVerdict =
  | { readonly kind: "allow" }
  | { readonly kind: "deny"; readonly error: JsonRpcError }
  | {
      readonly kind: "hold";
      readonly promise: Promise<JsonRpcResult | JsonRpcError>;
    };

export type LedgerEntryInput = {
  readonly at: string;
  readonly tool: string;
  readonly klass: string;
  readonly decision: string;
  readonly argsDigest: string;
  /**
   * Why this record exists, bound into the entry hash and its signature.
   * Absent only when no policy was consulted, which is a different claim
   * from an attribution that names a policy and no rule.
   */
  readonly attribution?: LedgerAttribution;
  /**
   * How long the operator took to answer a hold, on a record that records an
   * answer. Absent on a call that was never held, and absent when the hold
   * expired or was cancelled: a timeout is the window elapsing, not a decision.
   */
  readonly approvalMs?: number;
};

export type HoldContext = {
  /**
   * The digest of the policy content that produced this hold. A host that
   * parks the call on a durable queue carries it onto the held call so the
   * approval record binds the policy a human approved under.
   */
  readonly policyDigest?: string;
  /**
   * The canonical digest of the exact call arguments. It is computed once at
   * intercept time and carried onto the held call, so the approval record
   * binds the operation a human approved, not just the tool name.
   */
  readonly argsDigest: string;
};

export type InterceptDeps = {
  /**
   * The caller owns declared facts. When it merges this probe map, declared
   * facts stay authoritative because they are the operator safety contract.
   */
  readonly classify: (
    probeFacts: Readonly<Record<string, string>>,
  ) => EvaluationResult;
  readonly policy: (
    call: PolicyCall,
    /**
     * The classification this call was decided and recorded under, probe
     * facts merged. A hook that layers the agent policy on top judges this
     * same classification instead of recomputing it from no facts.
     */
    classification?: EvaluationResult,
  ) => PolicyDecision;
  readonly hold: (
    seconds: number,
    signal?: AbortSignal,
    context?: HoldContext,
  ) => Promise<HoldResolution>;
  /**
   * Aborts the hold when the caller cancels before dispatch. A hold that
   * cannot observe cancellation would park until its timer expires.
   */
  readonly signal?: AbortSignal;
  readonly ledger: (entry: LedgerEntryInput) => void | Promise<void>;
  /**
   * The digest of the policy content this call was decided under. A dep that
   * omits it records no attribution rather than an empty one, so a record
   * never claims a policy nobody can name.
   *
   * The shipped proxy loads its policy once at startup and pins it for the
   * process lifetime, so this digest cannot change while a hold is pending and
   * the recheck's digest comparison cannot observe an external edit. A restart
   * drops the hold queue, which is what keeps the pinned policy honest. Hosts
   * whose policy source is live (the Workbench file profiles) supply a fresh
   * digest at recheck time.
   */
  readonly policyDigest?: () => string;
  readonly probe?: ProbeProvider;
  readonly now?: () => Date;
  /**
   * WP-R02 capture gate: a durable snapshot of the call envelope that must
   * complete before the proxy forwards upstream. Rejection blocks dispatch;
   * the upstream is never called. Absent means no binding for this host.
   */
  readonly capture?: (
    call: InterceptedCall,
    argsDigest: string,
  ) => Promise<unknown>;
};

const ERROR_CODE = -32003;

export async function interceptCall(
  call: InterceptedCall,
  deps: InterceptDeps,
): Promise<CallVerdict> {
  const now = deps.now ?? (() => new Date());
  try {
    const digest = await legacyArgsDigest(call.args);
    const baseClassification = deps.classify({});
    const probeResult = await runProbe(
      deps,
      call,
      buildPolicyCall(call, baseClassification, undefined),
    );
    const probeFacts =
      probeResult !== undefined &&
      !("error" in probeResult) &&
      probeResult.facts !== undefined
        ? probeResult.facts
        : {};
    const classification =
      Object.keys(probeFacts).length === 0
        ? baseClassification
        : deps.classify(probeFacts);
    const policyCall = buildPolicyCall(
      call,
      classification,
      chooseBlastRadius(probeResult),
    );
    const decision = deps.policy(policyCall, classification);
    const attribution = decisionAttribution(deps, decision);
    // The decision record lands before the verdict, so a crash after the
    // decision still leaves the ledger saying what was about to happen.
    await writeLedger(
      deps,
      now,
      call.tool,
      policyCall.klass,
      decision.kind,
      digest,
      attribution,
    );

    if (decision.kind === "allow") {
      const captured = await runCaptureGate(
        deps,
        now,
        call,
        policyCall,
        digest,
        "allow",
        attribution,
      );
      if (!captured.ok) {
        return {
          kind: "deny",
          error: denyError(
            call,
            policyCall,
            -1,
            `${captured.rationale}; upstream was not called`,
          ),
        };
      }
      await writeLedger(
        deps,
        now,
        call.tool,
        policyCall.klass,
        "allow:resolved",
        digest,
        attribution,
      );
      return { kind: "allow" };
    }

    if (decision.kind === "deny" || decision.kind === "unmatched") {
      const error =
        decision.kind === "deny"
          ? denyError(call, policyCall, decision.ruleIndex, decision.rationale)
          : denyError(
              call,
              policyCall,
              -1,
              `policy returned ${decision.decision}`,
            );
      await writeLedger(
        deps,
        now,
        call.tool,
        policyCall.klass,
        `${decision.kind}:resolved`,
        digest,
        attribution,
      );
      return { kind: "deny", error };
    }

    const heldCall = toHeldCall(call, policyCall, decision);
    const holdContext: HoldContext = {
      argsDigest: digest,
      ...(attribution?.policyDigest === undefined
        ? {}
        : { policyDigest: attribution.policyDigest }),
    };
    const promise = deps.hold(decision.seconds, deps.signal, holdContext).then(async (resolution) => {
      if (
        resolution.outcome.kind === "released" &&
        resolution.outcome.release.kind === "approved"
      ) {
        const refusal = await refuseDispatchAfterApproval(
          deps,
          now,
          call,
          policyCall,
          resolution.call,
          attribution,
          classification,
        );
        if (refusal !== undefined) {
          await writeLedger(
            deps,
            now,
            call.tool,
            policyCall.klass,
            refusal.decision,
            digest,
            attribution,
          );
          return refusal.error;
        }
        const captured = await runCaptureGate(
          deps,
          now,
          call,
          policyCall,
          digest,
          "hold",
          attribution,
        );
        if (!captured.ok) {
          return holdError(
            resolution.call,
            {
              kind: "released",
              release: {
                kind: "denied",
                by: `${captured.rationale}; upstream was not called`,
              },
            },
            "hold",
          );
        }
        await writeLedger(
          deps,
          now,
          call.tool,
          policyCall.klass,
          "hold:approved",
          digest,
          attribution,
          answerLatency(resolution.call, now),
        );
        return {
          jsonrpc: "2.0",
          id: 0,
          result: { approved: true },
        } satisfies JsonRpcResult;
      }
      const result = resolution.outcome.kind === "expired"
        ? "expired"
        : resolution.outcome.kind === "cancelled"
          ? "cancelled"
          : "denied";
      await writeLedger(
        deps,
        now,
        call.tool,
        policyCall.klass,
        `hold:${result}`,
        digest,
        attribution,
        // A timeout is the window elapsing, not an operator answering. Writing
        // the window here would put a fabricated decision time on the board.
        result === "denied" ? answerLatency(resolution.call, now) : undefined,
      );
      return holdError(resolution.call, resolution.outcome, "hold");
    });
    void heldCall;
    return { kind: "hold", promise };
  } catch {
    const policyCall = {
      tool: call.tool,
      connector: call.connector,
      workspace: call.workspace,
      klass: UNCLASSIFIED_CLASS,
      blastRadius: undefined,
    };
    return {
      kind: "deny",
      error: denyError(
        call,
        policyCall,
        -1,
        "internal dependency failure; operator review required",
      ),
    };
  }
}

function buildPolicyCall(
  call: InterceptedCall,
  classification: EvaluationResult,
  blastRadius: number | undefined,
): PolicyCall {
  const classified = classification.outcome === "classified";
  return {
    tool: call.tool,
    connector: call.connector,
    workspace: call.workspace,
    klass: classified ? classification.tone : UNCLASSIFIED_CLASS,
    blastRadius,
    ...(classified ? {} : { unclassified: true as const }),
  };
}

async function runProbe(
  deps: InterceptDeps,
  call: InterceptedCall,
  policyCall: PolicyCall,
): Promise<ProbeProviderResult | undefined> {
  if (deps.probe === undefined) return undefined;
  try {
    return await deps.probe({ ...policyCall, args: call.args });
  } catch (error) {
    return { error: error instanceof Error ? error.message : String(error) };
  }
}

function chooseBlastRadius(
  probeResult: ProbeProviderResult | undefined,
): number | undefined {
  if (
    probeResult !== undefined &&
    !("error" in probeResult) &&
    typeof probeResult.radius === "number" &&
    Number.isSafeInteger(probeResult.radius) &&
    probeResult.radius >= 0
  ) {
    return probeResult.radius;
  }
  // Caller-supplied counts are claims, never measurements that authorize writes.
  return undefined;
}

/**
 * Runs the WP-R02 capture gate. Returns success or the failure rationale when
 * dispatch must be blocked. Never throws: a throwing capture dependency
 * resolves to a blocked dispatch, and the caller answers deny locally without
 * contacting the upstream.
 */
type CaptureGateResult =
  | { readonly ok: true }
  | { readonly ok: false; readonly rationale: string };

async function runCaptureGate(
  deps: InterceptDeps,
  now: () => Date,
  call: InterceptedCall,
  policyCall: PolicyCall,
  argsDigest: string,
  decision: string,
  attribution: LedgerAttribution | undefined,
): Promise<CaptureGateResult> {
  if (deps.capture === undefined) return { ok: true };
  try {
    await deps.capture(call, argsDigest);
    return { ok: true };
  } catch (error) {
    await writeLedger(
      deps,
      now,
      call.tool,
      policyCall.klass,
      `${decision}:capture-failed`,
      argsDigest,
      attribution,
    );
    return { ok: false, rationale: captureFailureRationale(error) };
  }
}

function captureFailureRationale(error: unknown): string {
  if (error instanceof LegacyCaptureRefusalError) return error.rationale;
  return "snapshot capture failed";
}

type DispatchRefusal = {
  readonly decision: string;
  readonly error: JsonRpcError;
};

/**
 * The contract's second half: after an approved hold resolves, and before the
 * capture gate or any upstream dispatch, the current policy decides the same
 * PolicyCall again. A decision kind that changed, a policy digest that changed,
 * a signal aborted after approval (revocation or stop) and an expired hold all
 * refuse dispatch. The refusal is a ledger decision of its own, so the record
 * says why an approved call did not happen instead of looking like a denial.
 */
async function refuseDispatchAfterApproval(
  deps: InterceptDeps,
  now: () => Date,
  call: InterceptedCall,
  policyCall: PolicyCall,
  held: HeldCall,
  attribution: LedgerAttribution | undefined,
  classification: EvaluationResult,
): Promise<DispatchRefusal | undefined> {
  const refuse = (decision: string, code: string, reason: string): DispatchRefusal => ({
    decision,
    error: dispatchRefusalError(call, policyCall, code, reason),
  });
  if (deps.signal?.aborted === true)
    return refuse("hold:revoked", "revoked", "the approval was revoked before dispatch");
  if (now().getTime() > held.expiresAt)
    return refuse(
      "hold:expired-before-dispatch",
      "expired",
      "the approved hold expired before dispatch",
    );
  // The operation digest the approval bound. A legacy record carries none and
  // is read as unknown rather than compared against a fabricated value.
  if (held.argsDigest !== undefined) {
    let currentArgs: string;
    try {
      currentArgs = await legacyArgsDigest(call.args);
    } catch {
      return refuse(
        "hold:args-unreadable",
        "args-unreadable",
        "the call arguments could not be re-read before dispatch",
      );
    }
    if (currentArgs !== held.argsDigest)
      return refuse(
        "hold:args-changed",
        "args-changed",
        `the call arguments changed after approval (${held.argsDigest} -> ${currentArgs})`,
      );
  }
  // The digest the approval bound. A legacy record carries none and is read
  // as unknown rather than compared against a fabricated value.
  const bound = held.policyDigest ?? attribution?.policyDigest;
  const current = deps.policyDigest?.();
  if (bound !== undefined && current === undefined)
    return refuse(
      "hold:policy-unavailable",
      "policy-unavailable",
      "the policy digest could not be re-read before dispatch",
    );
  if (bound !== undefined && current !== undefined && bound !== current)
    return refuse(
      "hold:policy-changed",
      "policy-changed",
      `the policy changed after approval (${bound} -> ${current})`,
    );
  let rechecked: PolicyDecision;
  try {
    rechecked = deps.policy(policyCall, classification);
  } catch {
    return refuse(
      "hold:policy-unavailable",
      "policy-unavailable",
      "the policy could not be re-evaluated before dispatch",
    );
  }
  if (rechecked.kind !== "hold")
    return refuse(
      "hold:policy-changed",
      "policy-changed",
      `the policy decision changed from hold to ${rechecked.kind} after approval`,
    );
  return undefined;
}

function dispatchRefusalError(
  call: InterceptedCall,
  policyCall: PolicyCall,
  code: string,
  reason: string,
): JsonRpcError {
  return {
    jsonrpc: "2.0",
    error: {
      code: ERROR_CODE,
      message:
        `The call to ${call.tool} (${policyCall.klass}, blast radius ${policyCall.blastRadius ?? "unknown"}) was denied after approval. ` +
        `${reason}. Do not retry the same call; NOMO rejected it.`,
      data: {
        tool: call.tool,
        class: policyCall.klass,
        blastRadius: policyCall.blastRadius,
        result: "denied",
        recheck: code,
        retry: "do-not-retry",
      },
    },
  };
}

async function writeLedger(
  deps: InterceptDeps,
  now: () => Date,
  tool: string,
  klass: string,
  decision: string,
  argsDigest: string,
  attribution: LedgerAttribution | undefined,
  /** How long the operator took to answer a hold. Absent on a call that was
   * never held, so the harness can tell "no hold" from "held and answered". */
  approvalMs?: number,
): Promise<void> {
  await deps.ledger({
    at: now().toISOString(),
    tool,
    klass,
    decision,
    argsDigest,
    ...(approvalMs === undefined ? {} : { approvalMs }),
    // Spread rather than a bare undefined: canonicalJson refuses undefined,
    // and a record that names no policy must simply not carry the field.
    ...(attribution === undefined ? {} : { attribution }),
  });
}

/**
 * The reason bound to this record. One read of the decision and one digest of
 * the policy, computed once per call and written on every record the call
 * produces, so the first record and the resolved one cannot disagree about
 * which policy and rule produced them.
 */
function decisionAttribution(
  deps: InterceptDeps,
  decision: PolicyDecision,
): LedgerAttribution | undefined {
  const digest = deps.policyDigest?.();
  if (digest === undefined) return undefined;
  // An unmatched call names no rule and that is not a rule zero: the policy
  // file it was decided under is still worth binding.
  if (!("ruleIndex" in decision)) return buildAttribution(digest, {});
  // -1 marks a decision no numbered rule produced (unmatched, or a named
  // agent-policy rule). The ledger reader rejects a negative rule index, so
  // the record binds the policy digest and claims no rule.
  if (decision.ruleIndex !== undefined && decision.ruleIndex < 0)
    return buildAttribution(digest, {});
  return buildAttribution(digest, decision);
}

function denyError(
  call: InterceptedCall,
  policyCall: PolicyCall,
  ruleIndex: number,
  rationale: string | undefined,
): JsonRpcError {
  return {
    jsonrpc: "2.0",
    error: {
      code: ERROR_CODE,
      message:
        `The call to ${call.tool} (${policyCall.klass}, blast radius ${policyCall.blastRadius ?? "unknown"}) was denied. ` +
        (ruleIndex < 0
          ? `No numbered rule denied it${rationale === undefined ? "." : `: ${rationale}.`} `
          : `Rule ${ruleIndex} denied it${rationale === undefined ? "." : `: ${rationale}.`} `) +
        "Do not retry the same call; NOMO rejected it.",
      data: {
        tool: call.tool,
        class: policyCall.klass,
        blastRadius: policyCall.blastRadius,
        rule: ruleIndex,
        rationale,
        retry: "do-not-retry",
      },
    },
  };
}

function toHeldCall(
  call: InterceptedCall,
  policyCall: PolicyCall,
  decision: Extract<PolicyDecision, { readonly kind: "hold" }>,
): HeldCall {
  const heldAt = Date.now();
  return {
    id: "pending",
    tool: call.tool,
    klass: policyCall.klass,
    blastRadius: policyCall.blastRadius,
    ruleIndex: decision.ruleIndex,
    rationale: decision.rationale,
    args: call.args,
    heldAt,
    expiresAt: heldAt + decision.seconds * 1000,
    notify: decision.notify,
  };
}

/**
 * The operator's latency, read from the same clock the record's `at` uses.
 *
 * A hold with no finite start, or a clock that moved backwards, reports no
 * latency rather than a number nobody observed.
 */
function answerLatency(call: HeldCall, now: () => Date): number | undefined {
  const ms = now().getTime() - call.heldAt;
  return Number.isFinite(ms) && ms >= 0 ? ms : undefined;
}

function holdError(
  call: HeldCall,
  outcome: HoldResolution["outcome"],
  decision: "hold" | "deny" | "allow",
): JsonRpcError {
  const body = holdErrorMessage(call, outcome, decision);
  return {
    jsonrpc: "2.0",
    error: {
      code: outcome.kind === "cancelled" ? body.code : ERROR_CODE,
      message: body.message.includes("Do not retry")
        ? body.message
        : `${body.message} Do not retry the same call; NOMO rejected it.`,
      data: body.data,
    },
  };
}
