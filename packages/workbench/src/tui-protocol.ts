import type { SessionEvent, SessionView } from "./index.ts";

export const TUI_PROTOCOL_VERSION = 1;
export const TUI_TRANSCRIPT_PAGE_DEFAULT_LIMIT = 100;
export const TUI_TRANSCRIPT_PAGE_MAX_LIMIT = 500;
export const TUI_DEFAULT_PROMPT_MAX_CHARACTERS = 32000;

export const TUI_VIEWS = [
  "chat",
  "sessions",
  "runs",
  "documents",
  "ledger",
  "approvals",
  "policy",
  "tools",
  "mcp",
  "status",
  "models",
  "usage",
  "help",
] as const;
export type TuiViewName = (typeof TUI_VIEWS)[number];

export type TuiTerminalCapabilities = {
  readonly columns: number;
  readonly rows: number;
  readonly ansi: boolean;
  readonly colorDepth: 0 | 4 | 8 | 24;
  readonly cellHeightPixels?: number;
  readonly graphicsProtocol?: "kitty";
  readonly symbolPreset: "ascii" | "unicode" | "nerd";
  readonly motion: "full" | "reduced" | "off";
};

/** Static session metadata. Transcript text and payloads are deliberately not
 * part of this object; they belong to the paged transcript channel. */
export type TuiSessionSummary = {
  readonly id: string;
  readonly workspace: string;
  readonly model: string;
  readonly effort?: "low" | "medium" | "high" | "enabled" | "disabled";
  /** Operator-chosen session metadata, present only when it differs from
   * the create-time derivation (R31): a title equal to the derived first
   * prompt stays absent and the client derives it as today. Absent never
   * means untitled; it means derived-or-underivable. */
  readonly title?: string;
  readonly archived?: boolean;
  readonly pinned?: boolean;
  readonly tags?: readonly string[];
  readonly status: SessionView["status"];
  readonly state?: SessionView["state"];
  readonly provider?: string;
  readonly runId?: string;
  readonly parentId?: string;
  readonly project?: string;
  readonly agent?: string;
  readonly contextMessages?: number;
  readonly continuationCount: number;
  readonly runTokenCount: number;
};

export type TuiTranscriptEvent = Pick<
  SessionEvent,
  | "seq"
  | "at"
  | "kind"
  | "text"
  | "id"
  | "sessionId"
  | "runId"
  | "type"
  | "payload"
  | "schemaVersion"
>;

export type TuiTranscriptPage = {
  readonly sessionId: string;
  readonly events: readonly TuiTranscriptEvent[];
  readonly latestSeq: number;
  readonly oldestSeq: number;
  readonly hasMore: boolean;
  readonly nextBeforeSeq: number | null;
};

export type TuiUsageStatus = {
  readonly contextMessages: number;
  readonly runTokenCount: number;
  readonly promptTokens?: number;
  readonly completionTokens?: number;
  readonly totalTokens?: number;
  readonly cost?: number;
};

/** One usage record exactly as the transcript reported it: provider numbers
 *  or their absence, never invented. Harness-reviewer spend rides its own
 *  account and is excluded from operator totals. */
export type TuiUsageRecord = {
  readonly seq: number;
  readonly at: string;
  readonly model?: string;
  readonly inputTokens?: number;
  readonly outputTokens?: number;
  readonly totalTokens?: number;
  readonly cost?: number;
};

/** The operator usage surface: records of the active session plus the
 *  rollup the panel header prints. Absent means unmeasured, never zero. */
export type TuiUsagePanel = {
  readonly sessionId?: string;
  readonly records: readonly TuiUsageRecord[];
  readonly totalTokens?: number;
  readonly totalCost?: number;
  readonly recordCount: number;
};

/** One signed chain record as the operator needs to read it: position,
 *  stored digest and the verdict verification returned. The record body
 *  itself never crosses the wire, the ledger is evidence, not content. */
export type TuiLedgerRecord = {
  readonly id: string;
  readonly seq: number;
  readonly hash: string;
  readonly status: "verified" | "corrupt" | "unverified";
  readonly reason?: string;
};

/** The operator ledger surface: one chain summary per managed workspace.
 *  Counts and heads are verification output, never guesses; a chain whose
 *  key cannot resolve carries keyError and unverified records rather than
 *  silence. */
export type TuiLedgerChain = {
  readonly workspace: string;
  readonly entries: number;
  readonly verified: number;
  readonly corrupt: number;
  readonly unverified: number;
  readonly head: string;
  readonly headSeq?: number;
  readonly records: readonly TuiLedgerRecord[];
  readonly keyError?: string;
};

/** One managed document as the panel lists it: path and size only, the
 *  content itself never crosses the wire in the panel surface; diffs ride
 *  the operation rows instead. */
export type TuiDocumentFile = {
  readonly path: string;
  readonly bytes: number;
  readonly digestShort: string;
};

/** One workspace operation on the wire: the mutation metadata plus, for the
 *  newest operations, a bounded unified diff preview. `before`/`after`
 *  content never crosses raw, only through the bounded diff rows. */
export type TuiDocumentOperation = {
  readonly id: string;
  readonly kind: "write" | "delete" | "undo";
  readonly path: string;
  readonly at: string;
  readonly digestShort: string;
  readonly undoes?: string;
  /** Recovery state derived server-side mirroring the TS surface's
   *  recoveryRows semantics: undo operations and already-undone operations
   *  are settled; everything still open is recoverable. */
  readonly recoverable: "recoverable" | "kept" | "already-undone";
  /** Bounded unified diff rows, present only on the newest operations the
   *  panel previews. Absent means not previewed, never empty diff. */
  readonly diff?: readonly string[];
  /** Honest truncation marker: true when the diff preview was cut at the
   *  wire bound. */
  readonly diffTruncated?: boolean;
};

/** The operator documents surface: managed workspace documents and their
 *  operation history for the projected session. Session-scoped like the
 *  usage panel, documents belong to the session workspace. Read-only in
 *  this wave: recovery state is rendered, undo intents are not carried. */
export type TuiDocumentsPanel = {
  readonly sessionId?: string;
  readonly workspace: string;
  readonly files: readonly TuiDocumentFile[];
  readonly operations: readonly TuiDocumentOperation[];
};

/** One numeric harness limit row as the wire carries it: the projection of
 *  harnessSettingsView, label, bounds, resolved value and honest
 *  changed-marking against the compiled default. */
export type TuiSettingsNumericRow = {
  readonly key: string;
  readonly label: string;
  readonly description: string;
  readonly consumer: string;
  readonly icon: string;
  readonly min: number;
  readonly max: number;
  readonly default: number;
  readonly value: number;
  readonly changed: boolean;
};

/** One text selection row as the wire carries it. */
export type TuiSettingsTextRow = {
  readonly key: string;
  readonly label: string;
  readonly description: string;
  readonly consumer: string;
  readonly icon: string;
  readonly default: string;
  readonly value: string;
  readonly changed: boolean;
  readonly maxLength: number;
};

/** The operator settings surface: harness run limits and selections,
 *  read-only in this wave. Workbench-scoped, not session-scoped, the
 *  limits govern every run regardless of which session is projected. */
export type TuiSettingsPanel = {
  readonly numeric: readonly TuiSettingsNumericRow[];
  readonly text: readonly TuiSettingsTextRow[];
  /* The active preset level, or "custom" when the values match no level.
     Derived by the server from the same registry it validates against, so a
     client prints it instead of mirroring the preset tables. Optional and
     additive: an older server omits it and a client must say unknown. */
  readonly preset?: string;
};

/** One mined learned rule as the wire carries it: the mining OUTPUT,
 *  never the input. Record bodies never cross the wire by design, so the
 *  server mines and the client renders; identity fields come from the
 *  group key the miner itself builds. */
export type TuiLearnedRule = {
  readonly workspaceId8: string;
  readonly tool: string;
  readonly klass: string;
  readonly decision: string;
  readonly rationale: string;
  readonly repeats: number;
  readonly seqs: readonly number[];
};
/** One workspace-chain mining narrative: the verified entry count and the
 *  zero-state sentence the surface prints when the chain taught no rule.
 *  The sentence rides verbatim because its wording is evidence copy. */
export type TuiLearnedWorkspace = {
  readonly workspaceId8: string;
  readonly verified: number;
  readonly zeroState: string;
};
/** The descriptive harness scoring as the wire carries it: verdict,
 *  reasons, case count, the keys of metrics carrying no sample, and the
 *  rollback candidate sentence when the newest standing activation
 *  earned one. Metrics with no samples are named as keys, never rendered
 *  as numbers. */
export type TuiLearnedScores = {
  readonly verdict: string;
  readonly reasons: readonly string[];
  readonly caseCount: number;
  readonly unmeasured: readonly string[];
  readonly rollbackCandidate?: string;
};
/** The operator learned-rules surface: rules mined server-side from the
 *  verified chains plus the harness score board. Session-keyed counting
 *  mirrors the TypeScript surface exactly: two sessions sharing one
 *  workspace count the chain twice, the per-workspace memo only avoids
 *  walking it twice. totalRules is the unbounded truth beside the bounded
 *  rules window. */
export type TuiLearnedPanel = {
  readonly rules: readonly TuiLearnedRule[];
  readonly totalRules: number;
  readonly workspaces: readonly TuiLearnedWorkspace[];
  readonly verifiedCount: number;
  readonly scores: TuiLearnedScores;
};

/** Run states as the wire carries them: the RunState union verbatim.
 *  unknown renders as unknown in every client, never as a
 *  completed-looking state. */
export const TUI_RUN_STATES = [
  "idle",
  "running",
  "awaiting-approval",
  "stopping",
  "stopped",
  "failed",
  "unknown",
  "paused",
] as const;
export type TuiRunState = (typeof TUI_RUN_STATES)[number];

/** One run row as the operator needs to read it: identity, model, derived
 *  state and measured facts. progress and durationMs are null when
 *  unmeasured, never flattened to zero; reconcileRequired is the
 *  deriveRunState honesty contract surfacing (status unknown means the
 *  outcome was never confirmed and asks for reconciliation). */
export type TuiRunRow = {
  readonly runId: string;
  readonly sessionId: string;
  readonly model: string;
  readonly provider?: string;
  readonly status: string;
  readonly state: TuiRunState;
  readonly progress: number | null;
  readonly createdAt: string;
  readonly updatedAt?: string;
  readonly durationMs: number | null;
  readonly steps: number;
  readonly reconcileRequired: boolean;
};

/** The operator runs surface: a workspace-scoped list of runs, one row per
 *  workbench.runs() entry, newest first, bounded at the newest 50 with the
 *  honest total carried so a client can print "showing 50 of N".
 *  Workspace-scoped like the ledger panel: runs outlive any one session,
 *  a session switch never clears the surface. */
export type TuiRunsPanel = {
  readonly rows: readonly TuiRunRow[];
  readonly total: number;
  readonly shown: number;
};

/** Health states as the wire carries them: the TS health.ts HealthState
 *  union verbatim. unmeasured is the honest absence marker, never a pass. */
export const TUI_HEALTH_STATES = [
  "ok",
  "warn",
  "fail",
  "unknown",
  "unmeasured",
  "skipped",
] as const;
export type TuiHealthState = (typeof TUI_HEALTH_STATES)[number];

/** One health check row as the wire carries it. detail is never empty: a
 *  check that cannot explain itself names nothing to act on. remedy rides
 *  only when something can be done. */
export type TuiHealthCheck = {
  readonly name: string;
  readonly area: string;
  readonly state: TuiHealthState;
  readonly detail: string;
  readonly remedy?: string;
};

/** The operator health surface: workspace-scoped subsystem checks the
 *  server aggregates exactly like the TypeScript healthChecks(), ordered
 *  worst-first with the TS orderChecks discipline so every client renders
 *  the same reading order. Workspace-scoped like the ledger and runs
 *  surfaces: the verdict never depends on which session is focused. */
export type TuiHealthPanel = {
  readonly checks: readonly TuiHealthCheck[];
};

/** The wire tool catalog scope exactly as availableTools reports it:
 *  "session" when the catalog was read for a live session (harness, todo,
 *  plan and search tools included, project tools gated), "configured" when
 *  no session is active and only workspace plus confirmed connector tools
 *  ride. The scope is honest either way, never flattened. */
export const TUI_TOOLS_SCOPES = ["session", "configured"] as const;
export type TuiToolsScope = (typeof TUI_TOOLS_SCOPES)[number];

/** One tool row as the wire carries it. The rows are the workbench's own
 *  availableTools catalog verbatim, secrets already redacted server-side
 *  inside toolCatalog, never re-derived here. inputSchema is the tool's
 *  JSON schema object as operator documentation; when its serialized form
 *  exceeds the server cap the row carries schemaTruncated: true and no
 *  schema at all, so truncation is always visible, never silent. */
export type TuiToolRow = {
  readonly id: string;
  readonly name: string;
  readonly description: string;
  readonly source: string;
  readonly klass: string;
  readonly capturedUndo: boolean;
  readonly inputSchema?: Record<string, unknown>;
  readonly schemaTruncated: boolean;
};

/** The operator tools surface: the session-scoped tool catalog exactly as
 *  the workbench reports it for the focused session, falling back to the
 *  configured scope when no session is active. Session-scoped unlike the
 *  runs and health panels: the catalog changes with the session, so a
 *  session switch re-projects it. */
