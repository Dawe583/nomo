//! Versioned R0 NDJSON wire codec for the NOMO TUI protocol.
//!
//! Server messages arrive on stdin as `{version: 1, event: ...}` envelopes,
//! one JSON object per line. Client intents leave on stdout as
//! `{version: 1, intent: ...}` envelopes. This module is transport-agnostic:
//! framing newlines are owned by the transport, not by the codec.

use serde::Deserialize;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

pub const PROTOCOL_VERSION: u64 = 1;

// ---------------------------------------------------------------------------
// Server wire shapes (subset of packages/workbench/src/tui-protocol.ts)
// ---------------------------------------------------------------------------

#[allow(dead_code)]
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireSession {
    pub id: String,
    pub workspace: String,
    pub model: String,
    pub effort: Option<String>,
    /// Operator-chosen title, present only when it differs from the
    /// create-time derivation (R31). Absent means derive-or-underivable,
    /// never untitled.
    pub title: Option<String>,
    /// The run id of the session's newest run as the wire carries it
    /// (runId in the TS TuiSession type); absent means no run binding on
    /// the wire, never fabricated.
    #[serde(default)]
    pub run_id: Option<String>,
    #[serde(default)]
    pub archived: Option<bool>,
    #[serde(default)]
    pub pinned: Option<bool>,
    #[serde(default)]
    pub tags: Option<Vec<String>>,
    pub status: String,
    pub provider: Option<String>,
    pub continuation_count: u64,
    pub run_token_count: u64,
    /// Project the session was created under, when the operator selected
    /// one; absent means no project selection, never an empty string.
    #[serde(default)]
    pub project: Option<String>,
    /// Agent profile the session was created under, when the operator
    /// selected one; absent means no agent selection.
    #[serde(default)]
    pub agent: Option<String>,
    /// Parent session identity when this session was spawned as a child
    /// (r45): the wire carries parentId verbatim; absent means no parent
    /// link, never an empty string. The sessions browser's children
    /// section keys off it exactly like the TS browser.
    #[serde(default)]
    pub parent_id: Option<String>,
}

#[allow(dead_code)]
#[derive(Clone, Debug, Deserialize)]
pub struct WireTranscriptEvent {
    pub seq: u64,
    pub kind: String,
    pub text: String,
    pub at: String,
    /// Server-side event type ("approval.hold", …); optional on the wire.
    #[serde(rename = "type")]
    pub event_type: Option<String>,
    /// The run the event belongs to when the wire names one (r41: the
    /// todo ownership rule and the run inspector both key off it).
    #[serde(rename = "runId", default)]
    pub run_id: Option<String>,
    /// The full event payload exactly as the wire carries it (r41: the
    /// todo extraction reads todo.updated items and the tool-detail depth
    /// reads arguments/result). Loose json, never a typed shape: payload
    /// schemas belong to the event producer, not the wire decoder.
    #[serde(default)]
    pub payload: Option<serde_json::Value>,
}

#[allow(dead_code)]
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireTranscriptPage {
    pub session_id: String,
    pub events: Vec<WireTranscriptEvent>,
    pub latest_seq: u64,
    pub oldest_seq: u64,
    pub has_more: bool,
    pub next_before_seq: Option<u64>,
}

#[allow(dead_code)]
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireApproval {
    pub hold_id: String,
    pub session_id: Option<String>,
    pub tool: String,
    pub reversibility_class: Option<String>,
    pub status: String,
    pub expires_at: Option<u64>,
}

#[allow(dead_code)]
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireProvider {
    pub status: String,
    pub provider_id: Option<String>,
    pub model: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireDriftedSkill {
    pub id: String,
    pub locked_hash: String,
    pub actual_hash: String,
}

#[allow(dead_code)] // wire contract fidelity, `name` renders when distinct
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireModelEntry {
    pub id: String,
    pub name: String,
    /// Additive wire facts. The transport omits them when the provider does
    /// not report them, and `serde(default)` keeps every older payload
    /// valid. Absence stays absence: the picker never fabricates a window,
    /// a price or a capability.
    #[serde(default)]
    pub context_window: Option<u64>,
    #[serde(default)]
    pub max_output_tokens: Option<u64>,
    #[serde(default)]
    pub input_price: Option<String>,
    #[serde(default)]
    pub output_price: Option<String>,
    #[serde(default)]
    pub capabilities: Option<Vec<String>>,
}

/// One provider row of the wire model catalog. Only attached providers
/// carry models; idle ones are zero-cost rows.
#[allow(dead_code)] // `id` is wire contract fidelity even when not rendered
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireProviderCatalog {
    pub id: String,
    pub name: String,
    pub attached: bool,
    pub catalog_status: String,
    #[serde(default)]
    pub models: Vec<WireModelEntry>,
}

/// Pending project-access offer. The wire carries only what the operator
/// reads to decide; skill content never crosses the wire.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireProjectOffer {
    pub root: String,
    #[serde(default)]
    pub skills: Vec<String>,
    #[serde(default)]
    pub drifted: Vec<WireDriftedSkill>,
    pub sandbox: String,
}

#[allow(dead_code)]
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireUsage {
    pub context_messages: u64,
    pub run_token_count: u64,
    pub total_tokens: Option<u64>,
    pub prompt_tokens: Option<u64>,
    pub completion_tokens: Option<u64>,
    pub cost: Option<f64>,
}

#[allow(dead_code)]
#[derive(Clone, Debug, Deserialize)]
pub struct WirePaletteCommand {
    pub command: String,
    pub description: String,
}

#[allow(dead_code)]
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireUsageRecord {
    pub seq: u64,
    pub at: String,
    pub model: Option<String>,
    pub input_tokens: Option<f64>,
    pub output_tokens: Option<f64>,
    pub total_tokens: Option<f64>,
    pub cost: Option<f64>,
}

#[allow(dead_code)]
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireUsagePanel {
    pub session_id: String,
    pub records: Vec<WireUsageRecord>,
    pub total_tokens: Option<f64>,
    pub total_cost: Option<f64>,
    pub record_count: u64,
}

/// One signed chain record as the wire carries it: position, stored digest
/// and verification verdict. The record body never crosses the wire, the
/// ledger is evidence, not content.
#[allow(dead_code)]
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireLedgerRecord {
    pub id: String,
    pub seq: u64,
    pub hash: String,
    pub status: String,
    pub reason: Option<String>,
}

/// One managed workspace chain summary. Counts and heads are verification
/// output computed server-side; a chain whose key cannot resolve carries
/// key_error and unverified records rather than silence.
#[allow(dead_code)]
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireLedgerChain {
    pub workspace: String,
    pub entries: u64,
    pub verified: u64,
    pub corrupt: u64,
    pub unverified: u64,
    pub head: String,
    pub head_seq: Option<u64>,
    pub records: Vec<WireLedgerRecord>,
    pub key_error: Option<String>,
}

/// One mined learned rule as the wire carries it: derived output only.
/// The record bodies that taught the rule never cross; the client renders
/// exactly these rows and never re-mines anything itself.
#[allow(dead_code)]
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireLearnedRule {
    pub workspace_id8: String,
    pub tool: String,
    pub klass: String,
    pub decision: String,
    pub rationale: String,
    pub repeats: u64,
    pub seqs: Vec<u64>,
}

