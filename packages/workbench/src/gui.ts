import { createHash } from "node:crypto";
import type { WorkspaceState } from "./workspace.ts";
import type { McpTool } from "./mcp.ts";
import { defaultHarnessSettings, type HarnessSettings } from "./harness-settings.ts";
import {
  parseReasoningControl,
  REASONING_MODES,
  type ReasoningControl,
} from "./provider-adapters/reasoning-control.ts";

export function page<T>(
  source: readonly T[],
  query: URLSearchParams,
  scope = "workspace",
) {
  const filter = [...query.entries()]
    .filter(([key]) => !["cursor", "limit"].includes(key))
    .sort()
    .toString();
  const signature = createHash("sha256")
    .update(filter)
    .digest("hex")
    .slice(0, 16);
  const identity = (row: T) => {
    const item = row as Record<string, unknown>;
    return String(item.id ?? item.holdId ?? item.seq ?? JSON.stringify(row));
  };
  let offset = 0;
  if (query.get("cursor")) {
    const cursor = JSON.parse(
      Buffer.from(query.get("cursor")!, "base64url").toString(),
    );
    if (cursor.filter !== signature || typeof cursor.last !== "string")
      throw new Error("Invalid cursor for this filter.");
    offset = source.findIndex((row) => identity(row) === cursor.last) + 1;
    if (!offset)
      throw new Error(
        "Cursor anchor is no longer available. Refresh the list.",
      );
  }
  const limit = Math.min(100, Math.max(1, Number(query.get("limit")) || 50));
  const items = source.slice(offset, offset + limit),
    hasMore = offset + limit < source.length;
  return {
    items,
    nextCursor: hasMore
      ? Buffer.from(
          JSON.stringify({ last: identity(items.at(-1)!), filter: signature }),
        ).toString("base64url")
      : null,
    hasMore,
    total: source.length,
    asOf: new Date().toISOString(),
    scope,
  };
}
export function sessionPatch(body: Record<string, unknown>) {
  const patch: {
    title?: string;
    pinned?: boolean;
    archived?: boolean;
    project?: string;
    tags?: string[];
    reasoning?: ReasoningControl;
  } = {};
  for (const key of ["title", "project"] as const)
    if (key in body) {
      if (
        typeof body[key] !== "string" ||
        body[key].length > 160 ||
        !body[key].trim()
      )
        throw new Error(`Invalid ${key}.`);
      patch[key] = body[key].trim();
    }
  for (const key of ["pinned", "archived"] as const)
    if (key in body) {
      if (typeof body[key] !== "boolean") throw new Error(`Invalid ${key}.`);
      patch[key] = body[key];
    }
  if ("tags" in body) {
    if (
      !Array.isArray(body.tags) ||
      body.tags.length > 20 ||
      !body.tags.every((tag) => typeof tag === "string" && tag.length <= 40)
    )
      throw new Error("Invalid tags.");
    patch.tags = body.tags as string[];
  }
  if ("reasoning" in body) {
    const reasoning = parseReasoningControl(body.reasoning);
    if (!reasoning) throw new Error("Invalid reasoning.");
    patch.reasoning = reasoning;
  }
  return patch;
}
export function preferencePatch(body: Record<string, unknown>) {
  if (
    "permissionMode" in body ||
    (typeof body.preferences === "object" &&
      body.preferences !== null &&
      "permissionMode" in body.preferences)
  )
    throw new Error("Permission mode is server-controlled.");
  const result: Record<string, string> = {};
  const enums: Record<string, string[]> = {
    defaultAgent: ["cloud", "prime-agent"],
    defaultAgentPreset: ["default", "planner", "reviewer", "implementer"],
    locale: ["cs", "en"],
    appearance: ["system", "light", "dark"],
    sendBehavior: ["enter", "mod-enter"],
  };
  for (const key of [
    "defaultAgent",
    "defaultAgentPreset",
    "defaultProvider",
    "defaultModel",
    "locale",
    "appearance",
    "sendBehavior",
  ])
    if (key in body) {
      const value = body[key];
      if (
        typeof value !== "string" ||
        !value.length ||
        value.length > 200 ||
        (enums[key] && !enums[key].includes(value))
      )
        throw new Error(`Invalid ${key}.`);
      result[key] = value;
    }
  return result;
}
export function documentView(
  state: WorkspaceState,
  path: string,
  sessionId: string,
) {
  const content = Object.hasOwn(state.files, path) ? state.files[path]! : null;
  const last = [...state.operations].reverse().find((op) => op.path === path);
  return {
    path,
    content,
    revision: last?.id ?? null,
    bytes: content === null ? 0 : Buffer.byteLength(content),
    updatedAt: last?.at ?? null,
    sessionId,
  };
}
export function filterRows<T>(rows: readonly T[], query: URLSearchParams): T[] {
  const q = (query.get("q") ?? "").toLowerCase();
  const result = rows.filter((row) => {
    const r = row as Record<string, unknown>;
    return (
      (!q || JSON.stringify(row).toLowerCase().includes(q)) &&
      [
        "status",
        "state",
        "model",
        "workspace",
        "sessionId",
        "tool",
        "klass",
        "decision",
      ].every((key) => !query.get(key) || r[key] === query.get(key)) &&
      (!query.get("outcome") ||
        String(r.decision ?? "").replace(/^execute:/, "") ===
          query.get("outcome")) &&
      (!query.get("from") ||
        String(r.at ?? r.createdAt ?? "") >= query.get("from")!) &&
      (!query.get("to") ||
        String(r.at ?? r.createdAt ?? "") <= query.get("to")!)
    );
  });
  const sort = query.get("sort"),
    direction = query.get("order") === "asc" ? 1 : -1;
  if (sort && /^[A-Za-z][A-Za-z0-9]*$/.test(sort))
    result.sort((a, b) => {
      const x = (a as Record<string, unknown>)[sort],
        y = (b as Record<string, unknown>)[sort];
      return (
        direction *
        (typeof x === "number" && typeof y === "number"
          ? x - y
          : String(x ?? "").localeCompare(String(y ?? "")))
      );
    });
  return result;
}
export type PermissionMode = "plan" | "read-only" | "normal";


