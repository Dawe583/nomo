//! Client-side model rebuilt from server protocol events.
//!
//! Every `snapshot` event replaces the model wholesale; granular events
//! patch it incrementally. Transcript rows deduplicate by `seq`. Rows stream
//! in two directions: `transcript.appended` grows the tail live, while
//! `transcript.paged` prepends older history fetched through the paging
//! channel. Retention is capped at 2000 rows; rows drop only at the head.
//!
//! Scroll anchoring note: the viewport scroll offset is measured from the
//! bottom, so head growth (paging) and head drops (capping) never move the
//! content the operator is reading, only tail growth does. Rows appended at
//! the tail are therefore tracked in `tail_appended` so the event loop can
//! anchor precisely; head changes need no adjustment.

use crate::protocol::{
    ServerEvent, WireApproval, WireContextPanel, WireDocumentsPanel, WireHealthPanel,
    WireLearnedPanel, WireLedgerChain, WireMemoryPanel, WirePaletteCommand, WirePolicyPanel,
    WireProjectOffer,
    WireProjectsPanel, WireProviderCatalog, WireRunsPanel, WireSession, WireSessionCreateInput,
    WireSettingsPanel, WireSnapshot, WireToolsPanel, WireUsage, WireUsagePanel,
};
use std::collections::{HashMap, HashSet};

pub const TRANSCRIPT_CAP: usize = 2000;

#[derive(Clone, Debug)]
pub struct TranscriptRow {
    pub seq: u64,
    pub kind: String,
    pub text: String,
    /// Wire event type when the server sent one; empty string otherwise.
    pub wire_type: String,
    /// Wire timestamp verbatim; empty when the row never carried one.
    /// The activity strip parses this for gap and span derivations.
    pub at: String,
    /// The run the wire event belongs to when it names one (r41: the todo
    /// ownership rule and the run inspector key off it).
    pub run_id: Option<String>,
    /// The wire payload retained for tool-kind rows only, the targeted
    /// retention the r41 brief prescribes: todo.updated carries the
    /// structured checklist and tool.started/tool.result carry the detail
    /// the expand modes render. Nothing else retains a payload; wire
    /// payloads are unbounded and the transcript cap is 2000 rows, so a
    /// blanket retain would be an unmeasured memory claim. Rows whose
    /// serialized payload exceeds the cap retain nothing and set
    /// `payload_capped` instead, honest absence over a torn value.
    pub payload: Option<serde_json::Value>,
    /// True when the wire carried a payload this row did not retain
    /// because it exceeded the retention cap.
    pub payload_capped: bool,
}

/// The tool-activity render mode, mirroring TS ToolActivityMode exactly
/// (compact/details/expanded, workspace.ts:11520): compact renders one
/// summary line per tool row, details renders the recorded detail bounded,
/// expanded lifts the bounds. Client-local only; /expand sets expanded in
/// one direction exactly like TS, Ctrl+O cycles.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ToolActivityMode {
    Compact,
    #[default]
    Details,
    Expanded,
}

impl ToolActivityMode {
    /// The cycle order exactly like TS nextToolActivityMode:
    /// compact, details, expanded, wrapping.
    pub fn next(self) -> Self {
        match self {
            Self::Compact => Self::Details,
            Self::Details => Self::Expanded,
            Self::Expanded => Self::Compact,
        }
    }

    /// The mode word exactly as the TS status hint prints it.
    pub fn word(self) -> &'static str {
        match self {
            Self::Compact => "compact",
            Self::Details => "details",
            Self::Expanded => "expanded",
        }
    }
}

/// The per-row serialized payload retention cap (r41, 16 KiB).
pub const PAYLOAD_RETENTION_CAP: usize = 16 * 1024;

/// Retain a wire payload for a tool-kind row under the cap exactly. The
/// size is measured on the serialized form because that is what memory
/// tracks closest; a payload over the cap is dropped whole, never torn.
pub fn retain_payload(
    kind: &str,
    payload: &Option<serde_json::Value>,
) -> (Option<serde_json::Value>, bool) {
    if kind != "tool" {
        return (None, false);
    }
    let Some(value) = payload else {
        return (None, false);
    };
    let size = serde_json::to_string(value)
        .map(|text| text.len())
        .unwrap_or(usize::MAX);
    if size <= PAYLOAD_RETENTION_CAP {
        (Some(value.clone()), false)
    } else {
        (None, true)
    }
}