/// One workspace-chain mining narrative as the wire carries it: the verified
/// count and the server-derived zero-state sentence the surface prints when
/// the chain taught no rule. The sentence rides verbatim because its wording
/// is evidence copy, and two constructions of it could drift apart.
#[allow(dead_code)]
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireLearnedWorkspace {
    pub workspace_id8: String,
    pub verified: u64,
    pub zero_state: String,
}

/// The descriptive harness scoring as the wire carries it: verdict, reasons,
/// case count, the keys of metrics carrying no sample, and the rollback
/// candidate sentence when the newest standing activation earned one. The
/// client interpolates these fields into the TS verbatim sentence shapes
/// and never recomputes a rate itself.
#[allow(dead_code)]
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireHarnessScores {
    pub verdict: String,
    pub reasons: Vec<String>,
    pub case_count: u64,
    pub unmeasured: Vec<String>,
    pub rollback_candidate: Option<String>,
}

/// The learned-rules wire surface as the wire carries it: server-mined
/// rules and harness scores, workspace-scoped like the ledger chains it is
/// mined from. Absent whenever the ledger surface is absent plus whenever
/// the server could not mine, never fabricated rows.
#[allow(dead_code)]
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireLearnedPanel {
    pub rules: Vec<WireLearnedRule>,
    pub total_rules: u64,
    pub workspaces: Vec<WireLearnedWorkspace>,
    pub verified_count: u64,
    pub scores: WireHarnessScores,
}

/// One managed document row: path, size and short digest. Content never
/// crosses the wire in the files list; diffs ride the operation rows.
#[allow(dead_code)]
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireDocumentFile {
    pub path: String,
    pub bytes: u64,
    pub digest_short: String,
}

/// One workspace operation as the wire carries it: mutation metadata plus,
/// for the newest operations, a bounded unified diff preview. before/after
/// content never crosses raw, only through the bounded diff rows.
#[allow(dead_code)]
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireDocumentOperation {
    pub id: String,
    pub kind: String,
    pub path: String,
    pub at: String,
    pub digest_short: String,
    pub undoes: Option<String>,
    /// Server-derived recovery state mirroring recoveryRows semantics.
    pub recoverable: String,
    /// Bounded diff rows; absent means not previewed, never empty diff.
    pub diff: Option<Vec<String>>,
    pub diff_truncated: Option<bool>,
}

/// The operator documents surface: managed workspace documents and their
/// operation history for the projected session. Session-scoped like the
/// usage panel, a session change drops it.
#[allow(dead_code)]
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireDocumentsPanel {
    pub session_id: Option<String>,
    pub workspace: String,
    pub files: Vec<WireDocumentFile>,
    pub operations: Vec<WireDocumentOperation>,
}

/// One numeric harness limit row: label, bounds, resolved value and honest
/// changed-marking against the compiled default.
#[allow(dead_code)]
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireSettingsNumericRow {
    pub key: String,
    pub label: String,
    pub description: String,
    pub consumer: String,
    pub icon: String,
    pub min: f64,
    pub max: f64,
    pub default: f64,
    pub value: f64,
    pub changed: bool,
}

/// One text selection row.
#[allow(dead_code)]
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireSettingsTextRow {
    pub key: String,
    pub label: String,
    pub description: String,
    pub consumer: String,
    pub icon: String,
    pub default: String,
    pub value: String,
    pub changed: bool,
    pub max_length: u64,
}

/// The operator settings surface: harness run limits and selections,
/// read-only in this wave. Workbench-scoped, not session-scoped.
#[allow(dead_code)]
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireSettingsPanel {
    pub numeric: Vec<WireSettingsNumericRow>,
    pub text: Vec<WireSettingsTextRow>,
    /// The active preset level or "custom", derived server-side from the
    /// registry. Optional and additive: an older server omits it, which the
    /// client reports as unknown rather than guessing a level.
    #[serde(default)]
    pub preset: Option<String>,
}

/// The protocol run states exactly as the wire type enumerates them. A
/// state outside this list renders as unknown in the panel, never as a
/// completed-looking state.
pub const KNOWN_RUN_STATES: [&str; 8] = [
    "idle",
    "running",
    "awaiting-approval",
    "stopping",
    "stopped",
    "failed",
    "unknown",
    "paused",
];

/// The protocol health states exactly as the wire type enumerates them.
/// unmeasured is the honest absence marker: a state outside this list or
/// a check the server could not run renders as unmeasured or unknown,
/// never as ok.
pub const KNOWN_HEALTH_STATES: [&str; 6] =
    ["ok", "warn", "fail", "unknown", "unmeasured", "skipped"];

/// One health check row as the wire carries it. detail is never empty by
/// wire contract; remedy is absent when nothing can be done.
#[allow(dead_code)]
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireHealthCheck {
    pub name: String,
    pub area: String,
    pub state: String,
    pub detail: String,
    pub remedy: Option<String>,
}

/// The operator health surface: workspace-scoped subsystem checks the
/// server aggregates, already ordered worst-first with the TS orderChecks
/// discipline so the client renders the reading order verbatim.
#[allow(dead_code)]
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireHealthPanel {
    pub checks: Vec<WireHealthCheck>,
}

/// One run row as the wire carries it: identity, model, derived state and
/// measured facts. progress and duration_ms are absent-or-null on the wire
/// when unmeasured; serde sees explicit null through Option either way,
/// but the honest reading lives in the panel: None means unmeasured,
/// never zero.
#[allow(dead_code)]
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireRunRow {
    pub run_id: String,
    pub session_id: String,
    pub model: String,
    pub provider: Option<String>,
    pub status: String,
    pub state: String,
    pub progress: Option<f64>,
    pub created_at: String,
    pub updated_at: Option<String>,
    pub duration_ms: Option<f64>,
    pub steps: u64,
    pub reconcile_required: bool,
}

/// The operator runs surface: workspace-scoped run rows, newest first,
/// bounded server-side with the honest total carried so the panel can
/// print "showing N of total". Workspace-scoped like the ledger panel:
/// runs outlive any one session.
#[allow(dead_code)]
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireRunsPanel {
    pub rows: Vec<WireRunRow>,
    pub total: u64,
    pub shown: u64,
}

/// One tool row as the wire carries it: the workbench's own redacted
/// catalog row verbatim, secrets already scrubbed server-side inside
/// toolCatalog. input_schema is absent when the server truncated the
/// schema at the wire cap; schema_truncated then says so in words, never
/// silently.
#[allow(dead_code)]
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireToolRow {
    pub id: String,
    pub name: String,
    pub description: String,
    pub source: String,
    pub klass: String,
    pub captured_undo: bool,
    pub input_schema: Option<serde_json::Value>,
    pub schema_truncated: bool,
}

/// The operator tools surface: the session-scoped tool catalog exactly as
/// the workbench reports it for the focused session. Session-scoped
/// unlike the runs and health panels: the catalog changes with the
/// session, so a session switch re-projects it server-side and the client
/// drops the panel. scope is the verbatim workbench scope word, "session"
/// or "configured", honest either way.
#[allow(dead_code)]
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireToolsPanel {
    pub scope: String,
    pub rows: Vec<WireToolRow>,
}