/** The two permission defaults are deliberately different and both are
 * explicit, because an embedder must never have to guess which one it got.
 *
 * `DEFAULT_LOCAL_PERMISSION_MODE` applies to a local operator surface (CLI,
 * TUI, the embedded Workbench) that is already gated by host user
 * authentication: the operator starts it deliberately, so an absent variable
 * means "not restricted".
 *
 * `DEFAULT_HTTP_PERMISSION_MODE` applies to the remote-facing control-plane
 * API, where an absent variable means "locked" and a human has to open it
 * explicitly.
 */
export const DEFAULT_LOCAL_PERMISSION_MODE: PermissionMode = "normal";
export const DEFAULT_HTTP_PERMISSION_MODE: PermissionMode = "read-only";

/** The only permission source accepted by the local server. Missing or
 * malformed configuration is intentionally read-only, never normal. */
export function serverPermissionMode(value: unknown): PermissionMode {
  return value === "plan" || value === "read-only" || value === "normal"
    ? value
    : "read-only";
}

/**
 * A refused mutation in a restricted server mode. A named class rather than a
 * bare Error so the HTTP edge can answer one stable shape
 * (`403 {error:"permission_mode_blocks_mutation"}`) without string matching,
 * while every existing caller that only checks `instanceof Error` keeps the
 * same message and behaviour.
 */
export class PermissionModeBlockedError extends Error {
  readonly code = "permission_mode_blocks_mutation";
  readonly mode: PermissionMode;
  readonly action: string;
  constructor(mode: PermissionMode, action: string) {
    super(`Server permission mode ${mode} forbids ${action}.`);
    this.name = "PermissionModeBlockedError";
    this.mode = mode;
    this.action = action;
  }
}

