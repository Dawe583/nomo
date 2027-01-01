//! Slash-command interception for composer submits.
//!
//! Correctness boundary: any composer input starting with `/` and longer
//! than one character is intercepted BEFORE any session/prompt intent is
//! created, it is never sent to the model. A bare `/` is legitimate text
//! and passes through as a normal prompt. Unknown commands produce an honest
//! notice, never a fake success and never a silent pass-through.
//!
//! This module is pure decision logic; the event loop owns effects.

use crate::state::ClientState;

/// What the UI should do with a composer submit.
#[derive(Debug)]
pub enum SlashAction {
    /// Not a slash command (or a bare `/`): submit normally.
    Passthrough,
    /// Open the provider connect overlay, optionally on one preset.
    OpenConnect(String),
    /// Show a one-line notice in the composer row; nothing else happens.
    Notice(String),
    /// Arm or report the fresh-start flag for `/new` and `/clear`.
    ArmFreshStart(String),
    /// Open the session picker.
    OpenSessions,
    /// Open the approvals panel.
    OpenApprovals,
    /// Emit run.stop for the active session.
    StopRun,
    /// Scroll to the transcript tail (same as `G`).
    ScrollBottom,
    /// Close every panel, back to composer-less chat.
    ClosePanels,
    /// Open the help panel.
    OpenHelp,
    /// Quit exactly like `q`.
    Quit,
    /// Open the model picker panel.
    OpenModels,
    Effort(Option<usize>),
    /// Set the default model for new sessions directly (/model exact-id).
    SetModel { id: String, notice: String },
    /// Open the status detail overlay.
    OpenStatus,
    /// /config, the resolved paths and flags panel - the secret values
    /// never print, exactly the TypeScript redaction contract.
    OpenConfig,
    /// Open the usage detail overlay.
    OpenUsage,
    /// Open the ledger evidence overlay.
    OpenLedger,
    ReviewChanges,
    Explore(crate::views::Page),
    /// /learned, the server-mined learned-rules detail surface (r46): wire
    /// rows verbatim, honest absence when the server cannot mine.
    OpenLearned,
    /// /harness scores, the descriptive scoring detail over the same
    /// server-mined wire surface the ledger score row reads (r46).
    OpenHarnessScores,
    /// /harness list, approve and reject. The target is a list number or digest.
    HarnessAdmin { verb: &'static str, target: Option<String> },
    /// /harness style: status, add, start, use, off and clear.
    HarnessStyle { command: &'static str, value: Option<String> },
    /// Open the documents/operations overlay.
    OpenDocuments,
    /// /undo, opens the documents panel with guidance to select an
    /// operation; the undo flow itself lives there in this wave.
    OpenUndo,
    /// /diff, opens the interactive diff review at the first outstanding
    /// operation (TS: newest-last ordering, index 0 of the client-derived
    /// open list). Empty means the TS verbatim lines, never a blank screen.
    OpenDiff,
    /// /diff-next, advances to the next outstanding operation modulo the
    /// open list length exactly like TS; a different operation drops the
    /// cursor and staged flags because they belong to the old document.
    DiffNext,
    ProjectReview(Option<usize>),
    StageProject(String),
    /// /settings key value, a direct settings patch without opening the
    /// panel (TS parity). `raw` is the unconverted value text; numeric
    /// rows parse at send time.
    PatchSettings { key: String, raw: String },
    /// /preset [LEVEL], apply one harness preset level to every numeric
    /// limit through the same settings.patch intent the panel edits ride.
    /// Bare reports the level the wire rows currently match (or custom);
    /// the handler owns the report text because only it carries symbols.
    ApplyPreset { level: Option<String> },
    /// /rename TITLE, renames the active session. The title is free text
    /// (everything after the command), matching the TS arg semantics.
    RenameSession { title: String },
    /// /archive, archives the active session without confirmation, then
    /// opens the session picker (mirroring the TS view switch honestly).
    ArchiveSession,
    /// /compact, opens the compaction confirmation overlay for the active
    /// session, capturing the tail seq the operator last saw.
    CompactSession,
    /// /share, opens the redacted share preview flow: the client pages the
    /// complete transcript in first (the digest must cover everything the
    /// server would export), then the confirmation overlay reviews the
    /// redacted document before anything is written.
    ShareSession,
    /// /export ledger|chat, direct export intents.
    ExportSession { kind: String },
    /// /export document, exports the document selected in the documents
    /// panel (the selection survives panel close, mirroring the TS
    /// editTarget flow); no selection means an honest notice, no intent.
    ExportDocument,
    /// /rewind ID [ID...], recovery planning over explicit operation ids
    /// (TS parity exactly). The plan preview overlay reviews before apply.
    RewindOperations { operation_ids: Vec<String> },
    /// /recovery [JOB-ID], the read-only status refresh surface.
    RecoveryStatus { job_id: Option<String> },
    /// /queue, the queued-prompt inspection overlay.
    ShowQueue,
    /// /cancel, discards the queued prompt (TS parity exactly; the rust
    /// client has no separate run-cancel binding on this command yet).
    CancelQueue,
    /// /resume [N|ID], opens the picker bare, or selects by reversed-row
    /// number / exact id mirroring TS.
    ResumeSession { target: Option<String> },
    /// /open N|ID, the no-bare-arg sibling of /resume (TS parity).
    OpenSession { target: String },
    /// /branch [SEQ], deep-copy branch with documents snapshotted.
    BranchSession { seq: Option<u64> },
    /// /retry [SEQ], branch at the target seq then offer the TS retry
    /// confirmation: a fresh prompt submission against the child session.
    /// Bare resolves the last user-kind transcript row client-side; an
    /// explicit seq rides the wire unvalidated exactly like TS.
    RetrySession { seq: Option<u64> },
    /// /edit - opens the selected document in the editing surface (the
    /// documents-panel selection, mirroring TS editTarget).
    EditDocument,
    /// /filter [TEXT] - client-local substring filter over the documents
    /// panel rows; bare /filter clears (TS semantics exactly).
    FilterRows { text: Option<String> },
    /// /verify - forced refresh + ledger panel; verification is continuous
    /// server-side, so the honest rust surface re-opens the ledger panel
    /// and reports the chain counts it already carries.
    Verify,
    /// Open the settings overlay.
    OpenSettings,
    /// Open the runs overlay: workspace-scoped run states.
    OpenRuns,
    /// Open the health overlay: workspace-scoped subsystem verdicts.
    OpenHealth,
    /// /tools [TEXT], the session-scoped tool catalog overlay. The
    /// optional argument filters rows client-side over name, description
    /// and source, exactly the TS surface's tool search intent, never a
    /// wire change.
    OpenTools { filter: Option<String> },
    /// /memory, the workspace-scoped memory overlay.
    OpenMemory,
    /// /context, the session-scoped context overlay.
    OpenContext,
    /// /policy and /permissions both open the same overlay, the TS
    /// redirect exactly: one surface, two commands.
    OpenPolicy,
    /// /projects, the workspace-scoped projects overlay.
    OpenProjects,
    /// /project [ID|off], the client-local project selection for NEW
    /// sessions. Bare means no argument: the handler prints the current
    /// selection and usage honestly. Never server state.
    ProjectSelection { argument: Option<String> },
    /// /agent [ID|off], the client-local agent selection for NEW
    /// sessions, same shape as the project selection.
    AgentSelection { argument: Option<String> },
    /// /todos, the checklist panel over the retained transcript window.
    /// Read-only: the list is a projection of what the agent recorded,
    /// never operator state (TS is read-only too).
    OpenTodos,
    /// /expand, sets the tool-activity mode to expanded exactly like TS
    /// (one direction only, no collapse command exists; Ctrl+O cycles).
    ExpandActivity,
    /// /find TEXT, the transcript search detail: client-side filtering of
    /// the retained transcript window exactly like TS workspace.ts:9463,
    /// with the honesty line TS never prints when the wire transcript is
    /// trimmed.
    SearchTranscript { query: String },
    /// /approve [ID] [REASON], approval decision through the same wire
    /// intent the a key uses. Bare targets the first pending hold exactly
    /// like the base-view a/d keys.
    ApproveHold {
        hold_id: String,
        reason: Option<String>,
    },
    /// /deny [ID] [REASON], same shape as ApproveHold.
    DenyHold {
        hold_id: String,
        reason: Option<String>,
    },
    /// /history, per-document operations listing over the r20 documents
    /// wire panel, mirroring the TS output shape (JSON rows, sparse keys).
    OpenHistory,
    /// /keybindings [QUERY], the static binding inspector over the crate's
    /// own binding table.
    OpenKeybindings { query: Option<String> },
    /// /theme [ARGS], client-local render settings: the TS color palettes
    /// ported in `crate::theme` plus the two compile-time symbol presets
    /// (unicode/ascii). The raw argument text rides into the handler which
    /// owns the parsing and refusal texts.
    ThemeCommand { argument: Option<String> },
    /// /plan, client-local plan mode: prompts gain the TS verbatim prefix
    /// at send time. Accept mode is not implemented anywhere in rust (TS
    /// has no consumer for it either, verified R46), the mode is a boolean.
    EnterPlanMode,
    /// /pet [on|off|dock|perch|auto], the animated mascot display choice
    /// exactly the TypeScript command: a real choice persists beside the TUI
    /// state, bare or unknown input only reports the current state, and the
    /// draft is never touched.
    PetCommand { argument: Option<String> },
    /// /discover, the static command catalog browser derived from the
    /// crate's own command table.
    OpenDiscover,
    /// /revoke-agent ID, the local agent revocation review: opens the TS
    /// verbatim confirmation overlay. Bare, unknown-agent and
    /// already-revoked inputs are refused with the TS verbatim sentences
    /// before any overlay opens, exactly like the TS pre-checks.
    RevokeAgent { agent_id: String },
}

const UNSUPPORTED_NOTE: &str =
    "is not available in the Rust frontend yet, use nomo tui (TypeScript) for it";

/// Workbench.stopRun only accepts a running session or a queued run.
/// The latter is not the local draft queue handled by /cancel.
pub fn stop_refusal(state: &ClientState) -> Option<&'static str> {
    if !state.has_active_session() {
        Some("no active session, nothing to stop")
    } else if matches!(state.status.as_str(), "running" | "queued") {
        None
    } else {
        Some("Stop not sent. Check /runs.")
    }
}

/// Decide what a composer submit means. `text` is the raw composer buffer.
pub const EFFORTS: [&str; 6] = ["auto", "low", "medium", "high", "enabled", "disabled"];

pub fn interpret(text: &str, state: &ClientState, fresh_start_armed: bool) -> SlashAction {
    if !text.starts_with('/') || text.len() == 1 {
        return SlashAction::Passthrough;
    }
    // Command = first whitespace-delimited token; extra tokens are arguments.
    // The supported subset takes no arguments, arguments are honestly
    // ignored with the same effect, documented in the crate behavior.
    let command = text
        .split_whitespace()
        .next()
        .unwrap_or("")
        .trim_start_matches('/');
    let canonical = command.to_ascii_lowercase();
    match canonical.as_str() {
        "new" | "clear" => {
            if fresh_start_armed {
                SlashAction::Notice(
                    "fresh start already armed, the next prompt creates a new session".to_string(),
                )
            } else if !state.has_active_session() {
                SlashAction::Notice(
                    "no active session, the next prompt already creates a new session".to_string(),
                )
            } else {
                SlashAction::ArmFreshStart(format!(
                    "/{canonical}: fresh start armed, the next prompt creates a new session"
                ))
            }
        }
        "models" => SlashAction::OpenModels,
        "effort" => {
            let args = text.split_whitespace().skip(1).collect::<Vec<_>>();
            match args.as_slice() {
                [] => SlashAction::Effort(None),
                [value] if EFFORTS.contains(value) => SlashAction::Effort(EFFORTS.iter().position(|v| v == value)),
                _ => SlashAction::Notice("Use /effort auto, low, medium, high, enabled or disabled".into()),
            }
        }
        "model" => {
            // First whitespace-delimited argument after the command word.
            let argument = text.split_whitespace().nth(1).unwrap_or("");
            if argument.is_empty() {
                SlashAction::OpenModels
            } else if crate::state::model_exists(&state.model_catalog, argument) {
                SlashAction::SetModel {
                    id: argument.to_string(),
                    notice: format!("next sessions will use model {argument}"),
                }
            } else if state.model_catalog.is_none() {
                SlashAction::Notice(
                    "no model catalog on the wire, cannot validate model ids".to_string(),
                )
            } else {
                SlashAction::Notice(format!(
                    "unknown model '{argument}', /models opens the catalog browser"
                ))
            }
        }
        "rename" => {
            // The TS surface takes everything after the command as the
            // title verbatim, never whitespace-split. The extraction splits
            // at the first whitespace rather than stripping a case-sensitive
            // prefix: `canonical` is already lowercased, so a strip_prefix
            // here would drop the title of /Rename typed in any other case.
            let title = text
                .splitn(2, char::is_whitespace)
                .nth(1)
                .unwrap_or("")
                .trim();
            if title.is_empty() {
                SlashAction::Notice("/rename needs a title".to_string())
            } else {
                SlashAction::RenameSession {
                    title: title.to_string(),
                }
            }
        }
        "archive" => SlashAction::ArchiveSession,
        "compact" => SlashAction::CompactSession,
        "share" => SlashAction::ShareSession,
        "rewind" => {
            let ids: Vec<String> = text
                .split_whitespace()
                .skip(1)
                .map(|token| token.to_string())
                .collect();
            if ids.is_empty() {
                // TS bare-/rewind parity: the TS surface guides the operator
                // into its recovery surface rather than planning nothing.
                SlashAction::Notice(
                    "rewind needs explicit operation ids, the documents panel (D) lists operations with their digests; /rewind ID [ID...] plans a review"
                        .to_string(),
                )
            } else {
                SlashAction::RewindOperations { operation_ids: ids }
            }
        }
        "recovery" => {
            let job_id = text
                .split_whitespace()
                .nth(1)
                .map(|token| token.to_string());
            SlashAction::RecoveryStatus { job_id }
        }
        "queue" => {
            match text.split_whitespace().nth(1) {
                None => SlashAction::ShowQueue,
                Some("resume") => {
                    // TS /queue resume clears the recovery pause, the rust
                    // client has no paused queue state, so the honest answer
                    // is the inspection surface itself.
                    SlashAction::ShowQueue
                }
                Some(_) => SlashAction::Notice("/queue inspects the queued prompt".to_string()),
            }
        }
        "cancel" => SlashAction::CancelQueue,
        "resume" => SlashAction::ResumeSession {
            target: text
                .split_whitespace()
                .nth(1)
                .map(|token| token.to_string()),
        },
        "open" => match text.split_whitespace().nth(1) {
            None => SlashAction::Notice("/open conversation-number-or-ID".to_string()),
            Some(token) => SlashAction::OpenSession {
                target: token.to_string(),
            },
        },
        "branch" => {
            let arg = text.split_whitespace().nth(1);
            match arg {
                None => SlashAction::BranchSession { seq: None },
                Some(token) => match token.parse::<u64>() {
                    Ok(seq) if seq > 0 => SlashAction::BranchSession { seq: Some(seq) },
                    _ => SlashAction::Notice(
                        "/branch SEQ, the seq must be a positive integer".to_string(),
                    ),
                },
            }
        }
        "retry" => {
            let arg = text.split_whitespace().nth(1);
            match arg {
                None => SlashAction::RetrySession { seq: None },
                Some(token) => match token.parse::<u64>() {
                    Ok(seq) if seq > 0 => SlashAction::RetrySession { seq: Some(seq) },
                    _ => SlashAction::Notice(
                        "/retry SEQ, the seq must be a positive integer".to_string(),
                    ),
                },
            }
        }

        "edit" => SlashAction::EditDocument,
        "filter" => {
            let arg = text
                .split_whitespace()
                .skip(1)
                .collect::<Vec<_>>()
                .join(" ");
            SlashAction::FilterRows {
                text: if arg.is_empty() { None } else { Some(arg) },
            }
        }
        "verify" => SlashAction::Verify,
        "export" => {
            // /export with no argument defaults to ledger, the TS surface
            // does exactly this (`arg || "ledger"`).
            let kind = text.split_whitespace().nth(1).unwrap_or("ledger");
            match kind {
                "ledger" | "chat" => SlashAction::ExportSession {
                    kind: kind.to_string(),
                },
                "document" => SlashAction::ExportDocument,
                _ => SlashAction::Notice("/export ledger | chat".to_string()),
            }
        }
        "sessions" => SlashAction::OpenSessions,
        "approvals" => {
            if state.pending_approvals().is_empty() {
                SlashAction::Notice("no pending approvals".to_string())
            } else {
                SlashAction::OpenApprovals
            }
        }
        "stop" => match stop_refusal(state) {
            Some(message) => SlashAction::Notice(message.to_string()),
            None => SlashAction::StopRun,
        },
        "bottom" => SlashAction::ScrollBottom,
        "chat" => SlashAction::ClosePanels,
        "help" => SlashAction::OpenHelp,
        "exit" | "quit" => SlashAction::Quit,
        "status" => SlashAction::OpenStatus,
        "config" => SlashAction::OpenConfig,
        "cost" | "usage" | "stats" => SlashAction::OpenUsage,
        "review" => SlashAction::ReviewChanges,
        "timeline" => SlashAction::Explore(crate::views::Page::Timeline),
        "map" => SlashAction::Explore(crate::views::Page::Map),
        "window" => SlashAction::Explore(crate::views::Page::Window),
        "ledger" => SlashAction::OpenLedger,
        "runs" => SlashAction::OpenRuns,
        "health" => SlashAction::OpenHealth,
        "tools" => {
            // The filter text is everything after the command verbatim,
            // never whitespace-split per token: the TS surface searches
            // tools with the raw query.
            let argument = text
                .splitn(2, char::is_whitespace)
                .nth(1)
                .unwrap_or("")
                .trim();
            SlashAction::OpenTools {
                filter: if argument.is_empty() {
                    None
                } else {
                    Some(argument.to_string())
                },
            }
        }
        "memory" => SlashAction::OpenMemory,
        "context" => SlashAction::OpenContext,
        // /permissions is a pure redirect to the policy surface, the TS
        // redirect exactly: one panel, two commands, one key.
        "policy" | "permissions" => SlashAction::OpenPolicy,
        "projects" => SlashAction::OpenProjects,
        "project" => {
            // Client-local selection for NEW sessions, never server state.
            // The id is one whitespace-delimited token; bare means the
            // handler reports the current selection honestly.
            let argument = text.split_whitespace().nth(1).unwrap_or("").trim();
            SlashAction::ProjectSelection {
                argument: if argument.is_empty() {
                    None
                } else {
                    Some(argument.to_string())
                },
            }
        }
        "agent" => {
            // Same shape as /project: one token, client-local, NEW
            // sessions only.
            let argument = text.split_whitespace().nth(1).unwrap_or("").trim();
            SlashAction::AgentSelection {
                argument: if argument.is_empty() {
                    None
                } else {
                    Some(argument.to_string())
                },
            }
        }
        "todos" => SlashAction::OpenTodos,
        "expand" => SlashAction::ExpandActivity,
        "find" => {
            // TS workspace.ts:9463 exactly: bare /find throws the usage
            // error, the query is everything after the command verbatim.
            let query = text
                .splitn(2, char::is_whitespace)
                .nth(1)
                .unwrap_or("")
                .trim();
            if query.is_empty() {
                SlashAction::Notice("/find text: search this conversation".to_string())
            } else if !state.has_active_session() {
                // TS: no session events means "Select a conversation."
                SlashAction::Notice("Select a conversation.".to_string())
            } else {
                SlashAction::SearchTranscript {
                    query: query.to_string(),
                }
            }
        }
        "approve" | "deny" => {
            // TS workspace.ts:9875 exactly: first whitespace token is the
            // hold id, the remainder joins back as the reason. Bare targets
            // the first pending hold exactly like the base-view a/d keys
            // (TS defaults to the selected row of its approvals tab; the
            // rust client carries no approvals selection outside the panel,
            // and its only other decision surface is first-pending).
            let tokens: Vec<&str> = text.split_whitespace().skip(1).collect();
            let (id, reason) = match tokens.first() {
                None => (None, String::new()),
                Some(first) => (Some((*first).to_string()), tokens[1..].join(" ")),
            };
            let pending = state.pending_approvals();
            let hold: Option<&crate::protocol::WireApproval> = match &id {
                Some(wanted) => pending
                    .iter()
                    .find(|approval| approval.hold_id == *wanted)
                    .copied(),
                None => pending.first().copied(),
            };
            let decision = canonical.as_str();
            match hold {
                // TS prepareApproval throws verbatim for an id that matches
                // no active hold; bare-with-none-pending resolves undefined
                // through the same lookup and throws the same sentence.
                None => SlashAction::Notice(
                    "Approval is no longer active. Refresh /approvals.".to_string(),
                ),
                Some(approval) => {
                    let hold_id = approval.hold_id.clone();
                    let reason = if reason.is_empty() { None } else { Some(reason) };
                    if decision == "approve" {
                        SlashAction::ApproveHold { hold_id, reason }
                    } else {
                        SlashAction::DenyHold { hold_id, reason }
                    }
                }
            }
        }
        "history" => SlashAction::OpenHistory,
        "keybindings" => {
            let query = text
                .splitn(2, char::is_whitespace)
                .nth(1)
                .unwrap_or("")
                .trim();
            SlashAction::OpenKeybindings {
                query: if query.is_empty() {
                    None
                } else {
                    Some(query.to_string())
                },
            }
        }
        "theme" => {
            let argument = text
                .splitn(2, char::is_whitespace)
                .nth(1)
                .unwrap_or("")
                .trim();
            SlashAction::ThemeCommand {
                argument: if argument.is_empty() {
                    None
                } else {
                    Some(argument.to_string())
                },
            }
        }
        "plan" => SlashAction::EnterPlanMode,
        "pet" => {
            // Exactly the TypeScript /pet: one whitespace-delimited choice
            // token; bare means the handler reports the current state.
            let argument = text.split_whitespace().nth(1).unwrap_or("").trim();
            SlashAction::PetCommand {
                argument: if argument.is_empty() {
                    None
                } else {
                    Some(argument.to_string())
                },
            }
        }
        "discover" => SlashAction::OpenDiscover,
        "revoke-agent" => {
            // TS workspace.ts:9578 exactly: the argument is everything after
            // the command verbatim, trimmed. The pre-checks mirror the TS
            // order (bare usage, then sessions-using, then already-revoked)
            // with the TS verbatim sentences. They are best-effort
            // client-side mirrors: the wire session rows and the health
            // panel are the client's truth for them, and the server owns
            // the authoritative refusals on the same verbatim wording.
            let argument = text
                .splitn(2, char::is_whitespace)
                .nth(1)
                .unwrap_or("")
                .trim();
            if argument.is_empty() {
                SlashAction::Notice("/revoke-agent agent-id".to_string())
            } else if !state
                .sessions
                .iter()
                .any(|session| session.agent.as_deref() == Some(argument))
            {
                SlashAction::Notice(
                    "No local Workbench session uses that agent identity.".to_string(),
                )
            } else if agent_revoked_in_health(state, argument) {
                SlashAction::Notice(format!(
                    "Agent {argument} is already revoked locally."
                ))
            } else {
                SlashAction::RevokeAgent {
                    agent_id: argument.to_string(),
                }
            }
        }
        // TS refuses these verbatim from the same branch (workspace.ts:9269);
        // the command word in the sentence is the one the operator typed,
        // lowercased like TS's cmd.
        "vim" | "terminal-setup" | "output-style" => SlashAction::Notice(format!(
            "/{canonical} has no NOMO equivalent. Use /expand for tool output style."
        )),
        // Provider authentication and administration is TS-only by the R27
        // administration boundary (docs/plans/2026-11-26-tui-protocol-boundary.md:
        // the rust client is the operator surface, never the administration
        // surface). The refusal names the boundary honestly instead of the
        // generic "not available yet", because "yet" would be a lie: these
        // are classified permanently out of scope.
        "login" | "connect" | "providers" => SlashAction::OpenConnect(
            text.split_whitespace().nth(1).unwrap_or("").to_string(),
        ),
        "logout" => SlashAction::Notice(
            "/logout is not available here yet, use nomo tui --frontend ts".to_string(),
        ),
        "learned" => SlashAction::OpenLearned,
        "harness" => {
            // scores reads the mined wire surface like /learned; list, approve
            // and reject are the proposal gate. Review and harness switching
            // stay in the TypeScript frontend.
            if let Some(action) = harness_style_action(text) {
                return action;
            }
            let mut words = text.split_whitespace().skip(1);
            let verb = words.next().unwrap_or("");
            let target = words.next().map(str::to_string);
            let extra = words.next().is_some();
            match (verb, target, extra) {
                ("scores", None, false) => SlashAction::OpenHarnessScores,
                ("" | "list", None, false) => SlashAction::HarnessAdmin {
                    verb: "list",
                    target: None,
                },
                ("progress", None, false) => SlashAction::HarnessAdmin {
                    verb: "progress",
                    target: None,
                },
                ("approve", Some(target), false) => SlashAction::HarnessAdmin {
                    verb: "approve",
                    target: Some(target),
                },
                ("reject", Some(target), false) => SlashAction::HarnessAdmin {
                    verb: "reject",
                    target: Some(target),
                },
                ("approve" | "reject", _, _) => SlashAction::Notice(
                    "Use /harness approve <number> or /harness reject <number> from /harness list"
                        .to_string(),
                ),
                _ => SlashAction::Notice(format!("/{canonical} {UNSUPPORTED_NOTE}")),
            }
        }
        "documents" => SlashAction::OpenDocuments,
        "undo" => SlashAction::OpenUndo,
        "stage" => {
            let target = text.trim_start_matches('/')[command.len()..].trim();
            if target.is_empty() || target.len() > 4100 {
                SlashAction::Notice("Use /stage path:line or /stage path:first-last".into())
            } else {
                SlashAction::StageProject(target.to_owned())
            }
        }
        "changes" => {
            let mut args = text.split_whitespace().skip(1);
            match (args.next().map(str::parse::<usize>), args.next()) {
                (None, None) => SlashAction::ProjectReview(None),
                (Some(Ok(index)), None) if index > 0 && index <= 100_000 => {
                    SlashAction::ProjectReview(Some(index))
                }
                _ => SlashAction::Notice("Use /changes or /changes <number>".into()),
            }
        }
        "diff" => SlashAction::OpenDiff,
        "diff-next" => SlashAction::DiffNext,
        "settings" => {
            // Whitespace-delimited tokens: key is the first argument, the
            // value the second, a value with spaces is never a valid model
            // id or number anyway, so anything past it is honestly ignored.
            let key = text.split_whitespace().nth(1).unwrap_or("");
            let raw = text.split_whitespace().nth(2).unwrap_or("");
            if key.is_empty() {
                SlashAction::OpenSettings
            } else if raw.is_empty() {
                SlashAction::Notice(format!(
                    "/settings {key} needs a value, /settings alone opens the panel"
                ))
            } else {
                SlashAction::PatchSettings {
                    key: key.to_string(),
                    raw: raw.to_string(),
                }
            }
        }
        "preset" => {
            let argument = text
                .split_whitespace()
                .nth(1)
                .unwrap_or("")
                .trim()
                .to_lowercase();
            if argument.is_empty() {
                SlashAction::ApplyPreset { level: None }
            } else if HARNESS_PRESET_LEVELS.contains(&argument.as_str()) {
                SlashAction::ApplyPreset {
                    level: Some(argument),
                }
            } else {
                SlashAction::Notice(format!(
                    "/preset {argument}: unknown level. Known: {}",
                    HARNESS_PRESET_LEVELS.join(", ")
                ))
            }
        }
        other => SlashAction::Notice(format!("/{other} {UNSUPPORTED_NOTE}")),
    }
}

/// Whether the workspace health panel carries the fail verdict for this
/// exact agent: the server's own verdict read back verbatim, never a
/// client-side revocation guess. The health projection covers the newest
/// run-scoped identity server-side, so a revoked agent that is not the
/// newest one is invisible here and falls through to the server's own
/// authoritative refusal on the same verbatim wording, never a false pass.
pub fn agent_revoked_in_health(state: &ClientState, agent_id: &str) -> bool {
    let detail = format!("Agent {agent_id} is revoked on this node;");
    state
        .health_panel
        .as_ref()
        .map(|panel| {
            panel.checks.iter().any(|check| {
                check.name == "agent revocation"
                    && check.state == "fail"
                    && check.detail.starts_with(&detail)
            })
        })
        .unwrap_or(false)
}

/// Content rows for the status detail overlay: facts already in client
/// state, honestly absent when the wire does not carry them. `queued`
/// threads the client-local queued prompt state through (TS statusLines
/// prints the queued-prompt sentence verbatim, never silent).
pub fn status_lines(state: &ClientState, queued: Option<&str>) -> Vec<String> {
    let mut rows = vec![
        format!(
            "connection  {}",
            if state.connected {
                "live"
            } else {
                "waiting for snapshot"
            }
        ),
        format!(
            "session     {}",
            if state.has_active_session() {
                format!(
                    "{} ({})",
                    state.session_id,
                    state.session_label(&state.session_id)
                )
            } else {
                "none".to_string()
            }
        ),
        format!(
            "model       {}",
            if state.model.is_empty() {
                "-"
            } else {
                &state.model
            }
        ),
        format!("status      {}", state.status),
        format!("provider    {}", state.provider_status),
    ];
    // Project/agent ride only when the focused wire session carries them:
    // a create the operator never selected for prints nothing, never an
    // empty placeholder.
    if let Some(session) = state
        .sessions
        .iter()
        .find(|session| session.id == state.session_id)
    {
        if let Some(project) = session.project.as_ref() {
            rows.push(format!("project     {project}"));
        }
        if let Some(agent) = session.agent.as_ref() {
            rows.push(format!("agent      {agent}"));
        }
    }
    // Run state (r41, mirroring TS statusLines): the newest runs-panel row
    // matching the active session, wire rows arrive newest first. State
    // prints verbatim plus the TS reconciliation flag wording; an absent
    // panel or unmatched row is honest absence, never a fabricated state.
    rows.push(format!("run state   {}", run_state_status_text(state)));
    // Queued prompt (r41): TS wording exactly. The rust client has no
    // paused-after-recovery queue state, so the queued case is the
    // unpaused sentence verbatim.
    rows.push(format!(
        "queue       {}",
        if queued.is_some() {
            "One prompt is queued for the end of the run."
        } else {
            "No queued prompt."
        }
    ));

    match state.usage_tokens {
        Some(tokens) => rows.push(format!("tokens      {tokens}")),
        None => rows.push("tokens      - (wire carries no usage)".to_string()),
    }
    if let Some(usage) = state.usage.as_ref() {
        if let Some(cost) = usage.cost {
            rows.push(format!("cost        {cost}"));
        }
    }
    rows.push(format!(
        "malformed   {} skipped lines",
        state.malformed_lines
    ));
    rows
}

/// The run-state text for the status overlay: newest runs-panel row for
/// the active session (wire order is newest first), state verbatim plus
/// the TS "reconciliation required" flag. Honest absence for no panel,
/// no active session, or no matching row.
fn run_state_status_text(state: &ClientState) -> String {
    if !state.has_active_session() {
        return "unavailable (no active session)".to_string();
    }
    let Some(panel) = state.runs_panel.as_ref() else {
        return "unavailable (no runs surface on the wire)".to_string();
    };
    // Wire rows arrive newest first; createdAt descending is the same
    // ordering the wire carries, so the first match is the latest.
    match panel
        .rows
        .iter()
        .find(|row| row.session_id == state.session_id)
    {
        Some(run) => {
            if run.reconcile_required {
                format!("{} | reconciliation required", run.state)
            } else {
                run.state.clone()
            }
        }
        None => "unavailable (no run reported for this session)".to_string(),
    }
}

// ---------------------------------------------------------------------------
// Usage panel, the session-scoped wire usage surface
// ---------------------------------------------------------------------------
//
// Honesty discipline mirrors the TypeScript usage-visual surface: absent is
// not zero. Numbers the provider never reported print n/a or the unmeasured
// wording, never a fabricated zero.

/// A count as a measurement, or None, negative and non-finite wire values
/// are not measurements either (mirrors TS usageReportedNumber).
fn reported(value: Option<f64>) -> Option<f64> {
    value.filter(|number| number.is_finite() && *number >= 0.0)
}

fn thousands(value: f64) -> String {
    // en-US style grouping for integer-valued counts, mirroring the TS
    // toLocaleString rendering; costs and fractional values stay bare.
    if value.fract() == 0.0 && value < 1e15 {
        let digits = format!("{}", value as u64);
        let mut out = String::new();
        for (index, ch) in digits.chars().enumerate() {
            if index > 0 && (digits.len() - index) % 3 == 0 {
                out.push(',');
            }
            out.push(ch);
        }
        out
    } else {
        // round to 1e-6 like TS usageCostText
        format!("{}", (value * 1e6).round() / 1e6)
    }
}

/// Cost text for one value: integer costs print bare, fractional rounded
/// to 1e-6, mirrors TS usageCostText.
fn cost_text(value: f64) -> String {
    if value.fract() == 0.0 {
        format!("{}", value as u64)
    } else {
        format!("{}", (value * 1e6).round() / 1e6)
    }
}

// ---------------------------------------------------------------------------
// Flat usage detail, the snapshot usage object without the records surface
// ---------------------------------------------------------------------------
//
// The session-scoped panel is the primary usage surface, but it is built
// from per-run records. When the wire carries only the snapshot usage
// object, no usagePanel yet, the flat detail still shows what was
// measured. Same honesty discipline: absent prints n/a or the unmeasured
// wording, never a fabricated zero.

/// Fixed-width label column mirroring status_lines alignment (17 cells).
fn detail_row(label: &str, value: &str) -> String {
    format!("{label:<17}{value}")
}

/// The effective `/config` resolution, ported 1:1 from the TypeScript
/// `resolveConfig` (packages/cli/src/config.ts): pure over the injected
/// environment, never reads encrypted state and never prints secret
/// values - a pinned key reports only `set`. Every setting resolves
/// through the NOMO-first lookup with the legacy VOID spelling as the
/// fallback exactly like `envValue`, and the printed source names the
/// spelling that actually answered, so an operator reading the output can
/// never disagree with the resolver about which name is in force.
///
/// Returns `(key, value, source)` triples in the TypeScript row order.
pub fn config_entries_from(
    lookup: &dyn Fn(&str) -> Option<String>,
    home: &str,
    nomo_dir_exists: bool,
    void_dir_exists: bool,
) -> Vec<(String, String, String)> {
    // dataDir exactly: the new name wins whenever it exists, the legacy
    // one only when the new is absent and the old present.
    let data_dir = if nomo_dir_exists {
        format!("{home}/.nomo")
    } else if void_dir_exists {
        format!("{home}/.void")
    } else {
        format!("{home}/.nomo")
    };
    // The NOMO-first lookup: a present current name wins even when empty,
    // only an absent one falls back to the legacy spelling.
    let env_value = |key: &str| -> Option<String> {
        lookup(key).or_else(|| lookup(&key.replacen("NOMO_", "VOID_", 1)))
    };
    // The answering spelling, or None when neither is set.
    let source_of = |key: &str| -> Option<String> {
        if lookup(key).is_some() {
            Some(key.to_string())
        } else {
            let legacy = key.replacen("NOMO_", "VOID_", 1);
            lookup(&legacy).map(|_| legacy)
        }
    };
    let pick =
        |key: &str, value: Option<String>, from: Option<String>, fallback: String| match value {
            Some(v) if !v.is_empty() => {
                (key.to_string(), v, from.unwrap_or_else(|| key.to_string()))
            }
            _ => (key.to_string(), fallback, "default".to_string()),
        };
    let workspace = env_value("NOMO_WORKSPACE").unwrap_or_else(|| "default".to_string());
    let tui_color = env_value("NOMO_TUI_COLOR");
    let tui_motion = env_value("NOMO_TUI_MOTION");
    let term = lookup("TERM");
    let term_dumb = term.as_deref() == Some("dumb");
    let verify_key = env_value("NOMO_VERIFY_KEY");
    vec![
        pick(
            "data-dir",
            env_value("NOMO_DATA_DIR"),
            source_of("NOMO_DATA_DIR"),
            format!("{data_dir}/workbench"),
        ),
        pick(
            "ledger-dir",
            env_value("NOMO_LEDGER_DIR"),
            source_of("NOMO_LEDGER_DIR"),
            format!("{data_dir}/ledger"),
        ),
        pick(
            "approvals-dir",
            env_value("NOMO_APPROVALS_DIR"),
            source_of("NOMO_APPROVALS_DIR"),
            format!("{data_dir}/approvals/{workspace}"),
        ),
        (
            // The value never prints: a pinned key in a shell history, a
            // config listing or a pasted bug report cannot leak through.
            "verify-key".to_string(),
            if verify_key.is_some() { "set" } else { "unset" }.to_string(),
            source_of("NOMO_VERIFY_KEY").unwrap_or_else(|| "default".to_string()),
        ),
        (
            "tui-color".to_string(),
            if tui_color.as_deref() == Some("0") {
                "off"
            } else {
                "on"
            }
            .to_string(),
            if tui_color.is_none() {
                "default".to_string()
            } else {
                source_of("NOMO_TUI_COLOR").unwrap_or_else(|| "NOMO_TUI_COLOR".to_string())
            },
        ),
        (
            "tui-motion".to_string(),
            if tui_motion.as_deref() == Some("0") || term_dumb {
                "off"
            } else {
                "on"
            }
            .to_string(),
            if tui_motion.is_none() && !term_dumb {
                "default".to_string()
            } else {
                let mut parts: Vec<String> = Vec::new();
                if tui_motion.is_some() {
                    parts.push(
                        source_of("NOMO_TUI_MOTION")
                            .unwrap_or_else(|| "NOMO_TUI_MOTION".to_string()),
                    );
                }
                if term_dumb {
                    parts.push("TERM".to_string());
                }
                parts.join("+")
            },
        ),
        pick("term", term, Some("TERM".to_string()), "unset".to_string()),
    ]
}

/// The `/config` detail rows exactly the TypeScript TUI shape: the header
/// names the redaction rule, then one `key: value [source]` row per entry.
pub fn config_lines() -> Vec<String> {
    let lookup = |key: &str| std::env::var(key).ok();
    let home = lookup("HOME").unwrap_or_default();
    let nomo_exists = !home.is_empty() && std::path::Path::new(&format!("{home}/.nomo")).exists();
    let void_exists = !home.is_empty() && std::path::Path::new(&format!("{home}/.void")).exists();
    let mut rows = vec![
        "CONFIG, secret values never print".to_string(),
        String::new(),
    ];
    for (key, value, source) in config_entries_from(&lookup, &home, nomo_exists, void_exists) {
        rows.push(format!("{key}: {value} [{source}]"));
    }
    rows
}

/// Content rows for the flat usage detail over the snapshot usage object.
/// "no usage data" leads when the wire never carried a usage object.
pub fn usage_lines(state: &ClientState) -> Vec<String> {
    let Some(usage) = state.usage.as_ref() else {
        return vec![
            "no usage data".to_string(),
            String::new(),
            "The wire carried no usage object yet, provider-reported".to_string(),
            "figures appear after a conversation run.".to_string(),
        ];
    };
    let mut rows = vec![
        detail_row("context messages", &usage.context_messages.to_string()),
        detail_row("run tokens", &usage.run_token_count.to_string()),
        detail_row(
            "total tokens",
            &usage
                .total_tokens
                .map(|value| value.to_string())
                .unwrap_or_else(|| "n/a".to_string()),
        ),
        detail_row(
            "prompt tokens",
            &usage
                .prompt_tokens
                .map(|value| value.to_string())
                .unwrap_or_else(|| "n/a".to_string()),
        ),
        detail_row(
            "completion tokens",
            &usage
                .completion_tokens
                .map(|value| value.to_string())
                .unwrap_or_else(|| "n/a".to_string()),
        ),
    ];
    // The cost row is always present so an absent measurement is visible as
    // a measurement gap, not a missing line that reads as zero.
    rows.push(detail_row(
        "cost",
        &usage
            .cost
            .map(|value| {
                if value.is_finite() && value >= 0.0 {
                    cost_text(value)
                } else {
                    "n/a".to_string()
                }
            })
            .unwrap_or_else(|| "unmeasured · no producer reported a cost".to_string()),
    ));
    rows
}

/// Short clock from an ISO-ish wire timestamp: HH:MM when the shape is
// recognizable, the raw string trimmed otherwise, never fabricated.
fn short_clock(at: &str) -> String {
    // ISO 8601: ...T HH:MM:SS... Byte-length guards alone do not make the
    // slices safe: a malformed-but-parseable wire timestamp carrying a
    // multi-byte character inside the first five bytes would panic. Real
    // timestamps are ASCII; the boundary backoff keeps even malformed wire
    // input crash-free, which is the honest posture for untrusted strings.
    let head5 = |s: &str| -> String {
        if s.len() <= 5 {
            return s.to_string();
        }
        let mut end = 5;
        while !s.is_char_boundary(end) {
            end -= 1;
        }
        s[..end].to_string()
    };
    if let Some(time) = at.split('T').nth(1) {
        if time.len() >= 5 {
            return head5(time);
        }
    }
    head5(at)
}

/// Panel rows, mirroring the TS usage surface semantics in list form:
/// header, totals honesty, then one row per record newest last.
/// `ascii` selects the sparkline degradation: block characters in the
/// unicode preset, printable levels otherwise.
pub fn usage_panel_lines(state: &ClientState, ascii: bool) -> Vec<String> {
    let mut rows = vec!["TOKEN ACTIVITY".to_string(), String::new()];
    let Some(panel) = state.usage_panel.as_ref() else {
        rows.push("No usage records yet.".to_string());
        rows.push("Provider-reported usage appears after a conversation run.".to_string());
        return rows;
    };
    if panel.record_count == 0 || panel.records.is_empty() {
        rows.push("No usage records yet.".to_string());
        rows.push("Provider-reported usage appears after a conversation run.".to_string());
        return rows;
    }
    // Totals aggregate measured records only; a gap is not a zero.
    let measured: Vec<f64> = panel
        .records
        .iter()
        .filter_map(|record| reported(record.total_tokens))
        .collect();
    if measured.is_empty() {
        rows.push(format!(
            "tokens unmeasured · no record reported a total · {} records",
            panel.records.len()
        ));
    } else {
        let sum: f64 = measured.iter().sum();
        rows.push(format!(
            "{} reported tokens · {}/{} records",
            thousands(sum),
            measured.len(),
            panel.records.len()
        ));
    }
    let costs: Vec<f64> = panel
        .records
        .iter()
        .filter_map(|record| reported(record.cost))
        .collect();
    if costs.is_empty() {
        rows.push("cost unmeasured · no producer reported a cost".to_string());
    } else {
        let sum: f64 = costs.iter().sum();
        rows.push(format!(
            "cost {} · {}/{} records",
            cost_text(sum),
            costs.len(),
            panel.records.len()
        ));
    }
    // Composition shapes beside the numbers (wave r54, charts.rs): the
    // input/output mix and the per-model share aggregate exactly the
    // measured records already summarised above; unmeasured or non-finite
    // values stay out of the shares, never counted as zero. Width is fixed
    // exactly like the sparkline because the panel never learns the
    // terminal width.
    let chart_symbols = if ascii {
        &crate::render::ASCII_SYMBOLS
    } else {
        &crate::render::UNICODE_SYMBOLS
    };
    let chart_width = 36;
    let input_sum: f64 = panel
        .records
        .iter()
        .filter_map(|record| reported(record.input_tokens))
        .sum();
    let output_sum: f64 = panel
        .records
        .iter()
        .filter_map(|record| reported(record.output_tokens))
        .sum();
    if input_sum > 0.0 || output_sum > 0.0 {
        rows.push(String::new());
        rows.push("token mix".to_string());
        let mix = crate::charts::stacked_bar(
            &[
                crate::charts::Segment {
                    label: "in",
                    value: input_sum,
                },
                crate::charts::Segment {
                    label: "out",
                    value: output_sum,
                },
            ],
            chart_width,
            None,
            chart_symbols,
        );
        rows.extend(mix.lines().map(|line|format!("  {line}")));
    }
    // Token-per-run sparkline (r41, mirroring TS workspace.ts:5491-5516):
    // the last 24 records, finite totals only exactly like the TS filter
    // (typeof number, negative counts ride exactly as the wire reports
    // them), scaled to the series because a zero baseline would flatten a
    // tripled series into a "nothing happened" reading. Fewer than two
    // measured totals omit the sparkline honestly, exactly like TS; the
    // peak/median summary appears with at least one measured total. The
    // width is fixed (the panel lines function never learns the terminal
    // width), long enough to read shape from.
    let recent: Vec<&crate::protocol::WireUsageRecord> =
        panel.records.iter().rev().take(24).rev().collect();
    let totals: Vec<f64> = recent
        .iter()
        .filter_map(|record| record.total_tokens.filter(|v| v.is_finite()))
        .collect();
    if totals.len() > 1 {
        rows.push(format!(
            "tokens per run  {}",
            sparkline_text(&totals, 44, ascii)
        ));
        rows.push("  sparkline scaled to the series, not to zero".to_string());
    }
    if !totals.is_empty() {
        let peak = totals.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
        rows.push(format!(
            "peak {} tok / median {} tok",
            compact_number(peak),
            compact_number(median_of(&totals))
        ));
        if let [.., previous, latest] = totals.as_slice() {
            rows.push(format!(
                "latest vs previous  {}",
                delta_label(*latest, *previous, " tok")
            ));
        }
    }

    // Context pressure as a gauge, but only against a declared ceiling,
    // exactly the TypeScript usage panel row (workspace.ts:5537-5546): a
    // gauge drawn against an invented maximum would report pressure where
    // the only honest answer is that no limit was declared. `used` is the
    // cumulative total across the session's usage records with unmeasured
    // records counting as zero, gated on at least one measured total - the
    // exact TS `contextNumbers` reduction. The label carries the raw
    // numbers like TS (`12345 / 200000`); the gauge itself appends the
    // compacted value/max after the bar.
    let known = panel
        .records
        .iter()
        .any(|record| record.total_tokens.is_some());
    let used: f64 = panel
        .records
        .iter()
        .map(|record| record.total_tokens.unwrap_or(0.0))
        .sum();
    let limit = state
        .context_panel
        .as_ref()
        .and_then(|panel| panel.context_limit_tokens);
    if known {
        if let Some(limit) = limit.filter(|limit| *limit > 0) {
            let label = format!("{} / {}", used, limit);
            let gauge = crate::charts::gauge(
                used,
                limit as f64,
                Some(label.as_str()),
                None,
                chart_symbols,
            );
            rows.push(format!("context  {gauge}"));
        }
    }
    rows.push(String::new());
    rows.push("time   model                input    output   total    cost".to_string());
    rows.push("─────  ───────────────────  ───────  ───────  ───────  ──────────".to_string());
    for record in &panel.records {
        let input = reported(record.input_tokens)
            .map(thousands)
            .unwrap_or_else(|| "n/a".to_string());
        let output = reported(record.output_tokens)
            .map(thousands)
            .unwrap_or_else(|| "n/a".to_string());
        let total = reported(record.total_tokens)
            .map(thousands)
            .unwrap_or_else(|| "n/a".to_string());
        let cost = reported(record.cost)
            .map(cost_text)
            .unwrap_or_else(|| "n/a".to_string());
        let model = record.model.as_deref().unwrap_or("-");
        let model = if model.starts_with('/') { model.rsplit('/').next().unwrap_or(model) } else { model };
        rows.push(format!(
            "{:<5}  {:<19.19}  {:>7}  {:>7}  {:>7}  {}",
            short_clock(&record.at),
            model,
            input,
            output,
            total,
            cost
        ));
    }
    // Per-model share rides after the records table on purpose: the table
    // is the first place each model name appears, so the wire ordering the
    // rows assert stays authoritative; the chart then recaps the shares.
    let mut per_model: Vec<(String, f64)> = Vec::new();
    for record in &panel.records {
        let Some(total) = reported(record.total_tokens) else {
            continue;
        };
        let model = record
            .model
            .clone()
            .unwrap_or_else(|| "unknown".to_string());
        if let Some(entry) = per_model.iter_mut().find(|(name, _)| *name == model) {
            entry.1 += total;
        } else {
            per_model.push((model, total));
        }
    }
    if per_model.len() > 1 {
        rows.push(String::new());
        rows.push("per model".to_string());
        let segments: Vec<crate::charts::Segment> = per_model
            .iter()
            .map(|(name, value)| crate::charts::Segment {
                label: name.as_str(),
                value: *value,
            })
            .collect();
        let share = crate::charts::stacked_bar(&segments, chart_width, None, chart_symbols);
        rows.push(format!("  {share}"));
    }
    rows
}

// ---------------------------------------------------------------------------
// r41 sparkline helpers, mirroring TS charts.ts sparkline/deltaLabel and the
// workspace.ts median exactly. TS has no ascii degradation at all; the rust
// client needs one because NOMO_TUI_SYMBOLS=ascii must degrade every glyph
// surface, so the level set degrades to printable characters, recorded as a
// divergence. Motion never applies: the rust client has no motion frame, so
// the trailing-edge pulse is absent entirely, exactly the TS static frame.
// ---------------------------------------------------------------------------

const SPARK_LEVELS_UNICODE: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
const SPARK_LEVELS_ASCII: [char; 8] = ['.', '_', '-', '=', '+', 'x', '%', '#'];

/// One row sparkline across exactly `cells` columns, scaled to the series
/// unless callers override. Mirrors TS sparkline: constant series draws at
/// the middle level because a bottom reading would look like zero and a
/// top reading like full.
pub fn sparkline_text(values: &[f64], cells: usize, ascii: bool) -> String {
    if cells == 0 {
        return String::new();
    }
    let levels = if ascii {
        SPARK_LEVELS_ASCII
    } else {
        SPARK_LEVELS_UNICODE
    };
    let finite: Vec<f64> = values.iter().copied().filter(|v| v.is_finite()).collect();
    if values.is_empty() || finite.is_empty() {
        return crate::render::fit_cells(&"no data".repeat(1), cells);
    }
    let lo = finite.iter().cloned().fold(f64::INFINITY, f64::min);
    let hi = finite.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
    if hi == lo {
        return levels[3].to_string().repeat(cells);
    }
    let count = values.len();
    let mut row = String::new();
    for column in 0..cells {
        let sample = values[(column * count) / cells];
        let value = if sample.is_finite() { sample } else { lo };
        let ratio = ((value - lo) / (hi - lo)).clamp(0.0, 1.0);
        let level = (ratio * 7.0).round() as usize;
        row.push(levels[level.min(7)]);
    }
    row
}

/// Median exactly like TS workspace.ts:453: sorted middle, even counts round
/// the mean of the two middle values to an integer.
fn median_of(values: &[f64]) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    let mut sorted: Vec<f64> = values.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let middle = sorted.len() / 2;
    if sorted.len() % 2 == 1 {
        sorted[middle]
    } else {
        ((sorted[middle - 1] + sorted[middle]) / 2.0).round()
    }
}