/// One memory conversation row as the wire carries it: the largest
/// conversations by event count, bounded server-side to ten rows.
#[allow(dead_code)]
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireMemoryRow {
    pub session_id: String,
    pub events: u64,
    pub status: String,
}

/// The operator memory surface: workspace-scoped memory facts exactly as
/// the server reports them. Absent means no memory surface on the wire at
/// all, never fabricated counts.
#[allow(dead_code)]
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireMemoryPanel {
    pub conversations: u64,
    pub events: u64,
    pub documents: u64,
    pub rows: Vec<WireMemoryRow>,
}

/// One context file row as the wire carries it.
#[allow(dead_code)]
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireContextFile {
    pub path: String,
    pub bytes: u64,
}

/// The operator context surface: session-scoped like the usage panel, the
/// context belongs to the focused session, so a session switch drops it
/// client-side while the server re-projects. context_messages and
/// cumulative_tokens are optional: the panel prints "unknown" when they
/// are absent, never a fabricated zero. documents_count, files and
/// files_total are optional together: the server omits all three when the
/// session workspace cannot be read, the files section then says
/// "unknown" in words, never zero. context_limit_tokens and
/// context_limit_profile ride together when a profile declares a limit.
#[allow(dead_code)]
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireContextPanel {
    pub session_id: String,
    pub transcript_messages: u64,
    pub context_messages: Option<u64>,
    pub cumulative_tokens: Option<u64>,
    pub documents_count: Option<u64>,
    pub files: Option<Vec<WireContextFile>>,
    pub files_total: Option<u64>,
    pub agent_profiles: Vec<String>,
    pub context_limit_tokens: Option<u64>,
    pub context_limit_profile: Option<String>,
}

/// One policy connector row as the wire carries it.
#[allow(dead_code)]
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WirePolicyRow {
    pub id: String,
    pub name: String,
    pub builtin: bool,
    pub consent_state: String,
    pub tool_count: u64,
}

/// The operator policy surface: workspace-scoped consent rows with
/// consent-state counts across the rows. /permissions redirects to the
/// same panel exactly like the TS client, there is one surface only.
#[allow(dead_code)]
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WirePolicyPanel {
    pub rows: Vec<WirePolicyRow>,
    pub staged: u64,
    pub probed: u64,
    pub confirmed: u64,
}

/// One project row as the wire carries it, newest first.
#[allow(dead_code)]
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireProjectRow {
    pub id: String,
    pub name: String,
    pub root: String,
    pub updated_at: String,
}

/// The operator projects surface: workspace-scoped project rows, bounded
/// server-side to fifty newest; total is the honest full count so the
/// panel can say "showing N of total" when bounded.
#[allow(dead_code)]
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireProjectsPanel {
    pub rows: Vec<WireProjectRow>,
    pub total: u64,
}

/// One agent catalog row as the wire carries it: the id the operator types
/// into /agent plus the server's description.
#[allow(dead_code)]
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireAgentCatalogRow {
    pub id: String,
    pub description: String,
}

/// The session.create input surface: discovery rows for the operator's
/// /project and /agent selections. Either side is absent when the server
/// could not read it; the whole surface is absent when both are
/// unreadable.
#[allow(dead_code)]
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireSessionCreateInput {
    pub agents: Option<Vec<WireAgentCatalogRow>>,
    pub projects: Option<Vec<WireProjectRow>>,
}

#[allow(dead_code)]
#[derive(Clone, Debug, Deserialize)]
pub struct WireSnapshot {
    pub version: u64,
    pub session: Option<WireSession>,
    pub sessions: Vec<WireSession>,
    pub transcript: Option<WireTranscriptPage>,
    pub approvals: Vec<WireApproval>,
    pub provider: WireProvider,
    pub usage: Option<WireUsage>,
    pub palette: Vec<WirePaletteCommand>,
    pub diagnostics: Vec<String>,
    /// Absent when there is no pending offer or it was already decided.
    #[serde(rename = "projectOffer")]
    pub project_offer: Option<WireProjectOffer>,
    /// Absent on older servers or when there is no projection, the picker
    /// then shows the honest empty state, never fabricated rows.
    #[serde(rename = "modelCatalog")]
    pub model_catalog: Option<Vec<WireProviderCatalog>>,
    /// Session-scoped usage records surface; absent when the server does
    /// not project one.
    #[serde(rename = "usagePanel")]
    pub usage_panel: Option<WireUsagePanel>,
    /// Workspace-scoped ledger chains surface. Workspace-scoped, not
    /// session-scoped: chains outlive any one session, so a session switch
    /// is not a reason to drop them. Absent when the server does not project
    /// chains or verification is pending, never fabricated rows.
    #[serde(rename = "ledger")]
    pub ledger: Option<Vec<WireLedgerChain>>,
    /// Workspace-scoped learned-rules surface, mined server-side in the
    /// same verification pass the chains come from. Absent whenever the
    /// chains are absent or the server cannot mine, never fabricated rows.
    #[serde(rename = "learned")]
    pub learned: Option<WireLearnedPanel>,
    /// Session-scoped documents surface; absent when the server does not
    /// project one or diff previews are still computing.
    #[serde(rename = "documents")]
    pub documents: Option<WireDocumentsPanel>,
    /// Harness settings surface; absent when the server does not project
    /// one, never fabricated rows.
    #[serde(rename = "settings")]
    pub settings: Option<WireSettingsPanel>,
    /// Workspace-scoped runs surface. Workspace-scoped like the ledger
    /// chains: runs outlive any one session, so a session switch is not a
    /// reason to drop them. Absent when the server cannot report runs,
    /// never fabricated rows.
    #[serde(rename = "runs")]
    pub runs: Option<WireRunsPanel>,
    /// Workspace-scoped health surface. Workspace-scoped like the runs
    /// panel: subsystem health never depends on which session is focused,
    /// so a session switch is not a reason to drop the verdict. Absent
    /// when the server projects no health surface at all; a check the
    /// server cannot measure rides as an unmeasured row inside the panel,
    /// never as a missing panel.
    #[serde(rename = "health")]
    pub health: Option<WireHealthPanel>,
    /// Session-scoped tools surface. Session-scoped unlike the health
    /// panel: the catalog is the focused session's own, so a session
    /// switch is exactly a reason to drop it, mirroring the usage panel.
    /// Absent when the server cannot report tools at all, never an empty
    /// array.
    #[serde(rename = "tools")]
    pub tools: Option<WireToolsPanel>,
    /// Workspace-scoped memory surface; absent when the server projects
    /// none, never fabricated counts.
    #[serde(rename = "memory")]
    pub memory: Option<WireMemoryPanel>,
    /// Session-scoped context surface; absent when the server projects
    /// none, never fabricated rows. Session-scoped exactly like the usage
    /// panel: the context belongs to the focused session.
    #[serde(rename = "context")]
    pub context: Option<WireContextPanel>,
    /// Workspace-scoped policy surface; absent when the server projects
    /// none, never fabricated rows.
    #[serde(rename = "policy")]
    pub policy: Option<WirePolicyPanel>,
    /// Workspace-scoped projects surface; absent when the server projects
    /// none, never fabricated rows.
    #[serde(rename = "projects")]
    pub projects: Option<WireProjectsPanel>,
    /// Discovery rows for /project and /agent selections; absent when
    /// both sides are unreadable server-side.
    #[serde(rename = "sessionCreateInput")]
    pub session_create_input: Option<WireSessionCreateInput>,
}