/** The advertised limits are the ones the run path will actually enforce.
 * An operator who lowers `maxQueuedRuns`, raises `maxConcurrentRuns` or raises
 * `maxRequestBytes` is configuring this host, so a client that reads defaults
 * here would size its requests against a ceiling the server no longer holds.
 * The settings parameter is optional so a caller that genuinely has no
 * workbench in hand (the view helpers, a test) still resolves to the
 * documented defaults rather than to `undefined` at a limit. */
export const capabilities = (
  mode: "local" | "cloud",
  permissionMode: PermissionMode = "read-only",
  settings: HarnessSettings = defaultHarnessSettings(),
  hooksSupported: boolean = mode === "local",
) => ({
  mode,
  permissionMode,
  permissionModeAuthority: "server",
  maxActiveRuns: settings.maxConcurrentRuns,
  ...(mode === "local" ? { maxQueuedRuns: settings.maxQueuedRuns } : {}),
  backgroundQueue: mode === "local",
  projects: mode === "local",
  customAgents: mode === "local",
  // Hooks fire on the live dispatch path on a local workbench (`index.ts`
  // `fireHooks` at the three run boundaries), but only for a command on the
  // operator allowlist. A hardcoded `true` advertised an executable capability
  // a workspace with an empty allowlist does not have, so the caller supplies
  // the allowlist-derived value. The default keeps the pure helper's local
  // contract for callers with no workbench in hand.
  hooks: hooksSupported,
  contextCompaction: mode === "local",
  recoveryJobs: true,
  reasoningControl: {
    api: mode === "local",
    modes: mode === "local" ? [...REASONING_MODES] : [],
    effort: false,
    budgetTokens: false,
    modelDependent: true,
  },
  limitations: [
    ...(mode === "local"
      ? hooksSupported
        ? []
        : [
            "Hooks are executable only for commands on the operator allowlist; this workspace allowlist is empty.",
          ]
      : ["Hooks are not executable on this host."]),
    "Project roots are descriptive metadata, not filesystem authority.",
  ],
  streaming: true,
  documentEditing: permissionMode === "normal",
  textAttachments: true,
  binaryAttachments: false,
  maxPromptCharacters: settings.maxPromptCharacters,
  maxRequestBytes: settings.maxRequestBytes,
  historicalEvents: "retained-only",
});
export type ProviderStatus =
  "ready" | "setup-required" | "rate-limited" | "unavailable";
export type ViewName =
  | "chat"
  | "sessions"
  | "runs"
  | "documents"
  | "approvals"
  | "ledger"
  | "tools"
  | "models";
export type RunState =
  | "idle"
  | "running"
  | "awaiting-approval"
  | "stopping"
  | "stopped"
  | "failed"
  | "unknown"
  | "paused";