export type TuiToolsPanel = {
  readonly scope: TuiToolsScope;
  readonly rows: readonly TuiToolRow[];
};

// --- r37 small read surfaces ----------------------------------------------

/** One retained-history row in the memory panel: a conversation's retained
 *  event count and status exactly as the workbench view carries them.
 *  Bytes are deliberately absent: the workbench does not expose per-session
 *  retained byte counts, and an absent count is never flattened to zero. */
export type TuiMemoryRow = {
  readonly sessionId: string;
  readonly events: number;
  readonly status: string;
};

/** The operator memory surface: retained local history counts exactly as
 *  the TS memoryLines() derives them from allViews() and documentsList(),
 *  workspace-scoped like the ledger. conversations, events and documents
 *  are counts over complete enumerations, so zero is an honest zero here,
 *  never an unknown. rows are the largest conversations, bounded at 10. */
export type TuiMemoryPanel = {
  readonly conversations: number;
  readonly events: number;
  readonly documents: number;
  readonly rows: readonly TuiMemoryRow[];
};

/** One managed file row in the context panel: path and byte count exactly
 *  as the session workspace carries them. */
export type TuiContextFile = {
  readonly path: string;
  readonly bytes: number;
};

/** The operator context surface: the focused session's context composition
 *  exactly as the TS contextNumbers() derives it, session-scoped like the
 *  usage panel. cumulativeTokens is absent when no provider usage event
 *  ever reported total_tokens, contextMessages absent when the session
 *  carries none, contextLimitTokens absent when no agent profile declares
 *  a positive limit: absence is the honest unknown, never a zero. files
 *  are bounded at the first 50 paths with filesTotal carrying the honest
 *  total so a client can print "showing 50 of N". documentsCount, files
 *  and filesTotal are absent together when the session workspace cannot be
 *  read at all: a count the workbench cannot answer is absent, not zero. */
export type TuiContextPanel = {
  readonly sessionId: string;
  readonly transcriptMessages: number;
  readonly contextMessages?: number;
  readonly cumulativeTokens?: number;
  readonly documentsCount?: number;
  readonly files?: readonly TuiContextFile[];
  readonly filesTotal?: number;
  readonly agentProfiles: readonly string[];
  readonly contextLimitTokens?: number;
  readonly contextLimitProfile?: string;
};

/** One connector row in the policy panel: id, display name, consent state
 *  and tool count exactly as connectionState().connectors carries them.
 *  The builtin workspace connector rides as a row like the others, its
 *  consent is always confirmed and builtin marks it. */
export type TuiPolicyRow = {
  readonly id: string;
  readonly name: string;
  readonly builtin: boolean;
  readonly consentState: "staged" | "probed" | "confirmed";
  readonly toolCount: number;
};

/** The operator policy surface: connector consent rows plus the consent
 *  counts the connectionState exposes, workspace-scoped like the runs
 *  panel. One panel serves both /policy and /permissions exactly like the
 *  TS surface, where /permissions is a pure redirect to the policy tab.
 *  Read-only in this wave: consent mutations never cross this wire. */
export type TuiPolicyPanel = {
  readonly rows: readonly TuiPolicyRow[];
  readonly staged: number;
  readonly probed: number;
  readonly confirmed: number;
};

/** One project row as listProjects returns it: id, name, root and
 *  updatedAt verbatim, newest first. */
export type TuiProjectRow = {
  readonly id: string;
  readonly name: string;
  readonly root: string;
  readonly updatedAt: string;
};

/** The operator projects surface: the persisted project catalog exactly
 *  as workbench.listProjects() returns it, bounded at the newest 50 with
 *  total carrying the honest count, workspace-scoped like the runs panel. */
export type TuiProjectsPanel = {
  readonly rows: readonly TuiProjectRow[];
  readonly total: number;
};

/** One read-only agent catalog row: id and description exactly as the TS
 *  agents runtime-catalog section shows them, nothing else. System prompts
 *  and limit internals never cross the wire; the management surface stays
 *  TS-only. */
export type TuiAgentCatalogRow = {
  readonly id: string;
  readonly description: string;
};

/** The session create input surface: the read-only catalogs an operator
 *  needs to make a /project or /agent selection that is not blind.
 *  agents is absent when the workbench cannot report agents() at all,
 *  projects absent when listProjects() cannot be read; the whole surface
 *  is absent only when both reads are impossible, a partial surface is
 *  honest and never padded with fabricated rows. */
export type TuiSessionCreateInput = {
  readonly agents?: readonly TuiAgentCatalogRow[];
  readonly projects?: readonly TuiProjectRow[];
};

export type TuiApprovalSummary = {
  readonly holdId: string;
  readonly sessionId?: string;
  readonly tool: string;
  readonly reversibilityClass?: string;
  readonly status:
    "pending" | "approved" | "denied" | "expired" | "interrupted";
  readonly expiresAt?: number;
};

const TUI_APPROVAL_STATUSES = [
  "pending",
  "approved",
  "denied",
  "expired",
  "interrupted",
] as const;

export type TuiApprovalInput = {
  readonly holdId: string;
  readonly sessionId?: string;
  readonly status: string;
  readonly expiresAt?: number;
  readonly call?: {
    readonly tool?: unknown;
    readonly class?: unknown;
    readonly klass?: unknown;
  };
};

/** Normalize a workbench or proxy hold without hiding a malformed one. An
 * unknown tool is printed as unknown; an impossible hold status is rejected
 * because the frontend cannot safely render a decision state it does not know. */
export function tuiApprovalSummary(hold: TuiApprovalInput): TuiApprovalSummary {
  const status = TUI_APPROVAL_STATUSES.find(
    (candidate) => candidate === hold.status,
  );
  if (!status) throw new Error(`Invalid TUI approval status: ${hold.status}`);
  const rawTool = hold.call?.tool;
  const rawClass = hold.call?.class ?? hold.call?.klass;
  return {
    holdId: hold.holdId,
    ...(hold.sessionId === undefined ? {} : { sessionId: hold.sessionId }),
    tool:
      typeof rawTool === "string" && rawTool.trim()
        ? rawTool.trim()
        : "unknown",
    ...(typeof rawClass === "string" && rawClass.trim()
      ? { reversibilityClass: rawClass.trim() }
      : {}),
    status,
    ...(hold.expiresAt === undefined ? {} : { expiresAt: hold.expiresAt }),
  };
}

export type TuiProviderStatus = {
  readonly providerId?: string;
  readonly status: "ready" | "setup-required" | "rate-limited" | "unavailable";
  readonly model?: string;
  readonly detail?: string;
};

/** One model in the wire catalog. Prices and capabilities are display facts
 * the picker needs; nothing here is a credential or a prompt. */
export type TuiModelEntry = {
  readonly id: string;
  readonly name: string;
  readonly contextWindow?: number;
  readonly capabilities?: readonly string[];
};

/** The wire model catalog. Only the attached provider carries models ,
 * configured-but-idle providers are rows in the picker, not payload. */
export type TuiProviderCatalog = {
  readonly id: string;
  readonly name: string;
  readonly attached: boolean;
  readonly catalogStatus: "ready" | "unavailable" | "idle";
  readonly models: readonly TuiModelEntry[];
};

export type TuiPaletteCommand = {
  readonly command: string;
  readonly description: string;
};

export type TuiClientContext = {
  readonly activeView: TuiViewName;
  readonly terminal: TuiTerminalCapabilities;
};

/** A pending project-access offer. The wire carries only what the operator
 * must read to decide: the canonical root, skill ids and lock-drift hashes,
 * and the sandbox label. Skill content never crosses the wire, the server
 * holds the material in memory and executes the confirmation itself. */
export type TuiProjectOffer = {
  readonly root: string;
  readonly skills: readonly string[];
  readonly drifted: readonly {
    readonly id: string;
    readonly lockedHash: string;
    readonly actualHash: string;
  }[];
  readonly sandbox: string;
};

/** Server-owned workbench state. Active panel and terminal capabilities are
 * deliberately absent: they are client-owned render context, not workbench
 * state a server should mirror or persist. */
export type TuiSnapshot = {
  readonly version: typeof TUI_PROTOCOL_VERSION;
  readonly session?: TuiSessionSummary;
  readonly sessions: readonly TuiSessionSummary[];
  readonly transcript?: TuiTranscriptPage;
  readonly approvals: readonly TuiApprovalSummary[];
  readonly provider: TuiProviderStatus;
  readonly usage?: TuiUsageStatus;
  readonly palette: readonly TuiPaletteCommand[];
  readonly diagnostics: readonly string[];
  readonly projectOffer?: TuiProjectOffer;
  readonly modelCatalog?: readonly TuiProviderCatalog[];
  readonly usagePanel?: TuiUsagePanel;
  readonly ledger?: readonly TuiLedgerChain[];
  readonly documents?: TuiDocumentsPanel;
  readonly settings?: TuiSettingsPanel;
  readonly runs?: TuiRunsPanel;
  readonly health?: TuiHealthPanel;
  readonly tools?: TuiToolsPanel;
  readonly memory?: TuiMemoryPanel;
  readonly context?: TuiContextPanel;
  readonly policy?: TuiPolicyPanel;
  readonly projects?: TuiProjectsPanel;
  readonly sessionCreateInput?: TuiSessionCreateInput;
  readonly learned?: TuiLearnedPanel;
};

export type TuiRenderState = {
  readonly version: typeof TUI_PROTOCOL_VERSION;
  readonly client: TuiClientContext;
  readonly workbench: TuiSnapshot;
};

export type TuiProtocolError = {
  readonly code: string;
  readonly message: string;
  readonly details?: Record<string, unknown>;
};

export type TuiServerEvent =
  | { readonly type: "snapshot"; readonly snapshot: TuiSnapshot }
  | {
      readonly type: "transcript.appended";
      readonly sessionId: string;
      readonly event: TuiTranscriptEvent;
    }
  | {
      readonly type: "transcript.paged";
      readonly page: TuiTranscriptPage;
    }
  | { readonly type: "session.updated"; readonly session: TuiSessionSummary }
  | { readonly type: "approval.changed"; readonly approval: TuiApprovalSummary }
  | { readonly type: "provider.changed"; readonly provider: TuiProviderStatus }
  | { readonly type: "provider.signin"; readonly url: string }
  | {
      readonly type: "intent.accepted";
      readonly idempotencyKey: string;
    }
  | {
      readonly type: "intent.rejected";
      readonly idempotencyKey?: string;
      readonly error: TuiProtocolError;
    }
  | {
      readonly type: "project.reviewed";
      readonly recovery?: boolean;
      readonly allToken?: string;
      readonly undo?: boolean;
      readonly message: string;
      readonly token?: string;
    }
  | { readonly type: "diagnostic"; readonly message: string }
  | {
      readonly type: "workspace.undo-preview-result";
      readonly result: TuiUndoPreviewResult;
    }
  | {
      readonly type: "session.compact-result";
      readonly result: TuiCompactResult;
    }
  | {
      readonly type: "harness.admin-result";
      readonly result: {
        readonly sessionId: string;
        readonly notice: string;
        readonly items: readonly import("./tui-harness-admin.ts").TuiHarnessItem[];
        readonly style?: boolean;
      };
    }
  | {
      readonly type: "session.export-result";
      readonly result: TuiExportResult;
    }
  | {
      readonly type: "workspace.recovery-plan-result";
      readonly result: TuiRecoveryPlan;
    }
  | {
      readonly type: "workspace.recovery-outcome";
      readonly result: TuiRecoveryOutcome;
    }
  | {
      readonly type: "workspace.recovery-status-result";
      readonly result: TuiRecoveryStatus;
    }
  | {
      readonly type: "session.branched";
      readonly result: TuiBranchResult;
    }
  | {
      readonly type: "workspace.document-content";
      readonly result: TuiDocumentContent;
    }
  | {
      readonly type: "documents.diff-result";
      readonly result: TuiDocumentsDiffResult;
    };

export type TuiProtocolMessage = {
  readonly version: typeof TUI_PROTOCOL_VERSION;
  readonly event: TuiServerEvent;
};

export type TuiClientMessage = {
  readonly version: typeof TUI_PROTOCOL_VERSION;
  readonly intent: TuiIntent;
};