/// The undo-preview answer as the wire carries it: one operation's
/// reversal transition as bounded diff rows plus the digest the operator
/// confirms against. before/after content never crosses raw, only
/// through the bounded diff rows.
#[allow(dead_code)]
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireExportResult {
    pub kind: String,
    pub path: String,
    pub bytes: u64,
    pub entries_count: Option<u64>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct WireHarnessItem {
    pub digest: String,
    /// False when the server could not fit the whole proposal on the wire.
    pub complete: bool,
    pub lines: Vec<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireHarnessAdmin {
    pub session_id: String,
    pub notice: String,
    pub items: Vec<WireHarnessItem>,
    /// A style search status, shown without proposal numbers.
    #[serde(default)]
    pub style: bool,
}

#[allow(dead_code)]
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireCompactResult {
    pub session_id: String,
    pub omitted_message_count: u64,
    pub created_at: String,
    #[serde(default)]
    pub retained_message_ids: Vec<String>,
    pub retained_count: u64,
    pub retained_truncated: bool,
    pub summary: String,
    pub summary_truncated: bool,
}

#[allow(dead_code)]
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireUndoPreviewResult {
    pub operation_id: String,
    pub path: String,
    pub can_apply: bool,
    pub reason: Option<String>,
    #[serde(default)]
    pub diff: Vec<String>,
    pub diff_truncated: Option<bool>,
    pub preview_digest: String,
}

// ---------------------------------------------------------------------------
// Server line codec
// ---------------------------------------------------------------------------

/// What one stdin line means after validation.
pub enum ServerLine {
    /// Well-formed, version-correct message; carry the parsed event.
    Event(ServerEvent),
    /// Well-formed envelope whose event type the client does not implement.
    /// Ignored without counting as malformed (forward compatibility).
    Ignored,
    /// Not JSON, not an envelope, or a required wire field is broken.
    Malformed,
    /// Envelope carries a version other than 1. The client must exit cleanly.
    VersionMismatch(u64),
}

#[allow(dead_code)] // wire fields are contract fidelity even when the UI ignores them
pub enum ServerEvent {
    Snapshot(Box<WireSnapshot>),
    TranscriptAppended {
        session_id: String,
        event: WireTranscriptEvent,
    },
    TranscriptPaged(WireTranscriptPage),
    SessionUpdated(WireSession),
    ApprovalChanged(WireApproval),
    ProviderChanged(WireProvider),
    ProviderSignIn(String),
    IntentAccepted(String),
    IntentRejected {
        idempotency_key: Option<String>,
        code: String,
        message: String,
    },
    Diagnostic(String),
    /// The server's undo-preview answer: opens the confirmation overlay.
    UndoPreviewResult(WireUndoPreviewResult),
    /// The compaction outcome: the confirmation closes with the counts.
    CompactResult(WireCompactResult),
    /// The pending harness proposals, after a list or a decision.
    HarnessAdminResult(WireHarnessAdmin),
    /// The export outcome: path and bytes for the notice.
    ExportResult(WireExportResult),
    RecoveryPlanResult(WireRecoveryPlan),
    RecoveryOutcome(WireRecoveryOutcome),
    RecoveryStatusResult(WireRecoveryStatus),
    Branched(WireBranchResult),
    DocumentContent(WireDocumentContent),
    ProjectReviewed {
        message: String,
        all_token: Option<String>,
        undo: bool,
        recovery: bool,
        token: Option<String>,
    },
    /// The lazy diff-review answer: the viewer builds its hunks from it.
    DocumentsDiffResult(WireDocumentsDiffResult),
}

/// Parse and validate one server NDJSON line. Never panics; every outcome is
/// classified so the UI loop can skip, ignore or exit as appropriate.
pub fn parse_server_line(raw: &str) -> ServerLine {
    let value: serde_json::Value = match serde_json::from_str(raw) {
        Ok(value) => value,
        Err(_) => return ServerLine::Malformed,
    };
    let Some(object) = value.as_object() else {
        return ServerLine::Malformed;
    };
    let Some(version) = object.get("version").and_then(|v| v.as_u64()) else {
        return ServerLine::Malformed;
    };
    if version != PROTOCOL_VERSION {
        return ServerLine::VersionMismatch(version);
    }
    let Some(event) = object.get("event") else {
        return ServerLine::Malformed;
    };
    let Some(kind) = event.get("type").and_then(|v| v.as_str()) else {
        return ServerLine::Malformed;
    };
    match kind {
        "snapshot" => {
            let Ok(snapshot) = serde_json::from_value::<WireSnapshot>(event["snapshot"].clone())
            else {
                return ServerLine::Malformed;
            };
            if snapshot.version != PROTOCOL_VERSION {
                return ServerLine::VersionMismatch(snapshot.version);
            }
            ServerLine::Event(ServerEvent::Snapshot(Box::new(snapshot)))
        }
        "transcript.appended" => {
            let Some(session_id) = event.get("sessionId").and_then(|v| v.as_str()) else {
                return ServerLine::Malformed;
            };
            let Ok(inner) = serde_json::from_value::<WireTranscriptEvent>(event["event"].clone())
            else {
                return ServerLine::Malformed;
            };
            ServerLine::Event(ServerEvent::TranscriptAppended {
                session_id: session_id.to_string(),
                event: inner,
            })
        }
        "transcript.paged" => {
            let Ok(page) = serde_json::from_value::<WireTranscriptPage>(event["page"].clone())
            else {
                return ServerLine::Malformed;
            };
            ServerLine::Event(ServerEvent::TranscriptPaged(page))
        }
        "session.updated" => {
            let Ok(session) = serde_json::from_value::<WireSession>(event["session"].clone())
            else {
                return ServerLine::Malformed;
            };
            ServerLine::Event(ServerEvent::SessionUpdated(session))
        }
        // The workbench contract emits "approval.changed"; the rs2 node
        // contract text names the same event "approval.updated". Accept both
        // so the client tracks whichever the transport server ships.
        "approval.changed" | "approval.updated" => {
            let Ok(approval) = serde_json::from_value::<WireApproval>(event["approval"].clone())
            else {
                return ServerLine::Malformed;
            };
            ServerLine::Event(ServerEvent::ApprovalChanged(approval))
        }
        "provider.changed" => {
            let Ok(provider) = serde_json::from_value::<WireProvider>(event["provider"].clone())
            else {
                return ServerLine::Malformed;
            };
            ServerLine::Event(ServerEvent::ProviderChanged(provider))
        }
        "provider.signin" => {
            let Some(url) = event.get("url").and_then(|v| v.as_str()) else {
                return ServerLine::Malformed;
            };
            ServerLine::Event(ServerEvent::ProviderSignIn(url.to_string()))
        }
        "intent.accepted" => {
            let Some(key) = event.get("idempotencyKey").and_then(|v| v.as_str()) else {
                return ServerLine::Malformed;
            };
            ServerLine::Event(ServerEvent::IntentAccepted(key.to_string()))
        }
        "intent.rejected" => {
            let Some(error) = event.get("error") else {
                return ServerLine::Malformed;
            };
            let (Some(code), Some(message)) = (
                error.get("code").and_then(|v| v.as_str()),
                error.get("message").and_then(|v| v.as_str()),
            ) else {
                return ServerLine::Malformed;
            };
            ServerLine::Event(ServerEvent::IntentRejected {
                idempotency_key: event
                    .get("idempotencyKey")
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
                code: code.to_string(),
                message: message.to_string(),
            })
        }
        "project.reviewed" => {
            let Some(message) = event["message"].as_str() else {
                return ServerLine::Malformed;
            };
            ServerLine::Event(ServerEvent::ProjectReviewed {
                recovery: event["recovery"].as_bool().unwrap_or(false),
                undo: event["undo"].as_bool().unwrap_or(false),
                all_token: event["allToken"].as_str().map(str::to_owned),
                message: message.to_string(),
                token: event["token"].as_str().map(str::to_owned),
            })
        }
        "diagnostic" => {
            let Some(message) = event.get("message").and_then(|v| v.as_str()) else {
                return ServerLine::Malformed;
            };
            ServerLine::Event(ServerEvent::Diagnostic(message.to_string()))
        }
        "session.export-result" => {
            let Ok(result) = serde_json::from_value::<WireExportResult>(event["result"].clone())
            else {
                return ServerLine::Malformed;
            };
            ServerLine::Event(ServerEvent::ExportResult(result))
        }
        "workspace.document-content" => {
            let Ok(result) = serde_json::from_value::<WireDocumentContent>(event["result"].clone())
            else {
                return ServerLine::Malformed;
            };
            ServerLine::Event(ServerEvent::DocumentContent(result))
        }
        "session.branched" => {
            let Ok(result) = serde_json::from_value::<WireBranchResult>(event["result"].clone())
            else {
                return ServerLine::Malformed;
            };
            ServerLine::Event(ServerEvent::Branched(result))
        }
        "workspace.recovery-plan-result" => {
            let Ok(result) = serde_json::from_value::<WireRecoveryPlan>(event["result"].clone())
            else {
                return ServerLine::Malformed;
            };
            ServerLine::Event(ServerEvent::RecoveryPlanResult(result))
        }
        "workspace.recovery-outcome" => {
            let Ok(result) = serde_json::from_value::<WireRecoveryOutcome>(event["result"].clone())
            else {
                return ServerLine::Malformed;
            };
            ServerLine::Event(ServerEvent::RecoveryOutcome(result))
        }
        "workspace.recovery-status-result" => {
            let Ok(result) = serde_json::from_value::<WireRecoveryStatus>(event["result"].clone())
            else {
                return ServerLine::Malformed;
            };
            ServerLine::Event(ServerEvent::RecoveryStatusResult(result))
        }
        "harness.admin-result" => {
            let Ok(result) = serde_json::from_value::<WireHarnessAdmin>(event["result"].clone())
            else {
                return ServerLine::Malformed;
            };
            ServerLine::Event(ServerEvent::HarnessAdminResult(result))
        }
        "session.compact-result" => {
            let Ok(result) = serde_json::from_value::<WireCompactResult>(event["result"].clone())
            else {
                return ServerLine::Malformed;
            };
            ServerLine::Event(ServerEvent::CompactResult(result))
        }
        "workspace.undo-preview-result" => {
            let Ok(result) =
                serde_json::from_value::<WireUndoPreviewResult>(event["result"].clone())
            else {
                return ServerLine::Malformed;
            };
            // The digest is the confirmation's identity: a malformed digest
            // is a malformed answer, never something the overlay may carry.
            let valid_digest = result.preview_digest.len() == 64
                && result
                    .preview_digest
                    .chars()
                    .all(|ch| ch.is_ascii_hexdigit() && !ch.is_ascii_uppercase());
            if result.operation_id.trim().is_empty() || !valid_digest {
                return ServerLine::Malformed;
            }
            ServerLine::Event(ServerEvent::UndoPreviewResult(result))
        }
        "documents.diff-result" => {
            let Ok(result) =
                serde_json::from_value::<WireDocumentsDiffResult>(event["result"].clone())
            else {
                return ServerLine::Malformed;
            };
            if result.operation_id.trim().is_empty() {
                return ServerLine::Malformed;
            }
            ServerLine::Event(ServerEvent::DocumentsDiffResult(result))
        }
        _ => ServerLine::Ignored,
    }
}

// ---------------------------------------------------------------------------
// Client intent serialization
// ---------------------------------------------------------------------------

pub fn valid_idempotency_key(key: &str) -> bool {
    (8..=128).contains(&key.len())
        && key
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, ':' | '_' | '-'))
}