/// Client-local TUI mode, mirroring the TS `TuiMode` union. Accept mode is
/// presentation only in TS: it shortens the edit-key surface but never
/// weakens tool approvals, so the Rust client carries it as a real mode word
/// without inventing a bypass.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Normal,
    Accept,
    Plan,
}

impl Mode {
    pub fn word(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Accept => "accept",
            Self::Plan => "plan",
        }
    }
}

#[derive(Default)]
pub struct ClientState {
    /// True once the first snapshot has arrived; before that the UI shows a
    /// waiting surface rather than fabricated session facts.
    pub connected: bool,
    pub session_id: String,
    pub model: String,
    pub status: String,
    /// Client-local substring filter over panel rows - /filter arg sets,
    /// bare /filter clears. Never sent over the wire.
    pub filter: String,
    pub run_tokens: u64,
    /// Tokens exactly as the wire carries them: totalTokens preferred,
    /// runTokenCount otherwise. None when the snapshot carries no usage
    /// object at all, the footer strip stays honestly blank then.
    pub usage_tokens: Option<u64>,
    pub latest_seq: u64,
    pub transcript: Vec<TranscriptRow>,
    pub sessions: Vec<WireSession>,
    pub approvals: Vec<WireApproval>,
    pub provider_status: String,
    /// Pending project-access offer straight from the wire. Absent means
    /// none was offered or it was decided, the client never invents one.
    pub project_offer: Option<WireProjectOffer>,
    /// Wire model catalog. `None` means the server does not project one at
    /// all (older server); `Some(vec![])` means an empty catalog, distinct
    /// honest states for the picker.
    pub model_catalog: Option<Vec<WireProviderCatalog>>,
    /// Session-scoped usage panel surface; cloned per snapshot, absent when
    /// the wire does not carry one.
    pub usage_panel: Option<WireUsagePanel>,
    /// Workspace-scoped ledger chains surface; cloned per snapshot. Chains
    /// outlive any one session, unlike the usage panel there is no
    /// session-change reset here, because the wire surface is
    /// workspace-scoped: a session switch does not invalidate evidence.
    /// Absent when the wire carries no chains or verification is pending.
    pub ledger_chains: Option<Vec<WireLedgerChain>>,
    /// Workspace-scoped learned-rules surface; cloned per snapshot. Mined
    /// server-side in the same pass as the chains, so it rides exactly the
    /// ledger surface's scoping: a session switch never drops evidence.
    /// Absent when the wire carries no panel, never fabricated rules.
    pub learned_panel: Option<WireLearnedPanel>,
    /// Session-scoped documents surface; cloned per snapshot, dropped when
    /// the wire omits it. Session-scoped like the usage panel: documents
    /// belong to the session workspace, so the panel resets on session
    /// change exactly like usage.
    pub documents_panel: Option<WireDocumentsPanel>,
    /// Harness settings surface; cloned per snapshot. Workbench-scoped, not
    /// session-scoped: the limits govern every run, so a session switch is
    /// not a reason to drop or reset anything here.
    pub settings_panel: Option<WireSettingsPanel>,
    /// Workspace-scoped runs surface; cloned per snapshot. Runs outlive
    /// any one session exactly like the ledger chains, so a session switch
    /// never drops or resets this surface. Absent when the wire carries no
    /// runs panel, never fabricated rows.
    pub runs_panel: Option<WireRunsPanel>,
    /// Workspace-scoped health surface; cloned per snapshot. Subsystem
    /// health never depends on which session is focused, exactly like the
    /// runs surface, so a session switch never drops the verdict. Absent
    /// when the wire carries no health panel, never fabricated checks.
    pub health_panel: Option<WireHealthPanel>,
    /// Session-scoped tools surface; cloned per snapshot. The catalog is
    /// the focused session's own exactly like the usage panel, so a
    /// session switch drops the panel client-side while the server
    /// re-projects. Absent when the wire carries no tools surface at all,
    /// never fabricated rows.
    pub tools_panel: Option<WireToolsPanel>,
    /// Workspace-scoped memory surface; cloned per snapshot. Memory facts
    /// outlive any one session exactly like the runs surface, so a session
    /// switch never drops the panel. Absent when the wire carries no
    /// memory surface, never fabricated counts.
    pub memory_panel: Option<WireMemoryPanel>,
    /// Session-scoped context surface; cloned per snapshot. The context
    /// belongs to the focused session exactly like the usage panel, so a
    /// session switch drops it client-side while the server re-projects.
    /// Absent when the wire carries no context surface, never fabricated
    /// rows.
    pub context_panel: Option<WireContextPanel>,
    /// Workspace-scoped policy surface; cloned per snapshot. Consent rows
    /// never depend on which session is focused, exactly like the health
    /// surface. Absent when the wire carries no policy surface, never
    /// fabricated rows.
    pub policy_panel: Option<WirePolicyPanel>,
    /// Workspace-scoped projects surface; cloned per snapshot. Projects
    /// outlive any one session, so a session switch never drops the panel.
    /// Absent when the wire carries no projects surface, never fabricated
    /// rows.
    pub projects_panel: Option<WireProjectsPanel>,
    /// Discovery rows for the /project and /agent selections; cloned per
    /// snapshot. Absent when both sides are unreadable server-side.
    pub session_create_input: Option<WireSessionCreateInput>,
    /// Default model for NEW sessions chosen in the picker or via /model.
    /// Client-side only: never a server mutation, survives a rejected
    /// session.create exactly because the server never saw it as state.
    pub pending_model: Option<String>,
    /// Client-local tool-activity mode (r41): compact/details/expanded,
    /// exactly the TS machine. Lives in state because the transcript
    /// rendering derives from it and every caller already threads state.
    /// Never on the wire, never persisted in this wave.
    pub activity_mode: ToolActivityMode,
    /// Client-local TUI mode (r43): plan mode prefixes prompts at send time,
    /// accept mode is presentation only. The wire never sees an unprefixed
    /// plan prompt, and the prefix never becomes part of the composer draft.
    pub mode: Mode,
    /// Mode to restore when plan mode toggles off, exactly like TS
    /// `modeBeforePlan`. Accept mode must survive a plan round trip.
    pub mode_before_plan: Option<Mode>,
    pub palette_len: usize,
    /// Palette command metadata exactly as the wire carries it. May be
    /// empty, the palette panel then shows the honest empty state.
    pub palette: Vec<WirePaletteCommand>,
    /// Full usage object when the wire carries one, for detail panels.
    pub usage: Option<WireUsage>,
    pub server_diagnostics: Vec<String>,
    /// Count of malformed stdin lines skipped. Surfaced in the footer.
    pub malformed_lines: u64,
    /// Server-reported truth: older rows exist beyond what is retained.
    pub has_more: bool,
    /// Cursor for the next older page, exactly as the server reports it.
    pub next_before_seq: Option<u64>,
    /// `beforeSeq` of the single in-flight page request, if any.
    pub paging_in_flight: Option<u64>,
    /// Every `beforeSeq` ever requested for the current transcript. A page is
    /// never requested twice, even if its response carried no usable rows.
    pub pages_requested: HashSet<u64>,
    /// Rows appended at the tail since the last viewport reconciliation.
    /// Drained by the event loop; used only for scroll anchoring.
    tail_appended: Vec<TranscriptRow>,
    /// Session display labels derived client-side from the earliest user
    /// transcript row ever seen per session (seq, label). Survives session
    /// switches because transcripts for other sessions are never retained ,
    /// this memo is the only place their text persists. Sessions without
    /// any loaded user rows honestly show their id.
    session_labels: HashMap<String, (u64, String)>,
    // Wire-carried session titles (R31): present means operator-chosen.
    session_titles: HashMap<String, String>,
}