export type TuiIntent =
  | {
      readonly type: "session.create";
      readonly prompt: string;
      readonly model?: string;
      /** Operator project/agent selections, optional and additive: absent
       *  means no selection, exactly the TS behavior of an unset picker.
       *  The wire passes the values through; the workbench's own refusal
       *  of an unknown selection surfaces as intent.rejected. */
      readonly project?: string;
      readonly agent?: string;
      readonly idempotencyKey: string;
    }
  | {
      readonly type: "prompt.submit";
      readonly sessionId: string;
      readonly prompt: string;
      readonly idempotencyKey: string;
    }
  | { readonly type: "session.select"; readonly sessionId: string }
  | { readonly type: "run.stop"; readonly sessionId: string }
  | {
      readonly type: "transcript.page";
      readonly sessionId: string;
      readonly beforeSeq?: number;
      readonly limit?: number;
    }
  | {
      readonly type: "approval.decide";
      readonly holdId: string;
      readonly decision: "approved" | "denied";
      readonly by: string;
      readonly reason?: string;
    }
  | { readonly type: "project.stage"; readonly target: string }
  | { readonly type: "project.recover"; readonly token: string; readonly choice: "keep"|"restore"|"later"|"previous"|"next"|"commit"|"fileBack"|"fileNext" }
  | {readonly type:"project.git"}
  | { readonly type:"project.editor";readonly mode:"edit"|"diff"; readonly token?:string; readonly seq?:number }
  | { readonly type: "project.undo"; readonly seq: number }
  | { readonly type: "project.review"; readonly index?: number }
  | { readonly type: "project.apply"; readonly token: string }
  | { readonly type: "palette.execute"; readonly command: string }
  | {
      /** The key is write-only: it is never echoed, logged or cached. */
      readonly type: "provider.connect";
      readonly providerId: string;
      readonly apiKey: string;
      readonly idempotencyKey: string;
    }
  | {
      readonly type: "project.decide";
      readonly decision: "confirmed" | "refused";
    }
  | {
      readonly type: "workspace.undo-preview";
      readonly sessionId: string;
      readonly operationId: string;
    }
  | {
      readonly type: "workspace.undo";
      readonly sessionId: string;
      readonly operationId: string;
      readonly confirmedPreviewDigest: string;
      readonly idempotencyKey: string;
    }
  | {
      readonly type: "session.patch";
      readonly sessionId: string;
      readonly patch: Record<string, unknown>;
      readonly idempotencyKey: string;
    }
  | {
      readonly type: "session.model.select";
      readonly sessionId: string;
      readonly modelId: string;
      readonly idempotencyKey: string;
    }
  | {
      readonly type: "agent.revoke";
      readonly agentId: string;
      readonly idempotencyKey: string;
    }
  | {
      readonly type: "harness.admin";
      readonly sessionId: string;
      readonly verb: "list" | "approve" | "reject" | "progress" | "style";
      readonly command?: "status" | "add" | "start" | "use" | "off" | "clear";
      readonly value?: string;
      readonly digest?: string;
      readonly idempotencyKey: string;
    }
  | {
      readonly type: "session.compact";
      readonly sessionId: string;
      readonly confirmedTailSeq: number;
      readonly idempotencyKey: string;
    }
  | {
      readonly type: "workspace.recovery-plan";
      readonly sessionId: string;
      readonly selection:
        | {
            readonly kind: "operations";
            readonly operationIds: readonly string[];
          }
        | { readonly kind: "run"; readonly runId: string };
      readonly jobId: string;
      readonly idempotencyKey: string;
    }
  | {
      readonly type: "workspace.recovery-apply";
      readonly sessionId: string;
      readonly jobId: string;
      readonly confirmedPlanDigest: string;
      readonly idempotencyKey: string;
    }
  | {
      readonly type: "workspace.recovery-status";
      readonly sessionId: string;
      readonly jobId: string;
    }
  | {
      readonly type: "workspace.document-read";
      readonly sessionId: string;
      readonly path: string;
    }
  | {
      readonly type: "documents.diff";
      readonly operationId: string;
    }
  | {
      readonly type: "workspace.document-edit";
      readonly sessionId: string;
      readonly path: string;
      readonly content: string;
      readonly expectedRevision: string | null;
      readonly idempotencyKey: string;
    }
  | {
      readonly type: "session.branch";
      readonly sessionId: string;
      readonly seq?: number;
      readonly idempotencyKey: string;
    }
  | {
      readonly type: "session.export";
      readonly kind: "ledger" | "chat" | "document" | "share";
      readonly sessionId: string;
      readonly documentPath?: string;
      /** The digest of the client-built share document the operator
       * confirmed: sha256 over the exact JSON serialization the server
       * would write. Present only on share exports; the server recomputes
       * the document and refuses drift honestly. */
      readonly confirmedShareDigest?: string;
      readonly idempotencyKey: string;
    }
  | {
      readonly type: "settings.patch";
      readonly patch: Record<string, unknown>;
      readonly idempotencyKey: string;
    }
  | { readonly type: "view.select"; readonly view: TuiViewName };

/** The operator undo-preview answer: one workspace operation's reversal
 * exactly as the server recomputed it at answer time. `diff` carries the
 * reversal transition (current content → restored content) bounded exactly
 * like the documents panel previews; `previewDigest` is sha256 over the
 * canonical JSON of the full preview result, so the operator confirms a
 * particular transition, not whatever state exists when the apply intent
 * arrives. Content never crosses raw, only through the bounded diff rows. */
export type TuiUndoPreviewResult = {
  readonly operationId: string;
  readonly path: string;
  readonly canApply: boolean;
  readonly reason?: string;
  readonly diff: readonly string[];
  readonly diffTruncated?: boolean;
  readonly previewDigest: string;
};

/** The compaction outcome the operator reads: counts and bounded identity
 * lists, mirroring the TS detail panel. `retainedMessageIds` caps at 50 ,
 * the operator's question is how much context moved, not a complete
 * enumeration; the full picture never leaves the transcript channel.
 * `summary` is the compaction's own text, bounded to 2000 characters with
 * `summaryTruncated`, the verbatim truth lives in the session compaction
 * record server-side, and the operator either reads a faithful summary or
 * is told it was truncated, never silently cut. */
export type TuiCompactResult = {
  readonly sessionId: string;
  readonly omittedMessageCount: number;
  readonly createdAt: string;
  readonly retainedMessageIds: readonly string[];
  readonly retainedCount: number;
  readonly retainedTruncated: boolean;
  readonly summary: string;
  readonly summaryTruncated: boolean;
};

/** The export outcome the operator reads: the host path (display string
 * only, the client never types or resolves it) and the byte count, plus
 * the entry count for ledger exports. The content itself never crosses
 * the wire: it was written host-side with wx/0600 exactly as the TS
 * surface writes it. */
export type TuiExportResult = {
  readonly kind: "ledger" | "chat" | "document" | "share";
  readonly path: string;
  readonly bytes: number;
  readonly entriesCount?: number;
};

/** Recovery plan preview: the steps and residuals the operator reviews,
 * bounded like diffs. `planDigest` covers the FULL canonical plan regardless
 * of bounding, the server validates it at apply time, so the truncated
 * display never weakens the drift check. Absent counts are never invented:
 * truncation flags tell the operator exactly what the wire carried. */
export type TuiRecoveryPlan = {
  readonly jobId: string;
  readonly planDigest: string;
  readonly selectionKind: "operations" | "run";
  readonly boundarySequence: number;
  readonly boundaryDigest: string;
  readonly steps: readonly {
    readonly operationId: string;
    readonly sequence: number;
    readonly scope: string;
    readonly resources: readonly string[];
  }[];
  readonly stepCount: number;
  readonly stepsTruncated: boolean;
  readonly residuals: readonly unknown[];
  readonly residualCount: number;
  readonly residualsTruncated: boolean;
};
/** Recovery outcome: status exactly as the runtime reports. `unconfirmed`
 * is the crash-honest shape, an apply error means the recovery may have
 * partially applied; it is never reported as a clean refusal. TS parity:
 * the TS surface treats every apply throw as unconfirmed. */
export type TuiRecoveryOutcome = {
  readonly jobId: string;
  readonly status: string;
  readonly unconfirmed?: true;
  readonly message?: string;
  readonly outcomes?: readonly unknown[];
  readonly residuals?: readonly unknown[];
  readonly pause?: { readonly code: string; readonly operationId: string };
};
/** Recovery status read: whichever shape the runtime currently holds ,
 * a plan-shaped digest status or a terminal result. */
export type TuiRecoveryStatus = {
  readonly jobId: string;
  readonly shape: "plan" | "result";
  readonly status?: string;
  readonly planDigest?: string;
  readonly steps?: readonly unknown[];
  readonly outcomes?: readonly unknown[];
  readonly residuals?: readonly unknown[];
  readonly detailJson: string;
};

/** The document read: full content within the workspace's own byte bounds
 * (256 kB per file server-side) - the honest shape is the document itself,
 * never a client-side summary. Revision rides verbatim for the optimistic
 * concurrency guard the edit path requires. */
export type TuiDocumentContent = {
  readonly path: string;
  readonly content: string;
  readonly revision: string;
};

/** The lazy diff-review answer: one workspace operation's full before and
 * after content exactly as the workspace operation record holds them, with
 * the TS verbatim fallback "[does not exist]" for missing sides (creation
 * carries no before, deletion carries no after), plus path/kind for the
 * viewer header. The one sanctioned revision of r20's no-lazy-pair decision
 * (docs/plans/2026-11-26-tui-protocol-boundary.md, R39): the operation list
 * still rides the r20 documents projection, only the expanded viewer payload
 * is lazy. Content never truncates: an operation whose combined sides
 * exceed the review cap refuses honestly with the size named, because
 * truncation of a review surface is a lie and refusal is honest. */
export type TuiDocumentsDiffResult = {
  readonly operationId: string;
  readonly path: string;
  readonly kind: "write" | "delete" | "undo";
  readonly before: string;
  readonly after: string;
};

/** The branch outcome: parent and child identities. The child session
 * itself arrives through the normal snapshot republish, this event carries
 * only the correlation the operator's client needs to follow it. */
export type TuiBranchResult = {
  readonly parentId: string;
  readonly childId: string;
  readonly seq: number;
};

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function invalid(message: string): never {
  throw new Error(`Invalid TUI intent: ${message}`);
}

function text(
  value: unknown,
  field: string,
  max: number,
  options: { readonly trim?: boolean; readonly pattern?: RegExp } = {},
): string {
  if (typeof value !== "string") invalid(`${field} must be a string`);
  const result = options.trim === false ? value : value.trim();
  if (!result.trim()) invalid(`${field} must not be empty`);
  if (result.length > max) invalid(`${field} exceeds ${max} characters`);
  if (options.pattern && !options.pattern.test(result))
    invalid(`${field} has an invalid shape`);
  return result;
}

function optionalText(
  value: unknown,
  field: string,
  max: number,
): string | undefined {
  return value === undefined ? undefined : text(value, field, max);
}

function idempotencyKey(value: unknown): string {
  return text(value, "idempotencyKey", 128, {
    pattern: /^[A-Za-z0-9:_-]{8,128}$/,
  });
}

/** Validate an operator intent crossing the terminal boundary. Unknown fields
 * are ignored so a newer client can extend the contract without breaking an
 * older host; required fields never become optional implicitly. */