// A run status is a workspace-wide primitive, so the mapping from the older
// string status to the discriminated RunState lives in one place. Unknown must
// never fall through to a completed-looking state: an unconfirmed outcome asks
// for reconciliation instead.
export function deriveRunState(
  status: string,
  events: readonly { text?: string; type?: string }[],
): RunState {
  if (status === "running")
    return events.some((e) =>
      (e.text ?? "").includes("waiting for your approval"),
    )
      ? "awaiting-approval"
      : "running";
  if (status === "cancelled") return "stopped";
  if (status === "stopping") return "stopping";
  if (status === "paused" || status === "queued") return "paused";
  if (status === "failed") return "failed";
  if (status === "unknown") return "unknown";
  return "idle";
}
export function activity(
  views: readonly {
    id: string;
    model: string;
    status: string;
    state?: RunState;
    provider?: string;
    runId?: string;
    createdAt?: string;
    events: readonly {
      seq: number;
      at: string;
      kind: string;
      runId?: string;
      type?: string;
      text?: string;
      payload?: Record<string, unknown>;
    }[];
  }[],
) {
  const runs = views.flatMap((s) => {
    const ids = [...new Set(s.events.map((e) => e.runId ?? `${s.id}:legacy`))];
    return ids.map((id) => {
      const events = s.events.filter(
        (e) => (e.runId ?? `${s.id}:legacy`) === id,
      );
      const first = events[0],
        last = events.at(-1);
      const status =
        id === s.runId || !s.runId
          ? s.status
          : String(
              [...events].reverse().find((e) => e.type === "run.status")
                ?.payload?.status ??
                (events.some((e) => e.kind === "error") ? "failed" : "unknown"),
            );
      const progressCandidate = [...events]
        .reverse()
        .find((e) => typeof e.payload?.progress === "number")
        ?.payload?.progress;
      const progress =
        typeof progressCandidate === "number" &&
        progressCandidate >= 0 &&
        progressCandidate <= 1
          ? progressCandidate
          : null;
      const state = (id === s.runId ? s.state : undefined) ?? deriveRunState(status, events);
      return {
        id,
        runId: id,
        sessionId: s.id,
        model: s.model,
        provider: s.provider,
        status,
        createdAt: first?.at ?? s.createdAt,
        updatedAt: last?.at,
        durationMs:
          first && last ? Date.parse(last.at) - Date.parse(first.at) : null,
        steps: events.filter((e) => e.type === "tool.started").length,
        legacy: id.endsWith(":legacy"),
        state,
        progress,
        reconcileRequired: status === "unknown",
      };
    });
  });
  const usage = views.flatMap((s) =>
    s.events
      .filter((e) => e.kind === "usage")
      .map((e) => ({
        id: `${s.id}:${e.seq}`,
        sessionId: s.id,
        runId: e.runId,
        at: e.at,
        model: s.model,
        provider: s.provider,
        inputTokens:
          e.payload?.prompt_tokens ?? e.payload?.input_tokens ?? null,
        outputTokens:
          e.payload?.completion_tokens ?? e.payload?.output_tokens ?? null,
        totalTokens: e.payload?.total_tokens ?? null,
        cost: e.payload?.cost ?? null,
        // Read the source the caller recorded rather than inferring it from the
        // presence of a payload. Both the turn path and the harness reviewer
        // write one, and an operator asking "what did this cost me" needs the
        // autonomous calls separable from the conversation.
        source:
          typeof e.payload?.source === "string"
            ? e.payload.source
            : e.payload
              ? "provider"
              : "legacy-unavailable",
      })),
  );
  return {
    runs,
    usage,
    overview: {
      sessions: views.length,
      running: views.filter((s) => s.status === "running").length,
      failed: views.filter((s) => s.status === "failed").length,
      runs: runs.length,
      usageRecords: usage.length,
      totalTokens: usage.some((u) => typeof u.totalTokens === "number")
        ? usage.reduce(
            (sum, u) =>
              sum + (typeof u.totalTokens === "number" ? u.totalTokens : 0),
            0,
          )
        : null,
      cost: usage.some((u) => typeof u.cost === "number")
        ? usage.reduce(
            (sum, u) => sum + (typeof u.cost === "number" ? u.cost : 0),
            0,
          )
        : null,
      scope: "retained-history",
      asOf: new Date().toISOString(),
    },
  };
}
export function providerFailure(error: {
  status: number;
  code?: string;
  retryAfter?: number;
  message: string;
}) {
  const messages: Record<number, string> = {
    401: "Provider rejected the credential. Reconnect the provider.",
    403: "Provider denied access to this model or account.",
    404: "The selected model or provider endpoint is unavailable.",
    429: "Provider rate limit reached. Wait before sending another message.",
  };
  return {
    text: error.code
      ? error.message
      : (messages[error.status] ?? error.message),
    payload: {
      status: error.status,
      code: error.code ?? null,
      retryAfter: error.retryAfter ?? null,
      retryAt:
        error.retryAfter === undefined
          ? null
          : new Date(Date.now() + error.retryAfter * 1000).toISOString(),
      automaticRetry: false,
    },
  };
}
// The provider state has exactly one source of truth. This maps an observed
// ProviderRequestError (or the absence of a credential) to a status without
// guessing a price or a quota; an unobserved retry time is null.
export function providerStateFromFailure(
  connected: boolean,
  failure: { status: number; retryAfter?: number; retryAt?: string | null } | null,
  credentials: boolean,
): { status: ProviderStatus; detail: string | null; retryAt: string | null } {
  if (failure?.status === 429)
    return {
      status: "rate-limited",
      detail: "Provider rate limit reached.",
      retryAt: failure.retryAt ?? (failure.retryAfter === undefined
          ? null
          : new Date(Date.now() + failure.retryAfter * 1000).toISOString()),
    };
  if (!connected && !credentials)
    return {
      status: "setup-required",
      detail: "No provider credential is configured.",
      retryAt: null,
    };
  if (failure)
    return {
      status: "unavailable",
      detail: providerFailure({
        status: failure.status,
        retryAfter: failure.retryAfter,
        message: `Provider request failed (HTTP ${failure.status}).`,
      }).text,
      retryAt: null,
    };
  return {
    status: connected ? "ready" : "unavailable",
    detail: connected ? null : "The provider is configured but not usable.",
    retryAt: null,
  };
}