/// Compact number text mirroring TS charts.ts formatNumber: integers exact,
/// floats rounded to two decimals.
fn compact_number(value: f64) -> String {
    if value.is_nan() {
        return "?".to_string();
    }
    if !value.is_finite() {
        return if value > 0.0 { "+inf" } else { "-inf" }.to_string();
    }
    if value.fract() == 0.0 && value.abs() < 1e15 {
        format!("{}", value as i64)
    } else {
        format!("{}", (value * 100.0).round() / 100.0)
    }
}

/// Trend wording mirroring TS deltaLabel: direction is a word as well as a
/// glyph because an arrow is the only signal for anyone who cannot see it.
pub fn delta_label(current: f64, previous: f64, suffix: &str) -> String {
    if !current.is_finite() || !previous.is_finite() {
        let head = if current.is_finite() {
            format!("{}{} ", compact_number(current), suffix)
        } else {
            String::new()
        };
        return format!("{head}? unknown");
    }
    let diff = current - previous;
    if diff > 0.0 {
        format!("+{}{} ▲ rising", compact_number(diff), suffix)
    } else if diff < 0.0 {
        format!("{}{} ▼ falling", compact_number(diff), suffix)
    } else {
        format!("±0{suffix} flat")
    }
}

// ---------------------------------------------------------------------------
// Ledger evidence overlay: chain summaries plus bounded record rows.
// Everything printed is verification output computed server-side, the
// client never recomputes, estimates or flattens absent counts to zero.
// ---------------------------------------------------------------------------
// Learned-rules surfaces (r46): the server mines rules and scores in the
// same verification pass the chains come from, because the mining inputs
// live inside signed record bodies and bodies never cross the wire. The
// client renders the wire rows verbatim and interpolates only the counts
// the panel carries, exactly the sentence shapes the TypeScript surface
// prints; it never re-mines, never re-measures, and absence is honest
// absence rather than a fabricated "no rules" success.