export function parseTuiIntent(
  value: unknown,
  options: { readonly maxPromptCharacters?: number } = {},
): TuiIntent {
  if (!isRecord(value) || typeof value.type !== "string")
    invalid("type is required");
  const promptMax =
    options.maxPromptCharacters ?? TUI_DEFAULT_PROMPT_MAX_CHARACTERS;
  if (value.type === "session.create") {
    return {
      type: "session.create",
      prompt: text(value.prompt, "prompt", promptMax, { trim: false }),
      ...(optionalText(value.model, "model", 200) === undefined
        ? {}
        : { model: optionalText(value.model, "model", 200) }),
      ...(optionalText(value.project, "project", 160) === undefined
        ? {}
        : { project: optionalText(value.project, "project", 160) }),
      ...(optionalText(value.agent, "agent", 160) === undefined
        ? {}
        : { agent: optionalText(value.agent, "agent", 160) }),
      idempotencyKey: idempotencyKey(value.idempotencyKey),
    };
  }
  if (value.type === "prompt.submit") {
    return {
      type: "prompt.submit",
      sessionId: text(value.sessionId, "sessionId", 160),
      prompt: text(value.prompt, "prompt", promptMax, { trim: false }),
      idempotencyKey: idempotencyKey(value.idempotencyKey),
    };
  }
  if (value.type === "session.select") {
    return {
      type: "session.select",
      sessionId: text(value.sessionId, "sessionId", 160),
    };
  }
  if (value.type === "run.stop") {
    return {
      type: "run.stop",
      sessionId: text(value.sessionId, "sessionId", 160),
    };
  }
  if (value.type === "transcript.page") {
    const beforeSeq = value.beforeSeq;
    const limit = value.limit;
    if (
      beforeSeq !== undefined &&
      (!Number.isInteger(beforeSeq) || (beforeSeq as number) < 1)
    )
      invalid("beforeSeq must be a positive integer");
    if (
      limit !== undefined &&
      (!Number.isInteger(limit) ||
        (limit as number) < 1 ||
        (limit as number) > TUI_TRANSCRIPT_PAGE_MAX_LIMIT)
    )
      invalid(
        `limit must be an integer between 1 and ${TUI_TRANSCRIPT_PAGE_MAX_LIMIT}`,
      );
    return {
      type: "transcript.page",
      sessionId: text(value.sessionId, "sessionId", 160),
      ...(beforeSeq === undefined ? {} : { beforeSeq: beforeSeq as number }),
      ...(limit === undefined ? {} : { limit: limit as number }),
    };
  }
  if (value.type === "approval.decide") {
    const decision = value.decision;
    if (decision !== "approved" && decision !== "denied")
      invalid("decision must be approved or denied");
    return {
      type: "approval.decide",
      holdId: text(value.holdId, "holdId", 256),
      decision,
      by: text(value.by, "by", 120),
      ...(optionalText(value.reason, "reason", 500) === undefined
        ? {}
        : { reason: optionalText(value.reason, "reason", 500) }),
    };
  }
  if (value.type === "palette.execute") {
    return {
      type: "palette.execute",
      command: text(value.command, "command", 200, {
        pattern: /^\/\S(?:[^\n\r]*)$/,
      }),
    };
  }
  if (value.type === "project.stage")
    return { type: value.type, target: text(value.target, "target", 4100) };
  if (value.type === "project.recover") {
    if (
      value.choice !== "keep" &&
      value.choice !== "restore" &&
      value.choice !== "previous" &&
      value.choice !== "next" &&
      value.choice !== "commit" &&
      value.choice !== "fileBack" &&
      value.choice !== "fileNext" &&
      value.choice !== "later"
    )
      invalid("Invalid recovery decision");
    return {
      type: value.type,
      choice: value.choice,
      token: text(value.token, "token", 36, { pattern: /^[a-f0-9-]{36}$/ }),
    };
  }
  if (value.type === "project.git") return { type: value.type };
  if (value.type === "project.editor") {
    if (value.mode !== "edit" && value.mode !== "diff")
      invalid("Invalid editor mode");
    if (value.seq !== undefined) {
      if (
        value.token !== undefined ||
        typeof value.seq !== "number" ||
        !Number.isSafeInteger(value.seq) ||
        value.seq < 1
      )
        invalid("Invalid editor event");
      return { type: value.type, mode: value.mode, seq: value.seq };
    }
    return {
      type: value.type,
      mode: value.mode,
      token: text(value.token, "token", 36, { pattern: /^[a-f0-9-]{36}$/ }),
    };
  }
  if (value.type === "project.undo") {
    if (typeof value.seq!=="number" || !Number.isSafeInteger(value.seq) || value.seq<1) invalid("Expected a Timeline event number");
    return { type:value.type,seq:value.seq };
  }
  if (value.type === "project.review") {
    if (value.index === undefined) return { type: value.type };
    if (
      typeof value.index !== "number" ||
      !Number.isSafeInteger(value.index) ||
      value.index < 1
    )
      invalid("Expected /changes or /changes <file number>");
    return { type: value.type, index: value.index };
  }
  if (value.type === "project.apply")
    return {
      type: value.type,
      token: text(value.token, "token", 36, { pattern: /^[a-f0-9-]{36}$/ }),
    };
  if (value.type === "project.decide") {
    if (value.decision !== "confirmed" && value.decision !== "refused")
      invalid("project.decide decision is not confirmed or refused");
    return { type: "project.decide", decision: value.decision };
  }
  if (value.type === "workspace.undo-preview") {
    return {
      type: "workspace.undo-preview",
      sessionId: text(value.sessionId, "sessionId", 160),
      operationId: text(value.operationId, "operationId", 240),
    };
  }
  if (value.type === "workspace.undo") {
    return {
      type: "workspace.undo",
      sessionId: text(value.sessionId, "sessionId", 160),
      operationId: text(value.operationId, "operationId", 240),
      confirmedPreviewDigest: text(
        value.confirmedPreviewDigest,
        "confirmedPreviewDigest",
        64,
        { pattern: /^[0-9a-f]{64}$/ },
      ),
      idempotencyKey: idempotencyKey(value.idempotencyKey),
    };
  }
  if (value.type === "settings.patch") {
    if (!isRecord(value.patch)) invalid("patch must be an object");
    const keys = Object.keys(value.patch);
    if (keys.length === 0) invalid("patch must carry at least one key");
    if (keys.length > 64) invalid("patch carries more than 64 keys");
    for (const key of keys) {
      if (!key.trim() || key.length > 80)
        invalid(
          "patch keys must be non-empty strings of at most 80 characters",
        );
      // Values deliberately pass unexamined: the numeric/text registry
      // semantics, type, range, precision, shape, are server-side domain
      // validation, and a wire validator that guessed them would duplicate
      // the registry with worse error messages.
    }
    return {
      type: "settings.patch",
      patch: value.patch,
      idempotencyKey: idempotencyKey(value.idempotencyKey),
    };
  }
  if (value.type === "session.patch") {
    const sessionId = text(value.sessionId, "sessionId", 160);
    if (!isRecord(value.patch)) invalid("patch must be an object");
    const patch = value.patch;
    const keys = Object.keys(patch);
    if (keys.length < 1 || keys.length > 8)
      invalid("patch must hold between 1 and 8 keys");
    if (keys.some((key) => key.length < 1 || key.length > 80))
      invalid("patch keys are bounded strings");
    return {
      type: "session.patch",
      sessionId,
      patch,
      idempotencyKey: idempotencyKey(value.idempotencyKey),
    };
  }
  if (value.type === "provider.connect") {
    if (
      typeof value.apiKey !== "string" ||
      value.apiKey.length > 4096 ||
      /\s/.test(value.apiKey)
    )
      invalid("apiKey must be text without spaces, up to 4096 characters");
    return {
      type: "provider.connect",
      providerId: text(value.providerId, "providerId", 80),
      apiKey: value.apiKey as string,
      idempotencyKey: idempotencyKey(value.idempotencyKey),
    };
  }
  if (value.type === "session.model.select") {
    return {
      type: "session.model.select",
      sessionId: text(value.sessionId, "sessionId", 160),
      modelId: text(value.modelId, "modelId", 240),
      idempotencyKey: idempotencyKey(value.idempotencyKey),
    };
  }
  if (value.type === "agent.revoke") {
    return {
      type: "agent.revoke",
      agentId: text(value.agentId, "agentId", 240),
      idempotencyKey: idempotencyKey(value.idempotencyKey),
    };
  }
  if (value.type === "harness.admin") {
    const sessionId = text(value.sessionId, "sessionId", 160);
    const verb = value.verb;
    if (verb === "style") {
      const command = value.command;
      if (command !== "status" && command !== "add" && command !== "start" &&
          command !== "use" && command !== "off" && command !== "clear")
        invalid("command must be status, add, start, use, off or clear");
      return {
        type: "harness.admin",
        sessionId,
        verb,
        command,
        ...(value.value === undefined ? {} : { value: text(value.value, "value", 400) }),
        idempotencyKey: idempotencyKey(value.idempotencyKey),
      };
    }
    if (verb !== "list" && verb !== "approve" && verb !== "reject" && verb !== "progress")
      invalid("verb must be list, approve, reject or progress");
    const digest = value.digest;
    if (verb === "list" || verb === "progress" ? digest !== undefined : typeof digest !== "string" || !/^[0-9a-f]{64}$/.test(digest))
      invalid("digest must be a full sha256 for approve and reject only");
    return {
      type: "harness.admin",
      sessionId,
      verb,
      ...(typeof digest === "string" ? { digest } : {}),
      idempotencyKey: idempotencyKey(value.idempotencyKey),
    };
  }
  if (value.type === "session.compact") {
    const sessionId = text(value.sessionId, "sessionId", 160);
    if (
      typeof value.confirmedTailSeq !== "number" ||
      !Number.isInteger(value.confirmedTailSeq) ||
      value.confirmedTailSeq < 0
    )
      invalid("confirmedTailSeq must be a non-negative integer");
    return {
      type: "session.compact",
      sessionId,
      confirmedTailSeq: value.confirmedTailSeq,
      idempotencyKey: idempotencyKey(value.idempotencyKey),
    };
  }
  if (value.type === "workspace.recovery-plan") {
    const sessionId = text(value.sessionId, "sessionId", 160),
      jobId = text(value.jobId, "jobId", 160),
      key = idempotencyKey(value.idempotencyKey);
    const selection = isRecord(value.selection)
      ? value.selection
      : invalid("selection");
    if (selection.kind === "operations") {
      const ids = wireArray(selection.operationIds, "selection.operationIds");
      if (ids.length < 1 || ids.length > 1000)
        invalid("selection.operationIds length");
      const operationIds = ids.map((entry) => {
        if (typeof entry !== "string" || !/^[\w-]{1,120}$/.test(entry))
          invalid("selection.operationIds entry");
        return entry;
      });
      if (new Set(operationIds).size !== operationIds.length)
        invalid("selection.operationIds duplicates");
      return {
        type: "workspace.recovery-plan",
        sessionId,
        jobId,
        idempotencyKey: key,
        selection: { kind: "operations", operationIds },
      };
    }
    if (selection.kind === "run") {
      if (
        typeof selection.runId !== "string" ||
        !/^[\w:-]{1,120}$/.test(selection.runId)
      )
        invalid("selection.runId");
      return {
        type: "workspace.recovery-plan",
        sessionId,
        jobId,
        idempotencyKey: key,
        selection: { kind: "run", runId: selection.runId },
      };
    }
    invalid("selection.kind");
  }
  if (value.type === "workspace.recovery-apply") {
    const sessionId = text(value.sessionId, "sessionId", 160),
      jobId = text(value.jobId, "jobId", 160),
      confirmedPlanDigest = text(
        value.confirmedPlanDigest,
        "confirmedPlanDigest",
        160,
      ),
      key = idempotencyKey(value.idempotencyKey);
    return {
      type: "workspace.recovery-apply",
      sessionId,
      jobId,
      confirmedPlanDigest,
      idempotencyKey: key,
    };
  }
  if (value.type === "workspace.recovery-status") {
    const sessionId = text(value.sessionId, "sessionId", 160),
      jobId = text(value.jobId, "jobId", 160);
    return { type: "workspace.recovery-status", sessionId, jobId };
  }
  if (value.type === "workspace.document-read") {
    const sessionId = text(value.sessionId, "sessionId", 160),
      path = text(value.path, "path", 240);
    return { type: "workspace.document-read", sessionId, path };
  }
  if (value.type === "documents.diff") {
    // A read-only point query exactly like transcript.page: no mutation,
    // no idempotency key. The server resolves the caller's projected
    // session workspace; the intent carries only the operation id.
    return {
      type: "documents.diff",
      operationId: text(value.operationId, "operationId", 240),
    };
  }
  if (value.type === "workspace.document-edit") {
    const sessionId = text(value.sessionId, "sessionId", 160),
      path = text(value.path, "path", 240),
      key = idempotencyKey(value.idempotencyKey);
    if (typeof value.content !== "string" || value.content.length > 256_000)
      invalid("content must be a string within the workspace file bound");
    if (
      value.expectedRevision !== null &&
      typeof value.expectedRevision !== "string"
    )
      invalid("expectedRevision must be a string or null");
    if (
      typeof value.expectedRevision === "string" &&
      value.expectedRevision.length > 160
    )
      invalid("expectedRevision exceeds 160 characters");
    return {
      type: "workspace.document-edit",
      sessionId,
      path,
      content: value.content,
      expectedRevision: value.expectedRevision as string | null,
      idempotencyKey: key,
    };
  }
  if (value.type === "session.branch") {
    const sessionId = text(value.sessionId, "sessionId", 160),
      key = idempotencyKey(value.idempotencyKey);
    if (value.seq !== undefined) {
      if (
        typeof value.seq !== "number" ||
        !Number.isSafeInteger(value.seq) ||
        value.seq < 1
      )
        invalid("seq must be a positive integer");
      return {
        type: "session.branch",
        sessionId,
        seq: value.seq,
        idempotencyKey: key,
      };
    }
    return { type: "session.branch", sessionId, idempotencyKey: key };
  }
  if (value.type === "session.export") {
    const sessionId = text(value.sessionId, "sessionId", 160);
    if (
      value.kind !== "ledger" &&
      value.kind !== "chat" &&
      value.kind !== "document" &&
      value.kind !== "share"
    )
      invalid("kind must be ledger, chat, document or share");
    const documentPath = optionalText(value.documentPath, "documentPath", 400);
    if (value.kind === "document" && documentPath === undefined)
      invalid(
        "document exports carry the document path, the server never guesses which document",
      );
    if (value.kind !== "document" && documentPath !== undefined)
      invalid("documentPath only rides document exports");
    const confirmedShareDigest = optionalText(
      value.confirmedShareDigest,
      "confirmedShareDigest",
      160,
    );
    if (value.kind === "share" && confirmedShareDigest === undefined)
      invalid(
        "share exports carry the confirmed share digest, the server never exports an unconfirmed preview",
      );
    if (value.kind !== "share" && confirmedShareDigest !== undefined)
      invalid("confirmedShareDigest only rides share exports");
    return {
      type: "session.export",
      kind: value.kind,
      sessionId,
      ...(documentPath === undefined ? {} : { documentPath }),
      ...(confirmedShareDigest === undefined ? {} : { confirmedShareDigest }),
      idempotencyKey: idempotencyKey(value.idempotencyKey),
    };
  }
  if (value.type === "view.select") {
    const view = TUI_VIEWS.find((candidate) => candidate === value.view);
    if (!view) invalid("view is not a protocol view");
    return { type: "view.select", view };
  }
  invalid(`unknown type ${value.type}`);
}

function invalidProtocolMessage(message: string): never {
  throw new Error(`Invalid TUI protocol message: ${message}`);
}

function wireRecord(value: unknown, field: string): Record<string, unknown> {
  if (!isRecord(value)) invalidProtocolMessage(`${field} must be an object`);
  return value;
}

function wireText(value: unknown, field: string, max = 4096): string {
  if (typeof value !== "string")
    invalidProtocolMessage(`${field} must be a string`);
  if (!value.trim()) invalidProtocolMessage(`${field} must not be empty`);
  if (value.length > max)
    invalidProtocolMessage(`${field} exceeds ${max} characters`);
  return value;
}

