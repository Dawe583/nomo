/**
 * Provider-native reasoning control.
 *
 * The contract is deliberately small: a session can ask for the provider
 * default, explicitly enable the source-backed adaptive control, or explicitly
 * disable reasoning where the provider documents a real off state. It is not a
 * boolean display toggle and it is not an effort/budget preset. Models whose
 * only control needs an exact token budget stay unsupported until that exact
 * control exists in the API.
 */

export type ThinkingEffort = "low" | "medium" | "high";
export function isEffort(value: unknown): value is ThinkingEffort {
  return value === "low" || value === "medium" || value === "high";
}

export const REASONING_MODES = [
  "provider-default",
  "enabled",
  "disabled",
] as const;
export type ReasoningMode = (typeof REASONING_MODES)[number];
export type ReasoningControl = {
  readonly mode: ReasoningMode;
};

export const DEFAULT_REASONING_CONTROL: ReasoningControl = Object.freeze({
  mode: "provider-default",
});

export type ReasoningControlCapability = {
  readonly status: "supported" | "unsupported" | "unknown";
  readonly reason: string;
};
export type ReasoningControlSupport = {
  readonly enabled: ReasoningControlCapability;
  readonly disabled: ReasoningControlCapability;
  readonly evidence: string;
};

export class ReasoningControlError extends Error {
  readonly code: "invalid_reasoning" | "reasoning_unsupported" | "reasoning_active";
  readonly support?: ReasoningControlSupport;

  constructor(
    code: "invalid_reasoning" | "reasoning_unsupported" | "reasoning_active",
    message: string,
    support?: ReasoningControlSupport,
  ) {
    super(message);
    this.name = "ReasoningControlError";
    this.code = code;
    this.support = support;
  }
}

function isReasoningMode(value: unknown): value is ReasoningMode {
  return (
    typeof value === "string" &&
    (REASONING_MODES as readonly string[]).includes(value)
  );
}

export function parseReasoningControl(value: unknown): ReasoningControl | undefined {
  if (value === undefined) return undefined;
  if (typeof value !== "object" || value === null || Array.isArray(value))
    throw new ReasoningControlError(
      "invalid_reasoning",
      "Reasoning control must be an object.",
    );
  const keys = Object.keys(value);
  const mode = "mode" in value ? value.mode : undefined;
  if (keys.length !== 1 || keys[0] !== "mode" || !isReasoningMode(mode)) {
    throw new ReasoningControlError(
      "invalid_reasoning",
      "Reasoning control must contain exactly mode: provider-default, enabled or disabled.",
    );
  }
  return { mode };
}

export function reasoningControlOrDefault(
  control: ReasoningControl | undefined,
): ReasoningControl {
  return control ?? DEFAULT_REASONING_CONTROL;
}

const ANTHROPIC_EVIDENCE =
  "Official Claude Messages API thinking matrix, https://platform.claude.com/docs/en/build-with-claude/thinking#configuring-thinking: adaptive is accepted where the matrix names adaptive thinking; disabled only where the matrix says thinking off. Extended-thinking-only models are not enabled here because NOMO has no exact budget_tokens control.";

type AnthropicThinkingRow = {
  readonly adaptive: boolean;
  readonly disabled: boolean;
  readonly note: string;
};

const ALWAYS_ADAPTIVE =
  "Adaptive thinking is already the model default; enabled also asks for the summarized thinking display so the wire can carry provider-native reasoning text.";
const NO_DISABLE = "The model rejects thinking type disabled.";
const DISABLED_DOCUMENTED = "The model documents thinking type disabled as a real off state at the default effort.";

const ANTHROPIC_THINKING_MATRIX: Readonly<Record<string, AnthropicThinkingRow>> = {
  "claude-opus-5-5": {
    adaptive: true,
    disabled: false,
    note: `${ALWAYS_ADAPTIVE} ${NO_DISABLE}`,
  },
  "claude-sonnet-5-5": {
    adaptive: true,
    disabled: false,
    note: `${ALWAYS_ADAPTIVE} type disabled is rejected; between_tools is not a full reasoning-off state.`,
  },
  "claude-haiku-5-5": {
    adaptive: true,
    disabled: true,
    note: `${ALWAYS_ADAPTIVE} ${DISABLED_DOCUMENTED}`,
  },
  "claude-fable-5-2": {
    adaptive: true,
    disabled: false,
    note: `${ALWAYS_ADAPTIVE} ${NO_DISABLE}`,
  },
  "claude-mythos-5-2": {
    adaptive: true,
    disabled: false,
    note: `${ALWAYS_ADAPTIVE} ${NO_DISABLE}`,
  },
  "claude-fable-5-1": {
    adaptive: true,
    disabled: false,
    note: `${ALWAYS_ADAPTIVE} ${NO_DISABLE}`,
  },
  "claude-mythos-5-1": {
    adaptive: true,
    disabled: false,
    note: `${ALWAYS_ADAPTIVE} ${NO_DISABLE}`,
  },
  "claude-fable-5": {
    adaptive: true,
    disabled: false,
    note: `${ALWAYS_ADAPTIVE} ${NO_DISABLE}`,
  },
  "claude-mythos-5": {
    adaptive: true,
    disabled: false,
    note: `${ALWAYS_ADAPTIVE} ${NO_DISABLE}`,
  },
  "claude-mythos-preview": {
    adaptive: true,
    disabled: false,
    note: `${ALWAYS_ADAPTIVE} ${NO_DISABLE}`,
  },
  "claude-opus-5": {
    adaptive: true,
    disabled: true,
    note: `${ALWAYS_ADAPTIVE} ${DISABLED_DOCUMENTED}`,
  },
  "claude-sonnet-5": {
    adaptive: true,
    disabled: true,
    note: `${ALWAYS_ADAPTIVE} ${DISABLED_DOCUMENTED}`,
  },
  "claude-opus-4-8": {
    adaptive: true,
    disabled: true,
    note: "Adaptive thinking is off by default and can be enabled; type disabled is documented as a real off state.",
  },
  "claude-opus-4-7": {
    adaptive: true,
    disabled: true,
    note: "Adaptive thinking is off by default and can be enabled; type disabled is documented as a real off state.",
  },
  "claude-opus-4-6": {
    adaptive: true,
    disabled: true,
    note: "Adaptive thinking is off by default and can be enabled; type disabled is documented as a real off state.",
  },
  "claude-sonnet-4-6": {
    adaptive: true,
    disabled: true,
    note: "Adaptive thinking is off by default and can be enabled; type disabled is documented as a real off state.",
  },
  // These models reject adaptive thinking. Their documented enabled control is
  // the legacy extended-thinking shape with an exact budget_tokens value, which
  // this minimal contract intentionally does not synthesize.
  "claude-opus-4-5": {
    adaptive: false,
    disabled: true,
    note: "Adaptive thinking is rejected; enabled is unsupported until an exact budget_tokens control exists. Type disabled is documented as a real off state.",
  },
  "claude-sonnet-4-5": {
    adaptive: false,
    disabled: true,
    note: "Adaptive thinking is rejected; enabled is unsupported until an exact budget_tokens control exists. Type disabled is documented as a real off state.",
  },
  "claude-haiku-4-5": {
    adaptive: false,
    disabled: true,
    note: "Adaptive thinking is rejected; enabled is unsupported until an exact budget_tokens control exists. Type disabled is documented as a real off state.",
  },
};