static INTENT_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Fresh key shaped like `cli-<nanos>-<counter>` per the contract suggestion.
pub fn next_idempotency_key() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let counter = INTENT_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("cli-{nanos}-{counter}")
}

fn valid_session_id(session_id: &str) -> bool {
    !session_id.trim().is_empty() && session_id.len() <= 160
}

fn envelope(intent: serde_json::Value) -> String {
    serde_json::json!({
        "version": 1,
        "intent": intent,
    })
    .to_string()
}

pub fn session_create_intent(
    prompt: &str,
    idempotency_key: &str,
    model: Option<&str>,
    project: Option<&str>,
    agent: Option<&str>,
) -> Option<String> {
    if prompt.trim().is_empty()
        || prompt.encode_utf16().count() > 32000
        || !valid_idempotency_key(idempotency_key)
    {
        return None;
    }
    let mut intent = serde_json::json!({
        "type": "session.create",
        "prompt": prompt,
        "idempotencyKey": idempotency_key,
    });
    if let Some(model) = model {
        // The wire validates model text up to 200 chars; longer ids are
        // rejected server-side anyway, so an over-long selection degrades
        // to no model rather than a guaranteed-invalid intent.
        if !model.is_empty() && model.len() <= 200 {
            intent["model"] = serde_json::Value::String(model.to_string());
        }
    }
    if let Some(project) = project {
        // The wire validates project ids up to 160 chars; longer or empty
        // selections degrade to absent exactly like the model discipline,
        // never a guaranteed-invalid intent.
        if !project.is_empty() && project.len() <= 160 {
            intent["project"] = serde_json::Value::String(project.to_string());
        }
    }
    if let Some(agent) = agent {
        // Same degradation discipline as project: non-empty, 160 chars.
        if !agent.is_empty() && agent.len() <= 160 {
            intent["agent"] = serde_json::Value::String(agent.to_string());
        }
    }
    Some(envelope(intent))
}

/// The retry confirmation prompt, TS verbatim: the text the operator's
/// confirm sends to the child session, exactly the workspace.ts copy.
pub const RETRY_PROMPT_TEXT: &str =
    "Respond to the preceding user message. Inspect existing documents before making changes.";