function wireInteger(value: unknown, field: string, minimum = 0): number {
  if (typeof value !== "number" || !Number.isInteger(value) || value < minimum)
    invalidProtocolMessage(`${field} must be an integer at least ${minimum}`);
  return value;
}

function wireArray(value: unknown, field: string): readonly unknown[] {
  if (!Array.isArray(value))
    invalidProtocolMessage(`${field} must be an array`);
  return value;
}

function wireSession(value: unknown, field: string): void {
  const session = wireRecord(value, field);
  wireText(session.id, `${field}.id`, 160);
  wireText(session.workspace, `${field}.workspace`, 240);
  if (session.effort !== undefined && (typeof session.effort !== "string" || !["low","medium","high","enabled","disabled"].includes(session.effort)))
    invalid("Invalid session effort");
  wireText(session.model, `${field}.model`, 240);
  if (session.title !== undefined)
    wireText(session.title, `${field}.title`, 160);
  for (const flag of ["archived", "pinned"] as const)
    if (session[flag] !== undefined && typeof session[flag] !== "boolean")
      invalidProtocolMessage(`${field}.${flag} must be a boolean`);
  if (session.tags !== undefined) {
    const tags = wireArray(session.tags, `${field}.tags`);
    if (tags.length > 20)
      invalidProtocolMessage(`${field}.tags holds at most 20 entries`);
    tags.forEach((tag, index) => {
      if (typeof tag !== "string" || (tag as string).length > 40)
        invalidProtocolMessage(
          `${field}.tags.${index} must be a string of at most 40 characters`,
        );
    });
  }
  // F4: the remaining declared optional fields validate to their shapes.
  if (session.state !== undefined)
    wireText(session.state, `${field}.state`, 80);
  if (session.provider !== undefined)
    wireText(session.provider, `${field}.provider`, 120);
  if (session.runId !== undefined)
    wireText(session.runId, `${field}.runId`, 160);
  if (session.parentId !== undefined)
    wireText(session.parentId, `${field}.parentId`, 160);
  if (session.project !== undefined)
    wireText(session.project, `${field}.project`, 400);
  if (session.agent !== undefined)
    wireText(session.agent, `${field}.agent`, 160);
  if (session.contextMessages !== undefined)
    wireInteger(session.contextMessages, `${field}.contextMessages`);
  wireText(session.status, `${field}.status`, 80);
  wireInteger(session.continuationCount, `${field}.continuationCount`);
  wireInteger(session.runTokenCount, `${field}.runTokenCount`);
}

function wireTranscriptEvent(value: unknown, field: string): void {
  const event = wireRecord(value, field);
  wireInteger(event.seq, `${field}.seq`, 1);
  wireText(event.at, `${field}.at`, 80);
  wireText(event.kind, `${field}.kind`, 80);
  if (typeof event.text !== "string")
    invalidProtocolMessage(`${field}.text must be a string`);
  // F4 (security review 2026-12-01): the cap is generous by design, it
  // protects the client from server defects, never legitimate content.
  // User prompts cap at 32000 chars; provider output rows have no hard
  // system bound, so the cap sits at 1 MiB: two orders past anything a
  // real event carries, low enough that a defect producing unbounded text
  // fails here in-process rather than at the client's allocator. The
  // correct response to a legitimate event exceeding this is raising the
  // cap to match the real bound, never truncation, because a cut row is
  // a lie about what the transcript holds.
  if ((event.text as string).length > 1024 * 1024)
    invalidProtocolMessage(`${field}.text exceeds the 1 MiB wire cap`);
  // Declared optional fields validated to their type shapes; absent stays
  // absent, present must be what the type claims.
  if (event.id !== undefined) wireText(event.id, `${field}.id`, 160);
  if (event.sessionId !== undefined)
    wireText(event.sessionId, `${field}.sessionId`, 160);
  if (event.runId !== undefined) wireText(event.runId, `${field}.runId`, 160);
  if (event.type !== undefined) wireText(event.type, `${field}.type`, 120);
  if (event.schemaVersion !== undefined)
    wireInteger(event.schemaVersion, `${field}.schemaVersion`, 1);
  // payload is deliberately unexamined beyond record-ness: it is the
  // structured catch-all whose shapes belong to each kind, and a closed
  // validation here would reject kinds added after this codec version ,
  // exactly the forward-compat the envelope versioning exists to allow.
  if (event.payload !== undefined && !isRecord(event.payload))
    invalidProtocolMessage(`${field}.payload must be an object`);
}

function wireTranscriptPage(value: unknown, field: string): void {
  const page = wireRecord(value, field);
  wireText(page.sessionId, `${field}.sessionId`, 160);
  wireArray(page.events, `${field}.events`).forEach((event, index) =>
    wireTranscriptEvent(event, `${field}.events.${index}`),
  );
  wireInteger(page.latestSeq, `${field}.latestSeq`);
  wireInteger(page.oldestSeq, `${field}.oldestSeq`);
  if (typeof page.hasMore !== "boolean")
    invalidProtocolMessage(`${field}.hasMore must be a boolean`);
  if (page.nextBeforeSeq !== null && page.nextBeforeSeq !== undefined)
    wireInteger(page.nextBeforeSeq, `${field}.nextBeforeSeq`, 1);
}

function wireUsage(value: unknown, field: string): void {
  const usage = wireRecord(value, field);
  wireInteger(usage.contextMessages, `${field}.contextMessages`);
  wireInteger(usage.runTokenCount, `${field}.runTokenCount`);
  for (const key of ["promptTokens", "completionTokens", "totalTokens"])
    if (usage[key] !== undefined) wireInteger(usage[key], `${field}.${key}`);
  if (
    usage.cost !== undefined &&
    (typeof usage.cost !== "number" || !Number.isFinite(usage.cost))
  )
    invalidProtocolMessage(`${field}.cost must be finite`);
}

function wireApproval(value: unknown, field: string): void {
  const approval = wireRecord(value, field);
  wireText(approval.holdId, `${field}.holdId`, 256);
  if (approval.sessionId !== undefined)
    wireText(approval.sessionId, `${field}.sessionId`, 160);
  try {
    tuiApprovalSummary(approval as TuiApprovalInput);
  } catch (error) {
    invalidProtocolMessage(
      `${field}.${error instanceof Error ? error.message : String(error)}`,
    );
  }
}

function wireProvider(value: unknown, field: string): void {
  const provider = wireRecord(value, field);
  if (
    !["ready", "setup-required", "rate-limited", "unavailable"].includes(
      String(provider.status),
    )
  )
    invalidProtocolMessage(`${field}.status is not a protocol provider status`);
  if (provider.providerId !== undefined)
    wireText(provider.providerId, `${field}.providerId`, 200);
  if (provider.model !== undefined)
    wireText(provider.model, `${field}.model`, 240);
  if (provider.detail !== undefined)
    wireText(provider.detail, `${field}.detail`, 1000);
}