/// The harness score content lines exactly as the TypeScript row assembles
/// them: the verdict sentence, the descriptive-only disclaimer, the
/// structurally-unmeasured first-pass line verbatim, the reason sentence,
/// every other no-sample metric in the wire's order, and the rollback
/// candidate sentence when the newest standing activation earned one.
pub fn harness_score_lines(scores: &crate::protocol::WireHarnessScores) -> Vec<String> {
    let mut lines = vec![
        format!("Verdict: {}.", scores.verdict),
        "Descriptive only; never changes a decision or permission.".to_string(),
        // first_pass_rate is computed from an empty case list, so its
        // sample count is structurally zero. Printing a rate and a CI for
        // it implied a measurement that cannot exist.
        "First-pass rate: unmeasured; no producer writes this metric yet.".to_string(),
        // The verdict is a sentence, not a grade: "flat" means nothing was
        // compared, which reads as "measured and unchanged" unless the
        // reason is printed next to it.
        format!("Reason: {}.", scores.reasons.join("; ")),
    ];
    for key in &scores.unmeasured {
        if key == "first_pass_rate" {
            continue;
        }
        lines.push(format!("{key}: no sample, so no rate can be computed."));
    }
    if let Some(candidate) = scores.rollback_candidate.as_ref() {
        lines.push(candidate.clone());
    }
    lines
}

/// The harness score row as it joins the ledger panel exactly where the
/// TypeScript surface places it inside the ledger tab items: the label row
/// followed by the content lines, indented like evidence under its row.
pub fn harness_score_section(scores: &crate::protocol::WireHarnessScores) -> Vec<String> {
    let mut rows = vec![format!(
        "\u{25c8} harness score {} \u{b7} {} case{}",
        scores.verdict,
        scores.case_count,
        if scores.case_count == 1 { "" } else { "s" }
    )];
    for line in harness_score_lines(scores) {
        rows.push(format!("  {line}"));
    }
    rows
}

/// /learned detail rows: the TS verbatim header, the aggregate count
/// sentence or the zero-entry zero-state, the per-workspace rule rows or
/// their server-derived zero-state sentences, and the evidence-not-authority
/// footer verbatim. Absent panel is honest absence, never a fabricated
/// success: the client cannot tell "nothing was mined" from "the server
/// never mined", and only one of those sentences is true.
pub fn learned_lines(state: &ClientState) -> Vec<String> {
    let mut rows = vec![
        "LEARNED RULES, mined from the verified chain".to_string(),
        String::new(),
    ];
    let Some(panel) = state.learned_panel.as_ref() else {
        rows.push("No learned-rules surface on the wire.".to_string());
        rows.push(
            "Rules appear once the server verifies and mines the workspace chains.".to_string(),
        );
        return rows;
    };
    if panel.verified_count > 0 {
        rows.push(format!(
            "{} verified entries, {} recurring refusals.",
            panel.verified_count, panel.total_rules
        ));
        rows.push(String::new());
    } else if panel.workspaces.is_empty() {
        rows.push(
            "0 verified entries, so no refusal has been observed and no rule was mined."
                .to_string(),
        );
        rows.push(String::new());
    }
    let mut per_workspace = 0usize;
    for workspace in &panel.workspaces {
        let rules: Vec<&crate::protocol::WireLearnedRule> = panel
            .rules
            .iter()
            .filter(|rule| rule.workspace_id8 == workspace.workspace_id8)
            .collect();
        if rules.is_empty() {
            rows.push(workspace.zero_state.clone());
            per_workspace += 1;
        } else {
            for rule in rules {
                rows.push(format!(
                    "{} {} ({}) -> {}",
                    rule.workspace_id8, rule.tool, rule.klass, rule.decision
                ));
                rows.push(format!(
                    "  {}",
                    if rule.rationale.is_empty() {
                        "no rationale recorded"
                    } else {
                        rule.rationale.as_str()
                    }
                ));
                per_workspace += 2;
            }
        }
    }
    // A truncated rule list is never indistinguishable from a complete one:
    // the cap rides in total_rules and the surface says so.
    if (panel.total_rules as usize) > panel.rules.len() {
        rows.push(format!(
            "showing {} of {} mined rules",
            panel.rules.len(),
            panel.total_rules
        ));
        per_workspace += 1;
    }
    if per_workspace > 0 {
        rows.push(String::new());
    }
    rows.push("A learned rule is evidence, not authority: it is appended after the".to_string());
    rows.push(
        "operator's own rules, and under the mandatory terminal catch-all it never binds."
            .to_string(),
    );
    rows
}

/// /harness scores detail rows: the TS verbatim detail exactly, minus the
/// rollback line the standalone TypeScript command itself never prints.
pub fn harness_scores_detail_lines(state: &ClientState) -> Vec<String> {
    let Some(panel) = state.learned_panel.as_ref() else {
        return vec![
            "No harness scores on the wire.".to_string(),
            "Scores appear once the server verifies and mines the workspace chains.".to_string(),
        ];
    };
    let scores = &panel.scores;
    let mut rows = vec![
        format!("HARNESS SCORES, verdict: {}", scores.verdict),
        "Descriptive only; never changes a decision or permission.".to_string(),
        "First-pass rate: unmeasured; no producer writes this metric yet.".to_string(),
        format!(
            "Case count: {} verified tool-call case{}",
            scores.case_count,
            if scores.case_count == 1 { "" } else { "s" }
        ),
        format!("Reason: {}.", scores.reasons.join("; ")),
    ];
    for key in &scores.unmeasured {
        if key == "first_pass_rate" {
            continue;
        }
        rows.push(format!("{key}: no sample, so no rate can be computed."));
    }
    rows
}

pub fn ledger_panel_lines(state: &ClientState) -> Vec<String> {
    let mut rows = vec!["LEDGER EVIDENCE".to_string(), String::new()];
    let Some(chains) = state.ledger_chains.as_ref() else {
        rows.push("No ledger verification on the wire.".to_string());
        rows.push("Chains appear once the server verifies the workspace evidence.".to_string());
        return rows;
    };
    if chains.is_empty() {
        rows.push("No ledger chains reported.".to_string());
        rows.push("A workspace chain appears after its first signed record.".to_string());
        return rows;
    }
    for chain in chains {
        rows.push(format!("workspace {}", chain.workspace));
        if let Some(key_error) = chain.key_error.as_ref() {
            rows.push(format!(
                "  key unresolved, records unverified: {}",
                key_error
            ));
        }
        // The counts line never carries its certification inline: at the
        // panel's 72-cell readability cap the parenthetical clipped mid
        // word, so the server-computed provenance rides its own row where
        // even narrow terminals print it whole.
        rows.push(format!(
            "  {} entries · {} verified · {} corrupt · {} unverified",
            chain.entries, chain.verified, chain.corrupt, chain.unverified
        ));
        rows.push("  counts are verification output".to_string());
        let head_short: String = chain.head.chars().take(16).collect();
        match chain.head_seq {
            Some(seq) => rows.push(format!("  head {}… (seq {})", head_short, seq)),
            None => rows.push(format!("  head {}… (no records)", head_short)),
        };
        if chain.records.len() < chain.entries as usize {
            rows.push(format!(
                "  showing newest {} of {} records",
                chain.records.len(),
                chain.entries
            ));
        }
        if chain.records.is_empty() {
            rows.push("  no signed records yet".to_string());
        } else {
            rows.push("  seq    hash              status       reason".to_string());
            rows.push("  ─────  ────────────────  ───────────  ─────────────────".to_string());
            let filter = state.filter.to_lowercase();
            for record in &chain.records {
                if !filter.is_empty()
                    && !format!(
                        "{} {} {}",
                        record.hash,
                        record.status,
                        record.reason.clone().unwrap_or_default()
                    )
                    .to_lowercase()
                    .contains(&filter)
                {
                    continue;
                }
                let hash_short: String = record.hash.chars().take(14).collect();
                let verdict = record.status.as_str();
                let reason = record.reason.clone().unwrap_or_default();
                rows.push(format!(
                    "  {:<5}  {:<14}…  {:<11}  {}",
                    record.seq, hash_short, verdict, reason
                ));
            }
        }
        rows.push(String::new());
    }
    // The harness score row joins the ledger rows exactly where the
    // TypeScript surface places it inside the ledger tab items: after the
    // chain and learned rows, inside the same panel. It rides the learned
    // wire surface because the scoring is mined server-side from the same
    // verified entries; a missing panel omits the row honestly rather than
    // inventing a verdict.
    if let Some(panel) = state.learned_panel.as_ref() {
        rows.extend(harness_score_section(&panel.scores));
        rows.push(String::new());
    }
    rows
}

// ---------------------------------------------------------------------------
// Runs overlay: workspace-scoped run states exactly as the server derives
// them. The client never re-derives state, never flattens an unmeasured
// progress or duration to zero, and unknown renders as unknown, never as
// a completed-looking state. The reconcile-required flag is prominent
// because it is the deriveRunState honesty contract surfacing: the outcome
// was never confirmed and asks for reconciliation.

/// One-cell state glyph per run state. Unicode preset first, ascii preset
/// degrades cleanly through the ascii selector; unknown never borrows a
/// completed-looking glyph.
pub fn run_state_glyph(state: &str, ascii: bool) -> char {
    match (state, ascii) {
        ("running", false) => '\u{25cf}', // BLACK CIRCLE
        ("running", true) => '*',
        ("awaiting-approval", false) => '\u{25c6}', // BLACK DIAMOND
        ("awaiting-approval", true) => '!',
        ("paused", false) => '\u{2016}', // DOUBLE VERTICAL LINE
        ("paused", true) => '|',
        ("idle", false) => '\u{25cb}', // WHITE CIRCLE
        ("idle", true) => 'o',
        ("stopping", false) => '\u{25d0}', // CIRCLE LEFT HALF BLACK
        ("stopping", true) => '~',
        ("stopped", false) => '\u{2298}', // CIRCLED SLASH
        ("stopped", true) => 'x',
        ("failed", false) => '\u{2717}', // BALLOT X
        ("failed", true) => 'X',
        // unknown and every unrecognized wire state: a question mark in
        // both presets, never a completed-looking glyph.
        _ => '?',
    }
}

fn duration_text(ms: f64) -> String {
    if ms < 1000.0 {
        format!("{:.0}ms", ms)
    } else if ms < 60_000.0 {
        format!("{:.1}s", ms / 1000.0)
    } else {
        format!(
            "{}m{:02.0}s",
            (ms / 60_000.0).floor(),
            (ms % 60_000.0) / 1000.0
        )
    }
}

/// Panel rows: header counts, then one row per run newest first exactly as
/// the wire carries them. Unmeasured progress and duration print as honest
/// absence wording, never zero. `selected` marks one run row with the
/// cursor shape for the r45 inspector interaction (j/k move, Enter
/// inspects); None renders the pre-r45 unmarked table exactly.
#[allow(dead_code)] // tests exercise the unmarked table through this wrapper
pub fn runs_panel_lines(state: &ClientState, ascii: bool) -> Vec<String> {
    runs_panel_lines_selected(state, ascii, None)
}

/// The selection-aware variant the panel keys drive.
pub fn runs_panel_lines_selected(
    state: &ClientState,
    ascii: bool,
    selected: Option<usize>,
) -> Vec<String> {
    let mut rows = vec!["RUNS".to_string(), String::new()];
    let Some(panel) = state.runs_panel.as_ref() else {
        rows.push("No runs surface on the wire.".to_string());
        rows.push("The panel appears once the server reports workspace run state.".to_string());
        return rows;
    };
    if panel.rows.is_empty() {
        rows.push("No runs reported yet.".to_string());
        rows.push("A run appears after the first conversation prompt.".to_string());
        return rows;
    }
    if (panel.shown as u64) < panel.total {
        rows.push(format!(
            "showing {} of {} runs · newest first",
            panel.shown, panel.total
        ));
    } else {
        rows.push(format!("{} run{} · newest first", panel.total, if panel.total == 1 { "" } else { "s" }));
    }
    let reconcile = panel
        .rows
        .iter()
        .filter(|row| row.reconcile_required)
        .count();
    if reconcile > 0 {
        rows.push(format!(
            "RECONCILE REQUIRED on {} run{} · outcome unconfirmed, never assume completion",
            reconcile,
            if reconcile == 1 { "" } else { "s" }
        ));
    }
    rows.push(String::new());
    // One row per run: state glyph, derived state, short run identity,
    // model, progress or honest absence, duration or honest absence, and
    // the reconcile flag. Widths fit the 72-cell panel inner exactly like
    // the other evidence tables; run identity truncates at nine characters
    // because the table is the reading surface, not the copy surface.
    rows.push("st state             run        model        progr  dur    reconcile".to_string());
    rows.push("-- -----------------  ---------  -----------  -----  -----  ---------".to_string());
    for (index, row) in panel.rows.iter().enumerate() {
        let glyph = run_state_glyph(row.state.as_str(), ascii);
        let progress = match row.progress {
            Some(value) if value >= 0.0 && value <= 1.0 => format!("{:>4.0}%", value * 100.0),
            // A measured value outside the wire contract or an absent one
            // both read as unmeasured: absent is never zero.
            _ => "    -".to_string(),
        };
        let duration = match row.duration_ms {
            Some(ms) if ms >= 0.0 => format!("{:>5.5}", duration_text(ms)),
            _ => "    -".to_string(),
        };
        let flag = if row.reconcile_required {
            "RECONCILE"
        } else {
            "-"
        };
        let state_text = if crate::protocol::KNOWN_RUN_STATES.contains(&row.state.as_str()) {
            row.state.clone()
        } else {
            // An unrecognized wire state renders as unknown, never as a
            // completed-looking state (the deriveRunState contract).
            format!("unknown ({})", row.state)
        };
        let short_run: String = row.run_id.chars().take(9).collect();
        let cursor = if selected == Some(index) {
            "\u{203a}"
        } else {
            " "
        };
        rows.push(format!(
            "{}{}  {:<17.17}  {:<9}  {:<12.12}  {}  {}  {}",
            cursor, glyph, state_text, short_run,
            row.model.rsplit('/').next().unwrap_or(&row.model), progress, duration, flag
        ));
    }
    if selected.is_some() {
        rows.push(String::new());
        rows.push("j/k select \u{00b7} Enter inspects the run \u{00b7} Esc closes".to_string());
    }
    rows
}

// ---------------------------------------------------------------------------
// Health overlay: workspace-scoped subsystem verdicts exactly as the server
// aggregates them. The client never re-derives a verdict, never colors an
// unmeasured or unknown state as ok, and absent evidence renders as
// unmeasured text, never as a pass. The summary comes first because an
// operator reads the verdict before the rows, mirroring the TS
// healthSummary intent. Rows carry the state so the overlay can color the
// glyph and state word without re-parsing the text.

/// One health panel row: the display text plus the wire state when the row
/// is a check row, None for headers, summaries and separators. The state
/// rides so coloring never re-parses text and an unrecognized wire state
/// still renders in the unknown lane rather than borrowing a pass color.
pub struct HealthPanelRow {
    pub text: String,
    pub state: Option<String>,
    /// Byte range of the state glyph inside `text` when this is a check
    /// row, so the overlay can color it without re-parsing.
    pub glyph_span: Option<(usize, usize)>,
    /// Byte range of the state word inside `text` when this is a check
    /// row, same coloring contract as the glyph.
    pub word_span: Option<(usize, usize)>,
}

impl HealthPanelRow {
    fn plain(text: String) -> Self {
        Self {
            text,
            state: None,
            glyph_span: None,
            word_span: None,
        }
    }
    fn check(
        text: String,
        state: &str,
        glyph_span: (usize, usize),
        word_span: (usize, usize),
    ) -> Self {
        Self {
            text,
            state: Some(state.to_string()),
            glyph_span: Some(glyph_span),
            word_span: Some(word_span),
        }
    }
}

/// One-cell state glyph per health state. Unicode preset first, ascii
/// preset degrades cleanly; unmeasured and unknown never borrow the ok
/// glyph.
pub fn health_state_glyph(state: &str, ascii: bool) -> char {
    match (state, ascii) {
        ("ok", false) => '\u{25cf}', // BLACK CIRCLE
        ("ok", true) => '+',
        ("warn", false) => '\u{25d4}', // CIRCLE WITH UPPER RIGHT QUADRANT BLACK
        ("warn", true) => '~',
        ("fail", false) => '\u{00d7}', // MULTIPLICATION SIGN
        ("fail", true) => 'X',
        ("skipped", false) => '\u{25aa}', // BLACK SMALL SQUARE
        ("skipped", true) => '=',
        ("unmeasured", false) => '\u{25ab}', // WHITE SMALL SQUARE
        ("unmeasured", true) => '-',
        // unknown and every unrecognized wire state: a question mark in
        // both presets, never a pass-looking glyph.
        _ => '?',
    }
}

/// The display state for one check: the exact wire word when it is one of
/// the protocol states, unknown(...) for anything else, mirroring the
/// runs panel honesty contract. Never a completed-looking word.
fn health_state_text(state: &str) -> String {
    if crate::protocol::KNOWN_HEALTH_STATES.contains(&state) {
        state.to_string()
    } else {
        format!("unknown ({})", state)
    }
}

/// The coloring lane for one wire state: recognized states keep their own
/// lane, everything unrecognized falls into unknown, never ok.
pub fn health_state_lane(state: &str) -> &'static str {
    if crate::protocol::KNOWN_HEALTH_STATES.contains(&state) {
        match state {
            "ok" => "ok",
            "warn" => "warn",
            "fail" => "fail",
            "unmeasured" => "unmeasured",
            "skipped" => "skipped",
            _ => "unknown",
        }
    } else {
        "unknown"
    }
}

/// One sentence mirroring the TS healthSummary: the worst verdict names
/// itself with its reason before any counts. Counting treats unrecognized
/// wire states as unknown because that is the lane they render in.
pub fn health_summary_line(checks: &[crate::protocol::WireHealthCheck]) -> String {
    if checks.is_empty() {
        return "No health checks ran.".to_string();
    }
    let count = |wanted: &str| {
        checks
            .iter()
            .filter(|c| health_state_lane(&c.state) == wanted)
            .count()
    };
    let name_worst = |check: &crate::protocol::WireHealthCheck| {
        let detail = check.detail.trim();
        let reason = if detail.is_empty() {
            health_state_text(&check.state)
        } else {
            detail.to_string()
        };
        let name = check.name.trim();
        let shown = if name.is_empty() {
            "unnamed check"
        } else {
            name
        };
        format!("{} -- {}", shown, reason)
    };
    // The server orders worst-first with the TS orderChecks discipline, so
    // the first check in a lane is its worst row.
    let first_in = |wanted: &str| {
        checks
            .iter()
            .find(|c| health_state_lane(&c.state) == wanted)
    };
    let fails = count("fail");
    if fails > 0 {
        let extra = if fails > 1 {
            format!(" ({} more failing)", fails - 1)
        } else {
            String::new()
        };
        return format!(
            "Failing: {}{}",
            first_in("fail").map(name_worst).unwrap_or_default(),
            extra
        );
    }
    let unknowns = count("unknown");
    if unknowns > 0 {
        let extra = if unknowns > 1 {
            format!(" ({} more unknown)", unknowns - 1)
        } else {
            String::new()
        };
        return format!(
            "Unknown: {}{}",
            first_in("unknown").map(name_worst).unwrap_or_default(),
            extra
        );
    }
    let unmeasured = count("unmeasured");
    if unmeasured > 0 {
        let extra = if unmeasured > 1 {
            format!(" ({} more unmeasured)", unmeasured - 1)
        } else {
            String::new()
        };
        return format!(
            "Unmeasured: {}{}",
            first_in("unmeasured").map(name_worst).unwrap_or_default(),
            extra
        );
    }
    let warns = count("warn");
    if warns > 0 {
        let extra = if warns > 1 {
            format!(" ({} more warnings)", warns - 1)
        } else {
            String::new()
        };
        return format!(
            "Warning: {}{}",
            first_in("warn").map(name_worst).unwrap_or_default(),
            extra
        );
    }
    let skipped = count("skipped");
    let passed = count("ok");
    if passed == 0 && skipped > 0 {
        return if skipped == 1 {
            "1 check skipped; health unverified.".to_string()
        } else {
            format!("All {} checks skipped; health unverified.", skipped)
        };
    }
    if skipped > 0 {
        return format!(
            "Healthy: {} of {} checks pass, {} skipped.",
            passed,
            checks.len(),
            skipped
        );
    }
    if passed == 1 {
        return "Healthy: 1 check passes.".to_string();
    }
    format!("Healthy: all {} checks pass.", passed)
}