const ANTHROPIC_DATED_ALIAS: Readonly<Record<string, string>> = {
  "claude-haiku-4-5-20251001": "claude-haiku-4-5",
  "claude-opus-4-5-20251101": "claude-opus-4-5",
  "claude-sonnet-4-5-20250929": "claude-sonnet-4-5",
};

function anthropicThinkingRow(model: string): AnthropicThinkingRow | undefined {
  return (
    ANTHROPIC_THINKING_MATRIX[model] ??
    ANTHROPIC_THINKING_MATRIX[ANTHROPIC_DATED_ALIAS[model] ?? ""]
  );
}

function capability(
  supported: boolean,
  supportedReason: string,
  unsupportedReason: string,
): ReasoningControlCapability {
  return supported
    ? { status: "supported", reason: supportedReason }
    : { status: "unsupported", reason: unsupportedReason };
}

const UNKNOWN_REASONING_SUPPORT: ReasoningControlSupport = {
  enabled: {
    status: "unknown",
    reason: "No source-backed reasoning control is known for this provider transport and model.",
  },
  disabled: {
    status: "unknown",
    reason: "No source-backed reasoning-off state is known for this provider transport and model.",
  },
  evidence: "NOMO reasoning-control registry: no exact provider documentation row.",
};

export function reasoningControlSupport(
  transport: string | undefined,
  model: string,
): ReasoningControlSupport {
  if (transport !== "anthropic-messages") return UNKNOWN_REASONING_SUPPORT;
  const row = anthropicThinkingRow(model);
  if (!row) return UNKNOWN_REASONING_SUPPORT;
  return {
    enabled: capability(
      row.adaptive,
      "Adaptive thinking is documented for this model; enabling also requests summarized thinking display.",
      row.adaptive
        ? "Adaptive thinking is documented."
        : "This model rejects adaptive thinking, and NOMO does not synthesize the deprecated budget_tokens control.",
    ),
    disabled: capability(
      row.disabled,
      "Thinking type disabled is documented as a real off state for this model.",
      row.disabled
        ? "Thinking type disabled is documented."
        : "This model rejects thinking type disabled, or documents only between-tools behavior rather than a full off state.",
    ),
    evidence: `${ANTHROPIC_EVIDENCE} ${row.note}`,
  };
}

export function assertReasoningControlSupported(
  transport: string | undefined,
  model: string,
  control: ReasoningControl,
): void {
  if (control.mode === "provider-default") return;
  const support = reasoningControlSupport(transport, model);
  const selected = support[control.mode];
  if (selected.status === "supported") return;
  throw new ReasoningControlError(
    "reasoning_unsupported",
    selected.status === "unknown"
      ? `Reasoning control is unknown for ${model} on ${transport ?? "this provider"}; provider-default is the only safe state.`
      : `Reasoning control '${control.mode}' is unsupported for ${model}: ${selected.reason}`,
    support,
  );
}

/** The exact Messages API fields for a validated Anthropic reasoning control. */
export function anthropicReasoningRequest(
  model: string,
  control: ReasoningControl | undefined,
): Record<string, unknown> {
  const resolved = reasoningControlOrDefault(control);
  assertReasoningControlSupported("anthropic-messages", model, resolved);
  if (resolved.mode === "provider-default") return {};
  if (resolved.mode === "enabled") {
    return {
      thinking: { type: "adaptive", display: "summarized" },
    };
  }
  return {
    thinking: { type: "disabled" },
  };
}

/** A transport with no source-backed control must fail closed, never ignore. */
export function assertNoReasoningControl(
  transport: string,
  control: ReasoningControl | undefined,
): void {
  const resolved = reasoningControlOrDefault(control);
  if (resolved.mode === "provider-default") return;
  throw new ReasoningControlError(
    "reasoning_unsupported",
    `Reasoning control is not implemented for ${transport}; the request was not sent.`,
  );
}