function wireSnapshot(value: unknown, field: string): void {
  const snapshot = wireRecord(value, field);
  if (snapshot.version !== TUI_PROTOCOL_VERSION)
    invalidProtocolMessage(`${field}.version must be ${TUI_PROTOCOL_VERSION}`);
  if (snapshot.session !== undefined)
    wireSession(snapshot.session, `${field}.session`);
  wireArray(snapshot.sessions, `${field}.sessions`).forEach((session, index) =>
    wireSession(session, `${field}.sessions.${index}`),
  );
  if (snapshot.transcript !== undefined)
    wireTranscriptPage(snapshot.transcript, `${field}.transcript`);
  wireArray(snapshot.approvals, `${field}.approvals`).forEach(
    (approval, index) => wireApproval(approval, `${field}.approvals.${index}`),
  );
  wireProvider(snapshot.provider, `${field}.provider`);
  if (snapshot.usage !== undefined) wireUsage(snapshot.usage, `${field}.usage`);
  wireArray(snapshot.palette, `${field}.palette`).forEach((command, index) => {
    const row = wireRecord(command, `${field}.palette.${index}`);
    wireText(row.command, `${field}.palette.${index}.command`, 200);
    wireText(row.description, `${field}.palette.${index}.description`, 500);
  });
  wireArray(snapshot.diagnostics, `${field}.diagnostics`).forEach(
    (diagnostic, index) =>
      wireText(diagnostic, `${field}.diagnostics.${index}`, 1000),
  );
  if (snapshot.projectOffer !== undefined) {
    const offer = wireRecord(snapshot.projectOffer, `${field}.projectOffer`);
    wireText(offer.root, `${field}.projectOffer.root`, 1000);
    wireArray(offer.skills, `${field}.projectOffer.skills`).forEach(
      (skill, index) =>
        wireText(skill, `${field}.projectOffer.skills.${index}`, 200),
    );
    wireArray(offer.drifted, `${field}.projectOffer.drifted`).forEach(
      (drift, index) => {
        const row = wireRecord(drift, `${field}.projectOffer.drifted.${index}`);
        wireText(row.id, `${field}.projectOffer.drifted.${index}.id`, 200);
        wireText(
          row.lockedHash,
          `${field}.projectOffer.drifted.${index}.lockedHash`,
          200,
        );
        wireText(
          row.actualHash,
          `${field}.projectOffer.drifted.${index}.actualHash`,
          200,
        );
      },
    );
    wireText(offer.sandbox, `${field}.projectOffer.sandbox`, 500);
  }
  if (snapshot.modelCatalog !== undefined) {
    wireArray(snapshot.modelCatalog, `${field}.modelCatalog`).forEach(
      (provider, index) => {
        const row = wireRecord(provider, `${field}.modelCatalog.${index}`);
        wireText(row.id, `${field}.modelCatalog.${index}.id`, 200);
        wireText(row.name, `${field}.modelCatalog.${index}.name`, 200);
        if (typeof row.attached !== "boolean")
          invalidProtocolMessage(
            `${field}.modelCatalog.${index}.attached must be a boolean`,
          );
        if (
          row.catalogStatus !== "ready" &&
          row.catalogStatus !== "unavailable" &&
          row.catalogStatus !== "idle"
        )
          invalidProtocolMessage(
            `${field}.modelCatalog.${index}.catalogStatus is not a protocol status`,
          );
        wireArray(row.models, `${field}.modelCatalog.${index}.models`).forEach(
          (model, modelIndex) => {
            const entry = wireRecord(
              model,
              `${field}.modelCatalog.${index}.models.${modelIndex}`,
            );
            wireText(
              entry.id,
              `${field}.modelCatalog.${index}.models.${modelIndex}.id`,
              200,
            );
            wireText(
              entry.name,
              `${field}.modelCatalog.${index}.models.${modelIndex}.name`,
              200,
            );
            if (
              entry.contextWindow !== undefined &&
              (!Number.isInteger(entry.contextWindow) ||
                (entry.contextWindow as number) < 1)
            )
              invalidProtocolMessage(
                `${field}.modelCatalog.${index}.models.${modelIndex}.contextWindow must be a positive integer`,
              );
            if (entry.capabilities !== undefined)
              wireArray(
                entry.capabilities,
                `${field}.modelCatalog.${index}.models.${modelIndex}.capabilities`,
              ).forEach((capability, capIndex) =>
                wireText(
                  capability,
                  `${field}.modelCatalog.${index}.models.${modelIndex}.capabilities.${capIndex}`,
                  100,
                ),
              );
          },
        );
      },
    );
  }
  if (snapshot.usagePanel !== undefined) {
    const panel = wireRecord(snapshot.usagePanel, `${field}.usagePanel`);
    wireArray(panel.records, `${field}.usagePanel.records`).forEach(
      (record, index) => {
        const row = wireRecord(record, `${field}.usagePanel.records.${index}`);
        wireText(row.at, `${field}.usagePanel.records.${index}.at`, 60);
        if (
          typeof row.seq !== "number" ||
          !Number.isInteger(row.seq) ||
          row.seq < 0
        )
          invalidProtocolMessage(
            `${field}.usagePanel.records.${index}.seq must be a non-negative integer`,
          );
      },
    );
  }
  if (snapshot.ledger !== undefined) {
    wireArray(snapshot.ledger, `${field}.ledger`).forEach((chain, index) => {
      const row = wireRecord(chain, `${field}.ledger.${index}`);
      wireText(row.workspace, `${field}.ledger.${index}.workspace`, 200);
      wireText(row.head, `${field}.ledger.${index}.head`, 200);
      wireArray(row.records, `${field}.ledger.${index}.records`).forEach(
        (record, recordIndex) => {
          const entry = wireRecord(
            record,
            `${field}.ledger.${index}.records.${recordIndex}`,
          );
          wireText(
            entry.id,
            `${field}.ledger.${index}.records.${recordIndex}.id`,
            240,
          );
          wireText(
            entry.hash,
            `${field}.ledger.${index}.records.${recordIndex}.hash`,
            200,
          );
          if (
            entry.status !== "verified" &&
            entry.status !== "corrupt" &&
            entry.status !== "unverified"
          )
            invalidProtocolMessage(
              `${field}.ledger.${index}.records.${recordIndex}.status must be verified, corrupt or unverified`,
            );
        },
      );
    });
  }
  if (snapshot.learned !== undefined) {
    const panel = wireRecord(snapshot.learned, `${field}.learned`);
    wireArray(panel.rules, `${field}.learned.rules`).forEach((rule, index) => {
      const row = wireRecord(rule, `${field}.learned.rules.${index}`);
      wireText(
        row.workspaceId8,
        `${field}.learned.rules.${index}.workspaceId8`,
        40,
      );
      wireText(row.tool, `${field}.learned.rules.${index}.tool`, 240);
      wireText(row.klass, `${field}.learned.rules.${index}.klass`, 240);
      wireText(row.decision, `${field}.learned.rules.${index}.decision`, 60);
      if (typeof row.rationale !== "string")
        invalidProtocolMessage(
          `${field}.learned.rules.${index}.rationale must be a string`,
        );
      wireInteger(row.repeats, `${field}.learned.rules.${index}.repeats`, 1);
      wireArray(row.seqs, `${field}.learned.rules.${index}.seqs`).forEach(
        (seq, seqIndex) =>
          wireInteger(
            seq,
            `${field}.learned.rules.${index}.seqs.${seqIndex}`,
            1,
          ),
      );
    });
    wireInteger(panel.totalRules, `${field}.learned.totalRules`);
    wireArray(panel.workspaces, `${field}.learned.workspaces`).forEach(
      (workspace, index) => {
        const row = wireRecord(
          workspace,
          `${field}.learned.workspaces.${index}`,
        );
        wireText(
          row.workspaceId8,
          `${field}.learned.workspaces.${index}.workspaceId8`,
          40,
        );
        wireInteger(
          row.verified,
          `${field}.learned.workspaces.${index}.verified`,
        );
        if (typeof row.zeroState !== "string")
          invalidProtocolMessage(
            `${field}.learned.workspaces.${index}.zeroState must be a string`,
          );
      },
    );
    wireInteger(panel.verifiedCount, `${field}.learned.verifiedCount`);
    const scores = wireRecord(panel.scores, `${field}.learned.scores`);
    wireText(scores.verdict, `${field}.learned.scores.verdict`, 60);
    wireArray(scores.reasons, `${field}.learned.scores.reasons`).forEach(
      (reason, index) =>
        wireText(reason, `${field}.learned.scores.reasons.${index}`, 400),
    );
    wireInteger(scores.caseCount, `${field}.learned.scores.caseCount`);
    wireArray(scores.unmeasured, `${field}.learned.scores.unmeasured`).forEach(
      (key, index) =>
        wireText(key, `${field}.learned.scores.unmeasured.${index}`, 120),
    );
    if (scores.rollbackCandidate !== undefined)
      wireText(
        scores.rollbackCandidate,
        `${field}.learned.scores.rollbackCandidate`,
        400,
      );
  }
  if (snapshot.documents !== undefined) {
    const panel = wireRecord(snapshot.documents, `${field}.documents`);
    wireText(panel.workspace, `${field}.documents.workspace`, 200);
    wireArray(panel.files, `${field}.documents.files`).forEach(
      (file, index) => {
        const row = wireRecord(file, `${field}.documents.files.${index}`);
        wireText(row.path, `${field}.documents.files.${index}.path`, 400);
        wireText(
          row.digestShort,
          `${field}.documents.files.${index}.digestShort`,
          40,
        );
      },
    );
    wireArray(panel.operations, `${field}.documents.operations`).forEach(
      (operation, index) => {
        const row = wireRecord(
          operation,
          `${field}.documents.operations.${index}`,
        );
        wireText(row.id, `${field}.documents.operations.${index}.id`, 240);
        wireText(row.path, `${field}.documents.operations.${index}.path`, 400);
        wireText(row.at, `${field}.documents.operations.${index}.at`, 60);
        wireText(
          row.digestShort,
          `${field}.documents.operations.${index}.digestShort`,
          40,
        );
        if (
          row.kind !== "write" &&
          row.kind !== "delete" &&
          row.kind !== "undo"
        )
          invalidProtocolMessage(
            `${field}.documents.operations.${index}.kind must be write, delete or undo`,
          );
        if (
          row.recoverable !== "recoverable" &&
          row.recoverable !== "kept" &&
          row.recoverable !== "already-undone"
        )
          invalidProtocolMessage(
            `${field}.documents.operations.${index}.recoverable must be recoverable, kept or already-undone`,
          );
        if (row.diff !== undefined)
          wireArray(row.diff, `${field}.documents.operations.${index}.diff`);
      },
    );
  }
  if (snapshot.settings !== undefined) {
    const panel = wireRecord(snapshot.settings, `${field}.settings`);
    wireArray(panel.numeric, `${field}.settings.numeric`).forEach(
      (row, index) => {
        const entry = wireRecord(row, `${field}.settings.numeric.${index}`);
        wireText(entry.key, `${field}.settings.numeric.${index}.key`, 80);
        wireText(entry.label, `${field}.settings.numeric.${index}.label`, 200);
        wireText(entry.icon, `${field}.settings.numeric.${index}.icon`, 16);
      },
    );
    wireArray(panel.text, `${field}.settings.text`).forEach((row, index) => {
      const entry = wireRecord(row, `${field}.settings.text.${index}`);
      wireText(entry.key, `${field}.settings.text.${index}.key`, 80);
      wireText(entry.label, `${field}.settings.text.${index}.label`, 200);
      // Empty is the legitimate unset selection, wireText's non-empty rule
      // would reject the honest default state, so the value validates as a
      // bounded string only.
      const value = entry.value;
      if (typeof value !== "string")
        invalidProtocolMessage(
          `${field}.settings.text.${index}.value must be a string`,
        );
      if ((value as string).length > 200)
        invalidProtocolMessage(
          `${field}.settings.text.${index}.value exceeds 200 characters`,
        );
    });
    // Optional additive field: absent on older servers, a bounded string
    // when present. The empty string is not a level, so it is refused.
    if (panel.preset !== undefined)
      wireText(panel.preset, `${field}.settings.preset`, 40);
  }
  if (snapshot.runs !== undefined) {
    const panel = wireRecord(snapshot.runs, `${field}.runs`);
    if (
      typeof panel.total !== "number" ||
      !Number.isInteger(panel.total) ||
      (panel.total as number) < 0
    )
      invalidProtocolMessage(
        `${field}.runs.total must be a non-negative integer`,
      );
    if (
      typeof panel.shown !== "number" ||
      !Number.isInteger(panel.shown) ||
      (panel.shown as number) < 0
    )
      invalidProtocolMessage(
        `${field}.runs.shown must be a non-negative integer`,
      );
    wireArray(panel.rows, `${field}.runs.rows`).forEach((row, index) => {
      const entry = wireRecord(row, `${field}.runs.rows.${index}`);
      wireText(entry.runId, `${field}.runs.rows.${index}.runId`, 240);
      wireText(entry.sessionId, `${field}.runs.rows.${index}.sessionId`, 240);
      wireText(entry.model, `${field}.runs.rows.${index}.model`, 200);
      wireText(entry.status, `${field}.runs.rows.${index}.status`, 80);
      wireText(entry.createdAt, `${field}.runs.rows.${index}.createdAt`, 60);
      if (!TUI_RUN_STATES.includes(entry.state as TuiRunState))
        invalidProtocolMessage(
          `${field}.runs.rows.${index}.state is not a protocol run state`,
        );
      if (typeof entry.reconcileRequired !== "boolean")
        invalidProtocolMessage(
          `${field}.runs.rows.${index}.reconcileRequired must be a boolean`,
        );
      if (
        entry.progress !== null &&
        (typeof entry.progress !== "number" ||
          !Number.isFinite(entry.progress as number))
      )
        invalidProtocolMessage(
          `${field}.runs.rows.${index}.progress must be a finite number or null`,
        );
      if (
        entry.durationMs !== null &&
        (typeof entry.durationMs !== "number" ||
          !Number.isFinite(entry.durationMs as number) ||
          (entry.durationMs as number) < 0)
      )
        invalidProtocolMessage(
          `${field}.runs.rows.${index}.durationMs must be a non-negative number or null`,
        );
      if (
        typeof entry.steps !== "number" ||
        !Number.isInteger(entry.steps) ||
        (entry.steps as number) < 0
      )
        invalidProtocolMessage(
          `${field}.runs.rows.${index}.steps must be a non-negative integer`,
        );
    });
  }
  if (snapshot.health !== undefined) {
    const panel = wireRecord(snapshot.health, `${field}.health`);
    wireArray(panel.checks, `${field}.health.checks`).forEach((row, index) => {
      const entry = wireRecord(row, `${field}.health.checks.${index}`);
      wireText(entry.name, `${field}.health.checks.${index}.name`, 120);
      wireText(entry.area, `${field}.health.checks.${index}.area`, 80);
      // detail is never empty: wireText enforces non-empty by contract,
      // a check that cannot explain itself names nothing to act on.
      wireText(entry.detail, `${field}.health.checks.${index}.detail`, 300);
      if (!TUI_HEALTH_STATES.includes(entry.state as TuiHealthState))
        invalidProtocolMessage(
          `${field}.health.checks.${index}.state is not a protocol health state`,
        );
      if (entry.remedy !== undefined)
        wireText(entry.remedy, `${field}.health.checks.${index}.remedy`, 240);
    });
  }
  if (snapshot.tools !== undefined) {
    const panel = wireRecord(snapshot.tools, `${field}.tools`);
    if (!TUI_TOOLS_SCOPES.includes(panel.scope as TuiToolsScope))
      invalidProtocolMessage(
        `${field}.tools.scope is not a protocol tools scope`,
      );
    wireArray(panel.rows, `${field}.tools.rows`).forEach((row, index) => {
      const entry = wireRecord(row, `${field}.tools.rows.${index}`);
      wireText(entry.id, `${field}.tools.rows.${index}.id`, 400);
      wireText(entry.name, `${field}.tools.rows.${index}.name`, 200);
      // description may honestly be empty (tools without docs), unlike
      // every other wire text field: presence-shaped, never non-empty.
      if (
        typeof entry.description !== "string" ||
        entry.description.length > 2000
      )
        invalidProtocolMessage(
          `${field}.tools.rows.${index}.description must be a bounded string`,
        );
      wireText(entry.source, `${field}.tools.rows.${index}.source`, 200);
      wireText(entry.klass, `${field}.tools.rows.${index}.klass`, 80);
      if (typeof entry.capturedUndo !== "boolean")
        invalidProtocolMessage(
          `${field}.tools.rows.${index}.capturedUndo must be a boolean`,
        );
      if (typeof entry.schemaTruncated !== "boolean")
        invalidProtocolMessage(
          `${field}.tools.rows.${index}.schemaTruncated must be a boolean`,
        );
      if (entry.inputSchema !== undefined) {
        if (
          typeof entry.inputSchema !== "object" ||
          entry.inputSchema === null ||
          Array.isArray(entry.inputSchema)
        )
          invalidProtocolMessage(
            `${field}.tools.rows.${index}.inputSchema must be an object when present`,
          );
        // The schema is operator documentation the server already bounded
        // at serialization time; the wire validates shape and size, never
        // schema semantics.
        if (JSON.stringify(entry.inputSchema).length > 8192)
          invalidProtocolMessage(
            `${field}.tools.rows.${index}.inputSchema exceeds the wire bound`,
          );
      }
    });
  }
  if (snapshot.memory !== undefined) {
    const panel = wireRecord(snapshot.memory, `${field}.memory`);
    wireInteger(panel.conversations, `${field}.memory.conversations`);
    wireInteger(panel.events, `${field}.memory.events`);
    wireInteger(panel.documents, `${field}.memory.documents`);
    wireArray(panel.rows, `${field}.memory.rows`).forEach((row, index) => {
      const entry = wireRecord(row, `${field}.memory.rows.${index}`);
      wireText(entry.sessionId, `${field}.memory.rows.${index}.sessionId`, 120);
      wireInteger(entry.events, `${field}.memory.rows.${index}.events`);
      wireText(entry.status, `${field}.memory.rows.${index}.status`, 60);
    });
  }
  if (snapshot.context !== undefined) {
    const panel = wireRecord(snapshot.context, `${field}.context`);
    wireText(panel.sessionId, `${field}.context.sessionId`, 120);
    wireInteger(
      panel.transcriptMessages,
      `${field}.context.transcriptMessages`,
    );
    if (panel.contextMessages !== undefined)
      wireInteger(panel.contextMessages, `${field}.context.contextMessages`);
    if (panel.cumulativeTokens !== undefined)
      wireInteger(panel.cumulativeTokens, `${field}.context.cumulativeTokens`);
    if (panel.documentsCount !== undefined)
      wireInteger(panel.documentsCount, `${field}.context.documentsCount`);
    if (panel.files !== undefined)
      wireArray(panel.files, `${field}.context.files`).forEach(
        (file, index) => {
          const entry = wireRecord(file, `${field}.context.files.${index}`);
          wireText(entry.path, `${field}.context.files.${index}.path`, 400);
          wireInteger(entry.bytes, `${field}.context.files.${index}.bytes`);
        },
      );
    if (panel.filesTotal !== undefined)
      wireInteger(panel.filesTotal, `${field}.context.filesTotal`);
    wireArray(panel.agentProfiles, `${field}.context.agentProfiles`).forEach(
      (profile, index) =>
        wireText(profile, `${field}.context.agentProfiles.${index}`, 200),
    );
    if (panel.contextLimitTokens !== undefined)
      wireInteger(
        panel.contextLimitTokens,
        `${field}.context.contextLimitTokens`,
      );
    if (panel.contextLimitProfile !== undefined)
      wireText(
        panel.contextLimitProfile,
        `${field}.context.contextLimitProfile`,
        120,
      );
  }
  if (snapshot.policy !== undefined) {
    const panel = wireRecord(snapshot.policy, `${field}.policy`);
    wireArray(panel.rows, `${field}.policy.rows`).forEach((row, index) => {
      const entry = wireRecord(row, `${field}.policy.rows.${index}`);
      wireText(entry.id, `${field}.policy.rows.${index}.id`, 240);
      wireText(entry.name, `${field}.policy.rows.${index}.name`, 240);
      if (typeof entry.builtin !== "boolean")
        invalidProtocolMessage(
          `${field}.policy.rows.${index}.builtin must be a boolean`,
        );
      if (
        entry.consentState !== "staged" &&
        entry.consentState !== "probed" &&
        entry.consentState !== "confirmed"
      )
        invalidProtocolMessage(
          `${field}.policy.rows.${index}.consentState must be staged, probed or confirmed`,
        );
      wireInteger(entry.toolCount, `${field}.policy.rows.${index}.toolCount`);
    });
    wireInteger(panel.staged, `${field}.policy.staged`);
    wireInteger(panel.probed, `${field}.policy.probed`);
    wireInteger(panel.confirmed, `${field}.policy.confirmed`);
  }
  if (snapshot.projects !== undefined) {
    const panel = wireRecord(snapshot.projects, `${field}.projects`);
    wireArray(panel.rows, `${field}.projects.rows`).forEach((row, index) => {
      const entry = wireRecord(row, `${field}.projects.rows.${index}`);
      wireText(entry.id, `${field}.projects.rows.${index}.id`, 240);
      wireText(entry.name, `${field}.projects.rows.${index}.name`, 240);
      wireText(entry.root, `${field}.projects.rows.${index}.root`, 400);
      wireText(
        entry.updatedAt,
        `${field}.projects.rows.${index}.updatedAt`,
        80,
      );
    });
    wireInteger(panel.total, `${field}.projects.total`);
  }
  if (snapshot.sessionCreateInput !== undefined) {
    const input = wireRecord(
      snapshot.sessionCreateInput,
      `${field}.sessionCreateInput`,
    );
    if (input.agents !== undefined)
      wireArray(input.agents, `${field}.sessionCreateInput.agents`).forEach(
        (row, index) => {
          const entry = wireRecord(
            row,
            `${field}.sessionCreateInput.agents.${index}`,
          );
          wireText(
            entry.id,
            `${field}.sessionCreateInput.agents.${index}.id`,
            240,
          );
          wireText(
            entry.description,
            `${field}.sessionCreateInput.agents.${index}.description`,
            500,
          );
        },
      );
    if (input.projects !== undefined)
      wireArray(input.projects, `${field}.sessionCreateInput.projects`).forEach(
        (row, index) => {
          const entry = wireRecord(
            row,
            `${field}.sessionCreateInput.projects.${index}`,
          );
          wireText(
            entry.id,
            `${field}.sessionCreateInput.projects.${index}.id`,
            240,
          );
          wireText(
            entry.name,
            `${field}.sessionCreateInput.projects.${index}.name`,
            240,
          );
          wireText(
            entry.root,
            `${field}.sessionCreateInput.projects.${index}.root`,
            400,
          );
          wireText(
            entry.updatedAt,
            `${field}.sessionCreateInput.projects.${index}.updatedAt`,
            80,
          );
        },
      );
  }
}