/// First line of the prompt, truncated to at most 40 characters at a char
/// boundary. NOTE: char boundaries, not full grapheme clusters, a
/// trailing combining mark can theoretically split (no grapheme crate in
/// the pinned dependency set); documented, practically invisible.
pub fn derive_label(text: &str) -> String {
    let first_line = text.lines().next().unwrap_or("").trim();
    let mut out = String::new();
    for (count, ch) in first_line.chars().enumerate() {
        if count >= 40 {
            out.push('…');
            break;
        }
        out.push(ch);
    }
    out
}

impl ClientState {
    pub fn new() -> Self {
        Self {
            status: "connecting".to_string(),
            provider_status: "unknown".to_string(),
            project_offer: None,
            model_catalog: None,
            usage_panel: None,
            ledger_chains: None,
            documents_panel: None,
            settings_panel: None,
            pending_model: None,
            ..Self::default()
        }
    }

    pub fn has_active_session(&self) -> bool {
        self.connected && !self.session_id.is_empty()
    }

    /// True while plan mode prefixes outgoing prompts.
    pub fn plan_mode(&self) -> bool {
        self.mode == Mode::Plan
    }

    /// Enter plan mode, remembering the mode to restore on toggle off.
    pub fn set_plan_mode(&mut self) {
        if self.mode != Mode::Plan {
            self.mode_before_plan = Some(self.mode);
        }
        self.mode = Mode::Plan;
    }