/// Panel rows: summary verdict first, then the counts line, then rows
/// grouped by area in the server-sent worst-first order. The server
/// already applies the TS orderChecks ordering, so grouping by first
/// appearance preserves it verbatim.
pub fn health_panel_rows(state: &ClientState, ascii: bool) -> Vec<HealthPanelRow> {
    let mut rows = vec![
        HealthPanelRow::plain("HEALTH".to_string()),
        HealthPanelRow::plain(String::new()),
    ];
    let Some(panel) = state.health_panel.as_ref() else {
        rows.push(HealthPanelRow::plain(
            "No health surface on the wire.".to_string(),
        ));
        rows.push(HealthPanelRow::plain(
            "The panel appears once the server reports subsystem health.".to_string(),
        ));
        return rows;
    };
    if panel.checks.is_empty() {
        rows.push(HealthPanelRow::plain("No health checks ran.".to_string()));
        return rows;
    }
    rows.push(HealthPanelRow::plain(health_summary_line(&panel.checks)));
    let count = |wanted: &str| {
        panel
            .checks
            .iter()
            .filter(|check| health_state_lane(&check.state) == wanted)
            .count()
    };
    rows.push(HealthPanelRow::plain(format!(
        "{} ok \u{00b7} {} warn \u{00b7} {} fail \u{00b7} {} unmeasured \u{00b7} {} unknown \u{00b7} {} skipped",
        count("ok"),
        count("warn"),
        count("fail"),
        count("unmeasured"),
        count("unknown"),
        count("skipped"),
    )));
    rows.push(HealthPanelRow::plain(String::new()));
    let mut seen_areas: Vec<String> = Vec::new();
    for check in &panel.checks {
        let area = if check.area.trim().is_empty() {
            "general".to_string()
        } else {
            check.area.clone()
        };
        if !seen_areas.contains(&area) {
            seen_areas.push(area.clone());
            rows.push(HealthPanelRow::plain(area));
        }
        let glyph = health_state_glyph(&check.state, ascii);
        let word = health_state_text(&check.state);
        let detail = check.detail.trim();
        let detail_text = if detail.is_empty() {
            // The wire contract says detail is never empty; a server that
            // violates it still renders the state word rather than a
            // blank, exactly the TS buildValue fallback.
            word.clone()
        } else {
            detail.to_string()
        };
        let remedy = check
            .remedy
            .as_ref()
            .map(|text| text.trim())
            .filter(|text| !text.is_empty());
        // Byte spans for coloring: the row layout is fixed, two spaces,
        // then the glyph, a space, then the state word padded to ten
        // cells. The glyph is one character and the word follows it
        // byte-exactly, so the spans compute from the pieces directly
        // rather than re-parsing the composed line. The word pads without
        // truncating: unknown(...) words exceed ten cells honestly rather
        // than clipping the state they name. The check name prints
        // truncated at twenty cells because the row is the reading
        // surface, exactly like the runs table.
        let glyph_text = glyph.to_string();
        let glyph_start = 2usize;
        let glyph_end = glyph_start + glyph_text.len();
        let word_start = glyph_end + 1;
        let word_end = word_start + word.len();
        let name = check.name.trim();
        let name_text = if name.is_empty() {
            "unnamed check"
        } else {
            name
        };
        let line = match remedy {
            Some(fix) => format!(
                "  {} {:<10} {:<20.20} {} (fix: {})",
                glyph, word, name_text, detail_text, fix
            ),
            None => format!(
                "  {} {:<10} {:<20.20} {}",
                glyph, word, name_text, detail_text
            ),
        };
        rows.push(HealthPanelRow::check(
            line,
            health_state_lane(&check.state),
            (glyph_start, glyph_end),
            (word_start, word_end),
        ));
    }
    rows
}

/// Plain-text projection of the health panel for scrolling math and tests:
/// exactly the texts the rich overlay draws.
pub fn health_panel_lines(state: &ClientState, ascii: bool) -> Vec<String> {
    health_panel_rows(state, ascii)
        .into_iter()
        .map(|row| row.text)
        .collect()
}
// ---------------------------------------------------------------------------
// Tools overlay: the session-scoped tool catalog exactly as the wire
// carries it. Rows group by source with the klass marked per row; Enter
// expands the selected row into description plus schema text. A truncated
// schema says so in words, never partial JSON: partial schema text invites
// misreading, the flag is the honest surface. The client never re-derives
// the catalog: the wire rows are the workbench's own redacted output.

/// Render one schema as bounded display lines: the compact serialization
/// split at display width. Schemas are operator documentation, never
/// execution payload, so compact json is the honest reading form.
fn schema_display_lines(schema: &serde_json::Value, width: usize) -> Vec<String> {
    let compact = serde_json::to_string(schema).unwrap_or_else(|_| "{}".to_string());
    let width = width.max(20);
    let mut lines = Vec::new();
    let mut rest = compact.as_str();
    while !rest.is_empty() {
        if rest.len() <= width {
            lines.push(rest.to_string());
            break;
        }
        // Split at a char boundary at or before the width, never mid-char.
        let mut cut = width;
        while cut > 0 && !rest.is_char_boundary(cut) {
            cut -= 1;
        }
        if cut == 0 {
            cut = rest.len();
        }
        lines.push(rest[..cut].to_string());
        rest = &rest[cut..];
    }
    if lines.is_empty() {
        lines.push("{}".to_string());
    }
    lines
}

/// One tool row's collapsed display text with the selection marker baked
/// in: the marker replaces the two leading spaces exactly like the
/// documents panel, never shifting the table. klass marking rides every
/// row, captured-undo tools gain the undo flag because reversibility is
/// the fact an operator acts on.
fn tool_row_text(row: &crate::protocol::WireToolRow, selected: bool, expanded: bool) -> String {
    let marker = if selected {
        if expanded {
            "\u{25bc}"
        } else {
            "\u{25b6}"
        }
    } else {
        " "
    };
    let undo = if row.captured_undo { " [undo]" } else { "" };
    let klass = if row.klass.trim().is_empty() {
        "unknown".to_string()
    } else {
        row.klass.trim().to_string()
    };
    format!(" {} {:<32.32} ({}){}", marker, row.name.trim(), klass, undo)
}

/// The full rendering: content rows plus, for every displayed tool, the
/// content line index where its row starts. `selected` and `expanded` are
/// tool indexes into the FILTERED row order, the same order the key
/// handling navigates. Returns (lines, tool_lines, filtered_count) so the
/// key handler can clamp without re-deriving the filter.
pub fn tools_panel_render(
    state: &ClientState,
    selected: Option<usize>,
    expanded: Option<usize>,
    filter: Option<&str>,
) -> (Vec<String>, Vec<usize>, usize) {
    let mut rows = vec!["TOOLS".to_string(), String::new()];
    let mut tool_lines: Vec<usize> = Vec::new();
    let Some(panel) = state.tools_panel.as_ref() else {
        rows.push("No tools surface on the wire.".to_string());
        rows.push("The panel appears once the server reports the tool catalog.".to_string());
        return (rows, tool_lines, 0);
    };
    let workspace_count = panel
        .rows
        .iter()
        .filter(|row| row.source == "workspace")
        .count();
    let connector_count = panel.rows.len() - workspace_count;
    rows.push(format!(
        "scope {} \u{00b7} {} tools \u{00b7} {} workspace \u{00b7} {} connector",
        panel.scope,
        panel.rows.len(),
        workspace_count,
        connector_count,
    ));
    if let Some(text) = filter {
        rows.push(format!("filter \"{}\"", text));
    }
    rows.push(String::new());
    if panel.rows.is_empty() {
        // The honest empty catalog state, distinct from the absent panel
        // above: the server reports a catalog and it contains nothing.
        rows.push("no tools available".to_string());
        return (rows, tool_lines, 0);
    }
    let needle = filter.map(|text| text.to_lowercase());
    let matches = |row: &crate::protocol::WireToolRow| -> bool {
        let Some(needle) = needle.as_ref() else {
            return true;
        };
        row.name.to_lowercase().contains(needle.as_str())
            || row.description.to_lowercase().contains(needle.as_str())
            || row.source.to_lowercase().contains(needle.as_str())
    };
    let filtered: Vec<&crate::protocol::WireToolRow> =
        panel.rows.iter().filter(|row| matches(row)).collect();
    if filtered.is_empty() {
        rows.push(format!(
            "no tools match the filter, {} available unfiltered",
            panel.rows.len()
        ));
        return (rows, tool_lines, 0);
    }
    let mut seen_sources: Vec<String> = Vec::new();
    for (index, row) in filtered.iter().enumerate() {
        let source = if row.source.trim().is_empty() {
            "unknown".to_string()
        } else {
            row.source.clone()
        };
        if !seen_sources.contains(&source) {
            seen_sources.push(source.clone());
            rows.push(source);
        }
        let is_selected = selected == Some(index);
        let is_expanded = expanded == Some(index);
        tool_lines.push(rows.len());
        rows.push(tool_row_text(row, is_selected, is_expanded));
        if is_expanded {
            let description = row.description.trim();
            if description.is_empty() {
                rows.push("     (no description)".to_string());
            } else {
                rows.push(format!("     {}", description));
            }
            if row.schema_truncated {
                // Truncation is visible in words, never partial JSON: the
                // server dropped the schema at the cap and the row says so.
                rows.push(
                    "     input schema: truncated by the server (exceeds the 4 KiB wire cap)"
                        .to_string(),
                );
            } else if let Some(schema) = row.input_schema.as_ref() {
                rows.push("     input schema:".to_string());
                for line in schema_display_lines(schema, 60) {
                    rows.push(format!("       {}", line));
                }
            } else {
                rows.push("     input schema: none reported".to_string());
            }
        }
    }
    rows.push(String::new());
    rows.push("j/k select \u{00b7} Enter expands the schema \u{00b7} Esc closes".to_string());
    (rows, tool_lines, filtered.len())
}

// ---------------------------------------------------------------------------
// Memory overlay: workspace-scoped memory facts plus the largest
// conversations. Simple scroll surface, no selection.

/// The full rendering: counts first, then the largest-conversation rows.
/// Absent panel means the honest two-line absence wording, never zeros.
pub fn memory_panel_render(state: &ClientState) -> Vec<String> {
    let mut rows = vec!["MEMORY".to_string(), String::new()];
    let Some(panel) = state.memory_panel.as_ref() else {
        rows.push("No memory surface on the wire.".to_string());
        rows.push("The panel appears once the server reports workspace memory.".to_string());
        return rows;
    };
    rows.push(format!(
        "{} conversations \u{00b7} {} events \u{00b7} {} documents",
        panel.conversations, panel.events, panel.documents,
    ));
    rows.push(String::new());
    if panel.rows.is_empty() {
        rows.push("no conversations reported".to_string());
    } else {
        rows.push("largest conversations".to_string());
        for row in &panel.rows {
            let prefix: String = row.session_id.chars().take(12).collect();
            rows.push(format!(
                "  {:<12.12}  {} events  {}",
                prefix, row.events, row.status
            ));
        }
    }
    rows.push(String::new());
    rows.push("Esc closes".to_string());
    rows
}

// ---------------------------------------------------------------------------
// Context overlay: session-scoped context facts. Simple scroll surface,
// no selection. Optional numerics print "unknown" when absent, never 0.

/// The full rendering: transcript and context counts, documents and
/// files, agent profiles, and the declared context limit. Absent panel
/// means the honest two-line absence wording, never zeros.
pub fn context_panel_render(state: &ClientState) -> Vec<String> {
    let mut rows = vec!["CONTEXT".to_string(), String::new()];
    let Some(panel) = state.context_panel.as_ref() else {
        rows.push("No context surface on the wire.".to_string());
        rows.push("The panel appears once the server reports the session context.".to_string());
        return rows;
    };
    rows.push(format!("session {}", panel.session_id));
    rows.push(format!(
        "transcript messages  {}",
        panel.transcript_messages
    ));
    match panel.context_messages {
        Some(count) => rows.push(format!("context messages     {count}")),
        None => rows.push("context messages     unknown".to_string()),
    }
    match panel.cumulative_tokens {
        Some(tokens) => rows.push(format!("cumulative tokens    {tokens}")),
        None => rows.push("cumulative tokens    unknown".to_string()),
    }
    match panel.documents_count {
        Some(count) => rows.push(format!("documents            {count}")),
        None => rows.push("documents            unknown".to_string()),
    }
    rows.push(String::new());
    match (&panel.files, panel.files_total) {
        (Some(files), Some(total)) => {
            if files.is_empty() {
                rows.push("no context files".to_string());
            } else {
                rows.push("files".to_string());
                for file in files {
                    rows.push(format!("  {:<48.48}  {} bytes", file.path, file.bytes));
                }
                if (total as usize) > files.len() {
                    rows.push(format!("  showing {} of {total} files", files.len()));
                }
            }
        }
        // The server omits documents_count, files and files_total together
        // when the session workspace cannot be read; the section says so
        // in words, never a fabricated zero.
        _ => rows.push("files unknown, the session workspace could not be read".to_string()),
    }
    rows.push(String::new());
    if panel.agent_profiles.is_empty() {
        rows.push("agent profiles  none reported".to_string());
    } else {
        rows.push(format!(
            "agent profiles  {}",
            panel.agent_profiles.join(", ")
        ));
    }
    match (
        panel.context_limit_tokens,
        panel.context_limit_profile.as_ref(),
    ) {
        (Some(limit), Some(profile)) => {
            rows.push(format!("context limit  {limit} tokens (profile {profile})"))
        }
        (Some(limit), None) => rows.push(format!("context limit  {limit} tokens")),
        _ => rows.push("context limit  no declared limit".to_string()),
    }
    rows.push(String::new());
    rows.push("Esc closes".to_string());
    rows
}

// ---------------------------------------------------------------------------
// Policy overlay: workspace-scoped consent rows, opened by /policy and
// /permissions alike plus the Y key. Simple scroll surface, no selection.

/// Compact IDs keep their distinguishing suffix. When the prefix and
/// suffix are both shared, expose the differing middle instead.
fn policy_ids(
    rows: &[crate::protocol::WirePolicyRow],
    width: usize,
    symbols: &crate::render::Symbols,
) -> Vec<String> {
    use crate::render::{picker_label, visible_len};
    let mut groups = std::collections::BTreeMap::<String, Vec<usize>>::new();
    let mut labels = Vec::with_capacity(rows.len());
    for (i, row) in rows.iter().enumerate() {
        let label = picker_label(&row.id, width, symbols, true);
        if visible_len(&row.id) > width {
            groups.entry(label.clone()).or_default().push(i);
        }
        labels.push(label);
    }
    for group in groups.values().filter(|group| group.len() > 1) {
        let first = &rows[group[0]].id;
        let common = group[1..]
            .iter()
            .map(|&i| {
                first
                    .chars()
                    .zip(rows[i].id.chars())
                    .take_while(|(a, b)| a == b)
                    .count()
            })
            .min()
            .unwrap_or(0);
        // Adjacent labels can share an outer component as well as a
        // prefix (east/west × primary/secondary, all ending in -account).
        let suffix = first
            .rfind(['-', '/'])
            .map(|pos| &first[pos..])
            .filter(|tail| group.iter().all(|&i| rows[i].id.ends_with(tail)));
        let dots = if symbols.ascii { ".." } else { "…" };
        let lead = if common == 0 { "" } else { dots };
        let room = width.saturating_sub(visible_len(lead));
        for &i in group {
            let rest: String = rows[i].id.chars().skip(common).collect();
            if rest.is_empty() {
                continue;
            }
            let middle = suffix
                .and_then(|tail| rest.strip_suffix(tail))
                .filter(|part| part.contains(['-', '/']) && visible_len(&rest) > room);
            labels[i] = if let Some(part) = middle {
                let body =
                    picker_label(part, room.saturating_sub(visible_len(dots)), symbols, true);
                format!("{lead}{body}{dots}")
            } else {
                format!("{lead}{}", settings_excerpt(&rest, room, symbols))
            };
        }
    }
    labels
}

/// Keep the actual consent and ID together. Fit optional fields only
/// after reserving them, without changing any scroll or footer indexes.
pub(crate) fn policy_panel_view(
    state: &ClientState,
    columns: usize,
    symbols: &crate::render::Symbols,
) -> Vec<String> {
    // The paged panel takes six outer cells and one inner leading space.
    let width = 72usize.min(columns.saturating_sub(6)).saturating_sub(1);
    policy_rows(state, Some((width, symbols)))
}

/// The full rendering: consent counts in the header, then one row per
/// connector. Absent panel means the honest two-line absence wording.
pub fn policy_panel_render(state: &ClientState) -> Vec<String> {
    policy_rows(state, None)
}

fn policy_rows(state: &ClientState, view: Option<(usize, &crate::render::Symbols)>) -> Vec<String> {
    let mut rows = vec!["POLICY".to_string(), String::new()];
    let Some(panel) = state.policy_panel.as_ref() else {
        rows.push("No policy surface on the wire.".to_string());
        rows.push("The panel appears once the server reports connector consent.".to_string());
        return rows;
    };
    rows.push(format!(
        "{} confirmed \u{00b7} {} probed \u{00b7} {} staged",
        panel.confirmed, panel.probed, panel.staged,
    ));
    rows.push(String::new());
    if panel.rows.is_empty() {
        rows.push("no connectors reported".to_string());
    } else if let Some((width, symbols)) = view {
        use crate::render::{pad, picker_label, visible_len};
        let id_start = visible_len("confirmed  ");
        let ids = policy_ids(&panel.rows, width.saturating_sub(id_start), symbols);
        let short = ids
            .iter()
            .map(|id| visible_len(id))
            .filter(|n| *n <= 16)
            .max()
            .unwrap_or(0);
        for (row, id) in panel.rows.iter().zip(ids) {
            let mut line = format!("{:<9}  {id}", row.consent_state);
            let room = width.saturating_sub(visible_len(&line) + 2);
            let builtin = if row.builtin { " builtin" } else { "" };
            let mut meta = format!("{} tools{builtin}", row.tool_count);
            if visible_len(&meta) > room {
                meta = if row.builtin && room >= 7 {
                    "builtin".into()
                } else {
                    String::new()
                };
            }
            let name_at = (id_start + short).max(visible_len(&line)) + 2;
            let name_width = width.saturating_sub(name_at + visible_len(&meta) + 2);
            if row.name != row.id && name_width >= 8 {
                line = pad(&line, name_at, symbols);
                line.push_str(&picker_label(&row.name, name_width, symbols, false));
            }
            if !meta.is_empty() {
                line = pad(&line, width - visible_len(&meta), symbols);
                line.push_str(&meta);
            }
            rows.push(line);
        }
    } else {
        for row in &panel.rows {
            let builtin = if row.builtin { " builtin" } else { "" };
            rows.push(format!(
                "  {:<16.16}  {:<24.24}  {:<10.10}  {} tools{}",
                row.id, row.name, row.consent_state, row.tool_count, builtin
            ));
        }
    }
    rows.push(String::new());
    rows.push("Esc closes".to_string());
    rows
}

// ---------------------------------------------------------------------------
// Projects overlay: workspace-scoped project rows, newest first. Simple
// scroll surface, no selection.

/// The full rendering: one row per project with the honest total count.
/// Absent panel means the honest two-line absence wording, never zeros.
pub fn projects_panel_render(state: &ClientState) -> Vec<String> {
    let mut rows = vec!["PROJECTS".to_string(), String::new()];
    let Some(panel) = state.projects_panel.as_ref() else {
        rows.push("No projects surface on the wire.".to_string());
        rows.push("The panel appears once the server reports the project list.".to_string());
        return rows;
    };
    if panel.rows.is_empty() {
        rows.push("no projects reported".to_string());
    } else {
        if (panel.total as usize) > panel.rows.len() {
            rows.push(format!(
                "showing {} of {} projects",
                panel.rows.len(),
                panel.total
            ));
        } else {
            rows.push(format!("{} projects", panel.total));
        }
        rows.push(String::new());
        for row in &panel.rows {
            rows.push(format!("  {}  {}", row.id, row.name));
            rows.push(format!("    {}  updated {}", row.root, row.updated_at));
        }
    }
    rows.push(String::new());
    rows.push("Esc closes".to_string());
    rows
}

// ---------------------------------------------------------------------------
// Documents overlay: managed workspace documents plus operation history.
// The mutation wave surface: j/k move an operation selection cursor (never
// the scroll, Up/Down/PgUp/PgDn still scroll), u asks the server for an
// undo preview on the selected operation, and the footer says so.
/// The full rendering: content rows plus, for every operation, the content
/// line index where its row starts. `selected` is the operation index the
/// cursor sits on, the row gains the selection marker in place of the two
/// leading spaces, never shifting the table. Selection indexes follow the
/// panel order (newest last), so the newest operation is the highest index.
pub fn documents_panel_render(
    state: &ClientState,
    selected: Option<usize>,
    symbols: &crate::render::Symbols,
) -> (Vec<String>, Vec<usize>) {
    documents_panel_view(state, selected, symbols, usize::MAX)
}

/// The display and scroll projections have exactly the same row indexes.
/// Only the operation's single descriptive line can change with width.
pub(crate) fn documents_panel_view(
    state: &ClientState,
    selected: Option<usize>,
    symbols: &crate::render::Symbols,
    width: usize,
) -> (Vec<String>, Vec<usize>) {
    let mut rows = vec!["DOCUMENTS & OPERATIONS".to_string(), String::new()];
    let mut operation_lines: Vec<usize> = Vec::new();
    let Some(panel) = state.documents_panel.as_ref() else {
        rows.push("No documents surface on the wire.".to_string());
        rows.push("The panel appears once the server projects the session workspace.".to_string());
        return (rows, operation_lines);
    };
    rows.push(format!("workspace {}", panel.workspace));
    rows.push(String::new());
    rows.push("documents".to_string());
    if panel.files.is_empty() {
        rows.push("  no managed documents yet".to_string());
    } else {
        rows.push("  path                                        bytes   digest".to_string());
        rows.push("  ──────────────────────────────────────────  ──────  ────────────".to_string());
        let filter = state.filter.to_lowercase();
        for file in &panel.files {
            if !filter.is_empty()
                && !format!("{} {}", file.path, file.digest_short)
                    .to_lowercase()
                    .contains(&filter)
            {
                continue;
            }
            rows.push(format!(
                "  {} {:<40}  {:>6}  {}",
                crate::icons::file_icon(&file.path, symbols),
                file.path,
                file.bytes,
                file.digest_short
            ));
        }
    }
    rows.push(String::new());
    if panel.operations.is_empty() {
        rows.push("operations".to_string());
        rows.push("  no operations yet".to_string());
    } else {
        rows.push("operations (newest last)".to_string());
        let mut previous_date = String::new();
        let filter = state.filter.to_lowercase();
        for (index, operation) in panel.operations.iter().enumerate() {
            if !filter.is_empty()
                && !format!(
                    "{} {} {}",
                    operation.path, operation.kind, operation.digest_short
                )
                .to_lowercase()
                .contains(&filter)
            {
                continue;
            }
            let selected_row = selected == Some(index);
            let date: String = operation.at.chars().take(10).collect();
            if date != previous_date {
                rows.push(format!("  ── {date}"));
                previous_date = date;
            }
            operation_lines.push(rows.len());
            rows.push(document_operation_row(
                operation,
                selected_row,
                width,
                symbols,
            ));
            if selected_row {
                // The full operation id rides the selected row, /rewind ID
                // needs it verbatim, and a shortened digest can never serve
                // as the exact identity a signed mutation requires.
                rows.push(format!(
                    "    id {} : /rewind {} plans a recovery review",
                    operation.id, operation.id
                ));
            }
            match operation.diff.as_ref() {
                Some(diff) => {
                    for line in diff {
                        rows.push(format!("    {line}"));
                    }
                    if operation.diff_truncated == Some(true)
                        && !diff
                            .iter()
                            .any(|line| line.contains("truncated at the wire bound"))
                    {
                        rows.push("    ... diff preview truncated at the wire bound".to_string());
                    }
                }
                None => {
                    rows.push(
                        "    (no diff preview, older than the newest preview window)".to_string(),
                    );
                }
            }
        }
    }
    rows.push(String::new());
    let footer = if !panel.operations.is_empty() {
        "j/k select operation · u undo preview · x export document · Up/Down scroll"
    } else if !panel.files.is_empty() {
        if symbols.ascii {
            "^v scroll  Esc close"
        } else {
            "↑↓ scroll  Esc close"
        }
    } else {
        "Esc close"
    };
    rows.push(footer.to_string());
    (rows, operation_lines)
}

/// Keep the action target and the server's recovery state together. The
/// selected ID and its /rewind command remain verbatim on the next line.
fn document_operation_row(
    operation: &crate::protocol::WireDocumentOperation,
    selected: bool,
    width: usize,
    symbols: &crate::render::Symbols,
) -> String {
    use crate::render::{pad, visible_len};
    let marker = if selected { symbols.select_marker } else { ' ' };
    let clock = short_clock(&operation.at);
    let status = &operation.recoverable;
    let undoes = operation
        .undoes
        .as_ref()
        .map(|target| format!(" undoes {}", target.chars().take(8).collect::<String>()))
        .unwrap_or_default();
    let full = format!(
        "{marker} {clock:<5} {:<7} {:<24} {status:<13} {}{}",
        operation.kind, operation.path, operation.digest_short, undoes
    );
    if width == usize::MAX || visible_len(&full) <= width {
        return full;
    }

    // Reserve the filename (or a useful suffix) before fitting complete
    // metadata fields. Two cells for the cursor and one before the status.
    let mut room = width.saturating_sub(3 + visible_len(status));
    let path = operation.path.as_str();
    let name = path.rsplit('/').next().unwrap_or(path);
    let minimum = (visible_len(name) + if path == name { 0 } else { 2 }).min(16);
    let mut take = |fact: String, reserve: usize| {
        let cells = visible_len(&fact);
        if reserve + cells > room {
            return String::new();
        }
        room -= cells;
        fact
    };
    // Two changes to the same file can be a write and a delete. Preserve
    // the verb before optional metadata, even on an abbreviated path.
    let kind = take(format!("{} ", operation.kind), minimum.min(8));
    let time = take(format!("{clock} "), minimum);
    let digest = take(format!(" {}", operation.digest_short), minimum);
    let link = take(undoes, minimum);
    let label = if symbols.ascii && path != name && room == visible_len(name) + 1 {
        // Only a single cell remains for the omitted parent directory.
        format!("<{name}")
    } else {
        settings_model_id(path, room, symbols)
    };
    let path = pad(&label, room, symbols);
    format!("{marker} {time}{kind}{path} {status}{digest}{link}")
}

/// Content rows without selection tracking, the plain surface.
pub fn documents_panel_lines(state: &ClientState) -> Vec<String> {
    documents_panel_render(state, None, &crate::render::symbols_from_env()).0
}