export function connectorInput(
  body: Record<string, unknown>,
  previous: Record<string, unknown> = {},
) {
  const result: {
    url: string;
    name?: string;
    token?: string;
    policy?: string;
    connectionless?: boolean;
    facts?: Record<string, boolean | string>;
    mapping?: Record<string, string>;
  } = { url: String(previous.url ?? "") };
  for (const key of ["url", "name", "token", "policy"] as const) {
    const value = body[key] ?? previous[key];
    if (value !== undefined) {
      if (
        typeof value !== "string" ||
        value.length > (key === "name" ? 80 : 16000)
      )
        throw new Error(`Invalid connector ${key}.`);
      result[key] =
        key === "token" && value === "" ? String(previous.token ?? "") : value;
    }
  }
  const connectionless = body.connectionless ?? previous.connectionless;
  if (connectionless !== undefined) {
    if (typeof connectionless !== "boolean")
      throw new Error("Invalid connector connectionless.");
    result.connectionless = connectionless;
  }
  for (const key of ["facts", "mapping"] as const) {
    const value = body[key] ?? previous[key] ?? {};
    if (
      !value ||
      typeof value !== "object" ||
      Array.isArray(value) ||
      Object.keys(value).length > 200 ||
      Object.entries(value).some(
        ([k, v]) =>
          ["__proto__", "constructor", "prototype"].includes(k) ||
          k.length > 200 ||
          (typeof v !== "string" &&
            (key === "mapping" || typeof v !== "boolean")) ||
          (typeof v === "string" && v.length > 2000),
      )
    )
      throw new Error(`Invalid connector ${key}.`);
    if (key === "facts")
      result.facts = value as Record<string, boolean | string>;
    else result.mapping = value as Record<string, string>;
  }
  return result;
}
export function publicConnector(config: {
  id: string;
  name?: string;
  url?: string;
  token?: string;
  policy?: string;
  facts?: Record<string, boolean | string>;
  mapping?: Record<string, string>;
  tools: readonly McpTool[];
  consentState: "staged" | "probed" | "confirmed";
  lastProbeOutcome?: "success" | "error";
}) {
  const result = {
    id: config.id,
    name: config.name,
    url: config.url,
    policy: config.policy,
    facts: config.facts ?? {},
    mapping: config.mapping ?? {},
    tools: config.tools.map((t) => t.name),
    toolDetails: config.tools,
    undo: false,
    consentState: config.consentState,
    lastProbeOutcome: config.lastProbeOutcome,
  };
  return config.token
    ? (JSON.parse(
        JSON.stringify(result).split(config.token).join("[redacted]"),
      ) as typeof result)
    : result;
}