    /// Toggle plan mode and return the resulting mode.
    pub fn toggle_plan_mode(&mut self) -> Mode {
        if self.mode == Mode::Plan {
            self.mode = self.mode_before_plan.take().unwrap_or(Mode::Normal);
        } else {
            self.set_plan_mode();
        }
        self.mode
    }

    /// Cycle normal -> accept -> plan -> normal, exactly like TS `cycleMode`.
    pub fn cycle_mode(&mut self) -> Mode {
        let previous = self.mode;
        self.mode = match self.mode {
            Mode::Normal => Mode::Accept,
            Mode::Accept => Mode::Plan,
            Mode::Plan => Mode::Normal,
        };
        self.mode_before_plan = if self.mode == Mode::Plan {
            Some(previous)
        } else {
            None
        };
        self.mode
    }

    pub fn pending_approvals(&self) -> Vec<&WireApproval> {
        self.approvals
            .iter()
            .filter(|approval| approval.status == "pending")
            .collect()
    }

    /// Rows appended at the tail since the last drain, for anchoring math.
    pub fn take_tail_appended(&mut self) -> Vec<TranscriptRow> {
        std::mem::take(&mut self.tail_appended)
    }

    /// Whether a page request should be issued for the current transcript
    /// when the operator scrolls to the oldest retained row. Never more than
    /// one in flight; never the same `beforeSeq` twice.
    pub fn page_request_needed(&self) -> Option<u64> {
        if !self.has_more || !self.has_active_session() {
            return None;
        }
        let before = self.next_before_seq?;
        if self.paging_in_flight.is_some() || self.pages_requested.contains(&before) {
            return None;
        }
        Some(before)
    }

    /// Mark a page request as emitted.
    pub fn note_page_requested(&mut self, before_seq: u64) {
        self.paging_in_flight = Some(before_seq);
        self.pages_requested.insert(before_seq);
    }