function wireServerEvent(event: Record<string, unknown>): void {
  const type = wireText(event.type, "event.type", 80);
  if (type === "snapshot") {
    wireSnapshot(event.snapshot, "event.snapshot");
    return;
  }
  if (type === "transcript.appended") {
    wireText(event.sessionId, "event.sessionId", 160);
    wireTranscriptEvent(event.event, "event.event");
    return;
  }
  if (type === "transcript.paged") {
    wireTranscriptPage(event.page, "event.page");
    return;
  }
  if (type === "session.updated") {
    wireSession(event.session, "event.session");
    return;
  }
  if (type === "approval.changed") {
    wireApproval(event.approval, "event.approval");
    return;
  }
  if (type === "provider.signin") {
    wireText(event.url, "event.url", 4096);
    return;
  }
  if (type === "provider.changed") {
    wireProvider(event.provider, "event.provider");
    return;
  }
  if (type === "intent.accepted") {
    wireText(event.idempotencyKey, "event.idempotencyKey", 128);
    return;
  }
  if (type === "intent.rejected") {
    if (event.idempotencyKey !== undefined)
      wireText(event.idempotencyKey, "event.idempotencyKey", 128);
    const error = wireRecord(event.error, "event.error");
    wireText(error.code, "event.error.code", 120);
    wireText(error.message, "event.error.message", 1000);
    return;
  }
  if (type === "project.reviewed") {
    wireText(event.message, "event.message", 65536);
    if (event.token !== undefined) wireText(event.token, "event.token", 36);
    if (event.recovery !== undefined && typeof event.recovery!=="boolean") invalidProtocolMessage("Invalid recovery marker");
    if (event.undo !== undefined && typeof event.undo!=="boolean") invalid("Invalid undo marker");
    if (event.allToken !== undefined) wireText(event.allToken, "event.allToken", 36);
    return;
  }
  if (type === "diagnostic") {
    wireText(event.message, "event.message", 1000);
    return;
  }
  if (type === "workspace.undo-preview-result") {
    const result = wireRecord(event.result, "event.result");
    wireText(result.operationId, "event.result.operationId", 240);
    wireText(result.path, "event.result.path", 400);
    if (typeof result.canApply !== "boolean")
      invalidProtocolMessage("event.result.canApply must be a boolean");
    if (result.reason !== undefined)
      wireText(result.reason, "event.result.reason", 500);
    wireArray(result.diff, "event.result.diff").forEach((line, index) => {
      if (typeof line !== "string")
        invalidProtocolMessage(`event.result.diff.${index} must be a string`);
    });
    if (
      result.diffTruncated !== undefined &&
      typeof result.diffTruncated !== "boolean"
    )
      invalidProtocolMessage("event.result.diffTruncated must be a boolean");
    const digest = result.previewDigest;
    if (typeof digest !== "string" || !/^[0-9a-f]{64}$/.test(digest))
      invalidProtocolMessage(
        "event.result.previewDigest must be a 64-character lowercase hex sha256",
      );
    return;
  }
  if (type === "harness.admin-result") {
    const result = wireRecord(event.result, "event.result");
    wireText(result.sessionId, "event.result.sessionId", 160);
    wireText(result.notice, "event.result.notice", 500);
    if (wireArray(result.items, "event.result.items").length > 20)
      invalidProtocolMessage("event.result.items holds at most 20 proposals");
    return;
  }
  if (type === "session.compact-result") {
    const result = wireRecord(event.result, "event.result");
    wireText(result.sessionId, "event.result.sessionId", 160);
    wireInteger(result.omittedMessageCount, "event.result.omittedMessageCount");
    wireText(result.createdAt, "event.result.createdAt", 80);
    const ids = wireArray(
      result.retainedMessageIds,
      "event.result.retainedMessageIds",
    );
    if (ids.length > 50)
      invalidProtocolMessage(
        "event.result.retainedMessageIds holds at most 50 entries",
      );
    ids.forEach((id, index) => {
      if (typeof id !== "string")
        invalidProtocolMessage(
          `event.result.retainedMessageIds.${index} must be a string`,
        );
    });
    wireInteger(result.retainedCount, "event.result.retainedCount");
    if (typeof result.retainedTruncated !== "boolean")
      invalidProtocolMessage(
        "event.result.retainedTruncated must be a boolean",
      );
    if (
      typeof result.summary !== "string" ||
      (result.summary as string).length > 2000
    )
      invalidProtocolMessage(
        "event.result.summary must be a string of at most 2000 characters",
      );
    if (typeof result.summaryTruncated !== "boolean")
      invalidProtocolMessage("event.result.summaryTruncated must be a boolean");
    return;
  }
  if (type === "workspace.recovery-plan-result") {
    const result = wireRecord(event.result, "event.result");
    wireText(result.jobId, "event.result.jobId", 160);
    wireText(result.planDigest, "event.result.planDigest", 160);
    wireInteger(result.boundarySequence, "event.result.boundarySequence");
    wireInteger(result.stepCount, "event.result.stepCount");
    wireInteger(result.residualCount, "event.result.residualCount");
    if (
      typeof result.stepsTruncated !== "boolean" ||
      typeof result.residualsTruncated !== "boolean"
    )
      invalidProtocolMessage("event.result truncation flags must be boolean");
    return;
  }
  if (type === "workspace.recovery-outcome") {
    const result = wireRecord(event.result, "event.result");
    wireText(result.jobId, "event.result.jobId", 160);
    wireText(result.status, "event.result.status", 80);
    return;
  }
  if (type === "workspace.recovery-status-result") {
    const result = wireRecord(event.result, "event.result");
    wireText(result.jobId, "event.result.jobId", 160);
    if (result.shape !== "plan" && result.shape !== "result")
      invalidProtocolMessage("event.result.shape is not plan or result");
    wireText(result.detailJson, "event.result.detailJson", 262144);
    return;
  }
  if (type === "workspace.document-content") {
    const result = wireRecord(event.result, "event.result");
    wireText(result.path, "event.result.path", 240);
    // Content rides within the workspace's own 256 kB file bound; the wire
    // carries the document, never a truncation of it.
    if (
      typeof result.content !== "string" ||
      (result.content as string).length > 256_000
    )
      invalidProtocolMessage(
        "event.result.content must be a string within the workspace file bound",
      );
    wireText(result.revision, "event.result.revision", 160);
    return;
  }
  if (type === "documents.diff-result") {
    const result = wireRecord(event.result, "event.result");
    wireText(result.operationId, "event.result.operationId", 240);
    wireText(result.path, "event.result.path", 400);
    if (
      result.kind !== "write" &&
      result.kind !== "delete" &&
      result.kind !== "undo"
    )
      invalidProtocolMessage("event.result.kind must be write, delete or undo");
    // Both sides ride within the workspace's own 256 kB per-side file
    // bound exactly like document-content; combined oversize refuses at
    // the source, so anything crossing the wire is complete.
    if (
      typeof result.before !== "string" ||
      (result.before as string).length > 256_000
    )
      invalidProtocolMessage(
        "event.result.before must be a string within the workspace file bound",
      );
    if (
      typeof result.after !== "string" ||
      (result.after as string).length > 256_000
    )
      invalidProtocolMessage(
        "event.result.after must be a string within the workspace file bound",
      );
    return;
  }
  if (type === "session.branched") {
    const result = wireRecord(event.result, "event.result");
    wireText(result.parentId, "event.result.parentId", 160);
    wireText(result.childId, "event.result.childId", 160);
    wireInteger(result.seq, "event.result.seq", 1);
    return;
  }
  if (type === "session.export-result") {
    const result = wireRecord(event.result, "event.result");
    if (
      result.kind !== "ledger" &&
      result.kind !== "chat" &&
      result.kind !== "document" &&
      result.kind !== "share"
    )
      invalidProtocolMessage(
        "event.result.kind must be ledger, chat, document or share",
      );
    wireText(result.path, "event.result.path", 1024);
    wireInteger(result.bytes, "event.result.bytes");
    if (result.entriesCount !== undefined)
      wireInteger(result.entriesCount, "event.result.entriesCount");
    return;
  }
  invalidProtocolMessage(`unknown event type ${type}`);
}

/** Wrap one operator intent in the versioned client envelope. */
export function tuiClientMessage(intent: TuiIntent): TuiClientMessage {
  return { version: TUI_PROTOCOL_VERSION, intent };
}

/** Serialize one client envelope as exactly one NDJSON object; framing
 * newlines are owned by the transport, not by the codec. */
export function serializeTuiClientMessage(intent: TuiIntent): string {
  return JSON.stringify(tuiClientMessage(intent));
}

/** Parse and validate one versioned client envelope. The intent validator
 * remains the single authority for operator intent shape and idempotency. */
export function parseTuiClientMessage(line: string): TuiClientMessage {
  let raw: unknown;
  try {
    raw = JSON.parse(line);
  } catch (error) {
    invalidProtocolMessage(
      `malformed JSON: ${error instanceof Error ? error.message : String(error)}`,
    );
  }
  const message = wireRecord(raw, "message");
  if (message.version !== TUI_PROTOCOL_VERSION)
    invalidProtocolMessage(`version must be ${TUI_PROTOCOL_VERSION}`);
  try {
    return {
      version: TUI_PROTOCOL_VERSION,
      intent: parseTuiIntent(message.intent),
    };
  } catch (error) {
    invalidProtocolMessage(
      `intent.${error instanceof Error ? error.message : String(error)}`,
    );
  }
}

/** Wrap one server event in the versioned protocol envelope. */
export function tuiProtocolMessage(event: TuiServerEvent): TuiProtocolMessage {
  return { version: TUI_PROTOCOL_VERSION, event };
}

/** Serialize one envelope as exactly one NDJSON object; framing newlines are
 * owned by the transport, not by the codec. */