/// Mint the retry confirmation-send key. The retry gesture mints two keys
/// mirroring the TS source exactly: branchIntent.key at gesture start, a
/// SEPARATE randomUUID before the confirmation shows. This helper encodes
/// the freshness invariant in one place: the send key is never the branch
/// key it was minted against.
pub fn retry_send_key(branch_key: &str) -> String {
    let mut key = next_idempotency_key();
    if key == branch_key {
        key = next_idempotency_key();
    }
    key
}

pub fn prompt_submit_intent(
    session_id: &str,
    prompt: &str,
    idempotency_key: &str,
) -> Option<String> {
    if !valid_session_id(session_id)
        || prompt.trim().is_empty()
        || prompt.encode_utf16().count() > 32000
        || !valid_idempotency_key(idempotency_key)
    {
        return None;
    }
    Some(envelope(serde_json::json!({
        "type": "prompt.submit",
        "sessionId": session_id,
        "prompt": prompt,
        "idempotencyKey": idempotency_key,
    })))
}

pub fn session_select_intent(session_id: &str) -> Option<String> {
    if !valid_session_id(session_id) {
        return None;
    }
    Some(envelope(serde_json::json!({
        "type": "session.select",
        "sessionId": session_id,
    })))
}

pub fn transcript_page_intent(
    session_id: &str,
    before_seq: Option<u64>,
    limit: Option<u64>,
) -> Option<String> {
    if !valid_session_id(session_id) {
        return None;
    }
    if matches!(before_seq, Some(0)) || matches!(limit, Some(0) | Some(501..)) {
        return None;
    }
    let mut intent = serde_json::json!({
        "type": "transcript.page",
        "sessionId": session_id,
    });
    if let Some(before) = before_seq {
        intent["beforeSeq"] = serde_json::Value::from(before);
    }
    if let Some(limit) = limit {
        intent["limit"] = serde_json::Value::from(limit);
    }
    Some(envelope(intent))
}

pub fn run_stop_intent(session_id: &str) -> Option<String> {
    if !valid_session_id(session_id) {
        return None;
    }
    Some(envelope(serde_json::json!({
        "type": "run.stop",
        "sessionId": session_id,
    })))
}

pub fn stage_project_intent(target: &str) -> Option<String> {
    Some(envelope(serde_json::json!({"type":"project.stage","target":target})))
}

pub fn project_review_intent(index: Option<usize>) -> Option<String> {
    let mut intent = serde_json::json!({"type":"project.review"});
    if let Some(number) = index {
        intent["index"] = number.into();
    }
    Some(envelope(intent))
}

pub fn project_recover_intent(token: &str, choice: &str) -> Option<String> {
    if !matches!(choice, "keep" | "restore" | "later" | "previous" | "next" | "commit" | "fileBack" | "fileNext") {
        return None;
    }
    Some(envelope(serde_json::json!({
        "type":"project.recover", "token":token, "choice":choice
    })))
}

pub fn project_undo_intent(seq: u64) -> Option<String> {
    Some(envelope(serde_json::json!({"type":"project.undo","seq":seq})))
}

pub fn project_apply_intent(token: &str) -> Option<String> {
    Some(envelope(
        serde_json::json!({"type":"project.apply","token":token}),
    ))
}

/// project.decide, exactly-once server state, no idempotency key.
/// `decision` is "confirmed" or "refused"; a second decide is rejected
/// server-side, so the client emits exactly one per keypress.
pub fn project_decide_intent(decision: &str) -> Option<String> {
    let intent = serde_json::json!({
        "type": "project.decide",
        "decision": decision,
    });
    Some(envelope(intent))
}

pub fn approval_decide_intent(
    hold_id: &str,
    decision: &str,
    by: &str,
    reason: Option<&str>,
) -> Option<String> {
    if hold_id.trim().is_empty()
        || hold_id.len() > 160
        || !matches!(decision, "approved" | "denied")
        || by.trim().is_empty()
    {
        return None;
    }
    let mut intent = serde_json::json!({
        "type": "approval.decide",
        "holdId": hold_id,
        "decision": decision,
        "by": by,
    });
    if let Some(reason) = reason {
        intent["reason"] = serde_json::Value::String(reason.to_string());
    }
    Some(envelope(intent))
}

/// workspace.undo-preview, asks the server to recompute one operation's
/// reversal. No idempotency key: a preview is a read, and the answer event
/// is not keyed. `sessionId`/`operationId` validate against the wire's
/// bounds exactly like the other intents.
pub fn undo_preview_intent(session_id: &str, operation_id: &str) -> Option<String> {
    if !valid_session_id(session_id) || operation_id.trim().is_empty() || operation_id.len() > 240 {
        return None;
    }
    Some(envelope(serde_json::json!({
        "type": "workspace.undo-preview",
        "sessionId": session_id,
        "operationId": operation_id,
    })))
}

/// workspace.undo, the mutation intent. Carries the digest the operator
/// confirmed plus a fresh idempotency key: the server recomputes the
/// preview, rejects drift rather than applying blindly, and a retried key
/// returns the same accepted outcome.
pub fn undo_intent(
    session_id: &str,
    operation_id: &str,
    confirmed_preview_digest: &str,
    idempotency_key: &str,
) -> Option<String> {
    let valid_digest = confirmed_preview_digest.len() == 64
        && confirmed_preview_digest
            .chars()
            .all(|ch| ch.is_ascii_hexdigit() && !ch.is_ascii_uppercase());
    if !valid_session_id(session_id)
        || operation_id.trim().is_empty()
        || operation_id.len() > 240
        || !valid_digest
        || !valid_idempotency_key(idempotency_key)
    {
        return None;
    }
    Some(envelope(serde_json::json!({
        "type": "workspace.undo",
        "sessionId": session_id,
        "operationId": operation_id,
        "confirmedPreviewDigest": confirmed_preview_digest,
        "idempotencyKey": idempotency_key,
    })))
}

/// settings.patch, the settings mutation intent. One intent covers both
/// numeric limits and text selections; the server routes each key by
/// registry membership. Naturally idempotent: the same patch converges, so
/// the key only dedupes retries. Values pass unexamined here, type, range
/// and shape are the server's domain validation, and a client that guessed
/// them would duplicate the registry with worse error messages.
pub fn settings_patch_intent(
    patch: &serde_json::Map<String, serde_json::Value>,
    idempotency_key: &str,
) -> Option<String> {
    if patch.is_empty() || patch.len() > 64 || !valid_idempotency_key(idempotency_key) {
        return None;
    }
    if patch
        .keys()
        .any(|key| key.trim().is_empty() || key.len() > 80)
    {
        return None;
    }
    Some(envelope(serde_json::json!({
        "type": "settings.patch",
        "patch": patch,
        "idempotencyKey": idempotency_key,
    })))
}

/// session.patch, session metadata mutation: title, pinned, archived or
/// tags. `project` never crosses: rebinding is an authority decision, not
/// wire metadata. Naturally convergent, so the key dedupes retries only.
pub fn session_patch_intent(
    session_id: &str,
    patch: &serde_json::Map<String, serde_json::Value>,
    idempotency_key: &str,
) -> Option<String> {
    if session_id.trim().is_empty()
        || session_id.len() > 160
        || patch.is_empty()
        || patch.len() > 8
        || !valid_idempotency_key(idempotency_key)
    {
        return None;
    }
    if patch
        .keys()
        .any(|key| key.trim().is_empty() || key.len() > 80)
    {
        return None;
    }
    Some(envelope(serde_json::json!({
        "type": "session.patch",
        "sessionId": session_id,
        "patch": patch,
        "idempotencyKey": idempotency_key,
    })))
}