    /// Apply one server event. Returns true when the projected session
    /// changed (the caller resets scroll to the bottom).
    pub fn apply(&mut self, event: ServerEvent) -> bool {
        let previous_session = self.session_id.clone();
        match event {
            ServerEvent::Snapshot(snapshot) => self.apply_snapshot(&snapshot),
            ServerEvent::TranscriptAppended { session_id, event } => {
                if event.kind == "user" {
                    self.note_user_row(&session_id, event.seq, &event.text);
                }
                if session_id != self.session_id
                    || self.transcript.iter().any(|row| row.seq == event.seq)
                {
                    return false;
                }
                let (payload, payload_capped) = retain_payload(&event.kind, &event.payload);
                let row = TranscriptRow {
                    seq: event.seq,
                    kind: event.kind,
                    text: event.text,
                    wire_type: event.event_type.unwrap_or_default(),
                    at: event.at,
                    run_id: event.run_id,
                    payload,
                    payload_capped,
                };

                self.transcript.push(row.clone());
                self.transcript.sort_by_key(|existing| existing.seq);
                self.cap_transcript();
                self.tail_appended.push(row);
                if let Some(last) = self.transcript.last() {
                    self.latest_seq = self.latest_seq.max(last.seq);
                }
            }
            ServerEvent::TranscriptPaged(page) => {
                // Whatever the in-flight request was, it is now answered.
                self.paging_in_flight = None;
                for event in &page.events {
                    if event.kind == "user" {
                        self.note_user_row(&page.session_id, event.seq, &event.text);
                    }
                }
                if page.session_id != self.session_id {
                    return self.session_id != previous_session;
                }
                let existing: HashSet<u64> = self.transcript.iter().map(|row| row.seq).collect();
                let mut fresh: Vec<TranscriptRow> = page
                    .events
                    .iter()
                    .filter(|event| !existing.contains(&event.seq))
                    .map(|event| {
                        let (payload, payload_capped) =
                            retain_payload(&event.kind, &event.payload);
                        TranscriptRow {
                            seq: event.seq,
                            kind: event.kind.clone(),
                            text: event.text.clone(),
                            wire_type: event.event_type.clone().unwrap_or_default(),
                            at: event.at.clone(),
                            run_id: event.run_id.clone(),
                            payload,
                            payload_capped,
                        }
                    })

                    .collect();
                if !fresh.is_empty() {
                    fresh.extend(self.transcript.iter().cloned());
                    fresh.sort_by_key(|row| row.seq);
                    self.transcript = fresh;
                    self.cap_transcript();
                }
                self.has_more = page.has_more;
                self.next_before_seq = page.next_before_seq;
            }
            ServerEvent::SessionUpdated(session) => {
                self.note_wire_title(&session.id.clone(), session.title.as_deref());
                if session.id == self.session_id {
                    self.model = session.model.clone();
                    self.status = session.status.clone();
                    self.run_tokens = session.run_token_count;
                }
                if let Some(existing) = self
                    .sessions
                    .iter_mut()
                    .find(|existing| existing.id == session.id)
                {
                    *existing = session;
                } else {
                    self.sessions.push(session);
                }
            }
            ServerEvent::ApprovalChanged(approval) => {
                if let Some(existing) = self
                    .approvals
                    .iter_mut()
                    .find(|existing| existing.hold_id == approval.hold_id)
                {
                    *existing = approval;
                } else {
                    self.approvals.push(approval);
                }
                self.approvals
                    .retain(|existing| existing.status == "pending");
            }
            ServerEvent::ProviderChanged(provider) => {
                self.provider_status = provider.status;
            }
            ServerEvent::IntentAccepted(_) => {}
            ServerEvent::IntentRejected { code, message, .. } => {
                self.server_diagnostics
                    .push(format!("intent rejected: {code}: {message}"));
                if self.server_diagnostics.len() > 20 {
                    let drop = self.server_diagnostics.len() - 20;
                    self.server_diagnostics.drain(..drop);
                }
            }
            ServerEvent::UndoPreviewResult(_) => {
                // The undo overlay is UI state owned by the event loop; the
                // client model deliberately carries no copy of it. The
                // preview answer is transient, the documents surface is
                // the durable truth and it republishes on its own channel.
            }
            ServerEvent::DocumentContent(_) => {
                // Editor input for the event loop's editing surface.
            }
            ServerEvent::DocumentsDiffResult(_) => {
                // The diff review is transient interaction state owned by
                // the event loop exactly like the undo overlay: the
                // documents surface is the durable truth, the lazy answer
                // feeds the viewer directly.
            }
            ServerEvent::Branched(_) => {
                // The branched event is correlation input for the event
                // loop's auto-switch, the child session itself arrives
                // through the snapshot.
            }
            ServerEvent::RecoveryPlanResult(_)
            | ServerEvent::RecoveryOutcome(_)
            | ServerEvent::RecoveryStatusResult(_) => {
                // Recovery surfaces are transient interaction state owned by
                // the event loop, overlays there consume them.
            }
            ServerEvent::ExportResult(_) => {
                // Export outcomes are transient UI state owned by the event
                // loop, the notice there consumes path and bytes.
            }
            ServerEvent::CompactResult(_) => {
                // The compact outcome is UI state owned by the event loop ,
                // the confirmation overlay there consumes the counts.
            }
            ServerEvent::Diagnostic(message) => {
                self.server_diagnostics.push(message);
                if self.server_diagnostics.len() > 20 {
                    let drop = self.server_diagnostics.len() - 20;
                    self.server_diagnostics.drain(..drop);
                }
            }
        }
        self.session_id != previous_session
    }