export function serializeTuiProtocolMessage(event: TuiServerEvent): string {
  return JSON.stringify(tuiProtocolMessage(event));
}

/** Parse and validate one versioned NDJSON object. Unknown fields are ignored
 * for forward compatibility; required wire shape fails closed. */
export function parseTuiProtocolMessage(line: string): TuiProtocolMessage {
  let raw: unknown;
  try {
    raw = JSON.parse(line);
  } catch (error) {
    invalidProtocolMessage(
      `malformed JSON: ${error instanceof Error ? error.message : String(error)}`,
    );
  }
  const message = wireRecord(raw, "message");
  if (message.version !== TUI_PROTOCOL_VERSION)
    invalidProtocolMessage(`version must be ${TUI_PROTOCOL_VERSION}`);
  const event = wireRecord(message.event, "message.event");
  wireServerEvent(event);
  return message as unknown as TuiProtocolMessage;
}

export function tuiSessionSummary(view: SessionView): TuiSessionSummary {
  // R31: a title carries when it differs from the create-time derivation ,
  // the first user prompt trimmed to 80 characters, exactly the workbench's
  // own `prompt.trim().slice(0, 80)`. A title equal to the derivation is
  // prompt content placement and stays absent (the client derives it); a
  // differing title is metadata someone chose, and no transcript row could
  // ever carry it. The derivation reads the same session events the wire
  // already projects, no second source. When the first user row fell out
  // of the retained event window the derivation is impossible; the title
  // then carries unconditionally, because absence would render an
  // operator-chosen title invisible and wrong.
  const firstUser = view.events.find((event) => event.kind === "user");
  const derived =
    firstUser === undefined ? undefined : firstUser.text.trim().slice(0, 80);
  const carryTitle =
    view.title !== undefined &&
    (derived === undefined || view.title !== derived);
  return {
    id: view.id,
    workspace: view.workspace,
    model: view.model,
    ...(view.effort ? { effort: view.effort } :
      view.reasoning && view.reasoning.mode !== "provider-default" ? { effort: view.reasoning.mode } : {}),
    ...(carryTitle ? { title: view.title } : {}),
    ...(view.archived === undefined ? {} : { archived: view.archived }),
    ...(view.pinned === undefined ? {} : { pinned: view.pinned }),
    ...(view.tags === undefined ? {} : { tags: [...view.tags] }),
    status: view.status,
    ...(view.state === undefined ? {} : { state: view.state }),
    ...(view.provider === undefined ? {} : { provider: view.provider }),
    ...(view.runId === undefined ? {} : { runId: view.runId }),
    ...(view.parentId === undefined ? {} : { parentId: view.parentId }),
    ...(view.project === undefined ? {} : { project: view.project }),
    ...(view.agent === undefined ? {} : { agent: view.agent }),
    ...(view.contextMessages === undefined
      ? {}
      : { contextMessages: view.contextMessages }),
    continuationCount: view.continuationCount,
    runTokenCount: view.runTokenCount,
  };
}

function transcriptEvent(event: SessionEvent): TuiTranscriptEvent {
  return {
    seq: event.seq,
    at: event.at,
    kind: event.kind,
    text: event.text,
    ...(event.id === undefined ? {} : { id: event.id }),
    ...(event.sessionId === undefined ? {} : { sessionId: event.sessionId }),
    ...(event.runId === undefined ? {} : { runId: event.runId }),
    ...(event.type === undefined ? {} : { type: event.type }),
    ...(event.payload === undefined
      ? {}
      : { payload: structuredClone(event.payload) }),
    ...(event.schemaVersion === undefined
      ? {}
      : { schemaVersion: event.schemaVersion }),
  };
}

/** Return the newest page older than `beforeSeq`, ordered ascending. The first
 * page uses the live tail, so a terminal can start at the bottom and page back
 * without loading the whole retained transcript. */
export function tuiTranscriptPage(
  view: SessionView,
  input: { readonly beforeSeq?: number; readonly limit?: number } = {},
): TuiTranscriptPage {
  const limit = input.limit ?? TUI_TRANSCRIPT_PAGE_DEFAULT_LIMIT;
  if (
    !Number.isInteger(limit) ||
    limit < 1 ||
    limit > TUI_TRANSCRIPT_PAGE_MAX_LIMIT
  )
    throw new Error(
      `TUI transcript limit must be an integer between 1 and ${TUI_TRANSCRIPT_PAGE_MAX_LIMIT}.`,
    );
  if (
    input.beforeSeq !== undefined &&
    (!Number.isInteger(input.beforeSeq) || input.beforeSeq < 1)
  )
    throw new Error("TUI transcript beforeSeq must be a positive integer.");
  const beforeSeq = input.beforeSeq;
  const source =
    beforeSeq === undefined
      ? view.events
      : view.events.filter((event) => event.seq < beforeSeq);
  const page = source.slice(-limit);
  const first = page[0];
  return {
    sessionId: view.id,
    events: page.map(transcriptEvent),
    latestSeq: view.events.at(-1)?.seq ?? 0,
    oldestSeq: view.events[0]?.seq ?? 0,
    hasMore: first !== undefined && view.events[0]?.seq !== first.seq,
    nextBeforeSeq:
      first !== undefined && view.events[0]?.seq !== first.seq
        ? first.seq
        : null,
  };
}

function usageNumber(
  payload: Record<string, unknown>,
  key: string,
): number | undefined {
  const value = payload[key];
  return typeof value === "number" && Number.isFinite(value)
    ? value
    : undefined;
}

export function tuiUsageStatus(view: SessionView): TuiUsageStatus {
  const usage = [...view.events]
    .reverse()
    .find((event) => event.kind === "usage")?.payload;
  return {
    contextMessages: view.contextMessages ?? 0,
    runTokenCount: view.runTokenCount,
    ...(usage && usageNumber(usage, "prompt_tokens") !== undefined
      ? { promptTokens: usageNumber(usage, "prompt_tokens") }
      : {}),
    ...(usage && usageNumber(usage, "completion_tokens") !== undefined
      ? { completionTokens: usageNumber(usage, "completion_tokens") }
      : {}),
    ...(usage && usageNumber(usage, "total_tokens") !== undefined
      ? { totalTokens: usageNumber(usage, "total_tokens") }
      : {}),
    ...(usage && usageNumber(usage, "cost") !== undefined
      ? { cost: usageNumber(usage, "cost") }
      : {}),
  };
}

export function tuiSnapshot(input: {
  readonly session?: SessionView;
  readonly sessions?: readonly SessionView[];
  readonly approvals?: readonly TuiApprovalSummary[];
  readonly provider: TuiProviderStatus;
  readonly palette?: readonly TuiPaletteCommand[];
  readonly diagnostics?: readonly string[];
  readonly transcriptLimit?: number;
  readonly transcriptBeforeSeq?: number;
  readonly projectOffer?: TuiProjectOffer;
  readonly modelCatalog?: readonly TuiProviderCatalog[];
  readonly usagePanel?: TuiUsagePanel;
  readonly ledger?: readonly TuiLedgerChain[];
  readonly documents?: TuiDocumentsPanel;
  readonly settings?: TuiSettingsPanel;
  readonly runs?: TuiRunsPanel;
  readonly health?: TuiHealthPanel;
  readonly tools?: TuiToolsPanel;
  readonly memory?: TuiMemoryPanel;
  readonly context?: TuiContextPanel;
  readonly policy?: TuiPolicyPanel;
  readonly projects?: TuiProjectsPanel;
  readonly sessionCreateInput?: TuiSessionCreateInput;
  readonly learned?: TuiLearnedPanel;
}): TuiSnapshot {
  const sessions = input.sessions ?? (input.session ? [input.session] : []);
  return {
    version: TUI_PROTOCOL_VERSION,
    ...(input.session === undefined
      ? {}
      : { session: tuiSessionSummary(input.session) }),
    sessions: sessions.map(tuiSessionSummary),
    ...(input.session === undefined
      ? {}
      : {
          transcript: tuiTranscriptPage(input.session, {
            ...(input.transcriptBeforeSeq === undefined
              ? {}
              : { beforeSeq: input.transcriptBeforeSeq }),
            ...(input.transcriptLimit === undefined
              ? {}
              : { limit: input.transcriptLimit }),
          }),
          usage: tuiUsageStatus(input.session),
        }),
    approvals: input.approvals ?? [],
    provider: input.provider,
    palette: input.palette ?? [],
    diagnostics: input.diagnostics ?? [],
    ...(input.projectOffer === undefined
      ? {}
      : { projectOffer: input.projectOffer }),
    ...(input.modelCatalog === undefined
      ? {}
      : { modelCatalog: input.modelCatalog }),
    ...(input.usagePanel === undefined ? {} : { usagePanel: input.usagePanel }),
    ...(input.ledger === undefined ? {} : { ledger: input.ledger }),
    ...(input.documents === undefined ? {} : { documents: input.documents }),
    ...(input.settings === undefined ? {} : { settings: input.settings }),
    ...(input.runs === undefined ? {} : { runs: input.runs }),
    ...(input.health === undefined ? {} : { health: input.health }),
    ...(input.tools === undefined ? {} : { tools: input.tools }),
    ...(input.memory === undefined ? {} : { memory: input.memory }),
    ...(input.context === undefined ? {} : { context: input.context }),
    ...(input.policy === undefined ? {} : { policy: input.policy }),
    ...(input.projects === undefined ? {} : { projects: input.projects }),
    ...(input.sessionCreateInput === undefined
      ? {}
      : { sessionCreateInput: input.sessionCreateInput }),
    ...(input.learned === undefined ? {} : { learned: input.learned }),
  };
}

/** Adapt the read-only workbench projection into the wire snapshot without
 * probing providers or letting the client choose server state. The active
 * session is explicit because panel focus is client-owned render context. */
export function tuiSnapshotFromWorkbench(
  source: {
    readonly allViews: () => readonly SessionView[];
    readonly approvals: () => readonly TuiApprovalInput[];
  },
  input: {
    readonly sessionId?: string;
    readonly provider: TuiProviderStatus;
    readonly palette?: readonly TuiPaletteCommand[];
    readonly diagnostics?: readonly string[];
    readonly transcriptLimit?: number;
    readonly transcriptBeforeSeq?: number;
    readonly projectOffer?: TuiProjectOffer;
    readonly modelCatalog?: readonly TuiProviderCatalog[];
    readonly usagePanel?: TuiUsagePanel;
    readonly ledger?: readonly TuiLedgerChain[];
    readonly documents?: TuiDocumentsPanel;
    readonly settings?: TuiSettingsPanel;
    readonly runs?: TuiRunsPanel;
    readonly health?: TuiHealthPanel;
    readonly tools?: TuiToolsPanel;
    readonly memory?: TuiMemoryPanel;
    readonly context?: TuiContextPanel;
    readonly policy?: TuiPolicyPanel;
    readonly projects?: TuiProjectsPanel;
    readonly sessionCreateInput?: TuiSessionCreateInput;
    readonly learned?: TuiLearnedPanel;
  },
): TuiSnapshot {
  const sessions = source.allViews();
  const session =
    input.sessionId === undefined
      ? undefined
      : sessions.find((candidate) => candidate.id === input.sessionId);
  if (input.sessionId !== undefined && session === undefined)
    throw new Error(`Unknown TUI snapshot session: ${input.sessionId}`);
  return tuiSnapshot({
    ...(session === undefined ? {} : { session }),
    sessions,
    approvals: source.approvals().map(tuiApprovalSummary),
    provider: input.provider,
    ...(input.palette === undefined ? {} : { palette: input.palette }),
    ...(input.diagnostics === undefined
      ? {}
      : { diagnostics: input.diagnostics }),
    ...(input.transcriptLimit === undefined
      ? {}
      : { transcriptLimit: input.transcriptLimit }),
    ...(input.transcriptBeforeSeq === undefined
      ? {}
      : { transcriptBeforeSeq: input.transcriptBeforeSeq }),
    ...(input.projectOffer === undefined
      ? {}
      : { projectOffer: input.projectOffer }),
    ...(input.modelCatalog === undefined
      ? {}
      : { modelCatalog: input.modelCatalog }),
    ...(input.usagePanel === undefined ? {} : { usagePanel: input.usagePanel }),
    ...(input.ledger === undefined ? {} : { ledger: input.ledger }),
    ...(input.documents === undefined ? {} : { documents: input.documents }),
    ...(input.settings === undefined ? {} : { settings: input.settings }),
    ...(input.runs === undefined ? {} : { runs: input.runs }),
    ...(input.health === undefined ? {} : { health: input.health }),
    ...(input.tools === undefined ? {} : { tools: input.tools }),
    ...(input.memory === undefined ? {} : { memory: input.memory }),
    ...(input.context === undefined ? {} : { context: input.context }),
    ...(input.policy === undefined ? {} : { policy: input.policy }),
    ...(input.projects === undefined ? {} : { projects: input.projects }),
    ...(input.sessionCreateInput === undefined
      ? {}
      : { sessionCreateInput: input.sessionCreateInput }),
    ...(input.learned === undefined ? {} : { learned: input.learned }),
  });
}

export function tuiRenderState(input: {
  readonly client: TuiClientContext;
  readonly workbench: TuiSnapshot;
}): TuiRenderState {
  return {
    version: TUI_PROTOCOL_VERSION,
    client: input.client,
    workbench: input.workbench,
  };
}