/// provider.connect: the server maps the preset id to its endpoint, checks
/// the key by reading the model catalog and saves it on success.
pub fn provider_connect_intent(provider_id: &str, api_key: &str, idempotency_key: &str) -> Option<String> {
    if provider_id.trim().is_empty()
        || provider_id.len() > 80
        || api_key.len() > 4096
        || !valid_idempotency_key(idempotency_key)
    {
        return None;
    }
    Some(envelope(serde_json::json!({
        "type": "provider.connect",
        "providerId": provider_id,
        "apiKey": api_key,
        "idempotencyKey": idempotency_key,
    })))
}

/// session.model.select, the TS session-scoped model override. Naturally
/// convergent like settings.patch: applying the same model twice converges,
/// so the key dedupes retries only; settle-state and catalog refusals are
/// the server's, the client never pre-validates them.
pub fn session_model_select_intent(
    session_id: &str,
    model_id: &str,
    idempotency_key: &str,
) -> Option<String> {
    if session_id.trim().is_empty()
        || session_id.len() > 160
        || model_id.trim().is_empty()
        || model_id.len() > 240
        || !valid_idempotency_key(idempotency_key)
    {
        return None;
    }
    Some(envelope(serde_json::json!({
        "type": "session.model.select",
        "sessionId": session_id,
        "modelId": model_id,
        "idempotencyKey": idempotency_key,
    })))
}

/// harness.admin, the proposal gate. approve and reject name the full digest
/// of a proposal the operator was shown.
pub fn harness_admin_intent(
    session_id: &str,
    verb: &str,
    digest: Option<&str>,
    idempotency_key: &str,
) -> Option<String> {
    let digest_ok = match (verb, digest) {
        ("list" | "progress", None) => true,
        ("approve" | "reject", Some(value)) => {
            value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
        }
        _ => false,
    };
    if !digest_ok || !valid_session_id(session_id) || !valid_idempotency_key(idempotency_key) {
        return None;
    }
    let mut intent = serde_json::json!({
        "type": "harness.admin",
        "sessionId": session_id,
        "verb": verb,
        "idempotencyKey": idempotency_key,
    });
    if let Some(value) = digest {
        intent["digest"] = value.into();
    }
    Some(envelope(intent))
}

/// harness.admin for the style search. The value is the instruction for add
/// and the shown digest for start and use.
pub fn harness_style_intent(
    session_id: &str,
    command: &str,
    value: Option<&str>,
    idempotency_key: &str,
) -> Option<String> {
    if !matches!(command, "status" | "add" | "start" | "use" | "off" | "clear")
        || value.is_some_and(|text| text.is_empty() || text.chars().count() > 400)
        || !valid_session_id(session_id)
        || !valid_idempotency_key(idempotency_key)
    {
        return None;
    }
    let mut intent = serde_json::json!({
        "type": "harness.admin",
        "sessionId": session_id,
        "verb": "style",
        "command": command,
        "idempotencyKey": idempotency_key,
    });
    if let Some(text) = value {
        intent["value"] = text.into();
    }
    Some(envelope(intent))
}

/// session.compact, context compaction drift-checked by tail seq. The seq
/// is the newest transcript row the client has SEEN, not the server's
/// truth: drift means events arrived the operator never reviewed. The
/// server compares against the live tail and rejects with the TS wording.
pub fn session_compact_intent(
    session_id: &str,
    confirmed_tail_seq: u64,
    idempotency_key: &str,
) -> Option<String> {
    if session_id.trim().is_empty()
        || session_id.len() > 160
        || !valid_idempotency_key(idempotency_key)
    {
        return None;
    }
    Some(envelope(serde_json::json!({
        "type": "session.compact",
        "sessionId": session_id,
        "confirmedTailSeq": confirmed_tail_seq,
        "idempotencyKey": idempotency_key,
    })))
}

/// session.export, server-side export with the TS write discipline exactly:
/// the server resolves the directory, generates the filename, writes wx/0600.
/// The client never supplies a host path. Document exports carry the path of
/// the document selected in the documents panel, the server never guesses.
/// Share exports carry confirmedShareDigest, sha256 over the exact bytes the
/// operator previewed; the server recomputes the document and refuses drift.
pub fn session_export_intent(
    kind: &str,
    session_id: &str,
    document_path: Option<&str>,
    confirmed_share_digest: Option<&str>,
    idempotency_key: &str,
) -> Option<String> {
    if !matches!(kind, "ledger" | "chat" | "document" | "share")
        || session_id.trim().is_empty()
        || session_id.len() > 160
        || !valid_idempotency_key(idempotency_key)
    {
        return None;
    }
    if kind == "document" {
        let path = document_path?;
        if path.trim().is_empty() || path.len() > 400 {
            return None;
        }
    } else if document_path.is_some() {
        return None;
    }
    // The digest rides share exports only: hex sha256, never absent there.
    match confirmed_share_digest {
        Some(digest)
            if kind == "share"
                && digest.len() == 64
                && digest.bytes().all(|byte| byte.is_ascii_hexdigit()) => {}
        None if kind != "share" => {}
        _ => return None,
    }
    let mut intent = serde_json::json!({
        "type": "session.export",
        "kind": kind,
        "sessionId": session_id,
        "idempotencyKey": idempotency_key,
    });
    if let Some(path) = document_path {
        intent["documentPath"] = serde_json::Value::String(path.to_string());
    }
    if let Some(digest) = confirmed_share_digest {
        intent["confirmedShareDigest"] = serde_json::Value::String(digest.to_string());
    }
    Some(envelope(intent))
}

/// agent.revoke, the operator revocation mutation: the server drops the
/// agent's local grants, stops its sessions and signs agent_revoke
/// evidence. Revocation is NOT convergent (the second execution refuses
/// already-revoked), so the idempotency key is the exactly-once anchor
/// through the server's completion cache, never a retry hint.
pub fn agent_revoke_intent(agent_id: &str, idempotency_key: &str) -> Option<String> {
    if agent_id.trim().is_empty() || agent_id.len() > 240 {
        return None;
    }
    if !valid_idempotency_key(idempotency_key) {
        return None;
    }
    Some(envelope(serde_json::json!({
        "type": "agent.revoke",
        "agentId": agent_id,
        "idempotencyKey": idempotency_key,
    })))
}

// ---------------------------------------------------------------------------
// r27 rewind/recovery wire shapes
// ---------------------------------------------------------------------------

#[allow(dead_code)] // the wire carries it, the display reads what it needs
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireRecoveryStep {
    pub operation_id: String,
    pub sequence: u64,
    pub scope: String,
    pub resources: Vec<String>,
}