    fn cap_transcript(&mut self) {
        if self.transcript.len() > TRANSCRIPT_CAP {
            let drop = self.transcript.len() - TRANSCRIPT_CAP;
            self.transcript.drain(..drop);
        }
    }

    fn apply_snapshot(&mut self, snapshot: &WireSnapshot) {
        self.connected = true;
        self.sessions = snapshot.sessions.clone();
        // R31 titles ride the sessions list: absence erases the override
        // because elided means derived, the derivation already shows.
        let titled: Vec<(String, Option<String>)> = snapshot
            .sessions
            .iter()
            .map(|session| (session.id.clone(), session.title.clone()))
            .collect();
        self.session_titles
            .retain(|id, _| !titled.iter().any(|(session_id, _)| session_id == id));
        for (session_id, title) in titled {
            self.note_wire_title(&session_id, title.as_deref());
        }
        self.approvals = snapshot.approvals.clone();
        self.provider_status = snapshot.provider.status.clone();
        self.project_offer = snapshot.project_offer.clone();
        self.model_catalog = snapshot.model_catalog.clone();
        self.usage_panel = snapshot.usage_panel.clone();
        self.ledger_chains = snapshot.ledger.clone();
        self.learned_panel = snapshot.learned.clone();
        self.documents_panel = snapshot.documents.clone();
        self.settings_panel = snapshot.settings.clone();
        self.runs_panel = snapshot.runs.clone();
        self.health_panel = snapshot.health.clone();
        self.tools_panel = snapshot.tools.clone();
        self.memory_panel = snapshot.memory.clone();
        self.context_panel = snapshot.context.clone();
        self.policy_panel = snapshot.policy.clone();
        self.projects_panel = snapshot.projects.clone();
        self.session_create_input = snapshot.session_create_input.clone();
        self.palette_len = snapshot.palette.len();
        self.palette = snapshot.palette.clone();
        self.usage = snapshot.usage.clone();
        self.server_diagnostics = snapshot.diagnostics.clone();
        self.session_id = snapshot
            .session
            .as_ref()
            .map(|session| session.id.clone())
            .unwrap_or_default();
        self.model = snapshot
            .session
            .as_ref()
            .map(|session| session.model.clone())
            .unwrap_or_default();
        self.status = snapshot
            .session
            .as_ref()
            .map(|session| session.status.clone())
            .unwrap_or_else(|| "no-session".to_string());
        self.run_tokens = snapshot
            .usage
            .as_ref()
            .map(|usage: &WireUsage| usage.run_token_count)
            .or_else(|| {
                snapshot
                    .session
                    .as_ref()
                    .map(|session| session.run_token_count)
            })
            .unwrap_or(0);
        self.usage_tokens = snapshot
            .usage
            .as_ref()
            .map(|usage: &WireUsage| usage.total_tokens.unwrap_or(usage.run_token_count));
        self.tail_appended = Vec::new();
        self.paging_in_flight = None;
        self.pages_requested = HashSet::new();
        if let Some(page) = snapshot.transcript.as_ref() {
            self.latest_seq = page.latest_seq;
            self.has_more = page.has_more;
            self.next_before_seq = page.next_before_seq;
            for event in &page.events {
                if event.kind == "user" {
                    self.note_user_row(&page.session_id, event.seq, &event.text);
                }
            }
            let mut rows: Vec<TranscriptRow> = page
                .events
                .iter()
                .map(|event| {
                    let (payload, payload_capped) = retain_payload(&event.kind, &event.payload);
                    TranscriptRow {
                        seq: event.seq,
                        kind: event.kind.clone(),
                        text: event.text.clone(),
                        wire_type: event.event_type.clone().unwrap_or_default(),
                        at: event.at.clone(),
                        run_id: event.run_id.clone(),
                        payload,
                        payload_capped,
                    }
                })
                .collect();
            rows.sort_by_key(|row| row.seq);
            self.transcript = rows;
            self.cap_transcript();
        } else {
            self.latest_seq = 0;
            self.transcript = Vec::new();
            self.has_more = false;
            self.next_before_seq = None;
        }
    }