// ---------------------------------------------------------------------------
// Settings overlay: harness run limits and selections, read-only. Every row
// is the server's own view projection, value, compiled default, bounds and
// honest changed-marking; the client never recomputes or re-derives.
// ---------------------------------------------------------------------------
// Fuzzy matching, ported 1:1 from the TypeScript palette.ts scorer: exact
// match outranks prefix, prefix outranks substring, substring outranks the
// gapped subsequence, and the 1000-wide tier gaps dwarf every length or
// position penalty, so the ordering can never invert across tiers.
/// Lowercase and strip the leading slash, exactly the TypeScript matchText.
pub fn match_text(value: &str) -> String {
    let lower = value.to_lowercase();
    lower.strip_prefix('/').unwrap_or(&lower).to_string()
}

/// Score one candidate string against the normalised query. The length
/// penalty uses the item id length for every candidate, so an alias match
/// scores as if the id itself matched.
fn score_candidate(candidate: &str, id_length: usize, query: &str, id_bonus: i64) -> Option<i64> {
    if candidate == query {
        return Some(5000 + id_bonus - id_length as i64);
    }
    if candidate.starts_with(query) {
        return Some(4000 + id_bonus - id_length as i64);
    }
    if let Some(at) = candidate.find(query) {
        return Some(2000 + id_bonus - at as i64 - id_length as i64);
    }
    // Gapped subsequence: every query character in order. The penalty grows
    // with the span of skipped characters plus the start offset, so a tight
    // early match outranks a scattered late one within the tier.
    let mut cursor = 0usize;
    let mut first: Option<usize> = None;
    let mut last = 0usize;
    for point in query.chars() {
        let found = candidate[cursor..].find(point).map(|at| at + cursor);
        let Some(found) = found else {
            return None;
        };
        if first.is_none() {
            first = Some(found);
        }
        last = found;
        cursor = found + point.len_utf8();
    }
    let first = first?;
    let gaps = last - first + 1 - query.chars().count();
    Some(1000 + id_bonus - gaps as i64 * 10 - first as i64 - id_length as i64)
}

/// The TypeScript fuzzyTextScore exactly: the best candidate score wins,
/// an empty query matches everything with a flat score.
pub fn fuzzy_text_score(query: &str, candidates: &[&str]) -> Option<i64> {
    let normalised = match_text(query.trim());
    if normalised.is_empty() {
        return Some(0);
    }
    let mut best: Option<i64> = None;
    for value in candidates {
        let candidate = match_text(value);
        if let Some(score) = score_candidate(&candidate, candidate.chars().count(), &normalised, 0)
        {
            if best.is_none_or(|current| score > current) {
                best = Some(score);
            }
        }
    }
    best
}

/// One selectable settings row: numeric limits first, then selections ,
/// the unified order the selection cursor walks. `value` is formatted for
/// the edit prompt pre-fill: numeric rows bare, text rows raw.
#[derive(Clone, Debug)]
pub struct SettingsRowInfo {
    pub key: String,
    pub label: String,
    pub numeric: bool,
    pub value: String,
    pub adjustable: bool,
}

/// The settings rows exactly as the panel orders them. Selection indexes
/// follow this vector, so index arithmetic stays honest across sections.
pub fn settings_row_infos(state: &ClientState) -> Vec<SettingsRowInfo> {
    let Some(panel) = state.settings_panel.as_ref() else {
        return Vec::new();
    };
    let mut rows: Vec<SettingsRowInfo> = panel
        .numeric
        .iter()
        .map(|row| SettingsRowInfo {
            key: row.key.clone(),
            label: row.label.clone(),
            numeric: true,
            value: format_number(row.value),
            adjustable: row.min < row.max,
        })
        .collect();
    rows.extend(panel.text.iter().map(|row| SettingsRowInfo {
        key: row.key.clone(),
        label: row.label.clone(),
        numeric: false,
        value: row.value.clone(),
        adjustable: false,
    }));
    rows
}

/// Harness preset level names, in the workbench registry order. Only the
/// names live here: the values are the server's registry, applied through
/// `settings.patch` with the single `preset` key, so the client offers and
/// validates the level but can never disagree about what it contains.
pub const HARNESS_PRESET_LEVELS: &[&str] = &["low", "medium", "high", "xhigh", "max", "absolute"];

/// The preset level the wire panel currently names, or "unknown" when the
/// server sent no panel or an older server omitted the additive field. The
/// server derives the name from its own registry, so the client never
/// mirrors the preset values and cannot disagree with what was applied.
pub fn current_preset_name(state: &ClientState) -> String {
    state
        .settings_panel
        .as_ref()
        .and_then(|panel| panel.preset.clone())
        .unwrap_or_else(|| "unknown".to_string())
}

/// The unified indexes of settings rows matching the filter query, exactly
/// the TypeScript `visibleSettingsControls` filter: every candidate is the
/// fuzzy scorer's input over the section, label, key and description, and
/// an empty or whitespace query matches everything. Selection indexes in
/// the filtered index space follow this vector's order.
#[cfg(test)]
pub fn settings_visible_indexes(state: &ClientState, query: &str) -> Vec<usize> {
    let Some(panel) = state.settings_panel.as_ref() else {
        return Vec::new();
    };
    let mut visible = Vec::new();
    for (index, row) in panel.numeric.iter().enumerate() {
        if fuzzy_text_score(
            query,
            &["run limits", &row.label, &row.key, &row.description],
        )
        .is_some()
        {
            visible.push(index);
        }
    }
    for (index, row) in panel.text.iter().enumerate() {
        if fuzzy_text_score(
            query,
            &["selections", &row.label, &row.key, &row.description],
        )
        .is_some()
        {
            visible.push(panel.numeric.len() + index);
        }
    }
    visible
}

/// The filtered row infos in the selection's index space, exactly the
/// TypeScript ordering where every navigation index addresses the filtered
/// controls vector, never the unfiltered backing list.
#[cfg(test)]
pub fn settings_row_infos_filtered(state: &ClientState, query: &str) -> Vec<SettingsRowInfo> {
    let all = settings_row_infos(state);
    settings_visible_indexes(state, query)
        .iter()
        .filter_map(|index| all.get(*index).cloned())
        .collect()
}

/// Keep whole words where possible; a long identifier may not have spaces.
pub(crate) fn settings_excerpt(
    text: &str,
    width: usize,
    symbols: &crate::render::Symbols,
) -> String {
    use crate::render::{fit, visible_len};
    if visible_len(text) <= width {
        return fit(text, width, symbols);
    }
    let dots = if symbols.ascii { ".." } else { "…" };
    let room = width.saturating_sub(visible_len(dots));
    let head = fit(text, room, symbols);
    let whole = if text
        .get(head.len()..)
        .is_some_and(|tail| tail.starts_with(' '))
    {
        &head
    } else {
        head.rsplit_once(' ')
            .map_or(head.as_str(), |(words, _)| words)
    };
    format!("{}{}", whole.trim_end(), fit(dots, width, symbols))
}

/// Keep the provider and model name when the middle of a scoped id is elided.
fn settings_model_id(value: &str, width: usize, symbols: &crate::render::Symbols) -> String {
    use crate::render::{tail_fit, visible_len};
    if visible_len(value) > width {
        if let (Some((first, _)), Some((_, last))) = (value.split_once('/'), value.rsplit_once('/'))
        {
            let dots = if symbols.ascii { ".." } else { "…" };
            for short in [format!("{first}/{dots}/{last}"), format!("{dots}/{last}")] {
                if visible_len(&short) <= width {
                    return short;
                }
            }
        }
    }
    tail_fit(value, width, symbols)
}

/// Preserve project-specific conditions when the whole wire explanation
/// will not fit alongside the numeric facts. A different wire explanation
/// is a different contract; never attach a cached hint to it by key alone.
#[cfg(test)]
fn settings_help_excerpt(
    row: &crate::protocol::WireSettingsNumericRow,
    width: usize,
    symbols: &crate::render::Symbols,
) -> String {
    use crate::render::visible_len;
    let description = row.description.trim();
    if visible_len(description) <= width {
        return settings_excerpt(description, width, symbols);
    }
    let hints: &[&str] = match (row.key.as_str(), description) {
        ("contextEntryLimit", "0 skips ranked entries, not skills. Signed history stays.") => &[
            "0: no ranked; skills/signed history stay.",
            "0: keep skills and signed history.",
        ],
        ("contextCharsPerEntry", "How much of a retrieved entry's text a prompt shows. The stored entry is never shortened.") => &[
            "Only prompt text is cut; stored text is unchanged.",
            "Stored entry stays unchanged.",
        ],
        ("refinementEnabled", "Off stops new reviews. Prompts can still use stored entries.") => &[
            "Off: no new reviews; stored entries usable.",
            "Off: no new review; stored entries OK.",
        ],
        ("refinementCooldownMs", "How long a review attempt blocks the next one. Zero means no wait at all.") => &[
            "Wait before next review. Zero means no wait at all.",
            "Before next review; 0 = no wait.",
            "0 means no wait.",
        ],
        ("refinementLensCount", "One call per lens. A proposal needs every lens to approve.") => &[
            "One call per lens; all must approve.",
        ],
        ("autoCompactMessages", "Messages at which a run compacts the conversation before its next turn. Zero disables it, so a conversation grows until the operator compacts it or the context limit stops the run.") => &[
            "Compacts before next turn; 0 disables it.",
            "0 disables auto-compaction.",
        ],
        _ => &[],
    };
    let copy = hints
        .iter()
        .copied()
        .find(|hint| visible_len(hint) <= width)
        .unwrap_or(description);
    settings_excerpt(copy, width, symbols)
}

/// Build one primary settings row from independent semantic spans; no
/// renderer needs to infer a value or a badge from display text.
#[cfg(test)]
fn settings_primary_row(
    marker: char,
    glyph: Option<&str>,
    (label, pad_cells): (&str, usize),
    tail: &[(&str, ratatui::style::Style)],
    theme: crate::theme::UiTheme,
) -> crate::render::FrameRow {
    use crate::render::styled_segments;
    use crate::theme::Tone;
    use ratatui::style::{Modifier, Style};

    let marker_style = if marker == ' ' {
        Style::default()
    } else {
        theme.styled(Tone::Accent, Modifier::BOLD)
    };
    let label_style = if marker == ' ' {
        theme.style(Tone::Fg)
    } else {
        marker_style
    };
    let marker = marker.to_string();
    let padding = " ".repeat(pad_cells);
    let mut parts = vec![(marker.as_str(), marker_style), (" ", Style::default())];
    if let Some(glyph) = glyph {
        parts.extend([(glyph, theme.style(Tone::Muted)), (" ", Style::default())]);
    }
    parts.extend([(label, label_style), (padding.as_str(), Style::default())]);
    parts.extend_from_slice(tail);
    styled_segments(&parts)
}

/// Display the configured value with the unit the retry delay uses. The
/// editor, defaults and bounds keep the raw integer.
#[cfg(test)]
fn settings_display_value(key: &str, value: f64) -> String {
    let text = format_number(value);
    if key == "retryBaseDelayMs" {
        format!("{text}ms")
    } else {
        text
    }
}

#[cfg(test)]
fn settings_type_glyph(key: &str, symbols: &crate::render::Symbols) -> &'static str {
    let (unicode, ascii) = match key {
        "maxRunTimeoutMs"
        | "hookTimeoutMs"
        | "retryBaseDelayMs"
        | "retryMaxDelayMs"
        | "refinementCooldownMs"
        | "providerRequestTimeoutMs"
        | "toolRequestTimeoutMs" => ("◷", "t"),
        "refinementEnabled" | "webToolsEnabled" | "sessionSearchEnabled" => ("◐", "="),
        "refinementModel" => ("◆", "M"),
        _ => ("#", "#"),
    };
    if symbols.ascii || crate::render::visible_len(unicode) != 1 {
        ascii
    } else {
        unicode
    }
}

/// The first and last rows stay pinned. Each filtered setting occupies
/// exactly two body lines for both presets, so hit testing never depends on
/// label length or the selected value.
#[cfg(test)]
pub(crate) fn settings_panel_projection(
    state: &ClientState,
    selected: Option<usize>,
    query: &str,
    (columns, rows_count): (usize, usize),
    symbols: &crate::render::Symbols,
    theme: crate::theme::UiTheme,
) -> (Vec<crate::render::FrameRow>, Vec<usize>) {
    use crate::render::{pad, settings_body_rows, settings_width, tail_fit, visible_len, FrameRow};
    use crate::theme::Tone;
    use ratatui::style::{Modifier, Style};

    // Label (up to 36 today) plus marker and type (4), gaps (4),
    // state (8) and right-aligned value (10). Keep the same grid at
    // all widths that fit, even when a short label could fit sooner.
    const MIN_GRID_WIDTH: usize = 62;
    const GRID_OVERHEAD: usize = 26;
    const VALUE_WIDTH: usize = 10;
    const DETAIL_INSET: &str = "    ";

    let width = settings_width(columns).saturating_sub(2);
    let label_slot = width.saturating_sub(GRID_OVERHEAD);
    let single_body_row = settings_body_rows(rows_count) == 1;
    let visible = settings_visible_indexes(state, query);
    let position = if visible.is_empty() {
        String::new()
    } else {
        format!(
            "{}/{}",
            selected.unwrap_or(0).min(visible.len() - 1) + 1,
            visible.len()
        )
    };
    let room = width.saturating_sub(visible_len(&position) + 1);
    let filter = if query.is_empty() {
        let preset = current_preset_name(state);
        let full = format!("type filter    /    preset  {preset}");
        if visible_len(&full) <= room {
            full
        } else {
            "type filter".to_string()
        }
    } else {
        format!(
            "filter: {}",
            tail_fit(query, room.saturating_sub(8), symbols)
        )
    };
    let mut rows = vec![FrameRow::plain(format!(
        "{} {position}",
        pad(&filter, room, symbols)
    ))];
    let mut row_lines = Vec::new();
    let escape = settings_escape(query);
    let Some(panel) = state
        .settings_panel
        .as_ref()
        .filter(|_| !visible.is_empty())
    else {
        let message = match state.settings_panel.as_ref() {
            None => "No settings surface on the wire.",
            Some(p) if p.numeric.is_empty() && p.text.is_empty() => "No harness settings reported.",
            _ => "No settings match this filter.",
        };
        rows.extend(
            crate::render::wrap_words(message, width, symbols)
                .into_iter()
                .map(FrameRow::plain),
        );
        rows.push(FrameRow::plain(escape.to_string()));
        return (rows, row_lines);
    };

    let numeric_len = panel.numeric.len();
    let mut section = "";
    let indent = "   ";
    let detail_width = width.saturating_sub(visible_len(indent));
    let style_plain = Style::default();
    let style_value = theme.styled(Tone::Fg, Modifier::BOLD);
    let style_changed = theme.style(Tone::Info);
    let grid_badge = |changed| match (changed, symbols.ascii) {
        (false, _) => ("        ", style_plain),
        (true, true) => ("*changed", style_changed),
        (true, false) => ("·changed", style_changed),
    };
    let compact_badge = |changed| match (changed, symbols.ascii) {
        (false, _) => "",
        (true, true) => "  changed",
        (true, false) => " ·changed",
    };

    for (index, &unified) in visible.iter().enumerate() {
        let group = if unified < numeric_len {
            "run limits"
        } else {
            "selections"
        };
        if section != group {
            section = group;
            rows.push(FrameRow::plain(section.to_string()));
        }
        let marker = if selected == Some(index) {
            symbols.select_marker
        } else {
            ' '
        };
        row_lines.push(rows.len());
        if let Some(row) = panel.numeric.get(unified) {
            let value = settings_display_value(&row.key, row.value);
            let default = format_number(row.default);
            let bounds = format!("{}-{}", format_number(row.min), format_number(row.max));
            let label = row.label.trim();
            let facts = format!("default {default}  range {bounds}");
            let grid = width >= MIN_GRID_WIDTH
                && visible_len(label) <= label_slot
                && visible_len(&value) <= VALUE_WIDTH
                && visible_len(&facts) + DETAIL_INSET.len() <= width;
            if grid {
                let badge = grid_badge(row.changed);
                let value_gap = " ".repeat(2 + VALUE_WIDTH - visible_len(&value));
                let label = crate::render::fit(label, label_slot, symbols);
                let mut label_pad = label_slot.saturating_sub(visible_len(&label));
                // Use only spare label cells. The real value, units, badge,
                // bounds and mouse row remain in their original positions.
                let mut meter = String::new();
                if label_pad >= 14 && row.max > row.min && row.value.is_finite() {
                    let ratio = ((row.value - row.min) / (row.max - row.min)).clamp(0., 1.);
                    let filled = (ratio * 10.).round() as usize;
                    let (on, off) = if symbols.ascii {
                        ("#", "-")
                    } else {
                        ("━", "┄")
                    };
                    meter = format!("{}{}  ", on.repeat(filled), off.repeat(10 - filled));
                    label_pad -= 12;
                }
                rows.push(settings_primary_row(
                    marker,
                    Some(settings_type_glyph(&row.key, symbols)),
                    (&label, label_pad),
                    &[
                        (
                            &meter,
                            theme.style(if selected == Some(index) {
                                Tone::Accent
                            } else {
                                Tone::Info
                            }),
                        ),
                        ("  ", style_plain),
                        badge,
                        (&value_gap, style_plain),
                        (&value, style_value),
                    ],
                    theme,
                ));
                let mut detail = format!("{DETAIL_INSET}{facts}");
                let room = width.saturating_sub(visible_len(&detail) + 2);
                if room >= 8 && !row.description.trim().is_empty() {
                    let prose = settings_help_excerpt(row, room, symbols);
                    detail.push_str("  ");
                    detail.push_str(&prose);
                    let consumer = format!("  [{}]", row.consumer.trim());
                    if !row.consumer.trim().is_empty()
                        && visible_len(&detail) + visible_len(&consumer) <= width
                    {
                        let space = width - visible_len(&detail);
                        detail.push_str(&crate::render::fit(&consumer, space, symbols));
                    }
                }
                rows.push(FrameRow::plain(detail));
            } else {
                // Compact and unusual wire rows preserve the current value
                // and whole numeric bounds before optional prose.
                let value = if visible_len(&value) <= width.saturating_sub(3) {
                    value.as_str()
                } else {
                    "value too wide"
                };
                let room = width.saturating_sub(3 + visible_len(value));
                let label = settings_excerpt(label, room, symbols);
                let label_pad = room.saturating_sub(visible_len(&label));
                rows.push(settings_primary_row(
                    marker,
                    None,
                    (&label, label_pad),
                    &[(" ", style_plain), (value, style_value)],
                    theme,
                ));
                let flag = compact_badge(row.changed);
                let facts = format!("default {default}  {bounds}{flag}");
                let short = format!("def {default}  {bounds}{flag}");
                let bounds_and_flag = format!("{bounds}{flag}");
                let detail = [&facts, &short, &bounds_and_flag, &bounds]
                    .into_iter()
                    .find(|candidate| visible_len(candidate) <= detail_width)
                    .map_or("range too wide", String::as_str);
                rows.push(FrameRow::plain(format!("{indent}{detail}")));
            }
        } else {
            let row = &panel.text[unified - numeric_len];
            let label = row.label.as_str();
            let grid = width >= MIN_GRID_WIDTH && visible_len(label) <= label_slot;
            if grid {
                let label = crate::render::fit(label, label_slot, symbols);
                let label_pad = label_slot.saturating_sub(visible_len(&label));
                rows.push(settings_primary_row(
                    marker,
                    Some(settings_type_glyph(&row.key, symbols)),
                    (&label, label_pad),
                    &[("  ", style_plain), grid_badge(row.changed)],
                    theme,
                ));
            } else {
                let mut flag = compact_badge(row.changed);
                let label_width = if single_body_row {
                    // One-row text keeps the old W−1 exception to use the
                    // spare right inset for identity plus the compact badge.
                    let room = width.saturating_sub(1);
                    if row.changed && visible_len(label) + visible_len(flag) > room {
                        flag = " custom";
                    }
                    room
                } else {
                    detail_width
                };
                let label = settings_excerpt(
                    label,
                    label_width.saturating_sub(visible_len(flag)),
                    symbols,
                );
                rows.push(settings_primary_row(
                    marker,
                    None,
                    (&label, 0),
                    &[(flag, style_changed)],
                    theme,
                ));
            }
            let indent = if grid { DETAIL_INSET } else { indent };
            let detail_width = width.saturating_sub(visible_len(indent));
            let value = if row.value.is_empty() && single_body_row {
                "(unset)".to_string()
            } else if row.value.is_empty() {
                settings_excerpt(
                    "(unset, the conversation's own model)",
                    detail_width,
                    symbols,
                )
            } else {
                settings_model_id(&row.value, detail_width, symbols)
            };
            rows.push(FrameRow::plain(format!("{indent}{value}")));
        }
    }

    // The viewport, not the projection, knows if the selected limit is on screen.
    rows.push(FrameRow::plain(settings_footer(
        (columns, rows_count),
        query,
        false,
        symbols,
    )));
    (rows, row_lines)
}

/// The plain projection uses the same fixed row indexes as the live view.
#[cfg(test)]
pub fn settings_panel_view(
    state: &ClientState,
    selected: Option<usize>,
    query: &str,
    size: (usize, usize),
    symbols: &crate::render::Symbols,
) -> (Vec<String>, Vec<usize>) {
    let theme = crate::theme::UiTheme::new(crate::theme::ColorTheme::Default, false);
    let (rows, starts) = settings_panel_projection(state, selected, query, size, symbols, theme);
    (rows.into_iter().map(|row| row.text).collect(), starts)
}

#[cfg(test)]
fn settings_escape(query: &str) -> &'static str {
    if query.is_empty() {
        "Esc close"
    } else {
        "Esc clear"
    }
}

#[cfg(test)]
pub(crate) fn settings_footer(
    (columns, rows): (usize, usize),
    query: &str,
    adjustable: bool,
    symbols: &crate::render::Symbols,
) -> String {
    use crate::render::{icon, settings_width, visible_len};
    let width = settings_width(columns).saturating_sub(2);
    let escape = settings_escape(query);
    let wide = if adjustable {
        "Left/Right adjust  "
    } else {
        ""
    };
    let compact = (adjustable && rows > 8).then(|| {
        let keys = icon(symbols, "↑↓ ←→ set", "U/D L/R set");
        format!("{keys} Enter edit {escape}")
    });
    std::iter::once(format!("Up/Down select  {wide}Enter edit  {escape}"))
        .chain(compact)
        .chain([
            format!("Up/Down  Enter edit  {escape}"),
            format!("Enter edit  {escape}"),
        ])
        .find(|line| visible_len(line) <= width)
        .unwrap_or_else(|| escape.to_string())
}

/// The plain projection uses the same fixed row indexes as the live view.
#[cfg(test)]
pub fn settings_panel_render(
    state: &ClientState,
    selected: Option<usize>,
    query: &str,
) -> (Vec<String>, Vec<usize>) {
    settings_panel_view(
        state,
        selected,
        query,
        (80, 24),
        &crate::render::UNICODE_SYMBOLS,
    )
}

/// Content rows without selection tracking, the plain surface.
#[cfg(test)]
pub fn settings_panel_lines(state: &ClientState, query: &str) -> Vec<String> {
    settings_panel_render(state, None, query).0
}

fn format_number(value: f64) -> String {
    if value.fract() == 0.0 {
        format!("{}", value as i64)
    } else {
        format!("{value}")
    }
}

// ---------------------------------------------------------------------------
// r41 /todos: the checklist panel. Two sources exactly like TS
// (workspace.ts chatEventSummaries + todo.ts todoItemsFromEventPayload):
// structured todo.updated tool events win within their own run, markdown
// checklists in assistant messages are the fallback, and every user event
// resets the list wholesale. A malformed structured payload is ignored
// whole rather than half-read, exactly the TS fail-closed contract.
// ---------------------------------------------------------------------------

/// One checklist item, mirroring TS TodoItem.
#[derive(Clone, Debug, PartialEq)]
pub struct TodoItem {
    pub done: bool,
    pub text: String,
    /// Structured rows carry the producer's state word; markdown rows do
    /// not, so the panel renders only what the source recorded.
    pub status: Option<String>,
}

const TODO_MAX_ITEMS: usize = 50;
const TODO_MAX_TEXT: usize = 200;

/// The rows a todo.updated payload carries, or None when the payload is
/// not one this renderer understands. Fail closed exactly like TS: one
/// malformed row rejects the whole event, the markdown fallback is the
/// honest answer to a contract break.
pub fn todo_items_from_payload(payload: &serde_json::Value) -> Option<Vec<TodoItem>> {
    let object = payload.as_object()?;
    let items = object.get("items")?.as_array()?;
    if items.is_empty() || items.len() > TODO_MAX_ITEMS {
        return None;
    }
    let mut out = Vec::new();
    for item in items {
        let row = item.as_object()?;
        // Only text and status keys are part of the contract; any other
        // key means the payload is a different shape.
        if row.keys().any(|key| key != "text" && key != "status") {
            return None;
        }
        let text = row.get("text")?.as_str()?;
        let status = row.get("status")?.as_str()?;
        if !matches!(status, "pending" | "in_progress" | "completed") {
            return None;
        }
        // Control characters are rejected exactly like TS: they move the
        // cursor and rewrite rows the operator is reading.
        if text
            .chars()
            .any(|ch| (ch as u32) < 0x20 || (0x7f..=0x9f).contains(&(ch as u32)))
        {
            return None;
        }
        let clean = text.trim();
        if clean.is_empty() || clean.chars().count() > TODO_MAX_TEXT {
            return None;
        }
        out.push(TodoItem {
            done: status == "completed",
            text: clean.to_string(),
            status: Some(status.to_string()),
        });
    }
    Some(out)
}