#[allow(dead_code)] // the wire carries it, the display reads what it needs
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireRecoveryPlan {
    pub job_id: String,
    pub plan_digest: String,
    pub selection_kind: String,
    pub boundary_sequence: u64,
    pub boundary_digest: String,
    pub steps: Vec<WireRecoveryStep>,
    pub step_count: u64,
    pub steps_truncated: bool,
    pub residuals: Vec<serde_json::Value>,
    pub residual_count: u64,
    pub residuals_truncated: bool,
}

#[allow(dead_code)] // the wire carries it, the display reads what it needs
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireRecoveryOutcome {
    pub job_id: String,
    pub status: String,
    #[serde(default)]
    pub unconfirmed: Option<bool>,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub outcomes: Option<Vec<serde_json::Value>>,
    #[serde(default)]
    pub residuals: Option<Vec<serde_json::Value>>,
    #[serde(default)]
    pub pause: Option<serde_json::Value>,
}

#[allow(dead_code)] // the wire carries it, the display reads what it needs
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireRecoveryStatus {
    pub job_id: String,
    pub shape: String,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub plan_digest: Option<String>,
    pub detail_json: String,
}

/// workspace.recovery-plan, the client mints the job id (TS parity: the TS
/// surface passes randomUUID()); replanning the same job converges.
pub fn recovery_plan_intent(
    session_id: &str,
    job_id: &str,
    operation_ids: &[String],
    idempotency_key: &str,
) -> Option<String> {
    if session_id.trim().is_empty()
        || session_id.len() > 160
        || job_id.trim().is_empty()
        || job_id.len() > 160
        || operation_ids.is_empty()
        || operation_ids.len() > 1000
        || !valid_idempotency_key(idempotency_key)
    {
        return None;
    }
    if operation_ids
        .iter()
        .any(|id| id.trim().is_empty() || id.len() > 120)
    {
        return None;
    }
    Some(envelope(serde_json::json!({
        "type": "workspace.recovery-plan",
        "sessionId": session_id,
        "jobId": job_id,
        "selection": { "kind": "operations", "operationIds": operation_ids },
        "idempotencyKey": idempotency_key,
    })))
}

/// workspace.recovery-apply, the digest is the operator-confirmed plan's
/// identity; the server reloads the signed plan and compares, which IS the
/// drift gate. The approval is inherent in the intent: sending it is the
/// operator's confirmation (input.approved !== true throws server-side).
pub fn recovery_apply_intent(
    session_id: &str,
    job_id: &str,
    confirmed_plan_digest: &str,
    idempotency_key: &str,
) -> Option<String> {
    if session_id.trim().is_empty()
        || job_id.trim().is_empty()
        || confirmed_plan_digest.len() != 64
        || !valid_idempotency_key(idempotency_key)
    {
        return None;
    }
    Some(envelope(serde_json::json!({
        "type": "workspace.recovery-apply",
        "sessionId": session_id,
        "jobId": job_id,
        "confirmedPlanDigest": confirmed_plan_digest,
        "idempotencyKey": idempotency_key,
    })))
}

/// workspace.recovery-status, the read-only refresh. No key: a read mutates
/// nothing.
pub fn recovery_status_intent(session_id: &str, job_id: &str) -> Option<String> {
    if session_id.trim().is_empty() || job_id.trim().is_empty() {
        return None;
    }
    Some(envelope(serde_json::json!({
        "type": "workspace.recovery-status",
        "sessionId": session_id,
        "jobId": job_id,
    })))
}

/// session.branch, deep-copies the conversation at a transcript seq with
/// documents snapshotted. seq absent means the server resolves the newest
/// user event, mirroring TS exactly. Idempotency is the workbench's own
/// (key + payload) dedupe; the wire passes the key through untouched.
pub fn session_branch_intent(
    session_id: &str,
    seq: Option<u64>,
    idempotency_key: &str,
) -> Option<String> {
    if session_id.trim().is_empty()
        || session_id.len() > 160
        || !valid_idempotency_key(idempotency_key)
    {
        return None;
    }
    let mut intent = serde_json::json!({
        "type": "session.branch",
        "sessionId": session_id,
        "idempotencyKey": idempotency_key,
    });
    if let Some(seq) = seq {
        if seq == 0 {
            return None;
        }
        intent["seq"] = serde_json::Value::Number(seq.into());
    }
    Some(envelope(intent))
}

#[allow(dead_code)] // the wire carries it, the display reads what it needs
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireBranchResult {
    pub parent_id: String,
    pub child_id: String,
    pub seq: u64,
}

/// workspace.document-read - no key: a read mutates nothing.
pub fn document_read_intent(session_id: &str, path: &str) -> Option<String> {
    if session_id.trim().is_empty() || path.trim().is_empty() || path.len() > 240 {
        return None;
    }
    Some(envelope(serde_json::json!({
        "type": "workspace.document-read",
        "sessionId": session_id,
        "path": path,
    })))
}

/// workspace.document-edit - the expected revision is the optimistic
/// concurrency token the server validates; expectedRevision null means the
/// document is absent (creation semantics in the domain).
pub fn document_edit_intent(
    session_id: &str,
    path: &str,
    content: &str,
    expected_revision: Option<&str>,
    idempotency_key: &str,
) -> Option<String> {
    if session_id.trim().is_empty()
        || path.trim().is_empty()
        || path.len() > 240
        || content.len() > 256_000
        || !valid_idempotency_key(idempotency_key)
    {
        return None;
    }
    Some(envelope(serde_json::json!({
        "type": "workspace.document-edit",
        "sessionId": session_id,
        "path": path,
        "content": content,
        "expectedRevision": expected_revision,
        "idempotencyKey": idempotency_key,
    })))
}

#[allow(dead_code)]
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireDocumentContent {
    pub path: String,
    pub content: String,
    pub revision: String,
}

/// The lazy documents.diff answer: one workspace operation's full before
/// and after content exactly as the workspace operation record holds them,
/// with the TS verbatim fallback "[does not exist]" for missing sides
/// (creation carries no before, deletion carries no after). Refusals are
/// intent.rejected server-side; this event only ever carries content the
/// operator can review end to end, never truncated content.
#[allow(dead_code)]
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WireDocumentsDiffResult {
    pub operation_id: String,
    pub path: String,
    pub kind: String,
    pub before: String,
    pub after: String,
}

/// documents.diff - a read-only point query exactly like transcript.page,
/// no mutation, no idempotency key. The intent carries only the operation
/// id; the server resolves the caller's projected session workspace and
/// refuses honestly when the operation is unknown or outside it.
pub fn documents_diff_intent(operation_id: &str) -> Option<String> {
    if operation_id.trim().is_empty() || operation_id.len() > 240 {
        return None;
    }
    Some(envelope(serde_json::json!({
        "type": "documents.diff",
        "operationId": operation_id,
    })))
}

pub fn project_editor_intent(token: Option<&str>, seq: Option<u64>, diff: bool) -> Option<String> {
    let mut request = serde_json::json!({"type":"project.editor", "mode": if diff {"diff"} else {"edit"}});
    match (token, seq) {
        (Some(t), None) => request["token"] = t.into(),
        (None, Some(n)) if n > 0 => request["seq"] = n.into(),
        _ => return None,
    }
    Some(envelope(request))
}

pub fn project_git_intent() -> Option<String> {
    Some(envelope(serde_json::json!({"type":"project.git"})))
}