    /// Record a user row for label derivation. The memo keeps the row with
    /// the LOWEST seq ever seen: paged history can only improve the label
    /// towards the true first user prompt, never regress it.
    fn note_user_row(&mut self, session_id: &str, seq: u64, text: &str) {
        let better = self
            .session_labels
            .get(session_id)
            .is_none_or(|(existing_seq, _)| seq < *existing_seq);
        if better {
            self.session_labels
                .insert(session_id.to_string(), (seq, derive_label(text)));
        }
    }

    /// The R31 wire-carried title override for a session, when present.
    /// Absence means the workbench title is the first-user-prompt
    /// derivation (or cannot be distinguished from it), not that no title
    /// exists.
    pub fn wire_title<'a>(&'a self, session_id: &str) -> Option<&'a str> {
        self.session_titles.get(session_id).map(String::as_str)
    }

    /// Display label for a session: the wire title when the server carried
    /// one (R31, present means operator-chosen), then the derived
    /// first-prompt label, otherwise the honest bare id.
    pub fn session_label<'a>(&'a self, session_id: &'a str) -> &'a str {
        if let Some(title) = self.session_titles.get(session_id) {
            return title.as_str();
        }
        self.session_labels
            .get(session_id)
            .map(|(_, label)| label.as_str())
            .unwrap_or(session_id)
    }

    /// Record the wire-title state for one session row. `None` erases the
    /// override: R31 absence means the title matches the derivation or is
    /// underivable, never that the session lost a chosen title, except on
    /// the exact no-op rename edge, which invisibility renders honestly.
    fn note_wire_title(&mut self, session_id: &str, title: Option<&str>) {
        match title {
            Some(title) => {
                self.session_titles
                    .insert(session_id.to_string(), title.to_string());
            }
            None => {
                self.session_titles.remove(session_id);
            }
        }
    }

    /// Sessions in snapshot order, position of the projected session 1-based.
    pub fn session_position(&self) -> (usize, usize) {
        let total = self.sessions.len();
        let current = self
            .sessions
            .iter()
            .position(|session| session.id == self.session_id)
            .map_or(0, |index| index + 1);
        (current, total)
    }

    /// Cycle target for `[` (back) or `]` (forward). Returns None when there
    /// is nothing to cycle to.
    pub fn cycle_target(&self, forward: bool) -> Option<String> {
        if self.sessions.len() < 2 {
            return None;
        }
        let current = self
            .sessions
            .iter()
            .position(|session| session.id == self.session_id)
            .unwrap_or(0);
        let len = self.sessions.len() as isize;
        let delta: isize = if forward { 1 } else { -1 };
        let next = (current as isize + delta).rem_euclid(len) as usize;
        let target = self.sessions[next].id.clone();
        (target != self.session_id).then_some(target)
    }
}

/// Outstanding operations, newest last, mirroring the TS workspace.ts
/// openOperations() exactly (verified 2026-12-02): open = kind != undo AND
/// not undone by a later undo op. The recoverable flag is display/undo
/// semantics, NOT part of the openness predicate; the rust workspace-wide
/// variant carries no documentPath focus because that TS variant is out of
/// scope for the rust wave.
pub fn open_operations(
    operations: &[crate::protocol::WireDocumentOperation],
) -> Vec<&crate::protocol::WireDocumentOperation> {
    let undone: HashSet<&str> = operations
        .iter()
        .filter_map(|operation| operation.undoes.as_deref())
        .collect();
    operations
        .iter()
        .filter(|operation| operation.kind != "undo" && !undone.contains(operation.id.as_str()))
        .collect()
}

/// True when `id` is a model of an ATTACHED provider in the catalog ,
/// unattached providers carry no models, so the check is honest either way.
pub fn model_exists(catalog: &Option<Vec<crate::protocol::WireProviderCatalog>>, id: &str) -> bool {
    catalog
        .as_ref()
        .map(|providers| {
            providers
                .iter()
                .any(|provider| provider.models.iter().any(|model| model.id == id))
        })
        .unwrap_or(false)
}

/// TS restore shape exactly (`workspace-runner.ts` Alt+Up/Shift+Up): the
/// queued text is prepended before the current draft, non-empty sides
/// blank-line joined. A whitespace-only draft never contributes a dangling
/// blank line, and nothing queued restores nothing.
pub fn queue_restore_merge(queued: &str, draft: &str) -> String {
    [queued, draft]
        .iter()
        .filter(|text| !text.trim().is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join("\n\n")
}