/// The markdown checklist out of one assistant message, mirroring TS
/// extractTodos per-event semantics: items outside fenced code blocks,
/// fence openers are runs of three or more backticks or tildes, a closer
/// matches the fence character, reaches its length and carries no info
/// string. Item text is trimmed and capped at 200 chars.
fn extract_markdown_checklist(text: &str) -> Vec<TodoItem> {
    let mut out = Vec::new();
    let mut fence: Option<(char, usize)> = None;
    for line in text.split('\n') {
        // Fence marker: up to three leading spaces, then a run of three
        // or more identical fence characters, then the info string.
        let trimmed_start = {
            let spaces = line.chars().take_while(|ch| *ch == ' ').count();
            if spaces > 3 {
                None
            } else {
                Some(&line[spaces..])
            }
        };
        if let Some(rest) = trimmed_start {
            let first = rest.chars().next();
            if matches!(first, Some('`') | Some('~')) {
                let ch = first.unwrap();
                let run = rest.chars().take_while(|c| *c == ch).count();
                if run >= 3 {
                    let info = rest[rest
                        .char_indices()
                        .nth(run)
                        .map(|(i, _)| i)
                        .unwrap_or(rest.len())..]
                        .trim();
                    match fence {
                        None => {
                            fence = Some((ch, run));
                            continue;
                        }
                        Some((fence_ch, fence_len))
                            if ch == fence_ch && run >= fence_len && info.is_empty() =>
                        {
                            fence = None;
                            continue;
                        }
                        _ => {}
                    }
                }
            }
        }
        if fence.is_some() {
            continue;
        }
        if let Some(item) = parse_checklist_line(line) {
            out.push(item);
        }
    }
    out
}

/// `- [ ] text` / `- [x] text` (also `*` and `+` bullets exactly like the
/// TS regex), or None. Text trimmed, capped at 200 chars.
fn parse_checklist_line(line: &str) -> Option<TodoItem> {
    let trimmed = line.trim_start();
    let rest = trimmed
        .strip_prefix('-')
        .or_else(|| trimmed.strip_prefix('*'))
        .or_else(|| trimmed.strip_prefix('+'))?;
    let rest = rest.trim_start_matches(|ch| ch == ' ');
    let rest = rest.strip_prefix('[')?;
    let mark = rest.chars().next()?;
    if !matches!(mark, ' ' | 'x' | 'X') {
        return None;
    }
    let rest = rest[mark.len_utf8()..].strip_prefix(']')?;
    // TS requires whitespace after the bracket.
    if !rest.starts_with(|ch: char| ch.is_whitespace()) {
        return None;
    }
    let text: String = rest.trim().chars().take(TODO_MAX_TEXT).collect();
    if text.is_empty() {
        return None;
    }
    Some(TodoItem {
        done: mark != ' ',
        text,
        status: None,
    })
}

/// The checklist for the retained transcript window, mirroring the TS
/// ownership rule exactly (workspace.ts chatEventSummaries): user events
/// reset wholesale, structured todo.updated rows own their own run,
/// markdown checklists replace wholesale when no structured row owns the
/// run. `(items, structured)` - structured says the source was the
/// model's own record rather than markdown.
pub fn transcript_todos(state: &ClientState) -> (Vec<TodoItem>, bool) {
    let mut todos: Vec<TodoItem> = Vec::new();
    let mut structured = false;
    let mut structured_run: Option<String> = None;
    for event in &state.transcript {
        if event.kind == "user" {
            todos.clear();
            structured = false;
            structured_run = None;
        }
        if event.kind == "tool" && event.wire_type == "todo.updated" {
            if let Some(items) = event.payload.as_ref().and_then(todo_items_from_payload) {
                todos = items;
                structured = true;
                structured_run = event.run_id.clone();
            }
        }
        if event.kind == "assistant"
            && (event.wire_type.is_empty() || event.wire_type == "message.completed")
        {
            let structured_owns = structured
                && (structured_run.is_none()
                    || event.run_id.is_none()
                    || structured_run == event.run_id);
            if structured_owns {
                continue;
            }
            let checklist = extract_markdown_checklist(&event.text);
            if !checklist.is_empty() {
                structured = false;
                structured_run = None;
                todos = checklist;
            }
        }
    }
    (todos, structured)
}

/// Content rows for the /todos panel. The retained-window honesty line
/// names the boundary exactly like the search surface does: extraction
/// runs over the retained window only.
pub fn todos_panel_lines(state: &ClientState, ascii: bool) -> Vec<String> {
    let (todos, structured) = transcript_todos(state);
    let mut rows = vec!["TODOS".to_string(), String::new()];
    if todos.is_empty() {
        rows.push("No checklist in the retained transcript.".to_string());
        rows.push(
            "The panel reads todo.updated events and markdown checklists the agent wrote."
                .to_string(),
        );
    } else {
        let open = todos.iter().filter(|item| !item.done).count();
        let done = todos.len() - open;
        let source = if structured { "structured" } else { "markdown" };
        rows.push(format!("{open} open, {done} done · {source} source",));
        rows.push(String::new());
        for item in &todos {
            // TS railItemRow shapes exactly: done rows carry the check
            // glyph again so the state survives without colour, a row the
            // model marked in progress carries the half-state, everything
            // else is the open box. Unicode and ascii presets both degrade
            // to the bracket words, the brackets ARE the ascii form.
            let line = if item.done {
                if ascii {
                    format!("[x] done {}", item.text)
                } else {
                    format!("[x] \u{2713} {}", item.text)
                }
            } else if item.status.as_deref() == Some("in_progress") {
                format!("[~] {}", item.text)
            } else {
                format!("[ ] {}", item.text)
            };
            rows.push(line);
        }
    }
    rows.push(String::new());
    if state.has_more {
        rows.push(
            "Extraction covers the retained transcript window only; older rows are paged out."
                .to_string(),
        );
    } else {
        rows.push(
            "Read-only: the checklist is what the agent recorded, not operator state.".to_string(),
        );
    }
    rows
}

// ---------------------------------------------------------------------------
// r45 surface 4: the sessions browser, mirroring the TS browser semantics in
// workspace.ts (sessionSection :972, sessionRowGlyph :1007,
// buildSessionBrowser :1206, sessionRowLine :1132, the hint bar :1318 and
// the chrome :11246-11260) verified against the committed TS 2026-12-02.
//
// Wire-scope notes, honest rather than fabricated:
// - The wire TuiSessionSummary carries no createdAt/updatedAt. TS sorts the
//   flat list pinned-first then most-recently-updated; the rust client sorts
//   pinned-first and then preserves the wire order verbatim, because the
//   only recency truth is server-side. The elapsed fact and the created
//   timestamp the TS inspector prints derive from those same absent fields:
//   elapsed never renders, created reads unknown, exactly the words TS
//   prints for an unparseable timestamp.
// - parentId DOES ride the wire (protocol.rs WireSession.parent_id), so the
//   children section and the attention-outranks-parent rule mirror exactly.
// ---------------------------------------------------------------------------

/// The four sections in the operator's question order, exactly the TS
/// SESSION_SECTION_ORDER: active, attention, children, archived.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionSection {
    Active,
    Attention,
    Children,
    Archived,
}

pub const SESSION_SECTION_ORDER: [SessionSection; 4] = [
    SessionSection::Active,
    SessionSection::Attention,
    SessionSection::Children,
    SessionSection::Archived,
];

impl SessionSection {
    pub fn word(self) -> &'static str {
        match self {
            SessionSection::Active => "active",
            SessionSection::Attention => "attention",
            SessionSection::Children => "children",
            SessionSection::Archived => "archived",
        }
    }
}

/// A parent link counts exactly like the TS truthiness check: present and
/// non-empty. An empty-string parentId is falsy in TS and here.
fn parent_present(parent_id: Option<&str>) -> bool {
    matches!(parent_id, Some(id) if !id.is_empty())
}

/// The attention substring set verbatim from TS sessionSection: every test
/// is a lowercase substring match, so `paus` catches paused/pause and the
/// hyphenated compounds match with the hyphen.
const ATTENTION_KEYS: [&str; 9] = [
    "fail",
    "error",
    "queue",
    "pending",
    "paus",
    "block",
    "await",
    "rate-limited",
    "setup-required",
];

/// The bucket one conversation files under, TS sessionSection exactly:
/// archived outranks everything, failure and blocked states outrank the
/// parent link, a running child stays in the working set.
pub fn session_section(status: &str, archived: bool, parent_id: Option<&str>) -> SessionSection {
    if archived {
        return SessionSection::Archived;
    }
    let key = status.to_lowercase();
    if ATTENTION_KEYS.iter().any(|needle| key.contains(needle)) {
        return SessionSection::Attention;
    }
    if key.contains("run") || key.contains("active") {
        return SessionSection::Active;
    }
    if parent_present(parent_id) {
        return SessionSection::Children;
    }
    SessionSection::Active
}

/// The single-cell row glyph, TS sessionRowGlyph exactly. The children
/// section marks every row with the spawned-child triangle; the remaining
/// sections read the status: running/active is the filled dot, failure is
/// the multiplication sign (U+00D7 deliberately, the heavier ballot glyph
/// counts two cells under the TS width table), blocked is the half dot and
/// everything else is the open circle. One cell in every preset, exactly
/// like TS: the glyph never degrades to ASCII.
pub fn session_row_glyph(status: &str, section: SessionSection) -> char {
    if section == SessionSection::Children {
        return '\u{25b8}'; // ▸
    }
    let key = status.to_lowercase();
    if key.contains("run") || key.contains("active") {
        return '\u{25cf}'; // ●
    }
    if key.contains("fail") || key.contains("error") {
        return '\u{00d7}'; // ×
    }
    if ATTENTION_KEYS[2..]
        .iter()
        .any(|needle| key.contains(needle))
    {
        return '\u{25d0}'; // ◐
    }
    '\u{25cb}' // ○
}

/// The model id without its provider prefix, capped at 18 characters
/// exactly like TS sessionModelLabel.
pub fn session_model_label(model: &str) -> String {
    let clean: String = model.trim().chars().filter(|ch| !ch.is_control()).collect();
    if clean.is_empty() {
        return String::new();
    }
    let short = match clean.rfind('/') {
        Some(at) => &clean[at + 1..],
        None => clean.as_str(),
    };
    short.chars().take(18).collect()
}

/// The token count compacted for a row exactly like TS sessionTokenLabel:
/// raw below a thousand, one decimal (trailing .0 stripped) below ten
/// thousand, rounded thousands below a million, one-decimal millions
/// above. The wire always carries a count so zero prints as 0; absent and
/// zero are never conflated because absence is impossible on this wire.
pub fn session_token_label(tokens: u64) -> String {
    if tokens < 1000 {
        return format!("{tokens}");
    }
    if tokens < 1_000_000 {
        let thousands = tokens as f64 / 1000.0;
        if thousands < 10.0 {
            let fixed = format!("{:.1}", thousands);
            return format!("{}k", fixed.strip_suffix(".0").unwrap_or(&fixed));
        }
        return format!("{}k", thousands.round() as u64);
    }
    let millions = tokens as f64 / 1_000_000.0;
    let fixed = format!("{:.1}", millions);
    format!("{}M", fixed.strip_suffix(".0").unwrap_or(&fixed))
}

/// The one-cell fact icons, mirroring TS sessionRowIcons: the unicode
/// preset uses the TS icon glyphs (every one a single cell, so none fall
/// back), the ascii preset uses the TS fallbacks verbatim.
pub struct SessionRowIcons {
    pub model: &'static str,
    pub tokens: &'static str,
    pub children: &'static str,
    pub created: &'static str,
}

pub fn session_row_icons(ascii: bool) -> SessionRowIcons {
    if ascii {
        SessionRowIcons {
            model: "m",
            tokens: "#",
            children: "a",
            created: "s",
        }
    } else {
        // TS unicode preset verbatim (theme-config.ts): model ◐, tokens #,
        // children borrows the agent icon ◆, created borrows the session
        // icon ◷. Each is one cell, so the TS one-cell guard never fires.
        SessionRowIcons {
            model: "\u{25d0}",
            tokens: "#",
            children: "\u{25c6}",
            created: "\u{25f7}",
        }
    }
}

/// One conversation as the browser model keeps it, mirroring the TS
/// SessionBrowserEntry minus the elapsed fact (the wire carries no
/// timestamps, so elapsed is impossible, never zero).
#[derive(Clone, Debug)]
#[allow(dead_code)] // section rides for tests and future render facts
pub struct BrowserEntry {
    pub id: String,
    pub section: SessionSection,
    pub status: String,
    pub title: String,
    pub glyph: char,
    pub model: String,
    pub tokens: String,
    pub children: usize,
}

/// One flattened browser row: a section heading or a conversation leaf,
/// exactly the TS tree's two node shapes.
#[derive(Clone, Debug)]
pub enum BrowserRow {
    Section { id: SessionSection, count: usize },
    Entry(BrowserEntry),
}

/// The filter haystack one session composes, approximating the TS
/// label-plus-lines text with the fields the wire actually carries:
/// status, title-or-id, id, model, provider, workspace and the pinned and
/// archived words when set. Case-insensitive substring matching happens at
/// the caller exactly like TS.
fn filter_haystack(session: &crate::protocol::WireSession, title: &str) -> String {
    format!(
        "{} {} {} {} {} {}{}",
        session.status.to_lowercase(),
        title.to_lowercase(),
        session.id.to_lowercase(),
        session.model.to_lowercase(),
        session.provider.as_deref().unwrap_or("").to_lowercase(),
        session.workspace.to_lowercase(),
        if session.pinned == Some(true) {
            " pinned"
        } else {
            ""
        }
    )
}

/// Build the browser grouping: pinned first inside every section (stable,
/// preserving the wire order within each pinned group), the wire order
/// verbatim otherwise because the wire carries no per-session timestamps
/// and inventing a recency order would be a fabricated measurement. Only
/// non-empty sections survive, exactly like TS. Child counts come from the
/// unfiltered list exactly like TS childCounts (a filtered-out child still
/// counts as a child).
pub fn browser_model(
    state: &ClientState,
    filter: &str,
) -> Vec<(SessionSection, Vec<BrowserEntry>)> {
    let mut child_counts: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
    for session in &state.sessions {
        if parent_present(session.parent_id.as_deref()) {
            let parent = session.parent_id.as_deref().unwrap_or("");
            *child_counts.entry(parent).or_insert(0) += 1;
        }
    }
    // The sort is stable: pinned conversations lead, the wire order
    // survives untouched inside both groups. The TS comparator's recency
    // key has no wire source; the wire order is the server's own order,
    // the only honest sequence the client holds.
    let mut ordered: Vec<&crate::protocol::WireSession> = state.sessions.iter().collect();
    ordered.sort_by_key(|session| if session.pinned == Some(true) { 0 } else { 1 });
    let needle = filter.to_lowercase();
    let mut sections: Vec<(SessionSection, Vec<BrowserEntry>)> = Vec::new();
    for section_id in SESSION_SECTION_ORDER {
        let mut entries: Vec<BrowserEntry> = Vec::new();
        for session in &ordered {
            let section = session_section(
                &session.status,
                session.archived == Some(true),
                session.parent_id.as_deref(),
            );
            if section != section_id {
                continue;
            }
            let title = state.session_label(&session.id).to_string();
            if !needle.is_empty() && !filter_haystack(session, &title).contains(needle.as_str()) {
                continue;
            }
            entries.push(BrowserEntry {
                id: session.id.clone(),
                section,
                status: if session.status.is_empty() {
                    "unknown".to_string()
                } else {
                    session.status.clone()
                },
                title,
                glyph: session_row_glyph(&session.status, section),
                model: session_model_label(&session.model),
                tokens: session_token_label(session.run_token_count),
                children: child_counts.get(session.id.as_str()).copied().unwrap_or(0),
            });
        }
        if !entries.is_empty() {
            sections.push((section_id, entries));
        }
    }
    sections
}

/// Flatten the model into visible rows under the expansion state, exactly
/// the TS flattenTree shape: a collapsed section contributes only its
/// heading, an expanded one contributes the heading then its rows.
pub fn flatten_browser(
    model: &[(SessionSection, Vec<BrowserEntry>)],
    collapsed: &std::collections::HashSet<String>,
) -> Vec<BrowserRow> {
    let mut rows = Vec::new();
    for (section, entries) in model {
        rows.push(BrowserRow::Section {
            id: *section,
            count: entries.len(),
        });
        let key = format!("section:{}", section.word());
        if collapsed.contains(&key) {
            continue;
        }
        for entry in entries {
            rows.push(BrowserRow::Entry(entry.clone()));
        }
    }
    rows
}

/// Natural-language titles use an omission between whole words; scoped
/// identifiers instead retain their namespace and final components.
fn browser_title(title: &str, width: usize, symbols: &crate::render::Symbols) -> String {
    use crate::render::{picker_label, visible_len};
    if visible_len(title) > width {
        if let Some((head, last)) = title.rsplit_once(' ') {
            let room = width.saturating_sub(visible_len(last) + 1);
            if room >= 8 && !last.is_empty() {
                let dots = if symbols.ascii { ".." } else { "…" };
                let excerpt = settings_excerpt(head, room, symbols);
                let prefix = excerpt
                    .trim_end_matches(dots)
                    .trim_end_matches([':', ',', ';', '\u{2014}']);
                let words = match prefix.rsplit_once(' ') {
                    Some((words, last)) if last.chars().count() == 1 => words,
                    _ => prefix,
                };
                return format!("{}{dots} {last}", words.trim_end());
            }
        }
    }
    picker_label(title, width, symbols, !title.contains(' '))
}

/// Keep whole facts only when they leave the title intact. If a title
/// itself is too long, retain its distinguishing end before adding metadata.
pub fn browser_row_line(
    entry: &BrowserEntry,
    width: usize,
    ascii: bool,
    symbols: &crate::render::Symbols,
) -> String {
    use crate::render::{fit, visible_len};
    let icons = session_row_icons(ascii);
    let status = if ascii {
        match entry.glyph {
            '●' => '*',
            '×' => 'x',
            '◐' => '!',
            '▸' => '+',
            _ => 'o',
        }
    } else {
        entry.glyph
    };
    let head = fit(&format!("{status} "), width, symbols);
    let room = width.saturating_sub(visible_len(&head));
    let title = browser_title(&entry.title, room, symbols);
    let mut line = format!("{head}{title}");
    if visible_len(&entry.title) > room {
        return line;
    }
    let children = entry.children.to_string();
    let sep = if ascii { " | " } else { " · " };
    for (icon, value) in [
        (icons.model, entry.model.as_str()),
        (icons.tokens, entry.tokens.as_str()),
        (
            icons.children,
            if entry.children > 0 {
                children.as_str()
            } else {
                ""
            },
        ),
    ] {
        if value.is_empty() {
            continue;
        }
        let fact = format!("{sep}{icon} {value}");
        if visible_len(&line) + visible_len(&fact) > width {
            break;
        }
        line.push_str(&fact);
    }
    line
}

/// The chevron in front of a section heading, TS sessionSectionChevron
/// exactly: the ascii preset degrades to the plain pair.
pub fn session_section_chevron(expanded: bool, ascii: bool) -> &'static str {
    if ascii {
        if expanded {
            "v"
        } else {
            ">"
        }
    } else if expanded {
        "\u{25be}" // ▾
    } else {
        "\u{25b8}" // ▸
    }
}

/// The key handler folds a heading, inspects an entry, and clears a
/// nonempty query before closing. Do not promise inspection on a group.
pub fn session_browser_hint(width: usize, ascii: bool, action: &str, filtering: bool) -> String {
    let arrows = if ascii { "^v" } else { "↑↓" };
    let esc = if filtering { "Esc clear" } else { "Esc close" };
    let group = if action == "inspect" { "" } else { "g or " };
    [
        format!("Up/Down move  [ ] groups  {group}Enter {action}  {esc}"),
        format!("{arrows} move  Enter {action}  {esc}"),
        format!("{arrows}  Enter {action}  {esc}"),
        format!("Enter {action}  {esc}"),
        format!("Enter {action}  Esc"),
        "Enter  Esc".to_string(),
    ]
    .into_iter()
    .find(|line| crate::render::visible_len(line) <= width)
    .unwrap_or_default()
}

/// The browser's mutable panel state: expansion is inverted storage (the
/// TS initial state expands ONLY the first section, so the set records
/// collapses against an expanded default), the cursor indexes the visible
/// flattened rows, and `inspecting` is the narrow-layout detail contract
/// exactly like TS: first Enter on a conversation shows its inspector,
/// second Enter opens it in Chat.
pub struct SessionBrowser {
    pub cursor: usize,
    pub collapsed: std::collections::HashSet<String>,
    pub filter: String,
    pub inspecting: Option<String>,
}

impl SessionBrowser {
    /// The first frame mirrors initialSessionBrowserState exactly: the
    /// first section open (collapse-inverted storage means everything
    /// starts open; sections beyond the first collapse here), the cursor
    /// on the first conversation rather than the heading above it.
    pub fn new(state: &ClientState) -> Self {
        let model = browser_model(state, "");
        let mut collapsed = std::collections::HashSet::new();
        for (section, _) in model.iter().skip(1) {
            collapsed.insert(format!("section:{}", section.word()));
        }
        let cursor = if model
            .first()
            .map(|(_, entries)| !entries.is_empty())
            .unwrap_or(false)
        {
            1
        } else {
            0
        };
        SessionBrowser {
            cursor,
            collapsed,
            filter: String::new(),
            inspecting: None,
        }
    }

    pub fn rows(&self, state: &ClientState) -> Vec<BrowserRow> {
        let model = browser_model(state, &self.filter);
        flatten_browser(&model, &self.collapsed)
    }

    /// Cursor movement clamps, never wraps, exactly like the TS tree.
    pub fn move_cursor(&mut self, delta: isize, state: &ClientState) {
        let rows = self.rows(state);
        if rows.is_empty() {
            self.cursor = 0;
            return;
        }
        let last = rows.len() - 1;
        let next = self.cursor as isize + delta;
        self.cursor = next.clamp(0, last as isize) as usize;
    }

    pub fn clamp_cursor(&mut self, state: &ClientState) {
        let rows = self.rows(state);
        if rows.is_empty() {
            self.cursor = 0;
        } else if self.cursor >= rows.len() {
            self.cursor = rows.len() - 1;
        }
    }

    /// The section heading row indexes, for the [ / ] section jumps.
    fn section_positions(&self, state: &ClientState) -> Vec<usize> {
        self.rows(state)
            .iter()
            .enumerate()
            .filter_map(|(index, row)| match row {
                BrowserRow::Section { .. } => Some(index),
                _ => None,
            })
            .collect()
    }

    /// [ / ] jump to the previous/next section heading, wrapping, and
    /// expand the landing section exactly like TS cycleSessionGroup.
    pub fn cycle_section(&mut self, direction: isize, state: &ClientState) {
        let positions = self.section_positions(state);
        if positions.is_empty() {
            return;
        }
        // Skip the current heading, not the next one after a conversation.
        let next = if direction < 0 {
            positions
                .iter()
                .rposition(|&index| index < self.cursor)
                .unwrap_or(positions.len() - 1)
        } else {
            positions
                .iter()
                .position(|&index| index > self.cursor)
                .unwrap_or(0)
        };
        self.cursor = positions[next];
        if let Some(BrowserRow::Section { id, .. }) = self.rows(state).get(self.cursor) {
            self.collapsed.remove(&format!("section:{}", id.word()));
        }
        self.inspecting = None;
    }
}

/// The recent-events lines of the conversation inspector, TS
/// sessionEventLine exactly: clock minutes or unknown, tool rows name the
/// tool from the payload with started/completed by event type, the kind
/// fallbacks spell the words TS spells.
fn browser_event_line(row: &crate::state::TranscriptRow) -> String {
    let clock = crate::render::parse_iso_ms(&row.at)
        .map(|_| {
            // HH:MM slice exactly like TS slice(11, 16): the wire timestamp
            // shape is fixed-width ISO, positions 11..16 are HH:MM.
            row.at.get(11..16).unwrap_or("unknown").to_string()
        })
        .unwrap_or_else(|| "unknown".to_string());
    if row.kind == "tool" {
        let tool = row
            .payload
            .as_ref()
            .and_then(|payload| payload.get("tool"))
            .and_then(|value| value.as_str())
            .unwrap_or("tool");
        let word = if row.wire_type == "tool.started" {
            "started"
        } else {
            "completed"
        };
        return format!("{clock} · {tool} {word}");
    }
    match row.kind.as_str() {
        "error" => format!("{clock} · run error"),
        "user" => format!("{clock} · prompt submitted"),
        "assistant" => format!("{clock} · agent response"),
        other => {
            let label = if row.wire_type.is_empty() {
                other
            } else {
                row.wire_type.as_str()
            };
            format!("{clock} · {label}")
        }
    }
}

/// The inspector has no independent scroll command: arrows navigate the
/// list instead. Reserve the identity, status and model first. Only the
/// active conversation may draw retained event metadata; never event text.
pub fn session_inspector_lines(
    state: &ClientState,
    session_id: &str,
    width: usize,
    budget: usize,
    symbols: &crate::render::Symbols,
) -> Vec<String> {
    use crate::render::{picker_label, tail_fit, visible_len, wrap_words};
    let Some(session) = state.sessions.iter().find(|row| row.id == session_id) else {
        return vec!["Session unavailable".to_string()];
    };
    let title = state.session_label(session_id);
    let full = width >= 50 && budget >= 12;
    let icons = session_row_icons(symbols.ascii);
    let mut rows = Vec::new();
    if title != session_id {
        let wrapped = if budget >= 9 && visible_len(title) > width && title.contains(' ') {
            wrap_words(title, width.saturating_sub(2), symbols)
        } else {
            Vec::new()
        };
        if wrapped.len() == 2 {
            rows.push(wrapped[0].clone());
            rows.push(format!("  {}", wrapped[1]));
        } else {
            rows.push(browser_title(title, width, symbols));
        }
    }
    let mut field = |icon: &str, key: &str, value: &str, is_id: bool| {
        let prefix = if full {
            format!("{icon} {key:<12} ")
        } else {
            format!("{key:<8} ")
        };
        let room = width.saturating_sub(visible_len(&prefix));
        // At the minimum width a namespace can crowd the actual ID out.
        let shown = if is_id && room < 20 {
            tail_fit(value, room, symbols)
        } else {
            picker_label(value, room, symbols, is_id)
        };
        rows.push(format!("{prefix}{shown}"));
    };
    field(" ", "id", session_id, true);
    field(" ", "status", &session.status, false);
    let model = if session.model.is_empty() {
        "not set"
    } else {
        &session.model
    };
    field(icons.model, "model", model, true);
    if full {
        // The summary wire carries no creation timestamp.
        field(icons.created, "created", "unknown", false);
    }
    field(
        icons.tokens,
        "tokens",
        &format!("{} run tokens", session.run_token_count),
        false,
    );
    if let Some(parent) = session.parent_id.as_deref().filter(|id| !id.is_empty()) {
        field(
            if symbols.ascii { "n" } else { "↔" },
            "parent",
            parent,
            true,
        );
    }
    let children = state
        .sessions
        .iter()
        .filter(|candidate| candidate.parent_id.as_deref() == Some(session_id))
        .count();
    if children > 0 {
        field(
            icons.children,
            "children",
            &format!("{children} spawned"),
            false,
        );
    }
    if rows.len() >= budget {
        rows.truncate(budget);
        return rows;
    }
    if rows.len() + 1 < budget {
        rows.push("recent events".into());
    }
    if state.session_id == session_id {
        let room = (budget - rows.len()).min(5);
        let events: Vec<_> = state
            .transcript
            .iter()
            .filter(|row| row.kind != "usage")
            .rev()
            .take(room)
            .map(browser_event_line)
            .collect();
        if events.is_empty() {
            rows.push("No retained events.".into());
        } else {
            for event in events.iter().rev() {
                let text = if symbols.ascii {
                    event.replacen(" · ", " | ", 1)
                } else {
                    event.clone()
                };
                rows.push(settings_excerpt(&text, width, symbols));
            }
        }
    } else {
        let message = "Events for other conversations are not in the client transcript window.";
        rows.push(if visible_len(message) <= width {
            message.into()
        } else if width >= 27 {
            "Events: current chat only.".into()
        } else {
            "Events not loaded.".into()
        });
    }
    rows
}

// ---------------------------------------------------------------------------
// r45 surface 5: the run-detail inspector timeline, mirroring TS
// run-timeline.ts buildTimeline/renderTimeline exactly (verified against
// the committed TS 2026-12-02). The wire-scope limit is stated in words:
// the client transcript covers the ACTIVE session's retained window only,
// so a run of another session, or one whose events paged out, has no event
// data here and the inspector says so instead of drawing an empty timeline.
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)] // thinking/verifying/settling exist for the full TS phase union even though the mirrored event mapping never constructs them (the TS inspector mapping never carries a status key either)
pub enum RunPhase {
    Queued,
    Starting,
    Thinking,
    Tool,
    Writing,
    Verifying,
    Settling,
    Done,
    Failed,
    Unknown,
}

impl RunPhase {
    /// The word is the signal, exactly TS phaseLabel.
    pub fn label(self) -> &'static str {
        match self {
            RunPhase::Queued => "queued",
            RunPhase::Starting => "starting",
            RunPhase::Thinking => "thinking",
            RunPhase::Tool => "tool",
            RunPhase::Writing => "writing",
            RunPhase::Verifying => "verifying",
            RunPhase::Settling => "settling",
            RunPhase::Done => "done",
            RunPhase::Failed => "failed",
            RunPhase::Unknown => "unknown",
        }
    }

    /// ASCII in every preset, exactly the TS PHASE_ICONS table.
    pub fn icon(self) -> char {
        match self {
            RunPhase::Queued => '+',
            RunPhase::Starting => '>',
            RunPhase::Thinking => '~',
            RunPhase::Tool => '*',
            RunPhase::Writing => '=',
            RunPhase::Verifying => 'v',
            RunPhase::Settling => '-',
            RunPhase::Done => 'o',
            RunPhase::Failed => 'x',
            RunPhase::Unknown => '?',
        }
    }
}

/// TS eventPhase exactly, as the TS inspector actually invokes it: the
/// mapped event objects carry no `status` key, so a run.status event
/// always resolves unknown. Null (no step) only when the type itself is
/// empty, exactly like the TS drop.
fn event_phase(wire_type: &str) -> Option<RunPhase> {
    if wire_type.is_empty() {
        return None;
    }
    Some(match wire_type {
        "tool.started" => RunPhase::Tool,
        "message.delta" => RunPhase::Writing,
        "run.queued" => RunPhase::Queued,
        "run.started" | "run.starting" => RunPhase::Starting,
        "run.completed" | "run.done" | "run.finished" => RunPhase::Done,
        "run.failed" | "run.error" => RunPhase::Failed,
        // run.status reads event.status in TS, but the inspector's mapped
        // objects never carry that key, so the lookup is undefined and the
        // phase is unknown. Mirrored, not fixed: parity over improvement.
        "run.status" => RunPhase::Unknown,
        _ => RunPhase::Unknown,
    })
}

/// The strict ISO round-trip of TS eventTimestamp: the string timestamp is
/// accepted only when it is already the exact canonical form
/// `YYYY-MM-DDTHH:MM:SS.sssZ` that Date.toISOString produces. Anything
/// else (missing milliseconds, a numeric offset, a date-only stamp) is not
/// a measurement and yields no timestamp, exactly like TS.
fn strict_iso_ms(at: &str) -> Option<i64> {
    let bytes = at.as_bytes();
    if bytes.len() != 24 {
        return None;
    }
    let shape_ok = bytes[4] == b'-'
        && bytes[7] == b'-'
        && bytes[10] == b'T'
        && bytes[13] == b':'
        && bytes[16] == b':'
        && bytes[19] == b'.'
        && bytes[23] == b'Z'
        && bytes.iter().enumerate().all(|(index, byte)| {
            matches!(index, 4 | 7 | 10 | 13 | 16 | 19 | 23) || byte.is_ascii_digit()
        });
    if !shape_ok {
        return None;
    }
    crate::render::parse_iso_ms(at)
}

#[derive(Clone, Debug)]
pub struct TimelineStep {
    pub phase: RunPhase,
    /// Milliseconds to the next step's timestamp; absent when either
    /// neighbour is unstamped, never zero, exactly like TS.
    pub ms: Option<i64>,
    pub detail: Option<String>,
}

pub struct TimelineState {
    pub steps: Vec<TimelineStep>,
    pub current: usize,
}

/// TS buildTimeline exactly: events without a type drop, unrecognized
/// types become unknown rather than a guess, an empty input yields zero
/// steps rather than a fabricated one. The detail reads the payload keys
/// in the TS priority order detail, tool, name; a step's duration measures
/// to the NEXT step's timestamp, so the last step never carries one.
pub fn build_timeline(rows: &[&crate::state::TranscriptRow]) -> TimelineState {
    let mut steps: Vec<TimelineStep> = Vec::new();
    let mut stamps: Vec<Option<i64>> = Vec::new();
    for row in rows {
        // TS maps type = event.type ?? event.kind before building: the wire
        // type wins, the kind is the fallback.
        let wire_type = if row.wire_type.is_empty() {
            row.kind.as_str()
        } else {
            row.wire_type.as_str()
        };
        let Some(phase) = event_phase(wire_type) else {
            continue;
        };
        let detail = ["detail", "tool", "name"]
            .iter()
            .filter_map(|key| {
                row.payload
                    .as_ref()
                    .and_then(|payload| payload.get(*key))
                    .and_then(|value| value.as_str())
            })
            .find(|value| !value.is_empty())
            .map(|value| value.to_string());
        steps.push(TimelineStep {
            phase,
            ms: None,
            detail,
        });
        stamps.push(strict_iso_ms(&row.at));
    }
    let mut timed: Vec<TimelineStep> = Vec::with_capacity(steps.len());
    for (index, mut step) in steps.into_iter().enumerate() {
        if let (Some(start), Some(end)) = (stamps.get(index), stamps.get(index + 1)) {
            if let (Some(start), Some(end)) = (start, end) {
                if end >= start {
                    step.ms = Some(end - start);
                }
            }
        }
        timed.push(step);
    }
    let current = timed.len().saturating_sub(1);
    TimelineState {
        steps: timed,
        current,
    }
}

/// TS formatDuration exactly: undefined is named, never blanked; under a
/// second whole milliseconds, under a minute one-decimal seconds, above
/// that minutes and rounded seconds.
pub fn timeline_duration(ms: Option<i64>) -> String {
    let Some(ms) = ms else {
        return "time unknown".to_string();
    };
    if ms < 1000 {
        return format!("{ms}ms");
    }
    if ms < 60_000 {
        return format!("{:.1}s", ms as f64 / 1000.0);
    }
    let minutes = ms / 60_000;
    let seconds = ((ms - minutes * 60_000) as f64 / 1000.0).round() as i64;
    format!("{minutes}m {seconds}s")
}

/// The static bar of TS animatedBar under reduced motion: the lit fraction
/// is round(value/max * width) cells, lit columns alternate █ and ▓ on
/// even/odd positions exactly like the TS no-motion fallback, unlit cells
/// are ░. Unicode in every preset exactly like TS (the blocks are not in
/// the two-cell dingbat range).
fn timeline_bar(value: i64, max: i64, width: usize) -> String {
    if width == 0 {
        return String::new();
    }
    let safe_max = max.max(1);
    let lit_cells = ((value as f64 / safe_max as f64) * width as f64).round() as usize;
    let lit_cells = lit_cells.min(width);
    let mut bar = String::new();
    for column in 0..width {
        if column >= lit_cells {
            bar.push('\u{2591}'); // ░
        } else if column % 2 == 0 {
            bar.push('\u{2588}'); // █
        } else {
            bar.push('\u{2593}'); // ▓
        }
    }
    bar
}

/// TS renderTimeline exactly under a static motion context: row zero is
/// the stepper ([done] <▸ current> future), then one row per step with the
/// icon, the word, the measured or honestly-unknown duration, the bar in
/// whatever width remains, the detail and the slowest mark. The output
/// caps at `height` rows; a zero-step state is the single row "no steps".
pub fn render_timeline(state: &TimelineState, width: usize, height: usize) -> Vec<String> {
    let cells = width.max(1);
    if height == 0 {
        return Vec::new();
    }
    if state.steps.is_empty() {
        return vec!["no steps".to_string()];
    }
    let current = state.current.min(state.steps.len() - 1);
    let mut stepper_parts: Vec<String> = Vec::new();
    for (index, step) in state.steps.iter().enumerate() {
        let label = step.phase.label();
        if index < current {
            stepper_parts.push(format!("[{label}]"));
        } else if index == current {
            stepper_parts.push(format!("<\u{25b8} {label}>"));
        } else {
            stepper_parts.push(format!("  {label}  "));
        }
    }
    let stepper_row: String = {
        let joined = stepper_parts.join(" ");
        joined.chars().take(cells).collect()
    };
    let mut slowest: Option<usize> = None;
    let mut top: i64 = -1;
    for (index, step) in state.steps.iter().enumerate() {
        if let Some(ms) = step.ms {
            if ms > top {
                top = ms;
                slowest = Some(index);
            }
        }
    }
    let max_ms = if top > 0 { top } else { 1 };
    let mut out = vec![stepper_row];
    for (index, step) in state.steps.iter().enumerate() {
        let glyph = step.phase.icon();
        let label = step.phase.label();
        let duration = timeline_duration(step.ms);
        let detail = step.detail.clone().unwrap_or_default();
        let mark = if slowest == Some(index) {
            " slowest"
        } else {
            ""
        };
        let head = format!("{glyph} {label} {duration}");
        let tail = format!(
            "{}{}",
            if detail.is_empty() {
                String::new()
            } else {
                format!(" {detail}")
            },
            mark
        );
        let head_width = crate::render::visible_len(&head);
        let tail_width = crate::render::visible_len(&tail);
        let bar_width =
            (cells as isize - head_width as isize - tail_width as isize - 1).max(0) as usize;
        let bar = timeline_bar(step.ms.unwrap_or(0), max_ms, bar_width);
        let line = format!(
            "{glyph} {label} {duration}{}{}",
            if bar.is_empty() {
                String::new()
            } else {
                format!(" {bar}")
            },
            tail
        );
        out.push(line.chars().take(cells).collect());
    }
    out.truncate(height);
    out
}

/// The run-detail inspector lines, mirroring the TS openSelected runs
/// branch fields the wire honestly carries. progress is the percentage or
/// the TS not-reported word; duration the decisecond or time unknown;
/// reported tokens is always the honest absence because the wire usage
/// records carry no runId and per-run attribution is impossible. The
/// RECORDED ACTIVITY timeline renders only when the client transcript
/// holds events tagged with this run; every other case states the
/// wire-scope limit in words rather than implying an empty run.
pub fn run_inspector_lines(
    state: &ClientState,
    run: &crate::protocol::WireRunRow,
    width: usize,
) -> Vec<String> {
    let mut rows = Vec::new();
    rows.push(format!("RUN {}", run.state.to_uppercase()));
    rows.push(run.run_id.clone());
    rows.push("run".to_string());
    rows.push(format!("state            {}", run.state));
    rows.push(format!("provider status  {}", run.status));
    rows.push(format!("model            {}", run.model));
    rows.push(format!(
        "provider         {}",
        run.provider.as_deref().unwrap_or("not reported")
    ));
    rows.push(format!("run id           {}", run.run_id));
    rows.push("execution".to_string());
    let progress = match run.progress {
        Some(value) if value >= 0.0 && value <= 1.0 => format!("{:.0}%", value * 100.0),
        _ => "not reported".to_string(),
    };
    rows.push(format!("progress         {progress}"));
    rows.push(format!("tool steps       {}", run.steps));
    let duration = match run.duration_ms {
        Some(ms) if ms >= 0.0 => format!("{:.1}s", (ms / 100.0).round() / 10.0),
        _ => "time unknown".to_string(),
    };
    rows.push(format!("duration         {duration}"));
    rows.push(format!(
        "started          {}",
        session_timestamp_word(&run.created_at)
    ));
    rows.push(format!(
        "updated          {}",
        run.updated_at
            .as_deref()
            .map(session_timestamp_word)
            .unwrap_or_else(|| "unknown".to_string())
    ));
    // The client transcript is the active session's retained window; a run
    // of this session whose events survive inside it can be detailed,
    // everything else states the limit. run_id exact tagging only: the
    // wire carries no legacy flag, so the TS legacy claim on untagged
    // events has no honest client-side equivalent.
    let events: Vec<&crate::state::TranscriptRow> = state
        .transcript
        .iter()
        .filter(|row| row.run_id.as_deref() == Some(run.run_id.as_str()))
        .collect();
    rows.push(format!("events           {}", events.len()));
    rows.push("conversation".to_string());
    rows.push(format!("id               {}", run.session_id));
    if let Some(session) = state
        .sessions
        .iter()
        .find(|candidate| candidate.id == run.session_id)
    {
        rows.push(format!(
            "title            {}",
            state.session_label(&session.id).to_string()
        ));
        rows.push(format!("workspace        {}", session.workspace));
    } else {
        rows.push("title            not in the wire session list".to_string());
    }
    rows.push("usage and recovery".to_string());
    rows.push("reported tokens  not reported".to_string());
    rows.push(format!(
        "reconciliation   {}",
        if run.reconcile_required {
            "required"
        } else {
            "not required by current state"
        }
    ));
    rows.push(format!("resume           /resume {}", run.session_id));
    rows.push("\u{25b6} RECORDED ACTIVITY".to_string());
    if events.is_empty() {
        let absence = if run.session_id != state.session_id {
            "No recorded events for this run in the client: the transcript window covers the active conversation only."
        } else {
            "No events tagged with this run survived in the retained transcript window."
        };
        // The overlay fits content rather than wrapping it: prose rows
        // split at natural word boundaries here so the honesty sentence
        // never truncates mid-word inside the 72-cell panel.
        if crate::render::visible_len(absence) > width.max(1) {
            for line in split_prose(absence) {
                rows.push(line);
            }
        } else {
            rows.push(absence.to_string());
        }
    } else {
        let timeline = build_timeline(&events);
        rows.extend(render_timeline(&timeline, width.max(1), 10));
    }
    let footer =
        "Only recorded run metadata is shown; code and tool output remain in the Chat activity stream.";
    if footer.len() > width.max(1) {
        for line in split_prose(footer) {
            rows.push(line);
        }
    } else {
        rows.push(footer.to_string());
    }
    rows
}

/// Split a prose sentence at the middle word boundary so neither half
/// truncates inside the panel. Deterministic, never a measured fact.
fn split_prose(sentence: &str) -> Vec<String> {
    let words: Vec<&str> = sentence.split(' ').collect();
    if words.len() < 2 {
        return vec![sentence.to_string()];
    }
    let half = words.len() / 2;
    vec![words[..half].join(" "), words[half..].join(" ")]
}

/// TS sessionTimestamp exactly: the ISO minute precision plus the UTC
/// word, unknown when the wire value does not parse.
fn session_timestamp_word(value: &str) -> String {
    match crate::render::parse_iso_ms(value) {
        Some(_) => format!("{} UTC", value.get(..16).unwrap_or(value).replace('T', " ")),
        None => "unknown".to_string(),
    }
}

// ---------------------------------------------------------------------------
// r43 client cleanup surfaces: transcript search, history JSON, keybindings,
// theme, discover. All client-local derivations over state the client
// already holds; nothing here crosses the wire.
// ---------------------------------------------------------------------------

/// One row of one transcript event exactly as the TS transcript() helper
/// renders it (workspace.ts:11481): tool/error kinds carry the [hh:mm:ss]
/// ROLE header line, every event contributes its text split by newline plus
/// one trailing blank row. The rust client never retains message.delta rows
/// as separate entries the way TS streams them, so the delta-accumulation
/// branch of the TS helper has no input here; the exclusion predicate below
/// already keeps delta rows out of the search either way.
pub fn transcript_event_lines(kind: &str, text: &str, at: &str, rows: &mut Vec<String>) {
    if kind == "tool" || kind == "error" {
        let clock = at.get(11..19).unwrap_or(at);
        rows.push(format!(
            "[{}] {}",
            clock,
            if kind == "tool" { "TOOL" } else { "ERROR" }
        ));
    }
    for line in text.split('\n') {
        rows.push(line.to_string());
    }
    rows.push(String::new());
}

/// Whether a transcript row joins the /find candidate set exactly like the
/// TS filter (workspace.ts:9463): message.delta, run.status and usage kinds
/// never match.
pub fn find_candidate(wire_type: &str, kind: &str) -> bool {
    wire_type != "message.delta" && wire_type != "run.status" && kind != "usage"
}

/// The /find detail rows. The filter is the TS verbatim case-insensitive
/// substring over the retained window; the header rows are the TS verbatim
/// "Search: {arg}" plus the count line. `has_more` is the server-reported
/// truth that older rows exist beyond the retained window: TS silently
/// searches its trimmed view, the rust client prints the honesty line the
/// TS surface never carries (the brief's option b, strictly better than TS
/// and small: full paging assembly rides the share flow's discipline and
/// would make a read-only search wait on the network).
pub fn search_result_lines(state: &ClientState, query: &str) -> Vec<String> {
    let needle = query.to_lowercase();
    let matches: Vec<&crate::state::TranscriptRow> = state
        .transcript
        .iter()
        .filter(|row| find_candidate(&row.wire_type, &row.kind))
        .filter(|row| row.text.to_lowercase().contains(&needle))
        .collect();
    let mut rows = vec![
        format!("Search: {query}"),
        format!("{} matching messages", matches.len()),
    ];
    if state.has_more {
        rows.push(
            "the server transcript is trimmed: this search covers the retained window, not the full history"
                .to_string(),
        );
    }
    rows.push(String::new());
    for row in matches {
        transcript_event_lines(&row.kind, &row.text, &row.at, &mut rows);
    }
    rows
}

/// The TS verbatim notice line the /find surface sets (workspace.ts:9479).
pub const SEARCH_NOTICE: &str = "Search results / PgUp PgDn scroll / Esc close";

/// One operation as sparse JSON rows exactly like the TS `json(o)` shape
/// (JSON.stringify with two-space indent): absent optional keys never
/// appear, so an operation without `undoes`, `diff` or `diffTruncated`
/// serializes exactly the keys the wire carried. Key order follows the wire
/// type declaration order, the same order TS stringifies its own rows in.
pub fn operation_json_rows(operation: &crate::protocol::WireDocumentOperation) -> Vec<String> {
    let mut value = serde_json::json!({
        "id": operation.id,
        "kind": operation.kind,
        "path": operation.path,
        "at": operation.at,
        "digestShort": operation.digest_short,
    });
    if let Some(undoes) = &operation.undoes {
        value["undoes"] = serde_json::Value::String(undoes.clone());
    }
    value["recoverable"] = serde_json::Value::String(operation.recoverable.clone());
    if let Some(diff) = &operation.diff {
        value["diff"] = serde_json::json!(diff);
    }
    if let Some(truncated) = operation.diff_truncated {
        value["diffTruncated"] = serde_json::Value::Bool(truncated);
    }
    serde_json::to_string_pretty(&value)
        .unwrap_or_else(|_| "{}".to_string())
        .split('\n')
        .map(|line| line.to_string())
        .collect()
}

/// The /history detail rows over the r20 documents wire panel, mirroring
/// the TS handler (workspace.ts:9860): operations filtered to the focused
/// document path when one is selected, pretty-printed JSON per operation
/// with one blank row between entries. `document_path` is the surviving
/// documents-panel selection exactly like /edit and /export document read
/// it. TS prints nothing for an empty projection; the rust honest surface
/// never renders a blank panel, so an empty result names itself.
pub fn history_lines(state: &ClientState, document_path: Option<&str>) -> Vec<String> {
    if !state.has_active_session() {
        return vec!["Select a document.".to_string()];
    }
    let Some(panel) = state.documents_panel.as_ref() else {
        return vec![
            "No documents surface on the wire.".to_string(),
            "The listing appears once the server projects the session workspace.".to_string(),
        ];
    };
    let mut rows = Vec::new();
    let mut count = 0usize;
    for operation in &panel.operations {
        if let Some(path) = document_path {
            if operation.path != path {
                continue;
            }
        }
        count += 1;
        rows.extend(operation_json_rows(operation));
        rows.push(String::new());
    }
    if count == 0 {
        match document_path {
            Some(path) => rows.push(format!("no operations recorded for {path}")),
            None => rows.push("no workspace operations recorded".to_string()),
        }
    }
    rows
}

/// One row of the /keybindings inspector. The single source is the crate's
/// KEY_CATALOG in render.rs, the same table the help panel and the header
/// hints already generate from: the panel DERIVES its rows from that table
/// (never a hand-copied second listing), and only the TS-style group is
/// attached here because the catalog groups by input context (global,
/// composer, panels) while the TS inspector groups by task (send, input,
/// navigate, review, session). Mapping is by context, deterministic, and
/// total: a new catalog row with an unmapped context lands in "session"
/// rather than vanishing.
pub struct KeybindingRow {
    pub keys: &'static str,
    pub action: &'static str,
    pub group: &'static str,
}

fn keybinding_group(context: &str, keys: &str, action: &str) -> &'static str {
    // The TS grouping is by task, not by input surface. The catalog's own
    // context is the primary signal; global rows group by what they do:
    // sending actions (submit, send, queue) are "send", scrolling and
    // panel opening are navigation or session by whether they move within
    // content or switch surfaces. The mapping is deterministic and total:
    // a row nobody classified lands in "session" rather than vanishing.
    match context {
        "composer" | "reason" => return "input",
        "search" | "sessions" | "palette" | "documents" | "undo" | "help" => return "navigate",
        "approvals" | "project" => return "review",
        "models" => return "session",
        _ => {}
    }
    let action_lower = action.to_lowercase();
    if action_lower.starts_with("approve")
        || action_lower.starts_with("deny")
        || action_lower.contains("pending hold")
    {
        return "review";
    }
    if action_lower.contains("composer")
        || action_lower.contains("slash commands")
        || action_lower.contains("submit")
    {
        return "send";
    }
    if action_lower.contains("scroll")
        || action_lower.contains("oldest")
        || action_lower.contains("search the retained")
        || keys.contains("wheel")
    {
        return "navigate";
    }
    "session"
}

/// Group order, icons and titles exactly like the TS /keybindings panel
/// (workspace.ts:16408); unknown groups fall back in TS and never occur
/// here because the mapping above is total.
pub const KEYBINDING_GROUPS: &[(&str, &str, &str)] = &[
    ("send", ">", "SENDING"),
    ("input", "|", "EDITING"),
    ("navigate", "±", "NAVIGATION"),
    ("review", "◆", "REVIEW"),
    ("session", "≡", "SESSION"),
];

/// The /keybindings panel rows. Shape mirrors the TS keybindingLines
/// grouping discipline (group headings with icons, key column sized to
/// content, count line) over rows derived from the crate's KEY_CATALOG.
/// The TS footer names TS-only features; the rust footer honestly names
/// what this client does not have, adjusted rather than copied.
pub fn keybinding_lines(query: Option<&str>) -> Vec<String> {
    let needle = query.unwrap_or("").trim().to_lowercase();
    let derived: Vec<KeybindingRow> = crate::render::KEY_CATALOG
        .iter()
        .map(|entry| KeybindingRow {
            keys: entry.keys,
            action: entry.action,
            group: keybinding_group(entry.context, entry.keys, entry.action),
        })
        .collect();
    let matching: Vec<&KeybindingRow> = derived
        .iter()
        .filter(|row| {
            needle.is_empty()
                || row.keys.to_lowercase().contains(&needle)
                || row.action.to_lowercase().contains(&needle)
                || row.group.contains(needle.as_str())
        })
        .collect();
    let mut rows = vec![
        "KEYBINDINGS, derived from the crate's single key catalog".to_string(),
        String::new(),
        format!("{} of {} bindings", matching.len(), derived.len()),
        String::new(),
    ];
    if matching.is_empty() {
        rows.push(format!(
            "No binding matches \"{}\".",
            query.unwrap_or("").trim()
        ));
        rows.push(String::new());
        rows.push("/keybindings alone lists every binding.".to_string());
        return rows;
    }
    // The column width caps at 24 and over-wide key strings truncate with
    // an ellipsis: composite rows like "Alt+Left/Right Ctrl+Left/Right"
    // otherwise overflow the padding (the format width is a minimum, never
    // a maximum) and push the action text past the panel's clip edge, which
    // is exactly how the r43 battery row check lost "open the prompt
    // composer" even though the catalog carried it.
    let key_width = matching
        .iter()
        .map(|row| crate::render::visible_len(row.keys))
        .max()
        .unwrap_or(6)
        .min(24);
    for (group, icon, title) in KEYBINDING_GROUPS {
        let group_rows: Vec<&&KeybindingRow> =
            matching.iter().filter(|row| row.group == *group).collect();
        if group_rows.is_empty() {
            continue;
        }
        rows.push(format!("  {icon} {title}"));
        for row in group_rows {
            let keys = if crate::render::visible_len(row.keys) > key_width {
                let mut cut: String = row.keys.chars().take(key_width - 1).collect();
                cut.push('\u{2026}');
                cut
            } else {
                row.keys.to_string()
            };
            rows.push(format!(
                "  {:<width$}  {}",
                keys,
                row.action,
                width = key_width
            ));
        }
        rows.push(String::new());
    }
    rows.push(
        "No rust equivalent: mouse input beyond the scroll wheel, session tabs, background tasks, Vim editing."
            .to_string(),
    );
    rows.push("/keybindings TEXT filters these bindings.".to_string());
    rows
}

/// The rust client's command catalog, the single source the /discover panel
/// groups. IDs carry the leading slash exactly like TS TUI_COMMANDS;
/// commands the rust client implements. The summaries are the crate's own.
/// A unit test pins every id here against interpret() so the table cannot
/// drift from the dispatch.
pub const COMMAND_ROWS: &[(&str, &str)] = &[
    ("/new", "Next prompt starts a fresh session"),
    ("/clear", "Alias of /new: the transcript itself stays"),
    ("/chat", "Return to chat"),
    ("/bottom", "Follow latest messages"),
    ("/find", "Search conversation text"),
    ("/sessions", "Open conversation history"),
    ("/resume", "Resume a conversation"),
    ("/open", "Open a conversation by number or id"),
    ("/runs", "Run states and progress"),
    ("/rewind", "Plan recovery over operation ids"),
    ("/recovery", "Read a recovery job status"),
    ("/queue", "Inspect the queued prompt"),
    ("/cancel", "Cancel the queued prompt"),
    ("/documents", "Documents and operations"),
    ("/context", "Open the session context panel"),
    ("/learned", "Learned rules mined from this workspace"),
    (
        "/harness scores",
        "Harness scoring detail over the learned wire",
    ),
    ("/review", "Review managed edits and send selected hunks to the composer"),
    ("/timeline", "Inspect session events and runs"),
    ("/map", "Browse reported project files and edits"),
    ("/window", "Inspect prompt size and model capacity"),
    ("/ledger", "Signed workspace evidence chains"),
    ("/approvals", "Pending decisions"),
    ("/models", "Open the model picker"),
    ("/status", "Workspace status"),
    ("/config", "Resolved paths and flags"),
    ("/health", "Subsystem verdicts"),
    ("/discover", "Commands grouped by the task you arrived with"),
    ("/cost", "Token usage and cost"),
    ("/usage", "Alias of /cost: token usage and cost"),
    ("/compact", "Compact the session context, with confirmation"),
    ("/todos", "Checklist from agent output"),
    (
        "/project",
        "Client-local project selection for new sessions",
    ),
    ("/projects", "Workspace projects"),
    ("/agent", "Client-local agent selection for new sessions"),
    (
        "/settings",
        "Harness settings, or /settings key value to write",
    ),
    (
        "/preset",
        "Harness preset level, or bare to report the current one",
    ),
    ("/memory", "Open the workspace memory panel"),
    ("/model", "Select the conversation model"),
    ("/effort", "Choose thinking effort"),
    ("/share", "Redacted share preview of this conversation"),
    ("/plan", "Switch to plan mode"),
    (
        "/stage",
        "Preview last code block · /stage path:first-last",
    ),
    (
        "/changes",
        "Review project files · /changes <number> to apply",
    ),
    ("/diff", "Outstanding document changes"),
    ("/diff-next", "Jump to the next outstanding change"),
    ("/theme", "Theme (color and symbols) for this session"),
    ("/pet", "The pet display decoration: on, off, dock or perch"),
    ("/keybindings", "Keyboard shortcut reference"),
    ("/exit", "Quit"),
    ("/quit", "Alias of /exit: quit the client"),
    ("/export", "Save ledger, chat or document"),
    ("/verify", "Re-open the ledger evidence panel"),
    ("/undo", "Preview undo over the documents panel"),
    ("/edit", "Open the document editor"),
    ("/history", "Document operation history"),
    ("/branch", "Branch the session at a message seq"),
    ("/retry", "Retry a prompt with confirmation"),
    ("/tools", "Search tools and inspect schemas"),
    ("/expand", "Expand tool output"),
    ("/filter", "Filter panel rows"),
    ("/policy", "Tool policies"),
    ("/permissions", "Tool policies and approvals"),
    ("/approve", "Approve a pending hold"),
    ("/deny", "Deny a pending hold"),
    ("/stop", "Stop the active run"),
    ("/revoke-agent", "Review local agent revocation"),
    ("/help", "Open the help panel"),
    ("/rename", "Rename the active session"),
    ("/archive", "Archive the active session"),
    ("/vim", "Refused: no NOMO equivalent"),
    ("/terminal-setup", "Refused: no NOMO equivalent"),
    ("/output-style", "Refused: no NOMO equivalent"),
    ("/login", "Connect a model provider"),
    ("/connect", "Connect a model provider"),
    ("/logout", "Refused: not available here yet"),
    ("/providers", "Connect a model provider"),
];

/// The slash completion candidates for a composer draft, mirroring TS
/// `commandSuggestions` (workspace.ts:12781): only a bare command name
/// qualifies, matching is a case-insensitive subsequence over the command
/// word, and prefix matches sort ahead of the rest. An argument hint after
/// the space is a different surface and stays silent here.
pub fn suggestions(input: &str) -> Vec<(&'static str, &'static str)> {
    if !input.starts_with('/') || input.chars().any(char::is_whitespace) {
        return Vec::new();
    }
    let query: Vec<char> = input[1..].to_lowercase().chars().collect();
    let matches = |id: &str| {
        let name = id.trim_start_matches('/').split(' ').next().unwrap_or("");
        let mut cursor = 0usize;
        for point in name.to_lowercase().chars() {
            if cursor < query.len() && point == query[cursor] {
                cursor += 1;
            }
        }
        cursor == query.len()
    };
    let mut rows: Vec<(&'static str, &'static str)> = COMMAND_ROWS
        .iter()
        .copied()
        .filter(|(id, _)| matches(id))
        .collect();
    let typed = input.to_lowercase();
    rows.sort_by_key(|(id, _)| !id.to_lowercase().starts_with(&typed));
    rows
}

/// Which task a command belongs to, mirroring the TS discoveryGroupFor
/// derivation (workspace.ts:16529): an explicit override map first, then a
/// prefix scan of the member table, never a hand-assigned column.
fn discovery_group_for(id: &str) -> &'static str {
    let name = id.trim_start_matches('/').split(' ').next().unwrap_or("");
    for (command, group) in [
        ("chat", "starting"),
        ("plan", "writing"),
        ("open", "reading"),
        ("rename", "sharing"),
    ] {
        if name == command {
            return group;
        }
    }
    let members: &[(&str, &[&str])] = &[
        (
            "starting",
            &["new", "resume", "sessions", "chat", "bottom", "clear"],
        ),
        (
            "reading",
            &[
                "documents",
                "context",
                "learned",
                "harness",
                "ledger",
                "review",
                "timeline",
                "map",
                "window",
                "history",
                "runs",
                "find",
                "todos",
                "memory",
                "cost",
                "usage",
                "keybindings",
                "help",
                "diff",
            ],
        ),
        (
            "writing",
            &[
                "edit", "undo", "approve", "deny", "compact", "expand", "export", "filter",
                "archive",
            ],
        ),
        (
            "running",
            &[
                "queue",
                "cancel",
                "stop",
                "retry",
                "branch",
                "rewind",
                "recovery",
                "verify",
                "revoke-agent",
            ],
        ),
        (
            "watching",
            &[
                "status",
                "health",
                "policy",
                "permissions",
                "tools",
                "models",
                "settings",
                "preset",
                "discover",
            ],
        ),
        ("sharing", &["projects", "project", "share"]),
        (
            "configuring",
            &[
                "config",
                "model",
                "theme",
                "pet",
                "vim",
                "terminal-setup",
                "output-style",
                "login",
                "connect",
                "logout",
                "providers",
                "agent",
                "exit",
                "quit",
            ],
        ),
    ];
    for (group, prefixes) in members {
        if prefixes.iter().any(|prefix| name.starts_with(prefix)) {
            return group;
        }
    }
    "other"
}

const DISCOVERY_ORDER: &[&str] = &[
    "starting",
    "reading",
    "writing",
    "running",
    "watching",
    "sharing",
    "configuring",
    "other",
];

fn discovery_blurb(group: &str) -> &'static str {
    match group {
        "starting" => "Start a session and find your way",
        "reading" => "Find and read what is already there",
        "writing" => "Change files and record why",
        "running" => "Run work and follow its progress",
        "watching" => "Check health, holds and history",
        "sharing" => "Bring other people and agents along",
        "configuring" => "Tune keys, models and defaults",
        _ => "More commands outside the main tasks",
    }
}

/// The discovery group a command belongs to, exposed so the completion menu
/// can paint the same category icon the /discover panel uses.
pub fn command_group(id: &str) -> &'static str {
    discovery_group_for(id)
}

fn discovery_icon(group: &str) -> &'static str {
    match group {
        "starting" => "▷",
        "reading" => "≡",
        "writing" => "+",
        "running" => "↻",
        "watching" => "◉",
        "sharing" => "⇥",
        "configuring" => "⌘",
        _ => "?",
    }
}

/// The rust client's deliberate absences, adjusted from the TS absent list
/// rather than copied: every sentence names something THIS client does not
/// have. The TS list lives in discover.ts; the rust render captures the
/// mouse for wheel scrolling (so native selection is not guaranteed), and
/// genuinely lacks session tabs and the editor-integration keys beyond
/// /edit.
pub fn rust_absent_capabilities() -> Vec<String> {
    vec![
        "Background tasks have no equivalent here -- keep the session open while a run works instead of parking it in the background.".to_string(),
        "Mouse capture is limited to wheel scrolling; with capture enabled, terminal-native text selection may need the terminal's own override key.".to_string(),
        "Clipboard paste has no shortcut beyond the operating system's normal terminal paste; clipboard image attachments are unsupported.".to_string(),
        "Live voice and speech input have no NOMO TUI backend here.".to_string(),
        "Vim editing has no equivalent here -- /edit opens the managed document editor, or type directly at the prompt.".to_string(),

        "Session tabs, the minimap and checkpoint browsing have no render surface here.".to_string(),
    ]
}

/// The /discover panel rows: the command catalog grouped exactly like the
/// TS discovery panel (group order, counts, blurbs) over the rust client's
/// own command table, plus the deliberate-absence tail adjusted to what
/// this client cannot do.
pub fn discover_lines(symbols: &crate::render::Symbols) -> Vec<String> {
    let mut grouped: Vec<(&str, Vec<(&str, &str)>)> = Vec::new();
    for (id, summary) in COMMAND_ROWS {
        let group = discovery_group_for(id);
        match grouped.iter_mut().find(|(name, _)| name == &group) {
            Some((_, rows)) => rows.push((*id, *summary)),
            None => grouped.push((group, vec![(*id, *summary)])),
        }
    }
    let mut rows = vec![
        "Discovery".to_string(),
        format!(
            "{} commands in {} groups",
            COMMAND_ROWS.len(),
            grouped.len()
        ),
        String::new(),
    ];
    for group in DISCOVERY_ORDER {
        let Some((_, commands)) = grouped.iter().find(|(name, _)| name == group) else {
            continue;
        };
        rows.push(format!(
            "{} {} ({} commands), {}",
            discovery_icon(group),
            group.to_uppercase(),
            commands.len(),
            discovery_blurb(group)
        ));
        for (id, summary) in commands {
            // One unique thematic glyph per command exactly like the slash
            // menu paints; group headers keep the group icon above.
            rows.push(format!(
                "  {} {:<18} {}",
                crate::icons::command_icon(id, symbols),
                id,
                summary
            ));
        }
        rows.push(String::new());
    }
    let absent = rust_absent_capabilities();
    rows.push(format!(
        "{} capabilities deliberately absent:",
        absent.len()
    ));
    for line in absent {
        rows.push(format!("  {line}"));
    }
    rows
}

/// The TS verbatim plan-mode prompt prefix (workspace.ts:8691), prepended
/// at send time exactly like TS: the wire never sees an unprefixed plan
/// prompt, and the prefix never becomes part of the composer draft.
pub const PLAN_PROMPT_PREFIX: &str =
    "Plan only. Describe the steps and the documents that would change. Do not request state changing tools yet.\n\n";

/// The TS verbatim plan-mode notice (workspace.ts:4366).
pub const PLAN_MODE_NOTICE: &str = "Plan mode. Prompts ask for a plan before any tool runs.";
/// The TS verbatim accept-mode notice (workspace.ts:4358).
pub const ACCEPT_MODE_NOTICE: &str = "Accept mode. Shorter edit keys, approvals stay explicit.";
/// The TS verbatim restore notice when plan mode toggles off into normal
/// (workspace.ts:4374).
pub const NORMAL_MODE_NOTICE: &str =
    "Normal mode restored. Every change and approval needs your key.";
/// The TS verbatim notice when Shift+Tab cycles into normal
/// (workspace.ts:4361). Distinct from the plan-toggle restore wording.
pub const NORMAL_MODE_CYCLE_NOTICE: &str = "Normal mode. Every change and approval needs your key.";
/// The TS verbatim restore notice when plan mode toggles back into accept
/// (workspace.ts:4372).
pub const ACCEPT_RESTORED_NOTICE: &str = "Accept mode restored. Tool approvals stay explicit.";

/// The /theme detail rows and switches. Color themes are the TS palettes
/// ported in `crate::theme`; symbol presets remain unicode/ascii because the
/// rust render has exactly two compile-time glyph sets. `current_symbols` is
/// the active preset word, `current_color` the active color-theme id.
pub enum ThemeOutcome {
    Detail(Vec<String>),
    Notice(String),
    Switch {
        color: Option<&'static str>,
        preset: Option<&'static str>,
        notice: String,
    },
    Reset {
        notice: String,
    },
    Save,
    Forget,
}

const SYMBOL_PRESETS: [&str; 2] = ["unicode", "ascii"];

fn theme_list_rows(current_color: &str, current_symbols: &str) -> Vec<String> {
    let mut rows = vec!["COLOR THEMES:".to_string()];
    for theme in crate::theme::ColorTheme::ALL {
        rows.push(format!(
            "  {} {}",
            if theme.id() == current_color {
                "▸"
            } else {
                " "
            },
            theme.id()
        ));
    }
    rows.push(String::new());
    rows.push("SYMBOL PRESETS:".to_string());
    for preset in SYMBOL_PRESETS {
        rows.push(format!(
            "  {} {}",
            if preset == current_symbols {
                "▸"
            } else {
                " "
            },
            preset
        ));
    }
    rows
}

pub fn theme_command(
    argument: Option<&str>,
    current_symbols: &str,
    current_color: &str,
) -> ThemeOutcome {
    let Some(raw) = argument else {
        let mut rows = vec![
            format!("THEME: color {current_color} | symbols {current_symbols}"),
            String::new(),
            "Usage: /theme <color|symbol> [symbol] | list | preview | reset | save | forget".to_string(),
            "The choice is client-local and holds for this session. /theme save remembers the current color palette as the launch default; /theme forget removes that saved default. NOMO_TUI_THEME and NOMO_TUI_SYMBOLS override the launch defaults.".to_string(),
            String::new(),
        ];
        rows.extend(theme_list_rows(current_color, current_symbols));
        rows.push(String::new());
        rows.push(
            "No terminal background is painted. The classic and nerd symbol presets are not available in the rust client.".to_string(),
        );
        return ThemeOutcome::Detail(rows);
    };
    let parts: Vec<&str> = raw.split_whitespace().collect();
    let sub = parts.first().copied().unwrap_or("").to_lowercase();
    if sub == "list" {
        return ThemeOutcome::Detail(theme_list_rows(current_color, current_symbols));
    }
    if sub == "reset" {
        return ThemeOutcome::Reset {
            notice: "theme and symbol preset reset to the launch defaults".to_string(),
        };
    }
    if sub == "save" || sub == "forget" {
        if parts.len() > 1 {
            return ThemeOutcome::Notice(format!("/theme {sub} takes no arguments"));
        }
        return if sub == "save" {
            ThemeOutcome::Save
        } else {
            ThemeOutcome::Forget
        };
    }
    let preview = sub == "preview";
    let requested = if preview { &parts[1..] } else { &parts[..] };
    let mut color: Option<&'static str> = None;
    let mut preset: Option<&'static str> = None;
    for word in requested {
        let word = word.to_lowercase();
        if let Some(theme) = crate::theme::ColorTheme::parse(&word) {
            color = Some(theme.id());
        } else if let Some(found) = SYMBOL_PRESETS.iter().find(|candidate| **candidate == word) {
            preset = Some(found);
        } else if matches!(word.as_str(), "classic" | "nerd") {
            // TS ships these symbol presets; the rust render has exactly two
            // compile-time glyph sets. Name the absence instead of calling a
            // known preset unknown.
            return ThemeOutcome::Notice(format!(
                "Symbol preset '{word}' is not available in the rust client. Run /theme list for unicode and ascii."
            ));
        } else {
            return ThemeOutcome::Notice(format!(
                "Unknown theme or symbol preset: {word}. Run /theme list."
            ));
        }
    }
    if color.is_none() && preset.is_none() {
        return ThemeOutcome::Notice(
            "/theme preview needs a color theme or symbol preset. Run /theme list.".to_string(),
        );
    }
    let mut applied = Vec::new();
    if let Some(color) = color {
        applied.push(format!("color {color}"));
    }
    if let Some(preset) = preset {
        applied.push(format!("symbols {preset}"));
    }
    let notice = if preview {
        format!(
            "Preview: {}. In-memory only, the rust client has no confirmation step; /theme reset restores the launch defaults.",
            applied.join(" + ")
        )
    } else if color.is_none() {
        // Keep the established symbol-only wording for compatibility with
        // the r43 PTY driver.
        format!(
            "symbol preset {} for this session",
            preset.unwrap_or_default()
        )
    } else {
        format!("{} for this session", applied.join(" + "))
    };
    ThemeOutcome::Switch {
        color,
        preset,
        notice,
    }
}

/// The digest behind `/harness approve|reject <target>`. Only a proposal that
/// was listed for this conversation qualifies, and approval needs it in full.
pub fn resolve_harness_target(
    listed: Option<&crate::protocol::WireHarnessAdmin>,
    session_id: &str,
    verb: &str,
    target: &str,
) -> Result<String, &'static str> {
    let listed = listed
        .filter(|result| result.session_id == session_id)
        .ok_or("Run /harness list first, then approve or reject by number")?;
    let item = match target.parse::<usize>() {
        Ok(number) if number >= 1 && number <= listed.items.len() => &listed.items[number - 1],
        _ => listed
            .items
            .iter()
            .find(|item| item.digest == target)
            .ok_or("No listed proposal matches, run /harness list")?,
    };
    if verb == "approve" && !item.complete {
        return Err("That proposal is too large to show here, approve it from the CLI");
    }
    Ok(item.digest.clone())
}

/// The proposal panel. Text is wrapped, never cut, to the panel width.
pub fn harness_proposal_lines(result: &crate::protocol::WireHarnessAdmin, width: usize) -> Vec<String> {
    let width = width.max(16);
    let mut rows = Vec::new();
    let mut push = |text: &str| {
        for line in text.split('\n') {
            let chars: Vec<char> = line.chars().collect();
            for chunk in chars.chunks(width) {
                rows.push(chunk.iter().collect::<String>());
            }
        }
    };
    if !result.notice.is_empty() {
        push(&result.notice);
    }
    if result.style {
        for line in result.items.iter().flat_map(|item| &item.lines) {
            push(line);
        }
        return rows;
    }
    for (index, item) in result.items.iter().enumerate() {
        push(&format!("[{}] {}", index + 1, &item.digest[..item.digest.len().min(12)]));
        for line in &item.lines {
            push(line);
        }
        if !item.complete {
            push("(cut off: approve from the CLI)");
        }
    }
    if !result.items.is_empty() {
        push("/harness approve <number> | reject <number>");
    }
    rows
}

/// The newest "Lesson proposed" row a snapshot carries, as (session, seq).
pub fn proposal_row(event: &crate::protocol::ServerEvent) -> Option<(String, u64)> {
    let crate::protocol::ServerEvent::Snapshot(snapshot) = event else {
        return None;
    };
    let page = snapshot.transcript.as_ref()?;
    page.events
        .iter()
        .rev()
        .find(|row| row.text.starts_with("Lesson proposed"))
        .map(|row| (page.session_id.clone(), row.seq))
}

/// `/harness style ...`, None when the command is something else.
fn harness_style_action(text: &str) -> Option<SlashAction> {
    let rest = text.split_once(char::is_whitespace)?.1.trim_start();
    let (word, tail) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
    if word != "style" {
        return None;
    }
    let tail = tail.trim();
    let (command, value) = tail.split_once(char::is_whitespace).unwrap_or((tail, ""));
    let value = value.trim();
    let command = match (command, value.is_empty()) {
        ("" | "status", true) => "status",
        ("add", false) => "add",
        ("start", true) => "start",
        ("use", true) => "use",
        ("off", true) => "off",
        ("clear", true) => "clear",
        _ => {
            return Some(SlashAction::Notice(
                "Use /harness style, or style add <text>, start, use, off, clear".to_string(),
            ))
        }
    };
    Some(SlashAction::HarnessStyle {
        command,
        value: (!value.is_empty()).then(|| value.to_string()),
    })
}
