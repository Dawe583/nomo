//! NOMO production Rust TUI client.
//!
//! Transport: versioned R0 NDJSON protocol over stdio pipes. Server messages
//! arrive on stdin, client intents leave on stdout. The terminal UI renders
//! to `/dev/tty` (stderr fallback) and never writes escape sequences to
//! stdout, so the protocol stream stays clean NDJSON.
//!
//! Keys (outside the composer):
//!   q               quit
//!   Ctrl+C / Ctrl+D cancel the active run; with no run, press twice
//!                   within 800 ms to exit (the TypeScript signalQuitAction)
//!   Esc             cancel the active run when no overlay owns it
//!   Type directly in Chat. Esc enters navigation, Enter returns to writing.
//!   s               stop the active run (run.stop)
//!   [ / ]           cycle sessions (session.select)
//!   o               sessions browser: sections, filter, inspector
//!   Ctrl+P          command palette (wire palette commands)
//!   P               reopen a pending project-access confirmation
//!   m               model browser, filter, navigate, Enter sets the default
//!                   model for NEW sessions (never mutates the running one);
//!                   the footer shows `next: <id>` while it differs
//!   u               token activity panel, session-scoped usage records off
//!                   the wire usage surface; absent metrics print n/a and
//!                   unmeasured totals say so, never fabricated zeros; panel
//!                   state resets when the session changes
//!   R               runs panel, workspace-scoped run states with the
//!                   deriveRunState glyph per row, unmeasured progress or
//!                   duration honestly absent, never zero; reconcile-required
//!                   rows are flagged prominently because their outcome was
//!                   never confirmed. R or Esc closes; j/k scroll inside
//!   h               health panel, workspace-scoped subsystem verdicts
//!                   with the summary before the rows; unmeasured and
//!                   unknown never paint as ok. h or Esc closes
//!   T               tools panel, the session-scoped tool catalog with
//!                   schemas: rows grouped by source with klass marking,
//!                   j/k move the selection cursor, Enter expands the
//!                   schema (truncated schemas say so in words, never
//!                   partial JSON), Up/Down/PgUp/PgDn scroll. Session-
//!                   scoped, resets on session change. T or Esc closes
//!   M               memory panel, workspace-scoped memory counts plus the
//!                   largest conversations; absence prints honest wording,
//!                   never zeros. M or Esc closes; j/k scroll inside
//!   C               context panel, session-scoped context facts like the
//!                   usage panel: optional numerics print unknown, never
//!                   zero; resets on session change. C or Esc closes
//!   Y               policy panel, workspace-scoped connector consent;
//!                   /policy and /permissions open the same surface exactly
//!                   like the TS redirect. Y or Esc closes
//!   J               projects panel, workspace-scoped project rows newest
//!                   first with the honest total. J or Esc closes
//!   l               ledger evidence panel, workspace chains with
//!                   verification-output counts and bounded record rows;
//!                   workspace-scoped, so it survives session switches
//!   D               documents panel, managed workspace documents and
//!                   operation history with diff previews; session-scoped,
//!                   resets on session change. Uppercase because lowercase d
//!                   denies approval holds. Inside the panel: j/k move an
//!                   operation selection cursor (Up/Down/PgUp/PgDn still
//!                   scroll), u requests an undo preview for the selected
//!                   operation, and the confirmation overlay's y applies it
//!                  , the server re-verifies the preview digest before
//!                   anything mutates
//!   S               searchable settings and choice lists. Enter confirms,
//!                   Esc returns. Profiles and review models are shared,
//!                   appearance changes apply to this client only.
//!   /               search the retained transcript window; Enter runs it,
//!                   n/N jump next/previous match, Esc clears; hit rows get a
//!                   gutter marker glyph
//!   mouse wheel     scrolls the transcript three rows per notch (also while
//!                   the composer is open); scrolls browser and help content
//!                   while those panels are open
//!   a / d           approve / deny the first pending approval hold
//!   Up/Down k/j     scroll one row
//!   PgUp/PgDn       scroll one page
//!   g/Home G/End    oldest / newest transcript
//!   mouse wheel     scroll three rows
//!
//! Keys (inside the composer):
//!   Enter           submit: prompt.submit when a session exists,
//!                   session.create otherwise, always with a fresh
//!                   idempotency key; empty prompts never emit
//!   Ctrl+J / Alt+Enter / Shift+Enter / Ctrl+Enter
//!                   insert a newline; backslash+Enter continues at buffer end
//!   Esc / Ctrl+C    close the composer without submitting
//!   Left/Right/Home/End, Backspace/Delete, Ctrl+A/E  editing
//!   Alt+Left/Right or Ctrl+Left/Right, Alt+B/F
//!                   move by punctuation-aware words
//!   Ctrl+W / Alt+D  backward rubout to whitespace / forward word kill
//!   Ctrl+U / Ctrl+K kill to prompt start / line end; repeated same-direction
//!                   kills accumulate in the 16-entry ring
//!   Ctrl+Y / Alt+Y  yank the newest kill / rotate the last yank older
//!   Ctrl+_ or Ctrl+- / Ctrl+Shift+Z
//!                   undo / redo the single-slot edit snapshot
//!   Ctrl+T          transpose characters within the current line
//!   Ctrl+] / Ctrl+Alt+] then a printable key
//!                   jump forward / backward to that character
//!   Up/Down         vertical movement; prompt history while empty or
//!                   still holding the unedited recalled entry
//!   Ctrl+Up/Down    previous / next blank-line-separated paragraph
//!   bracketed paste inserts at the cursor
//!   Alt+Shift+C     copy the draft: OS clipboard first, OSC52 terminal
//!                   fallback; the outcome notice rides the notice band
//!   Ctrl+Q          queue the draft while a run is active, one maximum
//!
//! Slash commands (composer submits starting with / are intercepted before
//! any intent is created, they never reach the model):
//!   /new /clear   arm fresh start: next plain prompt creates a new session
//!   /sessions     open the sessions browser  /approvals  approvals panel
//!   /stop         stop the active run       /bottom     scroll to the tail
//!   /chat         close every panel         /help       open help
//!   /status       status detail overlay     /cost /usage  usage overlay
//!   /ledger       ledger evidence overlay (same surface as the l key)
//!   /runs         runs overlay (same surface as the R key)
//!   /health       health overlay (same surface as the h key)
//!   /tools [TEXT] tools overlay (same surface as the T key); the optional
//!                 argument filters rows client-side over name, description
//!                 and source, never a wire change
//!   /memory       memory overlay (same surface as the M key)
//!   /context      context overlay (same surface as the C key)
//!   /policy       policy overlay (same surface as the Y key); /permissions
//!                 redirects to the exact same surface, the TS parity
//!   /projects     projects overlay (same surface as the J key)
//!   /project ID   client-local project selection for NEW sessions only,
//!                 rides only into the next session.create; /project off
//!                 clears, bare /project reports the selection honestly
//!   /agent ID     same shape as /project, selecting the agent profile
//!   /documents    documents overlay (same surface as the D key)
//!   /undo         documents overlay plus guidance, select an operation
//!                 with j/k, then u for its undo preview
//!   /settings     settings overlay, or /settings key value to write a
//!                 setting directly, the server validates against the
//!                 registry ranges, never a clamp
//!   /rename T     rename the active session (free text verbatim)
//!   /archive      archive the active session, no confirmation, the TS
//!                 semantics exactly; the browser opens at acceptance
//!   /compact      compact the active session's context: confirmation with
//!                 the drift-checked tail seq, y applies, anything else
//!                 cancels
//!   /share        page in the complete transcript, preview the redacted
//!                 share document, then y applies the digest-confirmed
//!                 server-side export and n or Esc cancels
//!   /retry [SEQ]  branch at the target seq (bare: the newest user event)
//!                 then confirm the retry prompt against the child: y
//!                 sends the fixed TS prompt with a fresh key, n or Esc
//!                 declines and the branch stays, the TS outcome exactly
//!   /model        open the model browser; /model exact-id sets directly
//!   /exit /quit   quit
//! Unknown /xxx commands render an honest notice and are never sent to the
//! model. A bare / inside the composer is legitimate text and submits
//! normally, outside the composer, / opens transcript search instead.
//!
//! Project access: when the snapshot carries a projectOffer the
//! confirmation panel opens automatically (nothing else open). y emits
//! project.decide confirmed, n refused, exactly once, no idempotency key;
//! Esc dismisses without deciding (latched per root so it never loops), P
//! reopens while the offer is pending. The client never invents offer
//! state: no wire offer, no panel.
//!
//! Panics are captured by a hook installed before raw mode: TerminalGuard
//! unwinds first (terminal restores), then the exit path prints the panic
//! to stderr.
//!
//! Known cosmetic limits, documented rather than hidden (reviewed
//! 2026-12-02, both P3):
//! - Rust format width specifiers count characters, not terminal cells, so
//!   CJK text in panel summaries can misalign a padded column. Panels
//!   re-fit every row through the cell-aware fit path before painting, so
//!   the frame geometry itself never breaks; the misalignment is visual
//!   only, inside the panel's own padding.
//! - The documents panel filter is client-local; the selection-scroll
//!   follow uses unfiltered row indices, so scroll-follow can point one
//!   row off while a filter is active. Selection correctness is unaffected
//!   and clearing the filter realigns immediately.
//!
//! Sessions browser (key o, /sessions, bare /resume): the TS sessions-tab
//! tree mirrored client-locally. Sections in the operator's question order
//! active, attention, children, archived; pinned conversations lead inside
//! every section and the wire order survives otherwise because the wire
//! carries no per-session timestamps. Up/Down or Ctrl+P/N move the cursor,
//! printable characters narrow the list exactly like the TS type-to-filter,
//! Enter folds a heading or inspects a conversation and opens it in Chat on
//! the second press, g folds the section under the cursor, [ and ] jump
//! section headings, Esc walks inspector then filter then panel closed.
//! The simple picker this replaces was fully subsumed: move, Enter-select
//! and Esc all exist here with strictly more information on every row.
//! While open the browser captures every key: the composer cannot open
//! and q does not quit.
//!
//! Scrollback paging: scrolling up to the oldest retained transcript row
//! while the server reports hasMore emits one in-flight transcript.page
//! intent for nextBeforeSeq; a page is never requested twice. Paged rows
//! prepend into the transcript deduplicated by seq. Because the scroll
//! offset is measured from the bottom, prepending older rows and dropping
//! capped rows at the head can never move the content under the viewport ,
//! only live tail appends need anchoring, and those are tracked exactly.
//!
//! Environment:
//!   NOMO_TUI_TYPE_TO_COMPOSE=0  `i` or Enter opens the composer, other keys are shortcuts
//!   NOMO_TUI_SYMBOLS=ascii   ASCII glyphs (default unicode)
//!   NOMO_TUI_THEME=<name>    color palette (default, paper, dark,
//!                            high-contrast, solarized-light, solarized-dark,
//!                            omp, prime)
//!   NOMO_TUI_COLOR=0         no foreground color, wins over every other flag
//!   NO_COLOR                 no foreground color unless FORCE_COLOR is set
//!                            (role emphasis degrades to bold/dim modifiers)

mod charts;
mod clipboard;
mod connect;
mod draft_store;
mod icons;
mod ledger;
mod markdown;
mod motion;
pub mod mouse_selection;
mod pet;
mod preferences;
mod protocol;
pub mod rail;
mod render;
mod search;
mod share;
mod slash;
mod state;
#[cfg(test)]
mod tests;
mod theme;
mod review;
mod views;
mod orbit;
mod patch_reader;
pub mod toast;

use crossterm::{
    event::{
        self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
        Event, KeyCode, KeyEventKind, KeyModifiers, KeyboardEnhancementFlags, MouseButton,
        MouseEventKind, PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
    },
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use ratatui::{backend::CrosstermBackend, Terminal};
use std::borrow::Cow;
use std::io::{BufRead, BufReader, Write};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use protocol::{
    approval_decide_intent, next_idempotency_key, parse_server_line, project_decide_intent,
    prompt_submit_intent, run_stop_intent, session_compact_intent, session_create_intent,
    session_export_intent, session_patch_intent, session_select_intent, settings_patch_intent,
    transcript_page_intent, undo_intent, undo_preview_intent, ServerLine,
};
use render::{
    anchored_scroll, body_budget_with_bands_and_draft, draw_lines, help_rows, history_active,
    history_down, history_up, line_index_of_seq, overlay_approvals_panel, overlay_compact_panel,
    overlay_compact_result, overlay_detail_panel, overlay_help_panel, overlay_model_panel,
    overlay_palette_panel, overlay_project_panel, overlay_retry_panel, overlay_revoke_panel,
    overlay_undo_panel, symbols_from_env, ApprovalsPanel, Composer, FrameOptions, PalettePanel,
    RevokeConfirmation, UndoConfirmation,
};
use slash::SlashAction;
use state::ClientState;

const APPROVAL_OPERATOR: &str = "tui-rust-operator";
fn recovery_confirmation(message: &str, keep: bool, width: usize, symbols: &render::Symbols) -> Vec<String> {
    let path = message.lines().nth(1).unwrap_or_default();
    if message.starts_with("RESULT ") {
        return project_review_rows(&format!("APPLY REVIEWED RESULT · ENTIRE BATCH\n{path}"), width, symbols, false);
    }
    if let Some(block) = message.lines().skip(1).find(|line| line.starts_with("BLOCK ")) {
        let action = if keep { "KEEP CURRENT BLOCK" } else { "RESTORE BACKUP BLOCK" };
        return project_review_rows(&format!("{action}\n{block}\n{path}"), width, symbols, false);
    }
    let action = if keep {
        "KEEP CURRENT   ·   Preserve this version, including any deletion."
    } else {
        "RESTORE BACKUP   ·   Replace this file with its pre-batch version."
    };
    project_review_rows(&format!("{action}\n\n{path}"), width, symbols, false)
}

fn project_review_rows(
    message: &str,
    columns: usize,
    symbols: &render::Symbols,
    actionable: bool,
) -> Vec<String> {
    let width = 100.min(columns.saturating_sub(6)).saturating_sub(2).max(1);
    let mut rows = Vec::new();
    for line in message.split('\n') {
        let mut safe = String::new();
        for ch in line.chars() {
            if ch.is_control() || matches!(ch, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}') {
                safe.extend(ch.escape_default());
            } else {
                safe.push(ch);
            }
        }
        rows.extend(render::wrap_cells(&safe, width, symbols));
    }
    if actionable {
        rows.extend(render::wrap_cells("E  Neovim   D  Interactive diff", width, symbols));
        rows.extend(render::wrap_cells(
            "c  Compose feedback   A  Apply to original project   Esc  Cancel",
            width,
            symbols,
        ));
    }
    rows
}

const HISTORY_CAP: usize = 100;

enum HistoryOwner {
    Session(String),
    Creating { key: String, from: String },
}

/// One bounded ring of local input. Session views borrow only their own
/// entries; switching never copies transcript text into the composer.
#[derive(Default)]
struct PromptHistory(std::collections::VecDeque<(HistoryOwner, String)>);

impl PromptHistory {
    fn push(&mut self, owner: HistoryOwner, prompt: String) {
        if self.0.len() == HISTORY_CAP {
            self.0.pop_front();
        }
        self.0.push_back((owner, prompt));
    }

    fn for_session(&self, id: &str) -> Vec<&str> {
        self.0
            .iter()
            .filter_map(|(owner, text)| match owner {
                HistoryOwner::Session(session) if session == id => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }

    // session.create publishes the new projection before its keyed
    // acknowledgement. Never guess a destination on refusal or mismatch.
    fn resolve_creation(&mut self, key: &str, state: Option<&ClientState>) {
        self.0.retain_mut(|(owner, prompt)| {
            let HistoryOwner::Creating { key: pending, from } = owner else {
                return true;
            };
            if pending != key {
                return true;
            }
            let Some(app) = state else { return false };
            if !app.has_active_session()
                || app.session_id == *from
                || !app.transcript.iter().any(|row| {
                    row.kind == "user"
                        && (row.text == *prompt
                            || row.text.strip_prefix(slash::PLAN_PROMPT_PREFIX)
                                == Some(prompt.as_str()))
                })
            {
                return false;
            }
            *owner = HistoryOwner::Session(app.session_id.clone());
            true
        });
    }
}

/// The catalog one picker frame sees. Session scope restricts the wire
/// catalog to the provider that created the session (TS
/// workspace-runner.ts:2591); default scope is the full catalog. Paint and
/// input both call this, so the rows they act on can never diverge.
fn picker_catalog<'a>(
    app: &'a ClientState,
    panel: &render::ModelPicker,
) -> Cow<'a, [protocol::WireProviderCatalog]> {
    let full = app.model_catalog.as_deref().unwrap_or(&[]);
    if panel.scope == render::ModelPickerScope::Session {
        let provider_id = app
            .sessions
            .iter()
            .find(|row| row.id == app.session_id)
            .and_then(|row| row.provider.as_deref());
        Cow::Owned(render::session_scoped_catalog(full, provider_id))
    } else {
        Cow::Borrowed(full)
    }
}

fn conversation_picker(app: &ClientState, fresh: bool) -> render::ModelPicker {
    let full = app.model_catalog.as_deref().unwrap_or(&[]);
    if app.has_active_session() && !fresh {
        let provider = app.sessions.iter().find(|row| row.id == app.session_id)
            .and_then(|row| row.provider.as_deref());
        let scoped = render::session_scoped_catalog(full, provider);
        render::ModelPicker::for_catalog(render::ModelPickerScope::Session, &scoped, &app.model)
    } else {
        render::ModelPicker::for_catalog(render::ModelPickerScope::Default, full,
            app.pending_model.as_deref().unwrap_or(&app.model))
    }
}

fn effort_rows(index: usize) -> Vec<String> {
    let labels = ["Provider default", "Low", "Medium", "High", "Enable thinking", "Disable thinking"];
    let mut rows: Vec<_> = labels.iter().enumerate()
        .map(|(i, label)| format!(" {}  {}", if i == index { ">" } else { " " }, label))
        .collect();
    rows.push("Up/Down   Enter apply   Esc cancel".into());
    rows.push("Options depend on provider and model.".into());
    rows
}

fn send_effort(out: &mut impl Write, id: &str, index: usize,
    pending: &mut std::collections::HashMap<String, SessionPatchKind>
) -> Result<(), Box<dyn std::error::Error>> {
    let value = slash::EFFORTS[index];
    let patch = match value {
        "enabled" | "disabled" => serde_json::json!({"reasoning":{"mode":value}}),
        _ => serde_json::json!({"effort":value}),
    };
    let key = next_idempotency_key();
    let line = session_patch_intent(id, patch.as_object().unwrap(), &key);
    if line.is_some() { pending.insert(key, SessionPatchKind::Effort); }
    emit(out, line)
}

enum Input {
    Event(protocol::ServerEvent),
    Malformed,
    /// Envelope version other than 1: the client must exit cleanly.
    VersionMismatch(u64),
    /// Server closed its pipe; nothing more can ever arrive.
    ServerGone,
}

/// Open the terminal for UI output. `/dev/tty` keeps escape sequences off
/// the stdout protocol pipe; stderr is the fallback when `/dev/tty` is
/// unavailable (some service managers), since stderr is never protocol data.
#[cfg(unix)]
fn open_ui_output() -> Result<Box<dyn Write + Send>, Box<dyn std::error::Error>> {
    match std::fs::OpenOptions::new().write(true).open("/dev/tty") {
        Ok(tty) => Ok(Box::new(tty)),
        Err(_) => Ok(Box::new(std::io::stderr())),
    }
}

#[cfg(not(unix))]
fn open_ui_output() -> Result<Box<dyn Write + Send>, Box<dyn std::error::Error>> {
    Ok(Box::new(std::io::stderr()))
}

/// Whether this process has a terminal it can own. On unix the client writes
/// to `/dev/tty`, so that handle is the authority: a CI runner without a
/// controlling terminal fails the open and is non-interactive exactly like
/// the TS `isTTY` gate.
#[cfg(unix)]
fn ui_tty_available() -> bool {
    use std::os::unix::io::AsRawFd;
    match std::fs::OpenOptions::new().write(true).open("/dev/tty") {
        Ok(tty) => unsafe { libc::isatty(tty.as_raw_fd()) == 1 },
        Err(_) => false,
    }
}

#[cfg(not(unix))]
fn ui_tty_available() -> bool {
    use crossterm::tty::IsTty;
    std::io::stderr().is_tty()
}

/// Restores the terminal no matter which exit path unwinds past it.
// ---------------------------------------------------------------------------
// Panic capture
// ---------------------------------------------------------------------------
//
// A panic inside the UI loop unwinds through TerminalGuard's Drop, so the
// terminal restores, but the panic text would vanish into the alternate
// screen. The hook (installed before raw mode) records payload + location
// here; the normal exit path prints it AFTER restore, where the operator
// can actually read and copy it. Cargo.toml has no `panic = "abort"` ,
// unwinding is what makes guard Drop run at all.
static PANIC_CAPTURE: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// Pure formatting extracted for testing: mirrors what the hook records.
fn format_panic(payload: Option<&str>, location: Option<(&str, u32, u32)>) -> String {
    let message = payload.unwrap_or("unknown panic");
    match location {
        Some((file, line, column)) => format!("{message} at {file}:{line}:{column}"),
        None => message.to_string(),
    }
}

fn record_panic(text: String) {
    if let Ok(mut slot) = PANIC_CAPTURE.lock() {
        if slot.is_none() {
            *slot = Some(text);
        }
    }
}

fn take_panic() -> Option<String> {
    PANIC_CAPTURE.lock().ok().and_then(|mut slot| slot.take())
}

fn install_panic_hook() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let payload = info
            .payload()
            .downcast_ref::<&str>()
            .map(|text| (*text).to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned());
        let location = info
            .location()
            .map(|at| (at.file(), at.line(), at.column()));
        record_panic(format_panic(payload.as_deref(), location));
        // The default hook still runs: when the panic happens before the
        // alternate screen exists, stderr output is the only honest trace.
        default_hook(info);
    }));
}

fn suspend_editor_tty() -> Result<(), Box<dyn std::error::Error>> {
    let mut out = open_ui_output()?;
    execute!(out, DisableBracketedPaste, DisableMouseCapture, PopKeyboardEnhancementFlags, LeaveAlternateScreen)?;
    Ok(disable_raw_mode()?)
}

struct TerminalGuard;

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        if let Ok(mut out) = open_ui_output() {
            let _ = execute!(
                out,
                DisableBracketedPaste,
                DisableMouseCapture,
                PopKeyboardEnhancementFlags,
                LeaveAlternateScreen
            );
        }
    }
}

/// The compact confirmation's lifecycle: which session, the tail seq the
/// operator last saw, whether the intent is already away.
/// Recovery interaction state: plan review, apply in flight, outcome, and
/// the status read surface. The overlay renders from these fields exactly
/// like the undo confirmation does, one session owns it, a switch drops it.
struct RecoveryState {
    session_id: String,
    job_id: String,
    /// The confirmed plan digest, the drift-checked identity of what the
    /// operator approved. Present once the plan result lands.
    plan_digest: Option<String>,
    plan: Option<crate::protocol::WireRecoveryPlan>,
    outcome: Option<crate::protocol::WireRecoveryOutcome>,
    status: Option<crate::protocol::WireRecoveryStatus>,
    /// Apply in flight: keys are captured and never interpreted.
    in_flight: bool,
    /// Read-only mode (/recovery), no apply keys exist there.
    read_only: bool,
}

struct CompactState {
    session_id: String,
    confirmed_tail_seq: u64,
    label: String,
    in_flight: bool,
}

// Crossterm's Unix reader checks queued keys before its resize signal pipe.
// Check for ANY waiting event without taking it from the eventual dispatcher;
// a stale review must not approve through a coalesced same-size round trip.
fn compact_can_confirm_at(size: (u16, u16)) -> std::io::Result<bool> {
    Ok(!event::poll(Duration::from_millis(8))?
        && crossterm::terminal::size().is_ok_and(|actual| actual == size))
}

/// The /share flow's lifecycle: paging reads the complete transcript in
/// through the transcript.page wire pair before anything is built (the
/// digest must cover everything the server would export, and the client's
/// retained 2000-row window may be smaller than the server's trimmed
/// view), the confirmation then reviews the byte-exact redacted document.
/// One session owns it; a session switch invalidates the assembly. Events
/// arriving mid-share drift the digest: the server refuses honestly.
enum SharePhase {
    /// Paging the complete transcript in: events are the raw wire rows,
    /// deduplicated by seq because overlapping pages can repeat rows.
    Paging {
        events: Vec<crate::protocol::WireTranscriptEvent>,
        next_before: Option<u64>,
        deadline_ms: u64,
        /// The initial retained window was partial (hasMore): the overlay
        /// gains the honest retained-window line.
        retained_window: bool,
    },
    /// The assembled document under review: document bytes are the exact
    /// serialization the server would write, the digest sha256 over them.
    Confirm {
        document: crate::share::ShareDocument,
        digest: String,
        retained_window: bool,
        in_flight: bool,
    },
}

struct ShareState {
    session_id: String,
    phase: SharePhase,
}

/// The retry confirmation overlay's lifecycle: the child session it
/// confirms against and the send key minted when the overlay appeared.
/// The key never outlives the overlay, exactly like the TS randomUUID
/// captured in the confirmation closure.
struct RetryOverlayState {
    child_session_id: String,
    send_key: String,
}

/// What a pending session.patch was for, the acceptance notice differs
/// honestly: a rename echoes the title, an archive opens the browser.
#[derive(Clone, Copy, PartialEq, Eq)]
enum SessionPatchKind {
    Effort,
    Rename,
    Archive,
}

/// Emit one settings patch intent: one key, the raw value converted to
/// number for numeric rows or passed as string for selections. Numeric
/// conversion failure is honest client-side: nothing sent, None returned
/// so the caller can name the problem. The idempotency key is registered
/// in-flight so the outcome correlates to a notice.
fn emit_settings_patch(
    out: &mut impl Write,
    pending: &mut std::collections::HashSet<String>,
    key: &str,
    numeric: bool,
    raw: &str,
) -> Result<Option<String>, Box<dyn std::error::Error>> {
    let mut patch = serde_json::Map::new();
    if numeric {
        let value: f64 = match raw.trim().parse() {
            Ok(value) => value,
            Err(_) => return Ok(Some(format!("{raw} is not a number, nothing sent"))),
        };
        if !value.is_finite() {
            return Ok(Some(format!("{raw} is not a finite number, nothing sent")));
        }
        // Integer-valued input rides as an integer literal: 8192.0 IS 8192,
        // and the canonical form keeps the wire honest to what the operator
        // typed. Non-integral values keep their exact float.
        let json_value = if value.fract() == 0.0 && value.abs() < 9.007_199_254_740_992e15 {
            serde_json::Value::from(value as i64)
        } else {
            serde_json::Value::from(value)
        };
        patch.insert(key.to_string(), json_value);
    } else {
        patch.insert(key.to_string(), serde_json::Value::String(raw.to_string()));
    }
    let key_out = next_idempotency_key();
    let line = settings_patch_intent(&patch, &key_out);
    match line {
        Some(line) => {
            out.write_all(line.as_bytes())?;
            out.write_all(b"\n")?;
            out.flush()?;
            pending.insert(key_out);
            Ok(None)
        }
        None => Ok(Some(
            "the patch intent would not validate, nothing sent".to_string(),
        )),
    }
}

/// Emit one preset intent: the level name alone, through the same
/// settings.patch the panel edits ride. The server owns the values, expands
/// the level, and refuses an unknown one by name.
fn emit_preset_patch(
    out: &mut impl Write,
    pending: &mut std::collections::HashSet<String>,
    level: &str,
) -> Result<Option<String>, Box<dyn std::error::Error>> {
    if !slash::HARNESS_PRESET_LEVELS.contains(&level) {
        return Ok(Some(format!(
            "/preset {level}: unknown level. Known: {}",
            slash::HARNESS_PRESET_LEVELS.join(", ")
        )));
    }
    let mut patch = serde_json::Map::new();
    patch.insert(
        "preset".to_string(),
        serde_json::Value::String(level.to_string()),
    );
    let key_out = next_idempotency_key();
    let line = settings_patch_intent(&patch, &key_out);
    match line {
        Some(line) => {
            out.write_all(line.as_bytes())?;
            out.write_all(b"\n")?;
            out.flush()?;
            pending.insert(key_out);
            Ok(None)
        }
        None => Ok(Some(
            "the patch intent would not validate, nothing sent".to_string(),
        )),
    }
}

/// Emit one export intent. The server writes host-side with the TS
/// discipline; the client only ever displays the reported path.
fn emit_export(
    out: &mut impl Write,
    pending: &mut Option<String>,
    kind: &str,
    session_id: &str,
    document_path: Option<&str>,
    confirmed_share_digest: Option<&str>,
) -> Result<Option<String>, Box<dyn std::error::Error>> {
    if pending.is_some() {
        return Ok(Some("an export is already in flight".to_string()));
    }
    let key_out = next_idempotency_key();
    match session_export_intent(
        kind,
        session_id,
        document_path,
        confirmed_share_digest,
        &key_out,
    ) {
        Some(line) => {
            out.write_all(line.as_bytes())?;
            out.write_all(b"\n")?;
            out.flush()?;
            *pending = Some(key_out);
            Ok(None)
        }
        None => Ok(Some(
            "the export intent would not validate, nothing sent".to_string(),
        )),
    }
}

/// Emit the staged decision for the highlighted hold with the typed reason
/// (empty reason is omitted, never sent as an empty string), then close the
/// reason line back to the panel.
fn decide_with_reason(
    out: &mut impl Write,
    panel: &mut ApprovalsPanel,
    pending: &[&crate::protocol::WireApproval],
    decision: &str,
    typed: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    let typed = typed.trim();
    if let Some(hold) = pending.get(panel.selected) {
        let line = approval_decide_intent(
            &hold.hold_id,
            decision,
            APPROVAL_OPERATOR,
            (!typed.is_empty()).then_some(typed),
        );
        emit(out, line)?;
    }
    panel.reason = None;
    Ok(())
}

fn now_millis() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

/// One operator-visible outcome with two homes, exactly the TypeScript
/// `announce` (workspace.ts:4473-4494): the one-line notice band, which the
/// next event overwrites, plus the transient toast stack, so an event that
/// matters after the operator looks away is not lost. The id is stable per
/// event kind, so repeating the event updates the existing toast rather
/// than stacking a new one. Tone decides the lifetime exactly like TS:
/// danger and pending are sticky (ttl 0) because an event the operator has
/// to act on must not time out while they look at something else; every
/// other tone lives the default four seconds.
///
/// Which outcomes earn the second home follows the five TS production
/// precedents (saved, undo-done, run-stop-requested, cancel-failed,
/// refresh-failed): consequential ASYNCHRONOUS operational outcomes -
/// completions, acceptances and refusals that arrive over the wire after
/// the operator's keystroke, plus stale or impossible async answers. Pure
/// keystroke feedback (validation, cancellations by the operator, mode
/// guidance) stays notice-only exactly like the TS `ui.notice` sites.
macro_rules! announce {
    ($notice:ident, $toasts:ident, $id:expr, $kind:expr, $message:expr) => {{
        let message: String = $message;
        let kind = $kind;
        let ttl: i64 = match kind {
            crate::toast::ToastKind::Danger | crate::toast::ToastKind::Pending => 0,
            _ => -1,
        };
        $toasts.push($id, kind, message.clone(), now_millis(), ttl);
        $notice = Some(message);
    }};
}

fn emit(stdout: &mut impl Write, line: Option<String>) -> Result<(), Box<dyn std::error::Error>> {
    if let Some(line) = line {
        stdout.write_all(line.as_bytes())?;
        stdout.write_all(b"\n")?;
        stdout.flush()?;
    }
    Ok(())
}

/// run.stop has no acknowledgement. A successful write proves only that
/// the request was sent; the workbench projection supplies the outcome.
fn request_stop(
    stdout: &mut impl Write,
    app: &ClientState,
    columns: u16,
) -> Result<String, Box<dyn std::error::Error>> {
    if let Some(message) = slash::stop_refusal(app) {
        return Ok(message.to_string());
    }
    let Some(line) = run_stop_intent(&app.session_id) else {
        return Ok("Stop not sent. Select a session.".to_string());
    };
    emit(stdout, Some(line))?;
    let full = "Stop requested. A dispatched tool may still complete. Check /runs.";
    let width = columns as usize;
    let notice = if app.status == "queued" {
        "Stop requested. Check /runs."
    } else if width > full.len() + 2 * render::chat_panel_margin_x(width) {
        full
    } else {
        "Stop requested. Tools may finish."
    };
    // Keep the entire first sentence if the caveat would be cut mid-word.
    let room = width.saturating_sub(1 + 2 * render::chat_panel_margin_x(width));
    Ok(if notice.len() <= room {
        notice
    } else {
        "Stop requested."
    }
    .to_string())
}

/// Wrapped line contribution of rows appended at the tail. Assistant rows
/// use the markdown pipeline so anchoring math matches what is painted;
/// other roles use the plain legacy wrap. Empty rows contribute nothing.
fn tail_growth(rows: &[state::TranscriptRow], width: usize, symbols: &render::Symbols) -> usize {
    rows.iter()
        .filter(|row| !row.text.trim().is_empty())
        .map(|row| {
            if row.kind == "assistant" {
                // The same row construction the frame uses, table layout
                // and quote gutters included, so anchor math counts exactly
                // what the renderer will paint. Style choice is irrelevant
                // to counts, so the default label style is honest here.
                render::assistant_event_rows(
                    Some(row.seq),
                    &row.kind,
                    &row.text,
                    width,
                    symbols,
                    ratatui::style::Style::default(),
                )
                .len()
            } else {
                render::wrap_words(&format!("{} {}", row.kind, row.text), width, symbols).len()
            }
        })
        .sum()
}

/// Truncate to at most `max` UTF-16 units, the wire's length unit. Rust
/// strings are UTF-8, so a codepoint walk carrying the unit budget is the
/// honest conversion; astral characters cost two units each and never
/// split.
fn take_utf16_units(text: &str, max: usize) -> String {
    let mut units = 0usize;
    let mut end = text.len();
    for (index, ch) in text.char_indices() {
        let cost = ch.len_utf16();
        if units + cost > max {
            end = index;
            break;
        }
        units += cost;
    }
    text[..end].to_string()
}

/// Composer draft rows at this terminal size: one when the composer is
/// closed, otherwise the wrapped+capped count the frame assembly uses, so
/// scroll math and paint never disagree while a draft grows.
fn draft_rows_for(composer: &Option<Composer>, columns: usize, rows: usize) -> usize {
    composer.as_ref().map_or(1, |buffer| {
        render::composer_draft_rows(&buffer.text, columns, rows)
    })
}

/// The key the open composer's text belongs to in the draft store, exactly
/// the TypeScript `ui.sessionId ?? "new"` rule: the pre-session composer
/// uses the literal `new`, every real session its own id, so one
/// conversation's words can never leak into another.
fn draft_key_for(app: &ClientState) -> String {
    if app.has_active_session() {
        app.session_id.clone()
    } else {
        crate::draft_store::NEW_SESSION_KEY.to_string()
    }
}

/// Write one keyed draft entry through the session-oriented store API: the
/// key round-trips because `key_for` is the identity on real session ids
/// and collapses only the pre-session composer to `new`.
fn draft_set_keyed(store: &mut crate::draft_store::DraftStore, key: &str, value: String) {
    if key == crate::draft_store::NEW_SESSION_KEY {
        store.set(None, value);
    } else {
        store.set(Some(key), value);
    }
}

/// Input and resize use the exact transcript slice the previous frame
/// painted. Optional bands, including the NIB reaction, are resolved only
/// after header placement, tool priority and wrapping are known.
#[derive(Default)]
struct ChatViewport {
    visible: bool,
    offset: usize,
    max_scroll: usize,
    page: usize,
    anchor: Option<ResizeAnchor>,
    search: Option<u64>,
}

impl ChatViewport {
    fn at_oldest(&self) -> bool {
        self.visible && self.offset >= self.max_scroll
    }

    fn capture(
        &self,
        app: &ClientState,
        width: usize,
        symbols: &render::Symbols,
        theme: theme::UiTheme,
        cache: &mut render::MarkdownCache,
    ) -> Option<ResizeAnchor> {
        if self.offset == 0 || self.anchor.is_some() {
            return None;
        }
        let lines = render::transcript_rich_lines_cached(app, width, symbols, theme, cache);
        ResizeAnchor::capture(&lines, self.max_scroll, self.offset)
    }

    fn paint(
        &mut self,
        columns: usize,
        rows: usize,
        app: &ClientState,
        options: &FrameOptions,
        cache: &mut render::MarkdownCache,
        growth: usize,
    ) -> Vec<render::FrameRow> {
        self.visible = options.chat_base_visible;
        render::frame_lines_impl(
            columns,
            rows,
            app,
            options,
            Some(cache),
            |lines, page, offset| {
                // An overlay can hide NIB and temporarily fit the entire
                // transcript. Do not let a covered frame put a reader at End.
                let max = lines.len().saturating_sub(page);
                if !self.visible && offset > 0 {
                    self.offset = anchored_scroll(0, growth, offset, usize::MAX);
                    self.max_scroll = lines.len().saturating_sub(self.page);
                    // Preview a resize behind the overlay without consuming
                    // the source anchor, even when every row currently fits.
                    return self
                        .anchor
                        .as_ref()
                        .and_then(|a| a.restore(lines, max))
                        .unwrap_or(self.offset);
                }
                let resized = self.anchor.take().and_then(|a| a.restore(lines, max));
                let position = if let Some(seq) = self.search.take() {
                    // A new match notice changes the available height itself.
                    line_index_of_seq(lines, seq)
                        .map(|line| search::scroll_to_line(lines.len(), page, line))
                        .unwrap_or(0)
                } else if let Some(restored) = resized {
                    // The projected rows already include any simultaneous append.
                    restored
                } else {
                    // Preserve the first visible row across band/draft changes.
                    // Offset zero must always follow the tail.
                    let at = anchored_scroll(0, growth, offset, lines.len());
                    if at == 0 {
                        0
                    } else {
                        (at + self.page).saturating_sub(page).min(max)
                    }
                };
                self.max_scroll = max;
                self.page = page;
                self.offset = position;
                position
            },
        )
    }
}

/// One-shot position for a reader, never a persistent "Home" mode.
/// Transcript separators have no source, so follow the message below one.
enum ResizeAnchor {
    Message { seq: u64, row: usize },
    Before(u64),
}

impl ResizeAnchor {
    fn capture(lines: &[render::FrameRow], max_scroll: usize, scroll: usize) -> Option<Self> {
        if scroll == 0 {
            return None; // Following the tail, including when everything fits.
        }
        let top = max_scroll.saturating_sub(scroll);
        match lines.get(top)?.source {
            Some(seq) => {
                let row = lines[..top]
                    .iter()
                    .rev()
                    .take_while(|r| r.source == Some(seq))
                    .count();
                Some(Self::Message { seq, row })
            }
            None => Some(Self::Before(lines.get(top + 1)?.source?)),
        }
    }

    fn restore(&self, lines: &[render::FrameRow], max_scroll: usize) -> Option<usize> {
        let top = match *self {
            Self::Message { seq, row } => {
                let first = line_index_of_seq(lines, seq)?;
                // A shorter wrap must never spill into a different message.
                let within = lines[first + 1..]
                    .iter()
                    .take(row)
                    .take_while(|r| r.source == Some(seq))
                    .count();
                first + within
            }
            Self::Before(seq) => line_index_of_seq(lines, seq)?.saturating_sub(1),
        };
        Some(max_scroll.saturating_sub(top))
    }
}

/// Install the SIGHUP-ignore disposition BEFORE the input thread starts
/// (R28 decision): the client's lifecycle is its pipes, not its controlling
/// terminal - stdin EOF is the death signal. Ignoring SIGHUP means the
/// client survives a wrapper parent death long enough to read EOF, restore
/// the terminal and print the server-closed line, rather than dying
/// silently mid-frame.
pub fn install_sighup_ignore() {
    #[cfg(unix)]
    unsafe {
        libc::signal(libc::SIGHUP, libc::SIG_IGN);
    }
}

/// The pet preference file beside the TUI state, following the TypeScript
/// placement rule: one workspace, one choice, private permissions.
///
/// One documented divergence: Node's `homedir()` resolves the passwd entry
/// when `HOME` is unset, while this client has no passwd lookup, so with no
/// `HOME` and no directory override the preference is not persisted at all.
/// The live choice still works; only the restart memory is lost.
fn pet_preference_path() -> Option<std::path::PathBuf> {
    // The file lives in tui/state/pet.json beside the saved theme record;
    // theme::tui_state_dir resolves the same TypeScript placement chain.
    theme::tui_state_dir().map(|dir| dir.join("pet.json"))
}

/// Read the saved pet choice; anything unreadable or unknown means the
/// product default (on), exactly the TypeScript readPetPreference catch.
fn pet_preference_read() -> (bool, crate::pet::PetPlacement) {
    // Exactly the TypeScript petPreferenceFrom normalization: a mistyped
    // field falls back to its own default rather than discarding the record,
    // an off pet always reads placement off, and an on pet never does.
    let default = (true, crate::pet::PetPlacement::Auto);
    let Some(path) = pet_preference_path() else {
        return default;
    };
    let Ok(text) = std::fs::read_to_string(path) else {
        return default;
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
        return default;
    };
    let enabled = value
        .get("enabled")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let placement = match value.get("placement").and_then(|v| v.as_str()) {
        Some("auto") => crate::pet::PetPlacement::Auto,
        Some("dock") => crate::pet::PetPlacement::Dock,
        Some("perch") => crate::pet::PetPlacement::Perch,
        Some("off") => crate::pet::PetPlacement::Off,
        _ => crate::pet::PetPlacement::Auto,
    };
    if !enabled {
        (false, crate::pet::PetPlacement::Off)
    } else if placement == crate::pet::PetPlacement::Off {
        (true, crate::pet::PetPlacement::Auto)
    } else {
        (true, placement)
    }
}

/// Save the choice atomically (temporary file renamed over the target),
/// exactly the TypeScript writePetPreference contract; a display preference
/// is never worth failing a session, so errors only return false.
fn pet_preference_write(enabled: bool, placement: crate::pet::PetPlacement) -> bool {
    let Some(path) = pet_preference_path() else {
        return false;
    };
    if let Some(dir) = path.parent() {
        if std::fs::create_dir_all(dir).is_err() {
            return false;
        }
    }
    // Exactly the TypeScript writePetPreference: the temporary file carries
    // the process id so concurrent clients can never clash mid-write, the
    // directory is private, and the file itself is private before the
    // atomic rename lands it.
    let tmp = path.with_extension(format!("json.{}.tmp", std::process::id()));
    let word = match placement {
        crate::pet::PetPlacement::Auto => "auto",
        crate::pet::PetPlacement::Dock => "dock",
        crate::pet::PetPlacement::Perch => "perch",
        crate::pet::PetPlacement::Off => "off",
    };
    // Exactly the TypeScript record: version 1, both fields, two-space
    // JSON with a trailing newline, so a hand inspection of the file reads
    // the same whichever client wrote it last.
    let body = format!(
        "{{\n  \"version\": 1,\n  \"enabled\": {enabled},\n  \"placement\": \"{word}\"\n}}\n"
    );
    if std::fs::write(&tmp, body).is_err() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Some(dir) = path.parent() {
            let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
        }
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
    }
    if std::fs::rename(&tmp, &path).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return false;
    }
    true
}

/// The /retry execution path shared by the slash command and the F5/Alt+R
/// shortcut, exactly the TypeScript `ui.command("/retry")` re-entry: the
/// bare form resolves the newest user-kind transcript row client-side, an
/// explicit seq rides the wire unvalidated and the server's refusal is the
/// honest answer for a seq that does not exist.
fn dispatch_session_branch(
    app: &ClientState,
    seq: Option<u64>,
    notice: &mut Option<String>,
    branch_pending: &mut Option<(String, bool)>,
    protocol_out: &mut dyn std::io::Write,
) -> std::io::Result<()> {
    let target = match seq {
        Some(seq) => Some(seq),
        None => app
            .transcript
            .iter()
            .rev()
            .find(|row| row.kind == "user")
            .map(|row| row.seq),
    };
    if app.session_id.is_empty() || !app.has_active_session() || target.is_none() {
        // TS verbatim.
        *notice = Some("Select a message to branch from.".to_string());
    } else if matches!(app.status.as_str(), "running" | "queued") {
        // TS verbatim: the operator-facing refusal while a run is active,
        // never a silent queue.
        *notice = Some("Wait for cancellation to finish.".to_string());
    } else if branch_pending.is_some() {
        *notice = Some("a branch is already in flight".to_string());
    } else {
        // The first of the gesture's two keys, minted at gesture start:
        // the TS branchIntent.key exactly.
        let key = next_idempotency_key();
        match crate::protocol::session_branch_intent(&app.session_id, target, &key) {
            Some(line) => {
                protocol_out.write_all(line.as_bytes())?;
                protocol_out.write_all(b"\n")?;
                protocol_out.flush()?;
                *branch_pending = Some((key, true));
            }
            None => {
                *notice = Some("the branch intent would not validate, nothing sent".to_string());
            }
        }
    }
    Ok(())
}

/// The F5/Alt+R retry shortcut guards, exactly the TypeScript ordering:
/// nothing-to-retry first, the active-run refusal second, then the same
/// /retry dispatch the slash command rides.
fn retry_shortcut(
    app: &ClientState,
    notice: &mut Option<String>,
    branch_pending: &mut Option<(String, bool)>,
    protocol_out: &mut dyn std::io::Write,
) -> std::io::Result<()> {
    let has_user_row = app.transcript.iter().any(|row| row.kind == "user");
    if app.session_id.is_empty() || !app.has_active_session() || !has_user_row {
        // TS verbatim.
        *notice = Some("Nothing to retry.".to_string());
        return Ok(());
    }
    if matches!(app.status.as_str(), "running" | "queued") {
        // TS verbatim.
        *notice = Some("Wait for the active run to settle before retrying.".to_string());
        return Ok(());
    }
    dispatch_session_branch(app, None, notice, branch_pending, protocol_out)
}

/// Screen cells available before constraining a transcript drag.
fn frame_selection_limit(columns: usize) -> usize {
    columns.max(1)
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    // Caps first: a non-interactive terminal must be refused before the
    // client owns anything. TS workspace-runner.ts:1346 refuses the rust
    // frontend under the same conditions with exit 2; matching that means
    // no alternate screen, raw mode, mouse capture or color is ever set up
    // for a dumb terminal, CI, or a non-TTY.
    let env: Vec<(String, String)> = std::env::vars().collect();
    let caps = theme::detect_caps(&env, ui_tty_available());
    if !caps.interactive {
        eprintln!(
            "The Rust frontend requires an interactive TTY; it owns the terminal itself. (non-interactive: {})",
            caps.reason
        );
        std::process::exit(2);
    }
    let mut args = std::env::args().skip(1);
    let mut initial_view = if args.next().as_deref() == Some("--view") {
        Some(args.next().ok_or("--view requires a value")?)
    } else {
        None
    };
    install_panic_hook();
    // The signal disposition installs before the input thread starts - the
    // ordering is the contract the crate test asserts through this comment
    // and the call sequence below.
    install_sighup_ignore();
    // Protocol input thread: stdin is NDJSON, never keystrokes. Crossterm is
    // built with use-dev-tty so terminal input and raw mode both target
    // /dev/tty independently of the pipes.
    let (tx, rx) = mpsc::channel::<Input>();
    thread::spawn(move || {
        let stdin = std::io::stdin();
        let reader = BufReader::new(stdin.lock());
        for line in reader.lines() {
            let Ok(line) = line else { break };
            if line.trim().is_empty() {
                continue;
            }
            let input = match parse_server_line(&line) {
                ServerLine::Event(event) => Input::Event(event),
                ServerLine::Malformed => Input::Malformed,
                ServerLine::Ignored => continue,
                ServerLine::VersionMismatch(version) => Input::VersionMismatch(version),
            };
            if tx.send(input).is_err() {
                return;
            }
        }
        let _ = tx.send(Input::ServerGone);
    });

    enable_raw_mode()?;
    let guard = TerminalGuard;
    let mut editing_external = false;
    let mut ui_out = open_ui_output()?;
    execute!(
        ui_out,
        EnterAlternateScreen,
        EnableBracketedPaste,
        EnableMouseCapture,
        PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES)
    )?;
    let backend = CrosstermBackend::new(&mut ui_out);
    let mut terminal = Terminal::new(backend)?;

    let mut size = crossterm::terminal::size()?;
    let mut app = ClientState::new();
    // The footer location resolves once at startup, exactly the TypeScript
    // cached git status trade: branch changes mid-session are rare enough
    // that a subprocess per repaint would buy nothing.
    app.location = render::resolve_location();
    // The pet ships enabled exactly like the TypeScript default preference;
    // a saved choice beside the TUI state wins, exactly like readPetPreference.
    let (pet_on, pet_place) = pet_preference_read();
    app.pet_enabled = pet_on;
    app.pet_placement = pet_place;
    let mut viewport = ChatViewport::default();
    // Capture the reader against the last frame before draining new events.
    let mut body_width = render::transcript_width(size.0 as usize);
    let mut composer: Option<Composer> = None;
    // Slash completion menu state: the selected row and whether Esc/Tab
    // dismissed it for the current draft. Editing the draft reopens it.
    let mut suggestion_selection = 0usize;
    let mut suggestions_dismissed = false;
    // One suggestion scan per draft change, shared by paint and input. The
    // cache is keyed by the draft it was built from, so a key decision reads
    // the same list the operator last saw and the paint block never rescans
    // an unchanged draft.
    let mut suggestion_cache: Vec<(&'static str, &'static str)> = Vec::new();
    let mut suggestion_cache_draft = String::new();
    let mut painted_overlays = render::PaintedOverlays::default();
    let mut browser: Option<slash::SessionBrowser> = None;
    let mut approvals_panel: Option<ApprovalsPanel> = None;
    let mut help_scroll: Option<usize> = None;
    let mut palette_panel: Option<PalettePanel> = None;
    // Detail overlay content for /status, /cost|/usage, /find, /history,
    // /keybindings, /theme, /discover and the queue surface: (title, rows,
    // scroll offset). The scroll offset exists because /find results page
    // exactly like the TS detail surface (PgUp/PgDn); every other consumer
    // opens at zero.
    let mut detail_panel: Option<(String, Vec<String>, usize)> = None;
    let mut project_review_token: Option<String> = None;
    let mut project_all_token: Option<String> = None;
    let mut confirming_all = false;
    let mut project_undo = false;
    let mut recovery_choice: Option<&str> = None;
    let mut project_review_message = String::new();
    let mut usage_panel_scroll: Option<usize> = None;
    // The /todos checklist overlay (r41): None means closed, Some is the
    // scroll offset. Session-scoped content, but the overlay does not
    // close on session change because the transcript it reads resets with
    // the same event; the panel then honestly shows the new window's list.
    let mut todos_panel_scroll: Option<usize> = None;
    // The ledger panel is workspace-scoped on the wire, not session-scoped:
    // chains outlive any one session, so a session switch neither closes it
    // nor resets its scroll, unlike the usage panel. `l` opens, Esc or `l`
    // closes.
    let mut ledger_panel: Option<ledger::Ledger> = None;
    let mut review = review::Review::default();
    let mut explorer: Option<views::Explorer> = None;
    // The runs panel is workspace-scoped like the ledger panel: runs
    // outlive any one session, so a session switch neither closes the
    // panel nor resets its scroll. `R` opens, Esc or `R` closes.
    let mut runs_panel_scroll: Option<usize> = None;
    // The runs panel selection cursor (r45): j/k move it exactly like the
    // tools panel, Enter opens the read-only run inspector for the run row
    // under the cursor, mirroring the TS openSelected runs branch. The
    // inspector state is the run id: the row resolves live each frame so a
    // snapshot refresh never leaves the inspector reading stale facts.
    let mut runs_selected: Option<usize> = None;
    let mut runs_inspect: Option<String> = None;
    // The health panel is workspace-scoped like the runs panel: subsystem
    // health never depends on which session is focused, so a session
    // switch neither closes the panel nor resets its scroll. `h` opens,
    // Esc or `h` closes.
    let mut health_panel_scroll: Option<usize> = None;
    // The tools panel is session-scoped like the usage panel: the catalog
    // is the focused session's own, so a session switch closes it and
    // drops its scroll. `T` (shift-t) opens, Esc or `T` closes; j/k move
    // the row selection cursor, Enter expands the schema, Up/Down/PgUp/
    // PgDn scroll, exactly the documents-panel key discipline.
    let mut tools_panel_scroll: Option<usize> = None;
    // The memory panel is workspace-scoped like the runs panel: memory
    // facts outlive any one session, so a session switch neither closes
    // the panel nor resets its scroll. `M` opens, Esc or `M` closes;
    // j/k/Up/Down/PgUp/PgDn scroll, no selection.
    let mut memory_panel_scroll: Option<usize> = None;
    // The context panel is session-scoped like the usage panel: the
    // context belongs to the focused session, so a session switch closes
    // it and drops its scroll. `C` opens, Esc or `C` closes.
    let mut context_panel_scroll: Option<usize> = None;
    // The policy panel is workspace-scoped like the health panel: consent
    // rows never depend on which session is focused. /policy and
    // /permissions open the same surface exactly like the TS redirect.
    // `Y` opens, Esc or `Y` closes.
    let mut policy_panel_scroll: Option<usize> = None;
    // The projects panel is workspace-scoped like the runs panel: projects
    // outlive any one session. `J` opens, Esc or `J` closes.
    let mut projects_panel_scroll: Option<usize> = None;
    // Client-local project/agent selections for NEW sessions, riding only
    // into the next session_create_intent. Never server state, surviving
    // a rejected create exactly because the server never saw them as
    // state; a create does not consume them, they are preferences.
    let mut pending_project: Option<String> = None;
    let mut pending_agent: Option<String> = None;
    // The row selection cursor inside the tools panel: an index into the
    // filtered wire row order. Enter toggles the expanded schema view for
    // the selected row; the expansion is one row at a time because two
    // open schemas overflow the reading surface.
    let mut tools_selected: Option<usize> = None;
    let mut tools_expanded: Option<usize> = None;
    // The client-side filter text the panel opened with (`/tools TEXT`
    // or re-filtering); None means unfiltered.
    let mut tools_filter: Option<String> = None;
    // The documents panel is session-scoped like usage: documents belong to
    // the session workspace, so a session change closes and resets it.
    // `D` opens (lowercase d is the approval-deny binding), Esc or `D` closes.
    let mut documents_panel_scroll: Option<usize> = None;
    // The operation selection cursor inside the documents panel: an index
    // into the wire operations order (newest last). j/k move it, u previews
    // an undo of the selected operation; scroll keys still scroll. Session-
    // scoped exactly like the panel itself.
    let mut documents_selected: Option<usize> = None;
    // The undo confirmation overlay: the server's preview answer plus
    // in-flight latching. Opens only for a canApply preview, a refused
    // preview is an honest notice, not a dead-end overlay. Captures every
    // key while open.
    let mut undo_overlay: Option<UndoConfirmation> = None;
    // The compact flow: the confirmation captures the tail seq the operator
    // last saw at open time (the honest drift anchor, events that arrive
    // later are ones they never reviewed). `in_flight` latches at confirm
    // until the outcome event or rejection closes it.
    let mut compact_overlay: Option<CompactState> = None;
    // A compact intent needs a successfully drawn review at the live tty size.
    let mut compact_review_painted = false;
    let mut compact_yielding = false;
    let mut compact_overlap = false;
    let mut compact_front_complete = false;
    // The /share flow: paging assembly or the confirmation overlay, one
    // session owns it exactly like the undo confirmation.
    let mut share_state: Option<ShareState> = None;
    let mut recovery_overlay: Option<RecoveryState> = None;
    // In-flight plan/apply idempotency keys for correlation, exactly-once
    // client-side, like every other mutation intent.
    let mut recovery_pending: std::collections::HashMap<String, String> =
        std::collections::HashMap::new();
    let mut recovery_notice_job: Option<String> = None;
    // The client-side prompt queue, TS parity exactly: ONE queued prompt
    // maximum, global (not session-scoped, matching the TS queuedPrompt),
    // submitted automatically when the active session goes idle with a
    // FRESH idempotency key. None means nothing queued; the wire is never
    // shadowed, queuedPrompt/queuedImages are server-side TS state that
    // does not apply to the rust client's own queue.
    let mut queued_prompt: Option<String> = None;
    // Branch flow: the key in flight plus whether the gesture is a retry,
    // so the branched event can trigger the auto-switch mirroring TS's
    // useSession(child) and, for retries, open the confirmation overlay.
    let mut branch_pending: Option<(String, bool)> = None;
    // Retry confirmation overlay: owned by the child session it confirms
    // against, carrying the send key minted when the overlay appeared -
    // the TS randomUUID-before-confirm exactly, never the branch key.
    let mut retry_overlay: Option<RetryOverlayState> = None;
    // Document editing surface: the composer doubles as the editor once the
    // content arrives (TS uses an external editor subprocess; the composer
    // mirror is the honest in-TUI equivalent - it is already multi-line).
    // Tuple: (path, original content, revision). The composer editing the
    // document is separate from prompt composition and captures keys first.
    let mut editing: Option<(String, String, String)> = None;
    // A document read in flight for the editor: (path) - the content event
    // arrives without correlation metadata, so one read at a time.
    let mut document_read_pending: Option<String> = None;
    // Save confirmation: unified-diff review before the apply, TS parity.
    let mut edit_confirmation: Option<(String, String, String, String)> = None;
    // Edit apply key in flight.
    let mut edit_pending: Option<String> = None;
    let mut compact_result_overlay: Option<crate::protocol::WireCompactResult> = None;
    // In-flight session.patch keys: the acceptance/rejection correlates the
    // rename/archive notices through them.
    let mut session_patches_pending: std::collections::HashMap<String, SessionPatchKind> =
        std::collections::HashMap::new();
    // In-flight export keys: exactly-once client-side. The result event
    // carries no key, so the latest result rides `export_last_result` and
    // the acceptance consumes it, the server's emit order guarantees
    // result-before-accepted per key, and a single operator never overlaps
    // exports.
    let mut export_pending: Option<String> = None;
    let mut export_last_result: Option<crate::protocol::WireExportResult> = None;
    // The operation id a workspace.undo-preview intent is in flight for.
    // Client-side single-flight: one preview at a time, because the
    // preview-result event carries no correlation key.
    let mut undo_preview_pending: Option<String> = None;
    // The idempotency key of the in-flight workspace.undo intent, captured
    // when y emits it so the matching acceptance/rejection can be told
    // apart from unrelated intent traffic.
    let mut undo_accept_key: Option<String> = None;
    // The agent revocation confirmation overlay (r44): the TS verbatim
    // decision surface built at /revoke-agent time from the wire session
    // rows. Workspace-scoped unlike the undo confirmation: revocation
    // never depends on the focused session, so a session change neither
    // closes nor resets it. Captures every key while open.
    let mut revoke_overlay: Option<RevokeConfirmation> = None;
    // The idempotency key of the in-flight agent.revoke intent, captured
    // when y emits it so the matching acceptance/rejection correlates
    // exactly like undo_accept_key.
    let mut revoke_pending: Option<String> = None;
    // The interactive diff review (/diff, /diff-next): session-scoped like
    // the documents panel it derives from. `index` is the position in the
    // client-derived open-operations list (newest last, index 0 = first
    // open exactly like TS); `id`/`path`/`kind` ride the header line while
    // the lazy payload is in flight, `view` is None until the
    // documents.diff-result lands. `empty` is the TS verbatim no-changes
    // surface: the overlay is open but there is nothing to review.
    struct DiffViewer {
        index: usize,
        id: String,
        path: String,
        kind: String,
        view: Option<render::DiffViewState>,
        empty: bool,
    }
    let mut diff_viewer: Option<DiffViewer> = None;
    // The operation id a documents.diff intent is in flight for. Client-side
    // single-flight exactly like transcript paging and undo previews: the
    // result event carries the operation id itself, but an in-flight slot
    // keeps keys from flooding the wire while the viewer waits.
    let mut diff_pending: Option<String> = None;
    // The settings panel is workbench-scoped: harness limits govern every
    // run regardless of the projected session, so a session change neither
    // closes it nor resets its scroll. `S` opens (lowercase s stops the
    // active run), Esc closes.
    let mut settings_open = false;
    let mut menu = preferences::Menu::default();
    let mut last_settings_click: Option<(usize, std::time::Instant)> = None;
    // In-flight settings.patch idempotency keys: the rejection notice is
    // correlated through them. A set rather than a single slot because
    // /settings can send while an edit prompt patch is already away.
    let mut settings_patches_pending: std::collections::HashSet<String> =
        std::collections::HashSet::new();
    // The key of the last harness intent, so a refusal is said out loud.
    let mut harness_pending: Option<String> = None;
    // The proposal row already announced, per conversation and seq.
    let mut lesson_announced: Option<(String, u64)> = None;
    // In-flight session.model.select keys: key -> the model id requested,
    // so the acceptance notice can name what actually applied and the
    // rejection surfaces the server's verbatim refusal text.
    let mut connect_overlay: Option<connect::Connect> = None;
    let mut connect_pending: Option<(String, &'static str)> = None;
    let mut model_select_pending: std::collections::HashMap<String, String> =
        std::collections::HashMap::new();
    // Fresh-start flag armed by /new or /clear: the next plain prompt
    // creates a new session instead of submitting to the current one.
    let mut fresh_start_armed = false;
    // One-line notice shown in the composer row after slash interception.
    let mut notice: Option<String> = None;
    // The notice lives at most NOTICE_TTL_MS, exactly the TypeScript default
    // toast lifetime: before this clock the band cost one transcript row
    // forever because nothing ever cleared it.
    let mut notice_at: Option<std::time::Instant> = None;
    // Content shadow detecting raises, clears and overwrites uniformly, so
    // the 159 raise sites keep their one-line shape instead of each
    // restamping the clock by hand.
    let mut notice_shadow: Option<String> = None;
    // The transient toast stack beside the notice band, exactly the
    // TypeScript pairing: the band is the one line the next event
    // overwrites, the stack is what an operator who looked away catches
    // up on. Only consequential asynchronous outcomes land here (see the
    // announce macro); keystroke feedback stays in the band alone.
    let mut toasts = crate::toast::ToastStack::new();
    // Mouse text selection: the drag state machine is the exact TypeScript
    // lifecycle - press anchors on passive text, drag extends, a moved
    // release keeps the highlight painted and copies, a motionless click
    // clears. The painted rows are cloned per frame while a selection
    // lives, so the copy reads exactly the cells the operator saw.
    let mut selection = crate::mouse_selection::MouseSelection::default();
    // The NIB signal card: Alt+Shift+N toggles it, Escape closes it first
    // among the chat overlays, and the frame paints it over the top body
    // rows exactly like the TypeScript ui.petCard surface.
    let mut pet_card_open = false;
    // Per-session composer drafts, exactly the TypeScript drafts map: the
    // store is the in-memory truth synced once per loop iteration, the
    // atomic drafts.json write rides the same 500 ms cadence the TS
    // debounce uses, and every lifecycle edge - quit, switch, submit -
    // flushes whatever is still dirty. `composer_draft_key` pins the open
    // composer's text to the session it was written for, so a switch can
    // never pour one conversation's words into another.
    let mut draft_store = crate::draft_store::DraftStore::load_default();
    let mut composer_draft_key = crate::draft_store::NEW_SESSION_KEY.to_string();
    let mut draft_dirty = false;
    let mut draft_last_save = std::time::Instant::now();
    // The Ctrl+C double-press quit window, exactly the TypeScript
    // signalQuitAction 800 ms: the first press on an empty composer arms
    // the exit with a notice, the second inside the window stops.
    let mut last_ctrl_c: Option<std::time::Instant> = None;
    // The Ctrl+D double-press quit window on the closed composer, exactly
    // the TypeScript quit-shortcut twin of Ctrl+C; inside the composer
    // Ctrl+D stays readline delete-char-forward (r52), so no conflict.
    let mut last_ctrl_d: Option<std::time::Instant> = None;
    // The Ctrl+L double-press window, exactly the TypeScript 2 s ladder:
    // one press repaints, the second inside the window arms a fresh start
    // like typing /clear.
    let mut last_ctrl_l: Option<std::time::Instant> = None;
    // The single-slot prompt stash behind Ctrl+S, exactly the TypeScript
    // workspace-runner stash: text plus the cursor position it had.
    let mut stash: Option<(String, usize)> = None;
    let mut painted_rows: Vec<render::FrameRow> = Vec::new();
    let mut selection_limit = 1;
    let mut prompt_row = None;
    let mut navigation = false;
    // NOMO_TUI_TYPE_TO_COMPOSE=0 keeps single-key shortcuts live in Chat until
    // the composer is opened, instead of typing straight into it.
    let type_to_compose = std::env::var("NOMO_TUI_TYPE_TO_COMPOSE").as_deref() != Ok("0");
    let mut direct = false;
    let mut nav_clicks = false;
    let mut workspace_page = None;
    // Project-access confirmation: the panel auto-opens when a snapshot
    // carries an offer and nothing else is open; Esc latches dismissal
    // per root so it never loops frame to frame, and P reopens manually.
    let mut effort_index = 0usize;
    let mut model_picker: Option<render::ModelPicker> = None;
    let mut project_panel_open = false;
    let mut project_dismissed: std::collections::HashSet<String> = std::collections::HashSet::new();
    // The failed-run rail dismissal exactly the TypeScript dismissedRunError
    // latch: (session id, wire seq) so a session switch or a newer error
    // never inherits the dismissal, and the transcript keeps the event -
    // only the rail's call to action goes.
    let mut dismissed_run_error: Option<(String, u64)> = None;
    // Transcript search: the input editor is a reused Composer (minimal line
    // editor, same insertion/backspace/left-right mechanics); the active
    // search result state lives separately so n/N navigate after the input
    // closes.
    let mut search_input: Option<Composer> = None;
    let mut search_state: Option<search::Search> = None;
    let mut search_hits: std::collections::HashSet<u64> = std::collections::HashSet::new();
    let mut quit = false;
    let mut prompt_history = PromptHistory::default();
    let mut markdown_cache = render::MarkdownCache::new();
    let mut git_target: Option<String> = None;
    let mut patch_reader:Option<patch_reader::Reader>=None;
    let mut pr_job: Option<std::thread::JoinHandle<Vec<String>>> = None;
    let mut git_job: Option<std::thread::JoinHandle<orbit::Snapshot>> = None;
    let mut next_git = std::time::Instant::now();
    let mut git_open = false;
    let mut redraw = true;
    // Motion frame counter and run-clock origin: the tick loop advances the
    // frame only while a run is active, so idle sessions never repaint and
    // the braille spinner/dots freeze exactly where the run stopped.
    let mut motion_enabled = motion::enabled_from_env(&env);
    let mut motion_frame: u64 = 0;
    // Spend a finite number of redraws on entry and keyboard navigation.
    let mut intro_ticks = if motion_enabled { 64u8 } else { 0 };
    let mut run_started: Option<std::time::Instant> = None;
    let mut exit_error: Option<String> = None;
    let mut server_gone = false;
    // Symbols are mutable because /theme unicode|ascii switches the preset
    // client-locally for the rest of the session; the environment value
    // remains the launch default exactly like TS treats its own overrides.
    let mut symbols = symbols_from_env();
    let mut ui_theme = theme::UiTheme::from_env();
    let mut protocol_out = std::io::stdout();
    // Clipboard copy outcomes arrive here from detached copy threads: the
    // spawn must never block the UI loop, and the OSC52 write itself happens
    // on this thread, serialized with frame rendering by construction. The
    // kind label selects the outcome notice: the prompt copy and the
    // selection copy share the ladder but speak different text, exactly
    // like the TypeScript pair of copy paths.
    #[derive(Clone, Copy)]
    enum CopyKind {
        Prompt,
        Selection,
    }
    let (copy_tx, copy_rx) = mpsc::channel::<(clipboard::CopyOutcome, CopyKind)>();

    loop {
        // Notice lifecycle: the clock restarts on every content change
        // (raise, overwrite, clear) and an expired notice disappears on the
        // next repaint, exactly the TypeScript toast expiry pass.
        if notice != notice_shadow {
            notice_at = if notice.is_some() {
                Some(std::time::Instant::now())
            } else {
                None
            };
            notice_shadow = notice.clone();
        }
        if let Some(at) = notice_at {
            if at.elapsed() >= std::time::Duration::from_millis(NOTICE_TTL_MS) {
                notice = None;
                notice_at = None;
                notice_shadow = None;
                redraw = true;
            }
        }
        // Toast expiry pass, exactly the TypeScript toast timer's job: age
        // out positive-ttl entries on the loop clock. Sticky danger/pending
        // entries carry open obligations, so the timer never clears them -
        // Ctrl+B or a click does. The pass runs before row composition so
        // an expired toast never paints one frame past its deadline.
        toasts.expire(now_millis());
        // The visible toast rows, composed once per iteration exactly like
        // the notice band computation upstream: the frame, the scroll math
        // and every hit-test then share one truth for the whole iteration.
        // Fresh pushes inside this iteration's drain paint next iteration -
        // the exact frame-lag semantics the notice band already has. Below
        // the 60x18 gate the composer and the review keys own every row,
        // exactly the TypeScript suppression.
        let toast_rows = if crate::toast::toast_stack_visible(size.0 as usize, size.1 as usize) {
            crate::toast::toast_stack_rows(
                &toasts,
                size.0 as usize,
                now_millis(),
                None,
                crate::toast::ToastGlyphs::from_symbols(&symbols),
                &symbols,
            )
        } else {
            Vec::new()
        };
        // Approval expiry watch, exactly the TypeScript watchHoldsForExpiry:
        // a hold inside its last minute warns once per second on a sticky
        // toast (the stable id updates in place instead of stacking), and a
        // hold past its deadline reports the loss the same way, because an
        // expired approval can no longer release the tool. Both are sticky
        // precisely so the operator afk during the expiry still finds the
        // fact on screen, the TS reasoning verbatim.
        {
            let now_ms = now_millis();
            for hold in app.pending_approvals() {
                let Some(expires_at) = hold.expires_at else {
                    continue;
                };
                let id = format!("expiry:{}", hold.hold_id);
                if expires_at <= now_ms {
                    toasts.push(
                        &id,
                        crate::toast::ToastKind::Danger,
                        format!(
                            "Approval for {} expired. It can no longer release the tool.",
                            hold.tool
                        ),
                        now_ms,
                        0,
                    );
                } else {
                    let left = (expires_at - now_ms) / 1000;
                    if left <= 60 {
                        toasts.push(
                            &id,
                            crate::toast::ToastKind::Warning,
                            format!("Approval for {} closes in {}s.", hold.tool, left),
                            now_ms,
                            0,
                        );
                    }
                }
            }
        }
        // The strip chip mirrors the queue uniformly instead of editing
        // every mutation site: the loop head is the one place the mirror
        // cannot drift.
        app.queued_prompt_waiting = queued_prompt.is_some();
        // The attachment chip scans the live draft exactly the TypeScript
        // way: only `@path` mentions naming a managed document count, so a
        // draft full of unknown @mentions shows nothing rather than lying.
        app.attachment_chip = composer.as_ref().and_then(|buffer| {
            let paths: Vec<String> = app
                .documents_panel
                .as_ref()
                .map(|panel| panel.files.iter().map(|file| file.path.clone()).collect())
                .unwrap_or_default();
            render::attachment_chip(&buffer.text, &paths)
        });
        // Draft sync, exactly the TypeScript saveDraft semantics in one
        // place instead of at every mutation site: the open composer's text
        // lands in the in-memory per-session map once per iteration, a `/`
        // draft is never written (the earlier non-slash entry survives),
        // and the document editor never touches the store because its text
        // is a file, not a prompt. The atomic write rides the TS 500 ms
        // debounce cadence; a failed save is one notice, never a loop of
        // them, and the in-memory copy stays correct either way.
        if let Some(buffer) = composer.as_ref() {
            if editing.is_none() && !buffer.text.starts_with('/') {
                let current = draft_store
                    .drafts()
                    .get(&composer_draft_key)
                    .map(String::as_str)
                    .unwrap_or("");
                if current != buffer.text {
                    draft_set_keyed(&mut draft_store, &composer_draft_key, buffer.text.clone());
                    draft_dirty = true;
                }
            }
        }
        if draft_dirty && draft_last_save.elapsed() >= std::time::Duration::from_millis(500) {
            match draft_store.save() {
                Ok(()) => {
                    draft_dirty = false;
                    draft_last_save = std::time::Instant::now();
                }
                Err(error) => {
                    notice = Some(format!("draft save failed: {error}"));
                    draft_dirty = false;
                }
            }
        }
        // Drain every queued protocol input before painting.
        let mut updated = false;
        let mut session_changed = false;
        let mut transcript_replaced = false;
        let mut reader_before_drain = None;
        let mut snapshot_reader_row = None;
        while let Ok(input) = rx.try_recv() {
            match input {
                Input::Event(event) => {
                    // A tail append can also remove NIB. Remember the
                    // actual source before either the text or bands change.
                    if !updated {
                        reader_before_drain = viewport.capture(
                            &app,
                            body_width,
                            &symbols,
                            ui_theme,
                            &mut markdown_cache,
                        );
                    }
                    // Undo wire events are consumed by the mutation flow
                    // before the generic state application: the preview
                    // answer opens the confirmation overlay, the acceptance
                    // closes it, and a rejection surfaces as an operator-
                    // visible notice, all in addition to the diagnostics
                    // the state layer keeps.
                    match &event {
                        protocol::ServerEvent::Snapshot(_) => {
                            // A replacement may reuse a sequence for different content.
                            // Keep just the reader's source, never the whole transcript.
                            if !transcript_replaced {
                                snapshot_reader_row =
                                    reader_before_drain.as_ref().and_then(|anchor| {
                                        let seq = match *anchor {
                                            ResizeAnchor::Message { seq, .. }
                                            | ResizeAnchor::Before(seq) => seq,
                                        };
                                        app.transcript
                                            .iter()
                                            .find(|row| row.seq == seq && !row.payload_capped)
                                            .cloned()
                                    });
                            }
                            transcript_replaced = true;
                        }
                        protocol::ServerEvent::DocumentContent(result) => {
                            if review.checking.as_deref() == Some(result.path.as_str()) {
                                if let Some(content) = review.checked(result, &app) {
                                    edit_confirmation = Some((result.path.clone(), result.content.clone(), content, result.revision.clone()));
                                    review.open = false;
                                    explorer = None;
                                }
                            } else if document_read_pending.as_deref() == Some(result.path.as_str()) {
                                document_read_pending = None;
                                if composer.is_some() && editing.is_none() {
                                    // The operator opened the prompt composer
                                    // while the read was in flight: replacing
                                    // their draft with the document was silent
                                    // data loss. The content is consumed, the
                                    // editor does not open, and /edit re-issued
                                    // after the composer closes starts a fresh
                                    // read - the document is never stale here
                                    // because nothing was applied.
                                    announce!(
                                        notice,
                                        toasts,
                                        "edit",
                                        crate::toast::ToastKind::Warning,
                                        format!(
                                            "edit of {} skipped - finish or close the composer first, then re-issue /edit",
                                            result.path
                                        )
                                    );
                                } else {
                                    // The editing surface opens with the REAL
                                    // content - the composer carries it verbatim.
                                    editing = Some((
                                        result.path.clone(),
                                        result.content.clone(),
                                        result.revision.clone(),
                                    ));
                                    let mut buffer = Composer::new();
                                    buffer.set(&result.content);
                                    composer = Some(buffer);
                                    notice = Some(format!(
                                        "editing {} - Enter adds a newline, Ctrl+S saves, Esc cancels",
                                        result.path
                                    ));
                                }
                            }
                        }
                        protocol::ServerEvent::ProjectReviewed { message, token, all_token, undo, recovery } => {
                            recovery_choice = None;
                            if editing_external {
                                editing_external = false;
                                enable_raw_mode()?;
                                let mut out = open_ui_output()?;
                                execute!(out, EnterAlternateScreen, EnableBracketedPaste, EnableMouseCapture,
                                    PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES))?;
                                size = crossterm::terminal::size()?;
                                terminal.resize(ratatui::layout::Rect::new(0, 0, size.0, size.1))?;
                                redraw = true;
                            }
                            project_undo = *undo;
                            project_all_token = all_token.clone();
                            confirming_all = false;
                            let title = if *recovery {
                                "Recovery conflict"
                            } else if token.is_some() {
                                "Project diff"
                            } else {
                                "Project changes"
                            };
                            project_review_token = token.clone();
                            let mut rows = project_review_rows(message, size.0 as usize, &symbols, token.is_some() && !project_undo && !*recovery);
                            if project_undo {
                                rows.push("A  Review undo    Esc  Cancel".into());
                            }
                            project_review_message = message.clone();
                            detail_panel = Some((title.into(), rows, 0));
                            notice = None;
                        }
                        protocol::ServerEvent::DocumentsDiffResult(result) => {
                            // The lazy answer feeds the viewer only when it
                            // answers the in-flight request for the operation
                            // the viewer currently shows. A stale answer (the
                            // operator already stepped to another operation)
                            // is consumed without touching the current view.
                            review.receive(result, &app);
                            if diff_pending.as_deref() == Some(result.operation_id.as_str()) {
                                diff_pending = None;
                            }
                            if let Some(viewer) = diff_viewer.as_mut() {
                                if viewer.id == result.operation_id {
                                    viewer.view = Some(render::build_diff_view(
                                        &result.before,
                                        &result.after,
                                    ));
                                }
                            }
                        }
                        protocol::ServerEvent::Branched(result) => {
                            if let Some((_key, is_retry)) = branch_pending.take() {
                                // TS parity: the operator follows the branch
                                // automatically, the select intent fires as
                                // soon as the child is known.
                                if let Some(line) = session_select_intent(&result.child_id) {
                                    let _ = protocol_out
                                        .write_all(line.as_bytes())
                                        .and_then(|_| protocol_out.write_all(b"\n"))
                                        .and_then(|_| protocol_out.flush());
                                }
                                if is_retry {
                                    // Two keys per gesture, never one: the
                                    // send key is minted here, when the
                                    // confirmation appears, distinct from
                                    // the branch key consumed above - the
                                    // TS randomUUID-before-confirm exactly.
                                    retry_overlay = Some(RetryOverlayState {
                                        child_session_id: result.child_id.clone(),
                                        send_key: crate::protocol::retry_send_key(&_key),
                                    });
                                } else {
                                    announce!(
                                        notice,
                                        toasts,
                                        "branch",
                                        crate::toast::ToastKind::Success,
                                        "Branch created. Historical tools are not replayed."
                                            .to_string()
                                    );
                                }
                            }
                        }
                        protocol::ServerEvent::RecoveryPlanResult(result) => {
                            if let Some(overlay) = recovery_overlay.as_mut() {
                                if overlay.job_id == result.job_id {
                                    overlay.plan_digest = Some(result.plan_digest.clone());
                                    overlay.plan = Some(result.clone());
                                }
                            } else {
                                recovery_notice_job = Some(result.job_id.clone());
                            }
                        }
                        protocol::ServerEvent::RecoveryOutcome(result) => {
                            if let Some(overlay) = recovery_overlay.as_mut() {
                                if overlay.job_id == result.job_id {
                                    overlay.in_flight = false;
                                    overlay.outcome = Some(result.clone());
                                }
                            }
                        }
                        protocol::ServerEvent::RecoveryStatusResult(result) => {
                            if let Some(overlay) = recovery_overlay.as_mut() {
                                if overlay.job_id == result.job_id {
                                    overlay.status = Some(result.clone());
                                }
                            }
                        }
                        protocol::ServerEvent::TranscriptPaged(page) => {
                            // Share assembly consumes every page for its
                            // session while paging is live: rows merge
                            // deduplicated by seq (overlapping pages can
                            // repeat rows), the chain follows the page's
                            // own hasMore/nextBeforeSeq until the retained
                            // window is fully assembled. Any failure is an
                            // honest refusal, never a partial transcript
                            // presented as complete.
                            enum ShareStep {
                                Continue(u64),
                                Complete,
                                Refuse(String),
                            }
                            let mut step: Option<ShareStep> = None;
                            if let Some(state) = share_state.as_mut() {
                                if state.session_id == page.session_id {
                                    if let SharePhase::Paging {
                                        events,
                                        next_before,
                                        ..
                                    } = &mut state.phase
                                    {
                                        for event in &page.events {
                                            if !events.iter().any(|row| row.seq == event.seq) {
                                                events.push(event.clone());
                                            }
                                        }
                                        step = Some(if page.has_more {
                                            match page.next_before_seq {
                                                Some(before) => {
                                                    *next_before = Some(before);
                                                    ShareStep::Continue(before)
                                                }
                                                None => ShareStep::Refuse(
                                                    "share cancelled: the transcript page chain broke, nothing shared"
                                                        .to_string(),
                                                ),
                                            }
                                        } else {
                                            ShareStep::Complete
                                        });
                                    }
                                }
                            }
                            match step {
                                Some(ShareStep::Continue(before)) => {
                                    let line = transcript_page_intent(
                                        &app.session_id,
                                        Some(before),
                                        Some(500),
                                    );
                                    emit(&mut protocol_out, line)?;
                                }
                                Some(ShareStep::Complete) => {
                                    if let Some(state) = share_state.as_mut() {
                                        let session_id = state.session_id.clone();
                                        if let SharePhase::Paging {
                                            events,
                                            retained_window,
                                            ..
                                        } = &mut state.phase
                                        {
                                            let mut assembled = events.clone();
                                            assembled.sort_by_key(|row| row.seq);
                                            let sources: Vec<crate::share::ShareSourceEvent> =
                                                assembled
                                                    .iter()
                                                    .map(|event| crate::share::ShareSourceEvent {
                                                        at: event.at.clone(),
                                                        kind: event.kind.clone(),
                                                        event_type: event.event_type.clone(),
                                                        text: event.text.clone(),
                                                    })
                                                    .collect();
                                            let title = crate::share::derive_share_title(
                                                app.wire_title(&session_id),
                                                &sources,
                                            );
                                            let document = crate::share::build_share_document(
                                                Some(&title),
                                                &sources,
                                            );
                                            let bytes =
                                                crate::share::serialize_share_document(&document);
                                            let digest = crate::share::share_digest(&bytes);
                                            let retained = *retained_window;
                                            state.phase = SharePhase::Confirm {
                                                document,
                                                digest,
                                                retained_window: retained,
                                                in_flight: false,
                                            };
                                            notice = Some(
                                                "Review the local share preview; nothing is written until you confirm."
                                                    .to_string(),
                                            );
                                        }
                                    }
                                }
                                Some(ShareStep::Refuse(message)) => {
                                    share_state = None;
                                    announce!(
                                        notice,
                                        toasts,
                                        "share",
                                        crate::toast::ToastKind::Danger,
                                        message
                                    );
                                }
                                None => {}
                            }
                        }
                        protocol::ServerEvent::ExportResult(result) => {
                            // Held until the matching acceptance consumes
                            // it, the result carries no idempotency key.
                            export_last_result = Some(result.clone());
                        }
                        protocol::ServerEvent::HarnessAdminResult(result) => {
                            // Only the conversation on screen may open a panel.
                            if result.session_id == app.session_id {
                                let width = 56usize.min((size.0 as usize).saturating_sub(6));
                                detail_panel = Some((
                                    if result.style { "harness style" } else { "harness proposals" }.to_string(),
                                    slash::harness_proposal_lines(result, width.saturating_sub(3)),
                                    0,
                                ));
                                browser = None;
                                approvals_panel = None;
                                help_scroll = None;
                                usage_panel_scroll = None;
                            }
                        }
                        protocol::ServerEvent::CompactResult(result) => {
                            // The outcome closes the confirmation and opens
                            // the result surface, counts the operator reads
                            // once, then dismisses.
                            compact_overlay = None;
                            compact_result_overlay = Some(result.clone());
                        }
                        protocol::ServerEvent::UndoPreviewResult(result) => {
                            undo_preview_pending = None;
                            let operation_known = app
                                .documents_panel
                                .as_ref()
                                .map(|panel| {
                                    panel
                                        .operations
                                        .iter()
                                        .any(|operation| operation.id == result.operation_id)
                                })
                                .unwrap_or(false);
                            if !operation_known {
                                // The answer belongs to no operation the
                                // panel renders, a session switch or a stale
                                // wire order. No fabricated overlay.
                                announce!(
                                    notice,
                                    toasts,
                                    "undo",
                                    crate::toast::ToastKind::Warning,
                                    "undo preview arrived for an operation no longer in the panel"
                                        .to_string()
                                );
                            } else if result.can_apply {
                                undo_overlay = Some(UndoConfirmation::new(result.clone()));
                            } else {
                                announce!(
                                    notice,
                                    toasts,
                                    "undo",
                                    crate::toast::ToastKind::Danger,
                                    format!(
                                        "cannot undo: {}",
                                        result
                                            .reason
                                            .clone()
                                            .unwrap_or_else(|| "no reason reported".to_string())
                                    )
                                );
                            }
                        }
                        protocol::ServerEvent::IntentAccepted(key) => {
                            prompt_history.resolve_creation(key, Some(&app));
                            if undo_overlay
                                .as_ref()
                                .map(|overlay| overlay.in_flight)
                                .unwrap_or(false)
                                && undo_accept_key.as_deref() == Some(key.as_str())
                            {
                                undo_overlay = None;
                                recovery_overlay = None;
                                undo_accept_key = None;
                                // TS parity: the exact announce id and the
                                // success outcome of the most consequential
                                // thing the TUI does on its own.
                                announce!(
                                    notice,
                                    toasts,
                                    "undo-done",
                                    crate::toast::ToastKind::Success,
                                    "undo completed and signed, history is preserved".to_string()
                                );
                            }
                            if settings_patches_pending.remove(key.as_str()) {
                                // The applied state echoes through the
                                // republished settings panel, the operator
                                // sees what the harness actually resolved,
                                // which is the honesty loop closing.
                                announce!(
                                    notice,
                                    toasts,
                                    "settings-patch",
                                    crate::toast::ToastKind::Success,
                                    "settings patch applied, the panel echoes the resolved value"
                                        .to_string()
                                );
                            }
                            if connect_pending.as_ref().is_some_and(|p| p.0 == key.as_str()) {
                                if connect_overlay.as_ref().is_some_and(|c| c.is_signing_in()) {
                                    connect_overlay = None;
                                }
                                if let Some((_, label)) = connect_pending.take() {
                                    announce!(
                                        notice,
                                        toasts,
                                        "provider-connect",
                                        crate::toast::ToastKind::Success,
                                        format!("{label} connected. Pick a model with /model")
                                    );
                                }
                            }
                            if let Some(model_id) = model_select_pending.remove(key.as_str()) {
                                // The session row echoes the new model on the
                                // republished snapshot; the notice names what
                                // the operator asked for, never a guess.
                                announce!(
                                    notice,
                                    toasts,
                                    "model-select",
                                    crate::toast::ToastKind::Success,
                                    format!("this conversation now uses model {model_id}")
                                );
                            }
                            if revoke_pending.as_deref() == Some(key.as_str()) {
                                revoke_pending = None;
                                revoke_overlay = None;
                                // The wire acceptance envelope carries no
                                // counts, so the count-rich TS notice is
                                // impossible here without extending the
                                // wire: the health surface fail row is the
                                // revocation evidence exactly like the TS
                                // republish, and the notice says so honestly.
                                announce!(
                                    notice,
                                    toasts,
                                    "revoke",
                                    crate::toast::ToastKind::Success,
                                    "revocation accepted, the health panel fail row carries the verdict"
                                        .to_string()
                                );
                            }
                            if edit_pending.as_deref() == Some(key.as_str()) {
                                edit_pending = None;
                                // TS parity: the exact announce id "saved"
                                // and the announcement copy verbatim - the
                                // signed change is the ledger truth.
                                announce!(
                                    notice,
                                    toasts,
                                    "saved",
                                    crate::toast::ToastKind::Success,
                                    "Saved. The signed change and Undo are in the ledger."
                                        .to_string()
                                );
                            }
                            if let Some(job) = recovery_pending.remove(key.as_str()) {
                                // The applied state echoes through the overlay
                                // events themselves; acceptance needs no notice
                                // beyond clearing in-flight on a missing outcome.
                                let _ = job;
                                recovery_notice_job = recovery_overlay
                                    .as_ref()
                                    .map(|overlay| overlay.job_id.clone())
                                    .or(recovery_notice_job);
                            }
                            if export_pending.as_deref() == Some(key.as_str()) {
                                export_pending = None;
                                if matches!(
                                    share_state.as_ref().map(|state| &state.phase),
                                    Some(SharePhase::Confirm {
                                        in_flight: true,
                                        ..
                                    })
                                ) {
                                    share_state = None;
                                }
                                match export_last_result.take() {
                                    Some(result) => {
                                        let detail = match result.entries_count {
                                            Some(count) => format!(" · {} entries", count),
                                            None => String::new(),
                                        };
                                        announce!(
                                            notice,
                                            toasts,
                                            "export",
                                            crate::toast::ToastKind::Success,
                                            format!(
                                                "Export: {} · {} bytes{detail}",
                                                result.path, result.bytes
                                            )
                                        );
                                    }
                                    None => {
                                        announce!(
                                            notice,
                                            toasts,
                                            "export",
                                            crate::toast::ToastKind::Info,
                                            "export accepted, the result event is still in flight"
                                                .to_string()
                                        );
                                    }
                                }
                            }
                            if let Some(kind) = session_patches_pending.remove(key.as_str()) {
                                match kind {
                                    SessionPatchKind::Effort => notice = Some(format!("Thinking · {}", app.effort.as_deref().unwrap_or("auto"))),
                                    SessionPatchKind::Rename => {
                                        announce!(
                                            notice,
                                            toasts,
                                            "session-rename",
                                            crate::toast::ToastKind::Success,
                                            "session renamed, the label echoes on republish"
                                                .to_string()
                                        );
                                    }
                                    SessionPatchKind::Archive => {
                                        // TS parity: the archive flow ends
                                        // in the session browser, the same
                                        // semantic as the TS view switch,
                                        // honestly mirrored, no friction.
                                        browser = Some(slash::SessionBrowser::new(&app));
                                        announce!(
                                            notice,
                                            toasts,
                                            "session-archive",
                                            crate::toast::ToastKind::Success,
                                            "session archived".to_string()
                                        );
                                    }
                                }
                            }
                        }
                        protocol::ServerEvent::ProviderSignIn(url) => {
                            connect_overlay = Some(connect::Connect::signing_in(url.clone()));
                        }
                        protocol::ServerEvent::IntentRejected {
                            idempotency_key,
                            message,
                            ..
                        } => {
                            if undo_overlay
                                .as_ref()
                                .map(|overlay| overlay.in_flight)
                                .unwrap_or(false)
                                && undo_accept_key.as_deref() == idempotency_key.as_deref()
                            {
                                // The server refused the apply, drift
                                // wording included. The overlay closes: the
                                // operator must re-preview because the
                                // confirmed transition is gone.
                                undo_overlay = None;
                                recovery_overlay = None;
                                undo_accept_key = None;
                                announce!(
                                    notice,
                                    toasts,
                                    "undo",
                                    crate::toast::ToastKind::Danger,
                                    format!("undo refused: {message}")
                                );
                            }
                            if harness_pending.is_some()
                                && harness_pending.as_deref() == idempotency_key.as_deref()
                            {
                                harness_pending = None;
                                announce!(
                                    notice,
                                    toasts,
                                    "harness",
                                    crate::toast::ToastKind::Danger,
                                    format!("harness: {message}")
                                );
                            }
                            if let Some(key) = idempotency_key.as_deref() {
                                prompt_history.resolve_creation(key, None);
                                if settings_patches_pending.remove(key) {
                                    // The validation message is the server
                                    // truth, bounds and key names included.
                                    announce!(
                                        notice,
                                        toasts,
                                        "settings-patch",
                                        crate::toast::ToastKind::Danger,
                                        format!("settings patch refused: {message}")
                                    );
                                }
                                if connect_pending.as_ref().is_some_and(|p| p.0 == key) {
                                    connect_pending = None;
                                    if connect_overlay.as_ref().is_some_and(|c| c.is_signing_in()) {
                                        connect_overlay = None;
                                    }
                                    announce!(
                                        notice,
                                        toasts,
                                        "provider-connect",
                                        crate::toast::ToastKind::Danger,
                                        message.clone()
                                    );
                                }
                                if model_select_pending.remove(key).is_some() {
                                    // The server owns the refusal reason
                                    // verbatim: settle state, provider
                                    // identity or catalog membership.
                                    announce!(
                                        notice,
                                        toasts,
                                        "model-select",
                                        crate::toast::ToastKind::Danger,
                                        message.clone()
                                    );
                                }
                                if revoke_pending.as_deref() == Some(key) {
                                    revoke_pending = None;
                                    revoke_overlay = None;
                                    // The server owns the refusal reason
                                    // verbatim: unknown agent, already
                                    // revoked or a mutation-path absence.
                                    announce!(
                                        notice,
                                        toasts,
                                        "revoke",
                                        crate::toast::ToastKind::Danger,
                                        message.clone()
                                    );
                                }
                                if let Some(kind) = session_patches_pending.remove(key) {
                                    let what = match kind {
                                        SessionPatchKind::Effort => "effort",
                                        SessionPatchKind::Rename => "rename",
                                        SessionPatchKind::Archive => "archive",
                                    };
                                    announce!(
                                        notice,
                                        toasts,
                                        format!("session-{what}"),
                                        crate::toast::ToastKind::Danger,
                                        format!("{what} refused: {message}")
                                    );
                                }
                                if edit_pending.as_deref() == Some(key) {
                                    edit_pending = None;
                                    announce!(
                                        notice,
                                        toasts,
                                        "saved",
                                        crate::toast::ToastKind::Danger,
                                        format!("edit refused: {message}")
                                    );
                                } else if branch_pending
                                    .as_ref()
                                    .is_some_and(|(pending, _)| pending == key)
                                {
                                    branch_pending = None;
                                    retry_overlay = None;
                                    announce!(
                                        notice,
                                        toasts,
                                        "branch",
                                        crate::toast::ToastKind::Danger,
                                        format!("branch refused: {message}")
                                    );
                                } else if let Some(_job) = recovery_pending.remove(key) {
                                    if let Some(overlay) = recovery_overlay.as_mut() {
                                        overlay.in_flight = false;
                                    }
                                    announce!(
                                        notice,
                                        toasts,
                                        "recovery",
                                        crate::toast::ToastKind::Danger,
                                        format!("recovery refused: {message}")
                                    );
                                }
                                if export_pending.as_deref() == Some(key) {
                                    export_pending = None;
                                    export_last_result = None;
                                    if matches!(
                                        share_state.as_ref().map(|state| &state.phase),
                                        Some(SharePhase::Confirm {
                                            in_flight: true,
                                            ..
                                        })
                                    ) {
                                        share_state = None;
                                    }
                                    announce!(
                                        notice,
                                        toasts,
                                        "export",
                                        crate::toast::ToastKind::Danger,
                                        format!("export refused: {message}")
                                    );
                                }
                                if compact_overlay
                                    .as_ref()
                                    .map(|overlay| overlay.in_flight)
                                    .unwrap_or(false)
                                {
                                    // Drift or refusal, the confirmation
                                    // closes; the operator must re-check.
                                    compact_overlay = None;
                                    announce!(
                                        notice,
                                        toasts,
                                        "compact",
                                        crate::toast::ToastKind::Danger,
                                        format!("compact refused: {message}")
                                    );
                                }
                                if idempotency_key.is_none() && (review.loading.is_some() || review.checking.is_some()) {
                                    review.cancel_requests();
                                    review.message = format!("Review failed: {message}");
                                } else if idempotency_key.is_none() && diff_pending.is_some() {
                                    // Keyless refusal correlation: documents.diff
                                    // is the only keyless intent this client emits
                                    // that the server can refuse, so a keyless
                                    // rejection while a diff is in flight is the
                                    // diff's refusal. The honest end of the loading
                                    // row is the server's own wording, never a
                                    // fabricated empty review.
                                    diff_pending = None;
                                    if let Some(viewer) = diff_viewer.as_mut() {
                                        viewer.view = None;
                                    }
                                    announce!(
                                        notice,
                                        toasts,
                                        "diff",
                                        crate::toast::ToastKind::Danger,
                                        format!("diff refused: {message}")
                                    );
                                } else if idempotency_key.is_none()
                                    && matches!(
                                        share_state.as_ref().map(|state| &state.phase),
                                        Some(SharePhase::Paging { .. })
                                    )
                                {
                                    // Same keyless correlation for share paging: a failed
                                    // page is an honest refusal, never a partial transcript
                                    // presented as complete.
                                    share_state = None;
                                    announce!(
                                        notice,
                                        toasts,
                                        "share",
                                        crate::toast::ToastKind::Danger,
                                        format!(
                                            "share cancelled: transcript paging refused: {message}"
                                        )
                                    );
                                }
                            }
                        }
                        _ => {}
                    }
                    if std::env::var_os("NOMO_TUI_WIRE_LOG").is_some() {
                        if let Ok(mut log) = std::fs::OpenOptions::new()
                            .create(true)
                            .append(true)
                            .open(std::env::var_os("NOMO_TUI_WIRE_LOG").unwrap())
                        {
                            use std::io::Write as _;
                            let name = match &event {
                                crate::protocol::ServerEvent::Snapshot(_) => "Snapshot",
                                crate::protocol::ServerEvent::TranscriptAppended { .. } => {
                                    "TranscriptAppended"
                                }
                                crate::protocol::ServerEvent::SessionUpdated(_) => "SessionUpdated",
                                crate::protocol::ServerEvent::IntentAccepted(_) => "IntentAccepted",
                                _ => "other",
                            };
                            let detail =
                                if let crate::protocol::ServerEvent::Snapshot(snap) = &event {
                                    format!(
                                        " status={} sessions={} seqs={}",
                                        snap.session
                                            .as_ref()
                                            .map(|x| x.status.as_str())
                                            .unwrap_or("none"),
                                        snap.sessions
                                            .iter()
                                            .map(|x| x.status.as_str())
                                            .collect::<Vec<_>>()
                                            .join(","),
                                        snap.transcript.as_ref().map(|x| x.latest_seq).unwrap_or(0)
                                    )
                                } else {
                                    String::new()
                                };
                            let _ = writeln!(log, "{name}{detail}");
                        }
                    }
                    // Tool rows stay out of the chat, so a proposal made from
                    // a correction is announced here or it goes unseen.
                    if let Some(found) = slash::proposal_row(&event) {
                        if lesson_announced.as_ref() != Some(&found) {
                            lesson_announced = Some(found);
                            announce!(
                                notice,
                                toasts,
                                "harness",
                                crate::toast::ToastKind::Info,
                                "Lesson: /harness list".to_string()
                            );
                        }
                    }
                    if app.apply(event) {
                        session_changed = true;
                    }
                    updated = true;
                }
                Input::Malformed => {
                    app.malformed_lines += 1;
                    updated = true;
                }
                Input::VersionMismatch(version) => {
                    exit_error = Some(format!(
                        "unsupported TUI protocol version {version} (client speaks 1)"
                    ));
                    break;
                }
                Input::ServerGone => {
                    server_gone = true;
                    break;
                }
            }
        }
        // Clipboard copy outcomes: the detached thread finished its ladder.
        // The OSC52 write happens here, on the UI thread between frames, so
        // the sequence can never interleave with frame bytes on /dev/tty.
        // ratatui's draw is synchronous and the terminal backend owns the
        // same /dev/tty handle, so a write outside draw is the serialization
        // discipline the crate already has - there is no second writer.
        while let Ok((outcome, copy_kind)) = copy_rx.try_recv() {
            match outcome {
                clipboard::CopyOutcome::System => {
                    notice = Some(
                        match copy_kind {
                            CopyKind::Prompt => clipboard::NOTICE_SYSTEM,
                            CopyKind::Selection => "Selection copied to clipboard.",
                        }
                        .to_string(),
                    );
                }
                clipboard::CopyOutcome::Osc52(sequence) => {
                    use std::io::Write as _;
                    let wrote = terminal
                        .backend_mut()
                        .write_all(sequence.as_bytes())
                        .and_then(|_| terminal.backend_mut().flush())
                        .is_ok();
                    notice = Some(
                        if wrote {
                            match copy_kind {
                                CopyKind::Prompt => clipboard::NOTICE_TERMINAL,
                                CopyKind::Selection => "Selection sent to terminal clipboard.",
                            }
                        } else {
                            clipboard::NOTICE_UNAVAILABLE
                        }
                        .to_string(),
                    );
                }
                clipboard::CopyOutcome::TooLarge => {
                    notice = Some(clipboard::NOTICE_TOO_LARGE.to_string());
                }
                clipboard::CopyOutcome::Unavailable => {
                    notice = Some(clipboard::NOTICE_UNAVAILABLE.to_string());
                }
            }
            redraw = true;
        }
        // Queue dispatch, TS parity exactly: the queued prompt sends when
        // the active session is idle, with a FRESH idempotency key. The
        // confirmation the operator sees is the transcript event itself;
        // there is no client-side echo.
        if queued_prompt.is_some()
            && app.has_active_session()
            && !matches!(app.status.as_str(), "running" | "queued")
        {
            let prompt = queued_prompt.take().expect("checked");
            let key = next_idempotency_key();
            // The plan prefix applies at send time exactly like the direct
            // submit path: the queue stores the raw draft (TS queues raw
            // text and prefixes on dispatch, workspace.ts:8690).
            let outgoing = if app.plan_mode() {
                format!("{}{}", slash::PLAN_PROMPT_PREFIX, prompt)
            } else {
                prompt.clone()
            };
            match prompt_submit_intent(&app.session_id, &outgoing, &key) {
                line @ Some(_) => {
                    emit(&mut protocol_out, line)?;
                    notice = Some("queued prompt sent".to_string());
                    redraw = true;
                }
                None => {
                    // The wire would refuse the shape, re-queue honestly
                    // rather than drop operator text.
                    queued_prompt = Some(prompt);
                }
            }
        }
        // Project offer auto-open: only when no panel or editor is open and
        // the operator has not dismissed this root. Re-offers after a server
        // restart re-appear because the dismissal latch is keyed by root and
        // the client never invents offer state.
        if let Some(offer) = app.project_offer.clone() {
            let anything_open = project_panel_open
                || browser.is_some()
                || approvals_panel.is_some()
                || help_scroll.is_some()
                || usage_panel_scroll.is_some()
                || explorer.is_some()
                || ledger_panel.is_some()
                || runs_panel_scroll.is_some()
                || health_panel_scroll.is_some()
                || memory_panel_scroll.is_some()
                || context_panel_scroll.is_some()
                || policy_panel_scroll.is_some()
                || projects_panel_scroll.is_some()
                || documents_panel_scroll.is_some()
                || diff_viewer.is_some()
                || settings_open
                || palette_panel.is_some()
                || detail_panel.is_some()
                || search_input.is_some()
                || composer.is_some()
                || undo_overlay.is_some()
                || compact_overlay.is_some()
                || compact_result_overlay.is_some()
                || retry_overlay.is_some();
            if !project_panel_open && !anything_open && !project_dismissed.contains(&offer.root) {
                project_panel_open = true;
                redraw = true;
            }
        } else if project_panel_open {
            // Offer left the snapshot (decided server-side or withdrawn) ,
            // an open panel must never keep showing a dead offer.
            project_panel_open = false;
            redraw = true;
        }

        // The share paging deadline: a chain that never completes inside
        // its window is an honest refusal, never a silent hang.
        if let Some(state) = share_state.as_ref() {
            if let SharePhase::Paging { deadline_ms, .. } = &state.phase {
                if now_millis() > *deadline_ms {
                    share_state = None;
                    notice = Some(
                        "share cancelled: transcript paging timed out, nothing shared".to_string(),
                    );
                    redraw = true;
                }
            }
        }

        if exit_error.is_some() || server_gone || quit {
            break;
        }

        // Anchoring: only rows appended at the tail can push content down.
        // Paged rows prepend at the head, and cap drops happen at the head ,
        // neither moves bottom-relative scroll offsets.
        let tail_rows = app.take_tail_appended();
        // A snapshot replaces retained history, even within the same
        // session. Cached assistant rows key on seq and byte length, which
        // can both match different text in the replacement.
        if transcript_replaced {
            markdown_cache = render::MarkdownCache::new();
        }
        if session_changed {
            viewport = ChatViewport::default();
            // The composer draft is session-scoped exactly like the
            // TypeScript restore-on-switch: the previous session's text is
            // already safe in the store because the sync ran before the
            // drain, so the open composer adopts the incoming session's
            // draft verbatim and the key follows.
            if let Some(buffer) = composer.as_mut() {
                buffer.history_index = None;
                if editing.is_none() {
                    let key = draft_key_for(&app);
                    let restored = draft_store.drafts().get(&key).cloned().unwrap_or_default();
                    buffer.set(&restored);
                    composer_draft_key = key;
                }
            }
            if draft_dirty {
                if let Err(error) = draft_store.save() {
                    notice = Some(format!("draft save failed: {error}"));
                }
                draft_dirty = false;
                draft_last_save = std::time::Instant::now();
            }
            // The usage panel is session-scoped on the wire: switching
            // sessions closes it and drops its scroll position.
            usage_panel_scroll = None;
            // The documents panel is session-scoped like usage: switching
            // sessions closes it and drops its scroll position.
            documents_panel_scroll = None;
            documents_selected = None;
            // The diff review is session-scoped like the documents panel it
            // derives from: a session change closes it and cancels any
            // in-flight lazy request, the answer for the old workspace can
            // never land in the new one.
            patch_reader=None;
            diff_viewer = None;
            diff_pending = None;
            // The tools panel is session-scoped like usage and documents:
            // the catalog belongs to the focused session, so switching
            // closes it and drops the selection, expansion and filter.
            tools_panel_scroll = None;
            tools_selected = None;
            tools_expanded = None;
            tools_filter = None;
            // The context panel is session-scoped like usage and tools:
            // the context belongs to the focused session, so switching
            // closes it and drops its scroll. memory, policy and projects
            // are workspace-scoped and survive, mirroring runs/health.
            review = review::Review::default();
            if detail_panel.as_ref().is_some_and(|(title,_,_)| matches!(title.as_str(), "Project diff" | "Apply to original?")) {
                detail_panel = None;
                project_review_token = None;
                project_review_message.clear();
            }
            explorer = None;
            context_panel_scroll = None;
            // An undo confirmation belongs to one session workspace: a
            // session change invalidates the confirmed transition, so the
            // overlay can never survive into another workspace.
            undo_overlay = None;
            // /share is session-scoped like the undo confirmation: a
            // switch invalidates the assembly and the digest, sharing a
            // partial transcript presented as complete is the failure this
            // wave exists to prevent.
            share_state = None;
            // The retry overlay is owned by the child session it confirms
            // against: a switch AWAY from that child drops it; the switch
            // INTO the child the branch itself triggered leaves it intact.
            if retry_overlay
                .as_ref()
                .is_some_and(|overlay| overlay.child_session_id != app.session_id)
            {
                retry_overlay = None;
            }
            recovery_overlay = None;
            undo_accept_key = None;
            undo_preview_pending = None;
        }

        // A startup view is a one-shot request, not a keypress. Wait for
        // the first snapshot and its session reset; project access always
        // gets the first decision. Closing a panel must not reopen it.
        if app.connected && !project_panel_open {
            if let Some(view) = initial_view.take() {
                match view.as_str() {
                    "chat" => {}
                    "sessions" => browser = Some(slash::SessionBrowser::new(&app)),
                    "runs" => runs_panel_scroll = Some(0),
                    "documents" => documents_panel_scroll = Some(0),
                    "ledger" => ledger_panel = Some(ledger::Ledger::default()),
                    "approvals" => approvals_panel = Some(ApprovalsPanel::new()),
                    "policy" => policy_panel_scroll = Some(0),
                    "tools" => tools_panel_scroll = Some(0),
                    // The workspace status tab shows subsystem health, not /status.
                    "status" => health_panel_scroll = Some(0),
                    "models" => model_picker = Some(conversation_picker(&app, fresh_start_armed)),
                    "usage" if app.usage_panel.is_some() => usage_panel_scroll = Some(0),
                    "usage" => {
                        detail_panel = Some(("usage".to_string(), slash::usage_lines(&app), 0))
                    }
                    "help" => help_scroll = Some(0),
                    _ => return Err("unsupported initial TUI view".into()),
                }
                redraw = true;
            }
        }

        // Use the same post-drain session, draft and notice for the body
        // and its receipt, even on the first frame after a snapshot switch.
        // Every overlay band row - the notice band plus each visible toast
        // row - costs exactly one transcript row, the TypeScript
        // chatOverlays accounting. One number feeds the frame budget, the
        // scroll math, and the slash menu budget.
        let band_rows = usize::from(notice.is_some()) + toast_rows.len();
        // The right-edge chat rail is gone: the transcript owns the full
        // body width at every terminal size, so wrapping, scroll math and
        // paint share one width with no rail-dependent reflow branch.
        let prior_width = body_width;
        body_width = render::transcript_width(size.0 as usize).max(1);
        let reflow = body_width != prior_width
            && (!transcript_replaced
                || snapshot_reader_row.is_some_and(|row| app.transcript.contains(&row)));
        let appended = !tail_rows.is_empty() && !transcript_replaced;
        if !session_changed && viewport.anchor.is_none() && (reflow || appended) {
            viewport.anchor = reader_before_drain;
        }

        let settings_paused =
            settings_open && !render::settings_fit(size.0 as usize, size.1 as usize);
        // The CLI lends /dev/tty to Neovim. Keep draining NDJSON without
        // consuming keys or painting over the editor.
        if editing_external {
            thread::sleep(Duration::from_millis(20));
            continue;
        }
        if patch_reader.as_mut().is_some_and(|reader|reader.ready()){redraw=true;}
        if pr_job.as_ref().is_some_and(|job| job.is_finished()) {
            app.github_pulls = pr_job.take().unwrap().join().unwrap_or_default();
            redraw = true;
        }
        if git_job.as_ref().is_some_and(|job| job.is_finished()) {
            app.checkout = git_job.take().unwrap().join().unwrap_or_default();
            redraw = true;
        }
        let visible_git = browser.is_some() || explorer.as_ref().is_some_and(|v| v.needs_checkout());
        if visible_git && !git_open {
            next_git = std::time::Instant::now();
        }
        git_open = visible_git;
        if visible_git && git_job.is_none() && std::time::Instant::now() >= next_git {
            next_git = std::time::Instant::now() + Duration::from_secs(20);
            let target = git_target.clone();
            let full = explorer.as_ref().is_some_and(|v| v.needs_checkout());
            git_job = std::thread::Builder::new()
                .name("orbit-local".into())
                .spawn(move || orbit::snapshot(target, full))
                .ok();
        }
        if redraw || updated {
            let mut decision_count = 0;
            let mut decision_complete = false;
            let mut note_decision = |coverage: Option<bool>| {
                if let Some(complete) = coverage {
                    decision_count += 1;
                    decision_complete = complete;
                }
            };
            // Derive after the snapshot drain so even the first paint after
            // a switch can only advertise the incoming session's own draft.
            let session = app.has_active_session().then_some(app.session_id.as_str());
            app.has_prompt_draft =
                composer.is_none() && !draft_store.get_or_empty(session).is_empty();
            // Exactly the TypeScript chatBaseVisible: every
            // frame-replacing overlay hides the chat base, so the pet
            // never docks or perches under one. The composer and the
            // search input are part of the base itself, never overlays.
            let chat_base_visible = !(project_panel_open
                || browser.is_some()
                || approvals_panel.is_some()
                || help_scroll.is_some()
                || usage_panel_scroll.is_some()
                || explorer.is_some()
                || ledger_panel.is_some()
                || runs_panel_scroll.is_some()
                || health_panel_scroll.is_some()
                || memory_panel_scroll.is_some()
                || context_panel_scroll.is_some()
                || policy_panel_scroll.is_some()
                || projects_panel_scroll.is_some()
                || documents_panel_scroll.is_some()
                || diff_viewer.is_some()
                || settings_open
                || palette_panel.is_some()
                || detail_panel.is_some()
                || undo_overlay.is_some()
                || compact_overlay.is_some()
                || compact_result_overlay.is_some()
                || retry_overlay.is_some()
                || todos_panel_scroll.is_some()
                || tools_panel_scroll.is_some()
                || model_picker.is_some()
                || share_state.is_some()
                || edit_confirmation.is_some()
                || recovery_overlay.is_some()
                || revoke_overlay.is_some()
                || pet_card_open);
            // Render the live editor without taking draft ownership until input.
            // Idle shortcuts and async document opens still see an empty editor.
            direct = chat_base_visible
                && type_to_compose
                && !navigation
                && composer.is_none()
                && search_input.is_none()
                && search_state.is_none()
                && editing.is_none()
                && app.pending_approvals().is_empty();
            nav_clicks = chat_base_visible
                && editing.is_none()
                && search_input.is_none()
                && search_state.is_none()
                && app.pending_approvals().is_empty()
                && composer
                    .as_ref()
                    .is_none_or(|b| !b.text.trim_start().starts_with('/'));
            let mut ready = Composer::new();
            if direct {
                ready.set(draft_store.get_or_empty(session));
            }
            let mut lines = viewport.paint(
                size.0 as usize,
                size.1 as usize,
                &app,
                &FrameOptions {
                    symbols: &symbols,
                    scroll: viewport.offset,
                    composer: composer.as_ref().or(direct.then_some(&ready)),
                    theme: ui_theme,
                    notice: notice.as_deref(),
                    toast_rows: &toast_rows,
                    pet_card_open,
                    chat_base_visible,
                    search: search_input.as_ref(),
                    search_hits: Some(&search_hits),
                    editing: editing.is_some(),
                    dismissed_run_error_seq: dismissed_run_error
                        .as_ref()
                        .filter(|(session, _)| session == &app.session_id)
                        .map(|(_, seq)| *seq),
                    motion_frame,
                    run_elapsed_secs: run_started.map(|start| start.elapsed().as_secs()),
                },
                &mut markdown_cache,
                tail_growth(&tail_rows, body_width, &symbols),
            );
            // Full pages own input. Leave the base intact for small-terminal
            // fallbacks, decision overlays and the NIB card.
            if !chat_base_visible
                && size.0 >= 30
                && size.1 >= 10
                && !pet_card_open
                && !project_panel_open
                && undo_overlay.is_none()
                && recovery_overlay.is_none()
                && retry_overlay.is_none()
                && edit_confirmation.is_none()
                && revoke_overlay.is_none()
                && compact_overlay.is_none()
                && share_state.is_none()
            {
                render::page(&mut lines, size.0 as usize, notice.is_some());
            }
            // Slash completion menu: shown while the composer holds a bare
            // `/command` draft, unless Esc/Tab dismissed it. Painted before
            // the panels below so a real overlay always wins.
            if let Some(buffer) = composer.as_ref() {
                if suggestion_cache_draft != buffer.text {
                    suggestion_cache_draft = buffer.text.clone();
                    suggestion_cache = slash::suggestions(&buffer.text);
                }
                if render::slash_menu_visible(
                    size.0 as usize,
                    size.1 as usize,
                    band_rows,
                    draft_rows_for(&composer, size.0 as usize, size.1 as usize),
                    editing.is_some(),
                    search_input.is_some(),
                    suggestions_dismissed,
                    suggestion_cache.is_empty(),
                ) {
                    render::overlay_slash_menu(
                        &mut lines,
                        size.0 as usize,
                        size.1 as usize,
                        band_rows,
                        draft_rows_for(&composer, size.0 as usize, size.1 as usize),
                        &suggestion_cache,
                        suggestion_selection,
                        &symbols,
                        ui_theme,
                    );
                }
            }
            if let Some(panel) = approvals_panel.as_mut() {
                panel.clamp(app.pending_approvals().len());
                let now = now_millis();
                overlay_approvals_panel(
                    &mut lines,
                    size.0 as usize,
                    size.1 as usize,
                    panel,
                    &app.pending_approvals(),
                    now,
                    &symbols,
                    ui_theme,
                );
            }
            if project_panel_open {
                if let Some(offer) = app.project_offer.as_ref() {
                    note_decision(overlay_project_panel(
                        &mut lines,
                        size.0 as usize,
                        size.1 as usize,
                        offer,
                        &symbols,
                        ui_theme,
                    ));
                }
            }
            if let Some(panel) = palette_panel.as_ref() {
                let filtered = panel.filtered(&app.palette);
                overlay_palette_panel(
                    &mut lines,
                    size.0 as usize,
                    size.1 as usize,
                    panel,
                    &filtered,
                    app.palette.is_empty(),
                    &symbols,
                    ui_theme,
                );
            }
            if let Some(panel) = model_picker.as_ref() {
                let catalog = picker_catalog(&app, panel);
                let rows = render::model_rows_for_provider(&catalog, panel.provider);
                let filtered = panel.filtered(&rows);
                overlay_model_panel(
                    &mut lines,
                    size.0 as usize,
                    size.1 as usize,
                    panel,
                    &filtered,
                    Some(&catalog),
                    &symbols,
                    ui_theme,
                );
            }
            if let Some((title, content, detail_scroll)) = detail_panel.as_ref() {
                overlay_detail_panel(
                    &mut lines,
                    size.0 as usize,
                    size.1 as usize,
                    title,
                    content,
                    *detail_scroll,
                    &symbols,
                    ui_theme,
                );
            }
            if let Some(viewer) = diff_viewer.as_mut() {
                // The diff review paints like the TS detail surface: the
                // DIFF header line, the hunk panel, the verbatim footer
                // hints. The count re-derives from the current open list at
                // paint time; the loading row is honest while the lazy
                // payload is in flight, never fabricated content.
                let inner = (size.0 as usize).saturating_sub(8).max(24);
                let body_rows = (size.1 as usize).saturating_sub(8).max(1);
                let rows: Vec<String> = if viewer.empty {
                    vec![
                        "No outstanding changes. Every edit is undone or kept.".to_string(),
                        String::new(),
                        "Esc closes diff review.".to_string(),
                    ]
                } else {
                    match viewer.view.as_mut() {
                        Some(view) => {
                            let count = app
                                .documents_panel
                                .as_ref()
                                .map(|panel| state::open_operations(&panel.operations).len())
                                .unwrap_or(1)
                                .max(1);
                            // renderDiffPanel windows its body internally
                            // against the panel height; the rust panel fits
                            // the overlay body minus the surrounding rows.
                            render::diff_detail_lines(
                                view,
                                viewer.index,
                                count,
                                &viewer.path,
                                &viewer.kind,
                                &viewer.id,
                                inner,
                                body_rows.saturating_sub(8).max(8),
                            )
                        }
                        None => vec![
                            format!(
                                "DIFF {} of ...: {} ({} {})",
                                viewer.index + 1,
                                viewer.path,
                                viewer.kind,
                                viewer.id.chars().take(8).collect::<String>()
                            ),
                            String::new(),
                            "loading diff - one request in flight".to_string(),
                            String::new(),
                            "Esc closes diff review.".to_string(),
                            "/diff-next steps to the next outstanding operation.".to_string(),
                        ],
                    }
                };
                render::overlay_diff_panel(
                    &mut lines,
                    size.0 as usize,
                    size.1 as usize,
                    &rows,
                    &symbols,
                    ui_theme,
                );
            }
            if let Some(usage_at) = usage_panel_scroll {
                let content = slash::usage_panel_lines(&app, symbols.ascii);
                render::overlay_usage_panel(
                    &mut lines,
                    size.0 as usize,
                    size.1 as usize,
                    &content,
                    usage_at,
                    &symbols,
                    ui_theme,
                );
            }
            if let Some(todos_at) = todos_panel_scroll {
                let content = slash::todos_panel_lines(&app, symbols.ascii);
                render::overlay_todos_panel(
                    &mut lines,
                    size.0 as usize,
                    size.1 as usize,
                    &content,
                    todos_at,
                    &symbols,
                    ui_theme,
                );
            }
            if review.open {
                review.paint(&mut lines, size.0 as usize, &symbols, ui_theme, &app);
            } else if let Some(view) = explorer.as_mut() {
                view.paint(&mut lines, size.0 as usize, &symbols, ui_theme, &app);
            }
            if let Some(panel) = ledger_panel.as_mut() {
                panel.paint(&mut lines, size.0 as usize, &symbols, ui_theme, &app);
            }
            if let Some(runs_at) = runs_panel_scroll {
                let ascii = std::env::var("NOMO_TUI_SYMBOLS").as_deref() == Ok("ascii");
                // The inspector replaces the list content exactly like the
                // TS detail pane; a run row that left the wire panel mid-
                // inspect renders the honest absence instead of stale facts.
                let inner_width = 100usize.min((size.0 as usize).saturating_sub(6));
                let content =
                    match runs_inspect.as_deref() {
                        Some(run_id) => {
                            match app.runs_panel.as_ref().and_then(|panel| {
                                panel.rows.iter().find(|row| row.run_id == run_id)
                            }) {
                                Some(run) => slash::run_inspector_lines(&app, run, inner_width),
                                None => vec![
                                    "RUN".to_string(),
                                    String::new(),
                                    "This run left the wire runs panel.".to_string(),
                                    "Esc returns to the runs list.".to_string(),
                                ],
                            }
                        }
                        None => {
                            let effective = app
                                .runs_panel
                                .as_ref()
                                .filter(|panel| !panel.rows.is_empty())
                                .map(|panel| runs_selected.unwrap_or(0).min(panel.rows.len() - 1));
                            slash::runs_panel_lines_selected(&app, ascii, effective)
                        }
                    };
                render::overlay_runs_panel(
                    &mut lines,
                    size.0 as usize,
                    size.1 as usize,
                    &content,
                    runs_at,
                    &symbols,
                    ui_theme,
                );
            }
            if let Some(health_at) = health_panel_scroll {
                let ascii = std::env::var("NOMO_TUI_SYMBOLS").as_deref() == Ok("ascii");
                let content = slash::health_panel_rows(&app, ascii);
                render::overlay_health_panel(
                    &mut lines,
                    size.0 as usize,
                    size.1 as usize,
                    &content,
                    health_at,
                    &symbols,
                    ui_theme,
                );
            }
            if let Some(tools_at) = tools_panel_scroll {
                // The filtered count comes from the projection itself; an
                // unset cursor means the first row, a cursor past a
                // shrunken filter result clamps rather than pointing at
                // nothing. Two passes: the count first, the rendering with
                // the clamped selection second.
                let count = slash::tools_panel_render(&app, None, None, tools_filter.as_deref()).2;
                let effective = if count == 0 {
                    (None, None)
                } else {
                    (
                        Some(tools_selected.unwrap_or(0).min(count - 1)),
                        tools_expanded.filter(|index| *index < count),
                    )
                };
                let (content, _, _) = slash::tools_panel_render(
                    &app,
                    effective.0,
                    effective.1,
                    tools_filter.as_deref(),
                );
                render::overlay_tools_panel(
                    &mut lines,
                    size.0 as usize,
                    size.1 as usize,
                    &content,
                    tools_at,
                    &symbols,
                    ui_theme,
                );
            }
            if let Some(memory_at) = memory_panel_scroll {
                let content = slash::memory_panel_render(&app);
                render::overlay_memory_panel(
                    &mut lines,
                    size.0 as usize,
                    size.1 as usize,
                    &content,
                    memory_at,
                    &symbols,
                    ui_theme,
                );
            }
            if let Some(context_at) = context_panel_scroll {
                let content = slash::context_panel_render(&app);
                render::overlay_context_panel(
                    &mut lines,
                    size.0 as usize,
                    size.1 as usize,
                    &content,
                    context_at,
                    &symbols,
                    ui_theme,
                );
            }
            if let Some(policy_at) = policy_panel_scroll {
                let content = slash::policy_panel_view(&app, size.0 as usize, &symbols);
                render::overlay_policy_panel(
                    &mut lines,
                    size.0 as usize,
                    size.1 as usize,
                    &content,
                    policy_at,
                    &symbols,
                    ui_theme,
                );
            }
            if let Some(projects_at) = projects_panel_scroll {
                let content = slash::projects_panel_render(&app);
                render::overlay_projects_panel(
                    &mut lines,
                    size.0 as usize,
                    size.1 as usize,
                    &content,
                    projects_at,
                    &symbols,
                    ui_theme,
                );
            }
            if let Some(documents_at) = documents_panel_scroll {
                // An unset cursor means the newest operation, the row an
                // undo most often aims at. A cursor past a shrunken
                // operation list clamps rather than pointing at nothing.
                let count = app
                    .documents_panel
                    .as_ref()
                    .map(|panel| panel.operations.len())
                    .unwrap_or(0);
                let effective = if count == 0 {
                    None
                } else {
                    Some(documents_selected.unwrap_or(count - 1).min(count - 1))
                };
                render::overlay_documents_panel(
                    &mut lines,
                    size.0 as usize,
                    size.1 as usize,
                    &app,
                    effective,
                    documents_at,
                    &symbols,
                    ui_theme,
                );
            }
            if settings_open && !settings_paused {
                menu.paint(
                    &mut lines,
                    size.0 as usize,
                    size.1 as usize,
                    &preferences::View {
                        app: &app,
                        theme: ui_theme,
                        motion: motion_enabled,
                        symbols: &symbols,
                    },
                    motion_frame,
                );
            }
            if let Some(help_at) = help_scroll {
                let inner = 60usize.min((size.0 as usize).saturating_sub(6));
                let lines_help = help_rows(inner.saturating_sub(2), &symbols);
                help_scroll = Some(overlay_help_panel(
                    &mut lines,
                    size.0 as usize,
                    size.1 as usize,
                    &lines_help,
                    help_at,
                    &symbols,
                    ui_theme,
                ));
            }
            if let Some(panel) = browser.as_ref() {
                render::overlay_browser_panel(
                    &mut lines,
                    size.0 as usize,
                    size.1 as usize,
                    &app,
                    panel,
                    &symbols,
                    ui_theme,
                );
            }
            if settings_paused {
                last_settings_click = None;
                render::overlay_settings_pause(
                    &mut lines,
                    size.0 as usize,
                    size.1 as usize,
                    menu.editing(),
                    menu.filtering(),
                    &symbols,
                    ui_theme,
                );
            }
            if let Some(state) = share_state.as_ref() {
                let share_lines: Vec<String> = match &state.phase {
                    SharePhase::Paging { .. } => vec![
                        "READING THE FULL TRANSCRIPT".to_string(),
                        String::new(),
                        "reading the full transcript".to_string(),
                        "Nothing is shared from a partial transcript.".to_string(),
                        String::new(),
                        "Esc cancel".to_string(),
                    ],
                    SharePhase::Confirm {
                        document,
                        retained_window,
                        ..
                    } => {
                        // The destination line is the honest adaptation of
                        // the TS copy: the filename is generated server-side
                        // at apply time, so the client names the folder and
                        // the generation truth rather than inventing a path.
                        let folder = std::env::var("NOMO_EXPORT_DIR")
                            .unwrap_or_else(|_| "nomo-exports".to_string());
                        let destination =
                            format!("{folder}/session-share-<generated server-side>.json");
                        let tail: Vec<(String, String)> = document
                            .events
                            .iter()
                            .rev()
                            .take(4)
                            .rev()
                            .map(|event| (event.kind.clone(), event.text.clone()))
                            .collect();
                        render::share_preview_lines(
                            &document.title,
                            document.events.len(),
                            &destination,
                            &tail,
                            *retained_window,
                        )
                    }
                };
                render::overlay_share_panel(
                    &mut lines,
                    size.0 as usize,
                    size.1 as usize,
                    &share_lines,
                    &symbols,
                    ui_theme,
                );
            }
            if let Some(result) = compact_result_overlay.as_ref() {
                overlay_compact_result(
                    &mut lines,
                    size.0 as usize,
                    size.1 as usize,
                    result,
                    &symbols,
                    ui_theme,
                );
            }
            if let Some(confirmation) = edit_confirmation.as_ref() {
                let (path, original, edited, _revision) = confirmation;
                let edit_rows = render::edit_confirmation_lines(path, original, edited);
                note_decision(render::overlay_recovery_panel(
                    &mut lines,
                    size.0 as usize,
                    size.1 as usize,
                    &edit_rows,
                    &symbols,
                    ui_theme,
                ));
            }
            // Recovery and undo confirmations paint last: they are mutation
            // decisions, and nothing may cover them while open.
            if let Some(overlay) = recovery_overlay.as_ref() {
                let recovery_rows = render::recovery_overlay_lines(
                    &overlay.job_id,
                    overlay.plan.as_ref(),
                    overlay.outcome.as_ref(),
                    overlay.status.as_ref(),
                    overlay.in_flight,
                    overlay.read_only,
                );
                note_decision(render::overlay_recovery_panel(
                    &mut lines,
                    size.0 as usize,
                    size.1 as usize,
                    &recovery_rows,
                    &symbols,
                    ui_theme,
                ));
            }
            if let Some(overlay) = undo_overlay.as_ref() {
                note_decision(overlay_undo_panel(
                    &mut lines,
                    size.0 as usize,
                    size.1 as usize,
                    overlay,
                    &symbols,
                    ui_theme,
                ));
            }
            // The revocation confirmation paints with the undo overlay:
            // it is a mutation decision, and nothing may cover it.
            if let Some(overlay) = revoke_overlay.as_ref() {
                note_decision(overlay_revoke_panel(
                    &mut lines,
                    size.0 as usize,
                    size.1 as usize,
                    overlay,
                    &symbols,
                    ui_theme,
                ));
            }
            if retry_overlay.is_some() {
                note_decision(overlay_retry_panel(
                    &mut lines,
                    size.0 as usize,
                    size.1 as usize,
                    &symbols,
                    ui_theme,
                ));
            }
            let compact_takeover = decision_count > 0;
            let other_decision_exists = edit_confirmation.is_some()
                || recovery_overlay.is_some()
                || undo_overlay.is_some()
                || revoke_overlay.is_some()
                || project_panel_open
                || retry_overlay.is_some();
            let compact_ready = !compact_takeover
                && compact_overlay.as_ref().is_some_and(|state| {
                    overlay_compact_panel(
                        &mut lines,
                        size.0 as usize,
                        size.1 as usize,
                        &state.label,
                        state.in_flight,
                        &symbols,
                        ui_theme,
                    )
                });
            workspace_page = if settings_open {Some(4)} else if tools_panel_scroll.is_some() {Some(3)}
                else if runs_panel_scroll.is_some() {Some(2)} else if browser.is_some() {Some(1)} else if nav_clicks {Some(0)} else {None};
            if explorer.is_some() || decision_count > 0 || compact_overlay.is_some() || diff_viewer.is_some() || detail_panel.is_some()
                || approvals_panel.is_some() || palette_panel.is_some() || model_picker.is_some()
                || share_state.is_some() || settings_paused || !app.pending_approvals().is_empty() {
                workspace_page = None;
            }
            if let Some(active @ 1..=4) = workspace_page {
                render::page_tabs(&mut lines,size.0 as usize,&symbols,ui_theme,active);
            }
            if !chat_base_visible && decision_count == 0 && !project_panel_open && compact_overlay.is_none()
                && share_state.is_none() && !settings_paused && !pet_card_open {
                use render::Surface;
                let surface = if settings_open { Some(Surface::Settings) }
                else if browser.is_some() { Some(Surface::Sessions) }
                else if runs_panel_scroll.is_some() { Some(Surface::Runs) }
                else if tools_panel_scroll.is_some() { Some(Surface::Tools) }
                else if model_picker.is_some() { Some(Surface::Models) }
                else if memory_panel_scroll.is_some() { Some(Surface::Memory) }
                else if policy_panel_scroll.is_some() { Some(Surface::Policy) }
                else if context_panel_scroll.is_some() { Some(Surface::Context) }
                else if projects_panel_scroll.is_some() { Some(Surface::Projects) }
                else if documents_panel_scroll.is_some() { Some(Surface::Documents) }
                else if usage_panel_scroll.is_some() { Some(Surface::Usage) }
                else if health_panel_scroll.is_some() { Some(Surface::Health) }
                else if approvals_panel.is_some() { Some(Surface::Approvals) }
                else if palette_panel.is_some() { Some(Surface::Commands) }
                else if help_scroll.is_some() { Some(Surface::Help) }
                else if todos_panel_scroll.is_some() { Some(Surface::Todos) }
                else if ledger_panel.is_some() { Some(Surface::Evidence) }
                else if diff_viewer.is_some() { Some(Surface::Diff) }
                else if detail_panel.is_some() { Some(Surface::Detail) }
                else { None };
                if let Some(surface)=surface {
                    surface.decorate(&mut lines,size.0 as usize,&symbols,ui_theme,&app,motion_frame);
                }
            }
            if let Some(reader)=patch_reader.as_mut(){reader.paint(&mut lines,size.0 as usize,&symbols,ui_theme);}
            // The live selection composites reverse video into the painted
            // rows at cell precision, after every overlay: the highlight
            // covers exactly what the operator sees, exactly the TypeScript
            // post-paint pass. Span splitting inside apply_reverse_highlight
            // keeps the row model overlap-free for draw_lines.
            // Pin the same bound as the rows that copy-on-release will read.
            selection_limit = frame_selection_limit(size.0 as usize);
            if let Some((anchor, _)) = selection.active {
                if let Some(row) = lines.get(anchor.y) {
                    selection_limit = row.selection_width(selection_limit, anchor.x);
                }
            }
            if let Some((select_start, select_end)) = selection.endpoints(selection_limit) {
                for row_index in select_start.y..=select_end.y {
                    if let Some(row) = lines.get_mut(row_index) {
                        if let Some((from, to)) = crate::mouse_selection::row_range(
                            row_index,
                            select_start,
                            select_end,
                            selection_limit,
                        ) {
                            crate::mouse_selection::apply_reverse_highlight(row, from, to);
                        }
                    }
                }
            }
            // The copy-on-release extraction reads this clone: exactly the
            // frame the operator saw while dragging, never a recompute.
            // Empty while no selection lives, so idle frames cost nothing.
            painted_rows = if selection.active.is_some() {
                lines.clone()
            } else {
                Vec::new()
            };
            // Publish only the field that survived all overlays, including
            // small-terminal clipping. The startup card may use the space
            // above it but must never hide the field or a decision surface.
            prompt_row = lines.iter().position(|row| row.prompt_target);
            painted_overlays =
                render::PaintedOverlays::from_frame(size.0 as usize, &lines, &toast_rows);
            let strip_row = (size.1 as usize).saturating_sub(1 + usize::from(notice.is_some()));
            let frame = terminal.draw(|frame| {
                draw_lines(frame, &lines, ui_theme, Some(strip_row));
                if let Some(overlay) = &connect_overlay {
                    overlay.draw(frame);
                }
            })?;
            let frame_matches = (frame.area.width, frame.area.height) == size;
            compact_yielding = compact_takeover && frame_matches;
            let front_ready = frame_matches && decision_count == 1 && decision_complete;
            if frame_matches {
                // Retain the overlap guard until the other decision exits, even
                // after discarding the unsent Compact that first established it.
                compact_overlap = other_decision_exists
                    && (compact_overlap
                        || compact_overlay.is_some()
                        || compact_result_overlay.is_some());
                if compact_yielding
                    && compact_overlay
                        .as_ref()
                        .is_some_and(|state| !state.in_flight)
                {
                    // A sent request still owns its lock, but an unsent review
                    // never silently restores when the visible decision closes.
                    compact_overlay = None;
                }
            }
            // Do not interpret a key already in the tty queue as consent to a
            // newly painted review (for example one write of /compact, Enter, y).
            // Crossterm's Unix tty reader skips its parser queue on a zero
            // timeout, so give the first review a small positive poll window.
            let review_buffered_input = compact_ready
                && frame_matches
                && !compact_review_painted
                && event::poll(Duration::from_millis(8))?;
            let front_buffered_input = compact_overlap
                && front_ready
                && !compact_front_complete
                && event::poll(Duration::from_millis(8))?;
            compact_review_painted = compact_ready && frame_matches && !review_buffered_input;
            compact_front_complete = compact_overlap && front_ready && !front_buffered_input;
            redraw = review_buffered_input || front_buffered_input;
            // Test-only hook: proves the panic path end-to-end (hook capture,
            // guard unwind, post-restore stderr print). Never fires without
            // the env var, which the production server never sets.
            if std::env::var_os("NOMO_TUI_FORCE_PANIC").is_some() {
                panic!("forced panic for verification");
            }
        }

        // Scrollback paging: hitting the oldest retained row with more
        // history available requests exactly one older page.
        if viewport.at_oldest()
            && !matches!(
                share_state.as_ref().map(|state| &state.phase),
                Some(SharePhase::Paging { .. })
            )
        {
            if let Some(before) = app.page_request_needed() {
                let line = transcript_page_intent(&app.session_id, Some(before), None);
                emit(&mut protocol_out, line)?;
                app.note_page_requested(before);
            }
        }

        // Run-clock bookkeeping: the clock starts at the first frame the
        // session reports active and stops when it settles, so the elapsed
        // readout is honest even if the wire reconnects mid-run.
        if render::run_active(&app) {
            if run_started.is_none() {
                run_started = Some(std::time::Instant::now());
            }
        } else {
            run_started = None;
        }

        if !event::poll(Duration::from_millis(100))? {
            // Motion tick: repaint at the TypeScript 10fps cadence while a
            // run is active, and repaint while a notice or any toast is
            // alive so expiry lands on time even in an idle session,
            // exactly the TypeScript toast timer's job. The toast life bar
            // drains on the same clock. An idle noticeless session costs
            // zero wakeups beyond the poll itself and the frame stays
            // frozen.
            if render::run_active(&app) || intro_ticks > 0 {
                intro_ticks = intro_ticks.saturating_sub(1);
                // Freeze decoration, not the elapsed clock or live status.
                if motion_enabled {
                    motion_frame = motion_frame.wrapping_add(1);
                }
                redraw = true;
            } else if notice.is_some() || !toasts.is_empty() {
                redraw = true;
            }
            continue;
        }
        // Resolve physical input before translating dashboard clicks to navigation keys.
        let input = event::read()?;
        if let Some(reader)=patch_reader.as_mut(){
            if let Event::Key(key)=input{
                if key.kind==KeyEventKind::Press && reader.key(key.code){patch_reader=None;}
            }
            redraw=true;
            continue;
        }
        // The connect overlay owns keys, paste and mouse while open, so a key
        // can never reach the composer or a decision underneath it.
        if let Some(overlay) = connect_overlay.as_mut() {
            if !matches!(input, Event::Resize(..)) {
                match overlay.handle(&input) {
                    connect::Outcome::Stay => {}
                    connect::Outcome::Close => connect_overlay = None,
                    connect::Outcome::Submit {
                        provider_id,
                        label,
                        api_key,
                    } => {
                        connect_overlay = None;
                        let key_out = next_idempotency_key();
                        match protocol::provider_connect_intent(provider_id, &api_key, &key_out) {
                            Some(line) => {
                                connect_pending = Some((key_out, label));
                                notice = Some(format!("connecting to {label}..."));
                                emit(&mut protocol_out, Some(line))?;
                            }
                            None => notice = Some("that key is too long, nothing sent".to_string()),
                        }
                    }
                }
                redraw = true;
                continue;
            }
        }
        // A tab change never sends the draft or confirms a pending choice.
        if let Some(current) = workspace_page.filter(|_| app.connected) {
            let target = match &input {
                Event::Key(k) if k.kind == KeyEventKind::Press && k.modifiers == KeyModifiers::ALT => match k.code {
                    KeyCode::Char(d @ '1'..='5') => Some((d as u8 - b'1') as usize),
                    _ => None,
                },
                Event::Mouse(m) if m.kind == MouseEventKind::Down(MouseButton::Left) && m.modifiers.is_empty() =>
                    painted_overlays.shortcut(m.row as usize,m.column as usize)
                        .and_then(|key| render::TABS.iter().position(|(id,_)| *id == key)),
                _ => None,
            };
            if let Some(next) = target {
                if next == current && current != 0 { continue; }
                selection.clear();
                composer = None;
                suggestions_dismissed = false;
                suggestion_selection = 0;
                navigation = next != 0;
                browser = (next == 1).then(|| slash::SessionBrowser::new(&app));
                runs_selected = None;
                runs_inspect = None;
                tools_selected = None;
                tools_expanded = None;
                tools_filter = None;
                runs_panel_scroll = (next == 2).then_some(0);
                tools_panel_scroll = (next == 3).then_some(0);
                settings_open = next == 4;
                menu = preferences::Menu::default();
                last_settings_click = None;
                redraw = true;
                continue;
            }
        }
        if direct {
            let enter_editor = match &input {
                Event::Paste(_) => true,
                Event::Key(k) if k.kind == KeyEventKind::Press => {
                    if k.code == KeyCode::Esc && !render::run_active(&app) {
                        navigation = true;

                        redraw = true;
                        continue;
                    }
                    matches!(
                        k.code,
                        KeyCode::Char(_)
                            | KeyCode::Enter
                            | KeyCode::Backspace
                            | KeyCode::Left
                            | KeyCode::Right
                            | KeyCode::Delete
                            | KeyCode::Tab
                            | KeyCode::Up
                            | KeyCode::Down
                    ) && (matches!(k.modifiers, KeyModifiers::NONE | KeyModifiers::SHIFT)
                        || k.code == KeyCode::Char('j') && k.modifiers == KeyModifiers::CONTROL)
                }
                _ => false,
            };
            if enter_editor {
                if let Some(error) = render::failed_run_rail_row(&app, None) {
                    dismissed_run_error = Some((app.session_id.clone(), error.seq));
                }
                composer_draft_key = draft_key_for(&app);
                let mut buffer = Composer::new();
                buffer.set(
                    draft_store
                        .drafts()
                        .get(&composer_draft_key)
                        .map(String::as_str)
                        .unwrap_or(""),
                );
                composer = Some(buffer);
                suggestions_dismissed = false;
                suggestion_selection = 0;
                direct = false;
            }
        }
        if let (Some(panel), Event::Mouse(mouse)) = (ledger_panel.as_mut(), &input) {
            if mouse.kind == MouseEventKind::Down(MouseButton::Left) {
                panel.click(mouse.column as usize, mouse.row as usize, &app);
                redraw = true;
                continue;
            }
        }
        let input = match input {
            Event::Mouse(mouse)
                if settings_open && mouse.kind == MouseEventKind::Down(MouseButton::Left) =>
            {
                if settings_paused {
                    continue;
                }
                let Some(index) = menu.click(mouse.column as usize, mouse.row as usize) else {
                    continue;
                };
                let now = std::time::Instant::now();
                let double = last_settings_click.is_some_and(|(i, at)| {
                    i == index && now.duration_since(at) <= Duration::from_millis(450)
                });
                last_settings_click = Some((index, now));
                if !double {
                    redraw = true;
                    continue;
                }
                Event::Key(event::KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
            }
            Event::Mouse(mouse)
                if nav_clicks
                    && app.connected
                    && mouse.kind == MouseEventKind::Down(MouseButton::Left)
                    && mouse.modifiers.is_empty() =>
            {
                if let Some(index) =
                    painted_overlays.recent(mouse.row as usize, mouse.column as usize)
                {
                    if let Some(session) = app.sessions.get(index) {
                        // As in the session browser, inspect first. Enter switches.
                        let mut panel = slash::SessionBrowser::new(&app);
                        panel.collapsed.clear();
                        let entries = panel.rows(&app);
                        if let Some(i) = entries.iter().position(|row| {
                            matches!(row, slash::BrowserRow::Entry(entry) if entry.id == session.id)
                        }) {
                            panel.cursor=i;
                            panel.inspecting=Some(session.id.clone());
                        }
                        browser = Some(panel);
                        composer = None;
                        selection.clear();
                        redraw = true;
                    }
                    continue;
                }
                if let Some(key) =
                    painted_overlays.shortcut(mouse.row as usize, mouse.column as usize)
                {
                    selection.clear();
                    // Draft sync already persisted this session's text in memory.
                    composer = None;
                    suggestions_dismissed = false;
                    suggestion_selection = 0;
                    if key == render::PALETTE_SHORTCUT {
                        Event::Key(event::KeyEvent::new(
                            KeyCode::Char('p'),
                            KeyModifiers::CONTROL,
                        ))
                    } else {
                        Event::Key(event::KeyEvent::new(KeyCode::Char(key), KeyModifiers::NONE))
                    }
                } else {
                    Event::Mouse(mouse)
                }
            }
            other => other,
        };
        if motion_enabled && matches!(input, Event::Key(_) | Event::Paste(_)) {
            intro_ticks = if settings_open || browser.is_some() { 40 } else { 7 };
        }
        if let Some(row) = prompt_row {
            let margin = render::chat_panel_margin_x(size.0 as usize);
            if matches!(&input, Event::Mouse(mouse) if mouse.kind==MouseEventKind::Down(MouseButton::Left)
                && mouse.modifiers.is_empty() && mouse.row as usize==row
                && (margin..size.0 as usize-margin).contains(&(mouse.column as usize)))
                || matches!(&input,Event::Key(k) if k.code==KeyCode::Enter && k.kind==KeyEventKind::Press)
            {
                navigation = false;
                selection.clear();
                redraw = true;
                continue;
            }
        }
        match input {
            Event::Mouse(_) | Event::Paste(_)
                if settings_paused || (compact_overlay.is_some() && !compact_yielding) => {}
            Event::Mouse(mouse) => {
                // A click anywhere on a painted toast row dismisses that
                // toast, exactly the TypeScript accelerator (runner.ts:3330):
                // the queue already ages out on its own, so this is never
                // the only way to clear it - Ctrl+B is the keyboard exit.
                // The hit region is the assembly's own geometry (right
                // aligned rows directly above the separator), never a
                // guessed strip.
                if matches!(mouse.kind, MouseEventKind::Down(_)) {
                    if !app.connected {
                        initial_view = None;
                    }
                    if let Some(id) =
                        painted_overlays.toast_hit(mouse.row as usize, mouse.column as usize)
                    {
                        toasts.dismiss(id);
                        redraw = true;
                        continue;
                    }
                }
                match mouse.kind {
                    // The transcript has no right-edge navigation target.
                    // A press on its padding behaves like ordinary text.
                    // Extraction reads the rows clone of the frame the
                    // operator actually saw, never a recomputed guess, and
                    // copying stops at the transcript text edge so a drag
                    // ending over the rail column pastes no status text.
                    MouseEventKind::Down(MouseButton::Left) => {
                        // A session click is inspect-only. Opening a conversation
                        // still takes Enter on the inspector's verified selection.
                        if mouse.modifiers.is_empty()
                            && !compact_overlap
                            && !project_panel_open
                            && undo_overlay.is_none()
                            && revoke_overlay.is_none()
                            && recovery_overlay.is_none()
                            && retry_overlay.is_none()
                            && edit_confirmation.is_none()
                        {
                            if let Some(panel) = browser.as_mut().filter(|p| p.inspecting.is_none())
                            {
                                if let Some(index) = painted_overlays
                                    .session_at(mouse.row as usize, mouse.column as usize)
                                {
                                    match panel.rows(&app).get(index) {
                                        Some(slash::BrowserRow::Section { id, .. }) => {
                                            let name = format!("section:{}", id.word());
                                            if !panel.collapsed.remove(&name) {
                                                panel.collapsed.insert(name);
                                            }
                                        }
                                        Some(slash::BrowserRow::Entry(entry)) => {
                                            panel.inspecting = Some(entry.id.clone())
                                        }
                                        None => continue,
                                    }
                                    panel.cursor = index;
                                    selection.clear();
                                    redraw = true;
                                    continue;
                                }
                            }
                        }
                        // Clickable strip chips first, exactly the TypeScript
                        // hit-target ordering where an interactive target
                        // wins over the passive text fallback. The strip row
                        // is the frame's last row, or the one above it while
                        // a notice band rides the bottom; the spans are
                        // visible-cell offsets inside the strip string plus
                        // the painted leading space and the panel margin.
                        let strip_frame_row = if notice.is_some() {
                            (size.1 as usize).saturating_sub(2)
                        } else {
                            (size.1 as usize).saturating_sub(1)
                        };
                        let panels_open = browser.is_some()
                            || approvals_panel.is_some()
                            || help_scroll.is_some()
                            || usage_panel_scroll.is_some()
                            || explorer.is_some()
                            || ledger_panel.is_some()
                            || documents_panel_scroll.is_some()
                            || settings_open
                            || todos_panel_scroll.is_some()
                            || runs_panel_scroll.is_some()
                            || health_panel_scroll.is_some()
                            || tools_panel_scroll.is_some()
                            || palette_panel.is_some()
                            || detail_panel.is_some()
                            || project_panel_open
                            || model_picker.is_some();
                        let mut chip_action: Option<render::StripChip> = None;
                        if mouse.row as usize == strip_frame_row && !panels_open {
                            let run_elapsed_secs =
                                run_started.map(|start| start.elapsed().as_secs());
                            let (_, targets) = render::status_strip_targeted(
                                &app,
                                &symbols,
                                motion_frame,
                                run_elapsed_secs,
                            );
                            let margin_x = render::chat_panel_margin_x(size.0 as usize);
                            let click = mouse.column as usize;
                            for (start, end, chip) in targets {
                                let lead = margin_x + 1 + start;
                                let stop = margin_x + 1 + end;
                                if click >= lead && click < stop {
                                    chip_action = Some(chip);
                                    break;
                                }
                            }
                        }
                        match chip_action {
                            Some(render::StripChip::Model) => {
                                model_picker = Some(conversation_picker(&app, fresh_start_armed));
                                browser = None;
                                approvals_panel = None;
                                help_scroll = None;
                                usage_panel_scroll = None;
                                palette_panel = None;
                                detail_panel = None;
                                project_panel_open = false;
                                composer = None;
                                search_input = None;
                                redraw = true;
                            }
                            Some(render::StripChip::Usage) => {
                                // The context chip is `/usage`, exactly the
                                // TypeScript contract: the same panel the u
                                // key opens, wire surface or flat fallback.
                                browser = None;
                                approvals_panel = None;
                                help_scroll = None;
                                palette_panel = None;
                                project_panel_open = false;
                                model_picker = None;
                                if app.usage_panel.is_some() {
                                    detail_panel = None;
                                    usage_panel_scroll = Some(0);
                                } else {
                                    detail_panel =
                                        Some(("usage".to_string(), slash::usage_lines(&app), 0));
                                    usage_panel_scroll = None;
                                }
                                redraw = true;
                            }
                            Some(render::StripChip::Documents) => {
                                // The attachment chip is `/documents`, exactly
                                // the TypeScript contract: the panel the D key
                                // opens.
                                browser = None;
                                approvals_panel = None;
                                help_scroll = None;
                                usage_panel_scroll = None;
                                explorer = None;
                                ledger_panel = None;
                                palette_panel = None;
                                detail_panel = None;
                                project_panel_open = false;
                                model_picker = None;
                                runs_panel_scroll = None;
                                health_panel_scroll = None;
                                tools_panel_scroll = None;
                                documents_panel_scroll = Some(0);
                                redraw = true;
                            }
                            None => {
                                selection.press(crate::mouse_selection::MousePoint::new(
                                    mouse.column as usize,
                                    mouse.row as usize,
                                ));
                                redraw = true;
                            }
                        }
                    }
                    MouseEventKind::Drag(MouseButton::Left) => {
                        if selection.dragging {
                            selection.drag(crate::mouse_selection::MousePoint::new(
                                mouse.column as usize,
                                mouse.row as usize,
                            ));
                            redraw = true;
                        }
                    }
                    MouseEventKind::Up(MouseButton::Left) => {
                        if let crate::mouse_selection::Release::Copy { anchor, focus } = selection
                            .release(crate::mouse_selection::MousePoint::new(
                                mouse.column as usize,
                                mouse.row as usize,
                            ))
                        {
                            let copied = crate::mouse_selection::selected_text(
                                &painted_rows,
                                anchor,
                                focus,
                                selection_limit,
                            );
                            if !copied.is_empty() {
                                let sender = copy_tx.clone();
                                std::thread::spawn(move || {
                                    // A dead receiver means the UI is gone;
                                    // the copy itself already happened.
                                    let _ = sender.send((
                                        clipboard::copy_detached(copied),
                                        CopyKind::Selection,
                                    ));
                                });
                            }
                        }
                        redraw = true;
                    }
                    // Panels with scrollable content consume the wheel;
                    // the transcript scrolls otherwise, including while the
                    // composer or search input is open.
                    MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => {
                        let up = matches!(mouse.kind, MouseEventKind::ScrollUp);
                        if browser.is_some() {
                            // The wheel moves the browser cursor like the
                            // arrow keys, one row per notch in threes to
                            // match the transcript wheel granularity.
                            if let Some(panel) = browser.as_mut() {
                                panel.inspecting = None;
                                panel.move_cursor(if up { -3 } else { 3 }, &app);
                            }
                        } else if let Some(at) = usage_panel_scroll {
                            let max_scroll = {
                                let rows = slash::usage_panel_lines(&app, symbols.ascii).len();
                                let visible = (size.1 as usize).saturating_sub(8).max(1);
                                rows.saturating_sub(visible)
                            };
                            if up {
                                usage_panel_scroll = Some(at.saturating_sub(3));
                            } else {
                                usage_panel_scroll = Some((at + 3).min(max_scroll));
                            }
                        } else if let Some(view) = explorer.as_mut() {
                            view.key(if up { KeyCode::Up } else { KeyCode::Down });
                        } else if let Some(panel) = ledger_panel.as_mut() {
                            panel.key(if up { KeyCode::Up } else { KeyCode::Down }, &app);
                        } else if let Some(at) = documents_panel_scroll {
                            let max_scroll = {
                                let rows = slash::documents_panel_lines(&app).len();
                                let visible = (size.1 as usize).saturating_sub(8).max(1);
                                rows.saturating_sub(visible)
                            };
                            if up {
                                documents_panel_scroll = Some(at.saturating_sub(3));
                            } else {
                                documents_panel_scroll = Some((at + 3).min(max_scroll));
                            }
                        } else if settings_open {
                            if !settings_paused {
                                menu.key(
                                    event::KeyEvent::new(
                                        if up { KeyCode::Up } else { KeyCode::Down },
                                        KeyModifiers::NONE,
                                    ),
                                    &preferences::View {
                                        app: &app,
                                        theme: ui_theme,
                                        motion: motion_enabled,
                                        symbols: &symbols,
                                    },
                                );
                            }
                        } else if let Some(at) = help_scroll {
                            help_scroll = Some(render::help_scrolled(
                                size.0 as usize,
                                size.1 as usize,
                                at,
                                up,
                                3,
                            ));
                        } else if approvals_panel.is_none()
                            && palette_panel.is_none()
                            && detail_panel.is_none()
                            && !project_panel_open
                            && model_picker.is_none()
                        {
                            // Bottom-relative offset: wheel up moves toward
                            // older rows and disengages tail-follow; back to
                            // zero re-engages it, same as the keyboard keys.
                            if up {
                                viewport.offset = (viewport.offset + 3).min(viewport.max_scroll);
                            } else {
                                viewport.offset = viewport.offset.saturating_sub(3);
                            }
                        }
                        redraw = true;
                    }
                    _ => {}
                }
            }
            Event::Paste(text) => {
                if browser.is_none() {
                    if let Some(buffer) = composer.as_mut() {
                        buffer.insert_str(&text);
                        suggestions_dismissed = false;
                        suggestion_selection = 0;
                        redraw = true;
                    }
                }
            }
            Event::Key(key) if key.kind == KeyEventKind::Press => {
                // A slow first snapshot must not steal focus from an early action.
                if !app.connected {
                    initial_view = None;
                }
                // The NIB signal card is the topmost chat overlay, so its
                // Escape close lands before every capture below, exactly the
                // TypeScript ordering (runner.ts:1893).
                if pet_card_open && matches!(key.code, KeyCode::Esc) {
                    pet_card_open = false;
                    notice = Some("NIB card closed.".to_string());
                    redraw = true;
                    continue;
                }
                // Alt+Shift+N toggles the NIB signal card, Alt+N/Alt+K the
                // pet itself - exactly the TypeScript isPetCardKey and
                // isPetToggleKey chords, both handled ahead of the composer
                // so neither ever inserts text into the draft. The toggle
                // is the same display choice as /pet, preference write and
                // all, so the key and the slash action never diverge.
                if key.modifiers.contains(KeyModifiers::ALT)
                    && !key.modifiers.contains(KeyModifiers::CONTROL)
                    && matches!(
                        key.code,
                        KeyCode::Char('n')
                            | KeyCode::Char('N')
                            | KeyCode::Char('k')
                            | KeyCode::Char('K')
                    )
                {
                    let shift = key.modifiers.contains(KeyModifiers::SHIFT);
                    let is_n = matches!(key.code, KeyCode::Char('n') | KeyCode::Char('N'));
                    if shift && is_n {
                        // Don't open a hidden card through a decision page.
                        if compact_overlay.is_some() {
                            continue;
                        }
                        pet_card_open = !pet_card_open;
                        notice = Some(
                            if pet_card_open {
                                "NIB card open. Alt+Shift+N closes it."
                            } else {
                                "NIB card closed."
                            }
                            .to_string(),
                        );
                        redraw = true;
                        continue;
                    }
                    if !shift {
                        // Exactly the TypeScript Alt+N: the toggle resets the
                        // placement to the automatic spot or off, the choice
                        // persists, and a write that cannot land is not worth
                        // a notice - the live choice stays either way.
                        app.pet_enabled = !app.pet_enabled;
                        app.pet_placement = if app.pet_enabled {
                            crate::pet::PetPlacement::Auto
                        } else {
                            crate::pet::PetPlacement::Off
                        };
                        pet_preference_write(app.pet_enabled, app.pet_placement);
                        notice = Some(
                            if app.pet_enabled {
                                "Pet is on. /pet off hides it."
                            } else {
                                "Pet is off. /pet on shows it."
                            }
                            .to_string(),
                        );
                        redraw = true;
                        continue;
                    }
                }
                // Ctrl+B dismisses the newest toast, exactly the TypeScript
                // chord (runner.ts isDismissNoticeKey): a sticky toast has
                // no deadline, so a mouse click was its only exit and a
                // keyboard-only operator could not clear one at all. The
                // action is display-only: it never moves a selection, runs
                // a command or touches an open decision surface, so it is
                // safe ahead of every capture below - and the composer
                // key table leaves the chord unbound exactly like the TS
                // one does.
                if key.modifiers.contains(KeyModifiers::CONTROL)
                    && !key.modifiers.contains(KeyModifiers::SHIFT)
                    && !key.modifiers.contains(KeyModifiers::ALT)
                    && matches!(key.code, KeyCode::Char('b') | KeyCode::Char('B'))
                {
                    if !toasts.is_empty() {
                        toasts.dismiss_newest();
                    }
                    redraw = true;
                    continue;
                }
                // The compaction result is read-only. Let a decision actually
                // painted over it handle Escape; the result will still be here.
                if compact_result_overlay.is_some() && !compact_yielding {
                    match key.code {
                        KeyCode::Esc | KeyCode::Char('q') => {
                            compact_result_overlay = None;
                        }
                        _ => {}
                    }
                    redraw = true;
                    continue;
                }
                // The diff review captures every key while open, mirroring
                // the TS workspace-runner diff-view takeover exactly: Esc
                // closes back to the chat context, j/k and Up/Down move the
                // hunk cursor with wraparound, space toggles the cursor
                // hunk's staged flag, `a` sets all staged or clears when all
                // staged, s/u switch the side. The staged flags are purely
                // client-local review cosmetics (R39 finding: no mutation
                // consumes them), exactly as TS.
                if let Some(viewer)=diff_viewer.as_ref(){
                    if matches!(key.code,KeyCode::Char('F')|KeyCode::PageDown|KeyCode::End){
                        if let Some(view)=viewer.view.as_ref(){
                            let rows=view.hunks.iter().flat_map(|h|h.rows.iter().cloned()).collect();
                            let mut reader=patch_reader::Reader::new(viewer.path.clone(),rows);
                            if key.code!=KeyCode::Char('F'){
                                let mut scratch=vec![render::FrameRow::plain(String::new());size.1 as usize];
                                reader.paint(&mut scratch,size.0 as usize,&symbols,ui_theme);
                                reader.key(key.code);
                            }
                            patch_reader=Some(reader);
                            redraw=true;
                        }
                        continue;
                    }
                }
                if diff_viewer.is_some() {
                    enum DiffKey {
                        Close,
                        Move(isize),
                        Toggle,
                        All,
                        SideUnified,
                        SideSplit,
                        Ignored,
                    }
                    let action = match key.code {
                        KeyCode::Esc => DiffKey::Close,
                        KeyCode::Char('j') | KeyCode::Down => DiffKey::Move(1),
                        KeyCode::Char('k') | KeyCode::Up => DiffKey::Move(-1),
                        KeyCode::Char(' ') => DiffKey::Toggle,
                        KeyCode::Char('a') => DiffKey::All,
                        KeyCode::Char('u') => DiffKey::SideUnified,
                        KeyCode::Char('s') => DiffKey::SideSplit,
                        _ => DiffKey::Ignored,
                    };
                    if matches!(action, DiffKey::Ignored) {
                        // TS parity exactly: the diff-view key block consumes
                        // only the review keys; every other key falls through
                        // to the normal handling, which is how /diff-next is
                        // typed through the composer while the review is open.
                    } else {
                        match action {
                            DiffKey::Close => {
                                diff_viewer = None;
                                diff_pending = None;
                            }
                            DiffKey::Move(delta) => {
                                if let Some(viewer) = diff_viewer.as_mut() {
                                    if let Some(view) = viewer.view.as_mut() {
                                        render::move_hunk(view, delta);
                                        // The scroll follows the cursor: the
                                        // cursor hunk's header row stays inside
                                        // the visible window. Hunk header rows
                                        // are the sum of each hunk's row count
                                        // in both unified and split bodies,
                                        // matching render_diff_panel geometry.
                                        let header_row: usize = view
                                            .hunks
                                            .iter()
                                            .take(view.cursor)
                                            .map(|hunk| hunk.rows.len())
                                            .sum();
                                        let visible = (size.1 as usize).saturating_sub(11).max(1);
                                        if header_row < view.scroll {
                                            view.scroll = header_row;
                                        } else if header_row >= view.scroll + visible {
                                            view.scroll = header_row + 1 - visible;
                                        }
                                    }
                                }
                            }
                            DiffKey::Toggle => {
                                if let Some(viewer) = diff_viewer.as_mut() {
                                    if let Some(view) = viewer.view.as_mut() {
                                        let cursor = view.cursor;
                                        render::toggle_hunk(view, cursor);
                                    }
                                }
                            }
                            DiffKey::All => {
                                if let Some(viewer) = diff_viewer.as_mut() {
                                    if let Some(view) = viewer.view.as_mut() {
                                        render::set_all_hunks(view);
                                    }
                                }
                            }
                            DiffKey::SideUnified => {
                                if let Some(viewer) = diff_viewer.as_mut() {
                                    if let Some(view) = viewer.view.as_mut() {
                                        view.side = render::DiffSide::Unified;
                                    }
                                }
                            }
                            DiffKey::SideSplit => {
                                if let Some(viewer) = diff_viewer.as_mut() {
                                    if let Some(view) = viewer.view.as_mut() {
                                        view.side = render::DiffSide::Split;
                                    }
                                }
                            }
                            DiffKey::Ignored => {}
                        }
                        redraw = true;
                        continue;
                    }
                }
                // During a Compact takeover, Escape always reaches the visible
                // decision. Never newly authorize a clipped (or multiple
                // stacked) review, even on a later key after Compact is gone.
                if compact_overlap
                    && (compact_yielding || compact_overlay.is_none())
                    && key.code == KeyCode::Char('y')
                    && (!compact_front_complete
                        || !key.modifiers.is_empty()
                        || !compact_can_confirm_at(size)?)
                {
                    redraw = true;
                    continue;
                }

                // The retry confirmation: y sends the fixed TS retry prompt
                // to the child session with the overlay's own key, n or Esc
                // cancels - the undo overlay's bindings exactly. The branch
                // session stays either way, the honest partial outcome.
                if retry_overlay.is_some() && (compact_overlay.is_none() || compact_yielding) {
                    enum RetryKey {
                        Confirm,
                        Cancel,
                        Ignored,
                    }
                    let action = match key.code {
                        KeyCode::Char('y') => RetryKey::Confirm,
                        KeyCode::Char('n') | KeyCode::Esc => RetryKey::Cancel,
                        _ => RetryKey::Ignored,
                    };
                    match action {
                        RetryKey::Confirm => {
                            let overlay = retry_overlay.take().expect("checked");
                            match prompt_submit_intent(
                                &overlay.child_session_id,
                                crate::protocol::RETRY_PROMPT_TEXT,
                                &overlay.send_key,
                            ) {
                                Some(line) => {
                                    emit(&mut protocol_out, Some(line))?;
                                    notice = Some("retry submitted to the new branch".to_string());
                                }
                                None => {
                                    notice = Some(
                                        "the retry prompt would not validate, nothing sent"
                                            .to_string(),
                                    );
                                }
                            }
                        }
                        RetryKey::Cancel => {
                            retry_overlay = None;
                            notice = Some("retry declined, the branch stays".to_string());
                        }
                        RetryKey::Ignored => {}
                    }
                    redraw = true;
                    continue;
                }

                // The compact confirmation: y sends the drift-checked
                // intent exactly once, anything else cancels, the TS
                // semantics mirrored.
                if compact_overlay.is_some() && !compact_yielding {
                    enum CompactKey {
                        Confirm,
                        ReviewAgain,
                        Cancel,
                        Ignored,
                    }
                    let action = {
                        let overlay = compact_overlay.as_ref().expect("checked");
                        match key.code {
                            _ if overlay.in_flight => CompactKey::Ignored,
                            KeyCode::Char('y') if !key.modifiers.is_empty() => CompactKey::Ignored,
                            KeyCode::Char('y')
                                if compact_review_painted && compact_can_confirm_at(size)? =>
                            {
                                CompactKey::Confirm
                            }
                            // Cancel rather than carry a blind press across a
                            // resize: legacy terminals also label held repeats Press.
                            KeyCode::Char('y') => CompactKey::ReviewAgain,
                            _ => CompactKey::Cancel,
                        }
                    };
                    match action {
                        CompactKey::Confirm => {
                            let state = compact_overlay.as_mut().expect("checked");
                            let key_out = next_idempotency_key();
                            match session_compact_intent(
                                &state.session_id,
                                state.confirmed_tail_seq,
                                &key_out,
                            ) {
                                Some(line) => {
                                    protocol_out.write_all(line.as_bytes())?;
                                    protocol_out.write_all(b"\n")?;
                                    protocol_out.flush()?;
                                    state.in_flight = true;
                                }
                                None => {
                                    compact_overlay = None;
                                    notice = Some(
                                        "the compact intent would not validate, nothing sent"
                                            .to_string(),
                                    );
                                }
                            }
                        }
                        CompactKey::ReviewAgain => {
                            compact_overlay = None;
                            notice = Some(
                                "compact cancelled: input changed; reopen to review".to_string(),
                            );
                        }
                        CompactKey::Cancel => {
                            compact_overlay = None;
                            notice = Some("compact cancelled, nothing changed".to_string());
                        }
                        CompactKey::Ignored => {}
                    }
                    redraw = true;
                    continue;
                }
                // The save confirmation captures keys while open: the operator is
                // reviewing a diff of a signed mutation.
                if edit_confirmation.is_some() {
                    match key.code {
                        KeyCode::Esc => {
                            edit_confirmation = None;
                            // The draft survives as editing state? No - TS closes
                            // into nothing; mirroring honestly means the operator
                            // re-edits from the document, never a hidden draft.
                            editing = None;
                        }
                        KeyCode::Char('y') => {
                            let confirm = edit_confirmation.take().expect("checked");
                            let (path, _original, edited, revision) = confirm;
                            let key_out = next_idempotency_key();
                            match crate::protocol::document_edit_intent(
                                &app.session_id.clone(),
                                &path,
                                &edited,
                                Some(&revision),
                                &key_out,
                            ) {
                                Some(line) => {
                                    protocol_out.write_all(line.as_bytes())?;
                                    protocol_out.write_all(b"\n")?;
                                    protocol_out.flush()?;
                                    edit_pending = Some(key_out);
                                    editing = None;
                                    notice =
                                        Some("saving - the edit signs into the ledger".to_string());
                                }
                                None => {
                                    notice = Some(
                                        "the edit intent would not validate - nothing sent"
                                            .to_string(),
                                    );
                                }
                            }
                        }
                        _ => {}
                    }
                    redraw = true;
                    continue;
                }

                // The recovery overlay captures every key while open: it is the
                // operator's review of a signed mutation plan, and nothing else
                // may act through it. Esc closes (never applies); y confirms only
                // a fully-loaded plan in review mode.
                if recovery_overlay.is_some() {
                    match key.code {
                        KeyCode::Esc => {
                            recovery_overlay = None;
                        }
                        KeyCode::Char('y') => {
                            let overlay = recovery_overlay.as_ref().expect("checked");
                            if !overlay.read_only && !overlay.in_flight && overlay.outcome.is_none()
                            {
                                if let Some(digest) = overlay.plan_digest.clone() {
                                    let key_out = next_idempotency_key();
                                    match crate::protocol::recovery_apply_intent(
                                        &overlay.session_id,
                                        &overlay.job_id,
                                        &digest,
                                        &key_out,
                                    ) {
                                        Some(line) => {
                                            protocol_out.write_all(line.as_bytes())?;
                                            protocol_out.write_all(b"\n")?;
                                            protocol_out.flush()?;
                                            recovery_pending
                                                .insert(key_out, overlay.job_id.clone());
                                            recovery_overlay.as_mut().expect("checked").in_flight =
                                                true;
                                        }
                                        None => {
                                            notice = Some(
                                                "the recovery apply intent would not validate"
                                                    .to_string(),
                                            );
                                        }
                                    }
                                } else {
                                    notice =
                                        Some("the plan preview has not arrived yet".to_string());
                                }
                            }
                        }
                        _ => {}
                    }
                    redraw = true;
                    continue;
                }

                // The share overlay captures every key while open: paging
                // is a loading state Esc cancels, the confirmation is a
                // mutation decision exactly like the undo overlay.
                if share_state.is_some() {
                    enum ShareKey {
                        Confirm,
                        Cancel,
                        Ignored,
                    }
                    let action = {
                        let state = share_state.as_ref().expect("checked");
                        match (&state.phase, key.code) {
                            (SharePhase::Paging { .. }, KeyCode::Esc) => ShareKey::Cancel,
                            (SharePhase::Paging { .. }, _) => ShareKey::Ignored,
                            (SharePhase::Confirm { in_flight, .. }, KeyCode::Char('y'))
                                if !in_flight =>
                            {
                                ShareKey::Confirm
                            }
                            (SharePhase::Confirm { in_flight, .. }, KeyCode::Esc) if !in_flight => {
                                ShareKey::Cancel
                            }
                            (SharePhase::Confirm { in_flight, .. }, KeyCode::Char('n'))
                                if !in_flight =>
                            {
                                ShareKey::Cancel
                            }
                            _ => ShareKey::Ignored,
                        }
                    };
                    match action {
                        ShareKey::Confirm => {
                            let (digest, session_id) = {
                                let state = share_state.as_ref().expect("checked");
                                match &state.phase {
                                    SharePhase::Confirm { digest, .. } => {
                                        (digest.clone(), state.session_id.clone())
                                    }
                                    SharePhase::Paging { .. } => unreachable!("checked"),
                                }
                            };
                            match emit_export(
                                &mut protocol_out,
                                &mut export_pending,
                                "share",
                                &session_id,
                                None,
                                Some(&digest),
                            ) {
                                Ok(Some(problem)) => {
                                    share_state = None;
                                    notice = Some(problem);
                                }
                                Ok(None) => {
                                    if let Some(state) = share_state.as_mut() {
                                        if let SharePhase::Confirm { in_flight, .. } =
                                            &mut state.phase
                                        {
                                            *in_flight = true;
                                        }
                                    }
                                }
                                Err(error) => return Err(error),
                            }
                        }
                        ShareKey::Cancel => {
                            share_state = None;
                            notice = Some("share cancelled, nothing written".to_string());
                        }
                        ShareKey::Ignored => {}
                    }
                    redraw = true;
                    continue;
                }
                // The revocation confirmation captures every key while open,
                // it is a mutation decision, nothing leaks through. The key
                // grammar mirrors the TS confirmation exactly: y confirms,
                // n rejects and Esc cancels, with in_flight latching so a
                // second y never double-emits.
                if revoke_overlay.is_some() {
                    enum RevokeKey {
                        Confirm,
                        Cancel,
                        Ignored,
                    }
                    let action = {
                        let overlay = revoke_overlay.as_ref().expect("checked");
                        match key.code {
                            KeyCode::Char('y') if !overlay.in_flight => RevokeKey::Confirm,
                            KeyCode::Char('n') | KeyCode::Esc if !overlay.in_flight => {
                                RevokeKey::Cancel
                            }
                            _ => RevokeKey::Ignored,
                        }
                    };
                    match action {
                        RevokeKey::Confirm => {
                            let overlay = revoke_overlay.as_mut().expect("checked");
                            let key_out = next_idempotency_key();
                            let line =
                                crate::protocol::agent_revoke_intent(&overlay.agent_id, &key_out);
                            match line {
                                Some(line) => {
                                    overlay.in_flight = true;
                                    revoke_pending = Some(key_out);
                                    emit(&mut protocol_out, Some(line))?;
                                }
                                // A None line means the wire would reject
                                // the shape anyway, the honest outcome is
                                // no intent and an explanation, not a fake.
                                None => {
                                    revoke_overlay = None;
                                    notice = Some(
                                        "revocation intent would not validate, nothing sent"
                                            .to_string(),
                                    );
                                }
                            }
                        }
                        RevokeKey::Cancel => {
                            revoke_overlay = None;
                            // TS reject() verbatim: the cancel notice is
                            // the TS confirmation rejection sentence.
                            notice = Some("Rejected. Nothing was applied.".to_string());
                        }
                        RevokeKey::Ignored => {}
                    }
                    redraw = true;
                    continue;
                }

                // The undo confirmation captures every key while open, it
                // is a mutation decision, nothing leaks through.
                if undo_overlay.is_some() {
                    // Keys decide an action first so no borrow of the
                    // overlay is live while it is closed or mutated.
                    enum UndoKey {
                        Confirm,
                        Cancel,
                        Ignored,
                    }
                    let action = {
                        let overlay = undo_overlay.as_ref().expect("checked");
                        match key.code {
                            KeyCode::Char('y')
                                if !overlay.in_flight && overlay.result.can_apply =>
                            {
                                UndoKey::Confirm
                            }
                            KeyCode::Esc if !overlay.in_flight => UndoKey::Cancel,
                            _ => UndoKey::Ignored,
                        }
                    };
                    match action {
                        UndoKey::Confirm => {
                            let overlay = undo_overlay.as_mut().expect("checked");
                            let key_out = next_idempotency_key();
                            let line = undo_intent(
                                &app.session_id,
                                &overlay.result.operation_id,
                                &overlay.result.preview_digest,
                                &key_out,
                            );
                            match line {
                                Some(line) => {
                                    overlay.in_flight = true;
                                    undo_accept_key = Some(key_out);
                                    emit(&mut protocol_out, Some(line))?;
                                }
                                // A None line means the wire would reject
                                // the shape anyway, the honest outcome is
                                // no intent and an explanation, not a fake.
                                None => {
                                    undo_overlay = None;
                                    recovery_overlay = None;
                                    undo_accept_key = None;
                                    notice = Some(
                                        "undo intent would not validate, nothing sent".to_string(),
                                    );
                                }
                            }
                        }
                        UndoKey::Cancel => {
                            undo_overlay = None;
                            recovery_overlay = None;
                            undo_accept_key = None;
                            notice = Some("undo cancelled, nothing sent".to_string());
                        }
                        UndoKey::Ignored => {}
                    }
                    redraw = true;
                    continue;
                }
                // The project-access confirmation captures every key while
                // open, it is a security decision, nothing leaks through.
                if project_panel_open {
                    match key.code {
                        KeyCode::Char('y') => {
                            emit(&mut protocol_out, project_decide_intent("confirmed"))?;
                            project_panel_open = false;
                            // A decision ends this offer instance: the
                            // dismissal latch clears so a genuinely new offer
                            // for the same root (server restart, re-provision)
                            // auto-opens again instead of staying silenced.
                            if let Some(offer) = &app.project_offer {
                                project_dismissed.remove(&offer.root);
                            }
                            notice = Some(
                                if app.project_offer.as_ref().is_some_and(|offer| offer.sandbox == "local-review") {
                                    // Sessions restored from disk may still point at an older
                                    // provider or another project. Bind the first prompt here.
                                    fresh_start_armed = true;
                                    "Describe a fix · NOMO finds the code and previews a diff".to_string()
                                } else {
                                    "Preparing copy…  /stage path:line for model edits · /changes for files".to_string()
                                },
                            );
                        }
                        KeyCode::Char('n') => {
                            emit(&mut protocol_out, project_decide_intent("refused"))?;
                            project_panel_open = false;
                            if let Some(offer) = &app.project_offer {
                                project_dismissed.remove(&offer.root);
                            }
                            notice = Some("project access refused".to_string());
                        }
                        KeyCode::Esc => {
                            if let Some(offer) = &app.project_offer {
                                project_dismissed.insert(offer.root.clone());
                            }
                            project_panel_open = false;
                        }
                        _ => {}
                    }
                    redraw = true;
                    continue;
                }
                // The usage panel captures every key while it is open: scrollable,
                // keyboard-driven, Esc or the binding key closes. It is session
                // scoped on the wire, so a session change closes and resets it.
                // The ledger panel captures every key while it is open: scrollable,
                // keyboard-driven, Esc or the binding key closes. Workspace-scoped:
                // unlike the usage panel there is no session-change reset.
                // The documents panel captures every key while it is open. It is
                // session-scoped on the wire, so a session change closes and resets
                // it, same semantics as the usage panel.
                // Never adjust or apply an invisible setting. Let Esc use the
                // usual cancel edit -> clear filter -> close panel sequence.
                if settings_paused && key.code != KeyCode::Esc {
                    redraw = true;
                    continue;
                }
                if settings_open {
                    last_settings_click = None;
                    let action = menu.key(
                        key,
                        &preferences::View {
                            app: &app,
                            theme: ui_theme,
                            motion: motion_enabled,
                            symbols: &symbols,
                        },
                    );
                    use preferences::{Action, Field};
                    match action {
                        Action::Close => settings_open = false,
                        Action::Stay => {}
                        Action::Apply(field, value) => match field {
                            Field::Theme => {
                                if let Some(name) = theme::ColorTheme::parse(&value) {
                                    ui_theme = theme::UiTheme::new(name, ui_theme.color);
                                }
                            }
                            Field::Motion => {
                                motion_enabled = value == "On";
                                motion_frame = 0;
                            }
                            Field::Icons => {
                                preferences::set_nerd(value == "Nerd Font");
                                symbols = if value == "ASCII" {
                                    render::ASCII_SYMBOLS
                                } else {
                                    render::UNICODE_SYMBOLS
                                };
                            }
                            Field::Profile | Field::Reviewer => {
                                let result = if field == Field::Profile {
                                    emit_preset_patch(
                                        &mut protocol_out,
                                        &mut settings_patches_pending,
                                        &value,
                                    )
                                } else {
                                    emit_settings_patch(
                                        &mut protocol_out,
                                        &mut settings_patches_pending,
                                        "refinementModel",
                                        false,
                                        &value,
                                    )
                                };
                                match result {
                                    Ok(problem) => notice = problem,
                                    Err(error) => return Err(error),
                                }
                            }
                        },
                    }

                    redraw = true;
                    continue;
                }
                if documents_panel_scroll.is_some() && !(editing.is_some() && composer.is_some()) {
                    // (While the composer IS the editing surface, keys route there -
                    // the TS runner's editingInput takeover exactly.)
                    // j/k move the operation selection cursor (and the scroll
                    // follows so the cursor is never off-screen); Up/Down/PgUp/PgDn
                    // keep their plain scrolling semantics. `u` previews an undo of
                    // the selected operation, the first mutation the wire carries.
                    enum DocumentsKey {
                        Export,
                        Edit,
                        Close,
                        Scroll(isize),
                        Select(isize),
                        Preview,
                        Ignored,
                    }
                    let action = match key.code {
                        KeyCode::Esc | KeyCode::Char('D') => DocumentsKey::Close,
                        KeyCode::Up => DocumentsKey::Scroll(-1),
                        KeyCode::Down => DocumentsKey::Scroll(1),
                        KeyCode::PageUp => DocumentsKey::Scroll(-8),
                        KeyCode::PageDown => DocumentsKey::Scroll(8),
                        KeyCode::Char('j') => DocumentsKey::Select(1),
                        KeyCode::Char('k') => DocumentsKey::Select(-1),
                        KeyCode::Char('u') => DocumentsKey::Preview,
                        KeyCode::Char('x') => DocumentsKey::Export,
                        KeyCode::Char('e') => DocumentsKey::Edit,
                        _ => DocumentsKey::Ignored,
                    };
                    let operation_count = app
                        .documents_panel
                        .as_ref()
                        .map(|panel| panel.operations.len())
                        .unwrap_or(0);
                    match action {
                        DocumentsKey::Close => {
                            documents_panel_scroll = None;
                            // The selection survives a close: /export document and a
                            // later reopening both read it, it is operator context,
                            // not panel furniture.
                        }
                        DocumentsKey::Edit => {
                            if editing.is_some()
                                || edit_confirmation.is_some()
                                || document_read_pending.is_some()
                                || review.checking.is_some()
                            {
                                notice = Some("an edit is already open".to_string());
                            } else {
                                let effective = if operation_count == 0 {
                                    None
                                } else {
                                    Some(
                                        documents_selected
                                            .unwrap_or(operation_count - 1)
                                            .min(operation_count - 1),
                                    )
                                };
                                let path = effective.and_then(|selected| {
                                    app.documents_panel
                                        .as_ref()
                                        .and_then(|panel| panel.operations.get(selected))
                                        .map(|operation| operation.path.clone())
                                });
                                match path {
                                    None => {
                                        notice = Some(
                                    "no document selected - the panel carries no operations"
                                        .to_string(),
                                );
                                    }
                                    Some(path) => {
                                        match crate::protocol::document_read_intent(
                                            &app.session_id.clone(),
                                            &path,
                                        ) {
                                            Some(line) => {
                                                if let Err(error) =
                                                    protocol_out.write_all(line.as_bytes())
                                                {
                                                    return Err(error.into());
                                                }
                                                if let Err(error) = protocol_out.write_all(b"\n") {
                                                    return Err(error.into());
                                                }
                                                if let Err(error) = protocol_out.flush() {
                                                    return Err(error.into());
                                                }
                                                document_read_pending = Some(path.clone());
                                                notice = Some(format!(
                                            "reading {path} - the editor opens when content arrives"
                                        ));
                                            }
                                            None => {
                                                notice = Some(
                                                    "the read intent would not validate"
                                                        .to_string(),
                                                );
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        DocumentsKey::Export => {
                            // x exports the document behind the selected operation
                            // row, the selection-based document export mirroring
                            // the TS editTarget flow. The server writes host-side.
                            if export_pending.is_some() {
                                notice = Some("an export is already in flight".to_string());
                            } else {
                                let effective = if operation_count == 0 {
                                    None
                                } else {
                                    Some(
                                        documents_selected
                                            .unwrap_or(operation_count - 1)
                                            .min(operation_count - 1),
                                    )
                                };
                                let path = effective.and_then(|selected| {
                                    app.documents_panel
                                        .as_ref()
                                        .and_then(|panel| panel.operations.get(selected))
                                        .map(|operation| operation.path.clone())
                                });
                                match path {
                                    None => {
                                        notice = Some(
                                            "no document selected, the panel carries no operations"
                                                .to_string(),
                                        );
                                    }
                                    Some(path) => {
                                        if app.session_id.is_empty() {
                                            notice =
                                                Some("no active session to export".to_string());
                                        } else {
                                            match emit_export(
                                                &mut protocol_out,
                                                &mut export_pending,
                                                "document",
                                                &app.session_id.clone(),
                                                Some(&path),
                                                None,
                                            ) {
                                                Ok(Some(problem)) => notice = Some(problem),
                                                Ok(None) => {
                                                    notice = Some(format!(
                                                "exporting document {path}, server writes host-side"
                                            ))
                                                }
                                                Err(error) => return Err(error),
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        DocumentsKey::Scroll(delta) => {
                            let rows = slash::documents_panel_lines(&app).len();
                            let at = documents_panel_scroll.as_mut().expect("checked");
                            if delta < 0 {
                                *at = at.saturating_sub((-delta) as usize);
                            } else {
                                *at = (*at + delta as usize).min(rows.saturating_sub(1));
                            }
                        }
                        DocumentsKey::Select(delta) => {
                            if operation_count > 0 {
                                // Default selection when none exists yet: the newest
                                // operation, the row an operator most likely aims
                                // an undo at. The order is the panel order (newest
                                // last), so the newest is the highest index.
                                let current = documents_selected.unwrap_or(operation_count - 1);
                                let next = if delta < 0 {
                                    current.saturating_sub((-delta) as usize)
                                } else {
                                    (current + delta as usize).min(operation_count - 1)
                                };
                                documents_selected = Some(next);
                                // The scroll follows the cursor: the operation's
                                // first content row must sit inside the visible
                                // window. The overlay chrome is the usage-panel
                                // shape, whose visible window is rows_count - 8.
                                let (_, operation_lines) = slash::documents_panel_render(
                                    &app,
                                    documents_selected,
                                    &symbols,
                                );
                                if let Some(start) = operation_lines.get(next) {
                                    let visible = (size.1 as usize).saturating_sub(8).max(1);
                                    let at = documents_panel_scroll.as_mut().expect("checked");
                                    if *start < *at {
                                        *at = *start;
                                    } else if *start >= *at + visible {
                                        *at = start.saturating_sub(visible - 1);
                                    }
                                }
                            }
                        }
                        DocumentsKey::Preview => {
                            let effective = if operation_count == 0 {
                                None
                            } else {
                                Some(
                                    documents_selected
                                        .unwrap_or(operation_count - 1)
                                        .min(operation_count - 1),
                                )
                            };
                            let operation = effective.and_then(|selected| {
                                app.documents_panel
                                    .as_ref()
                                    .and_then(|panel| panel.operations.get(selected))
                            });
                            match operation {
                                None => {
                                    notice = Some(
                                        "no operation selected, the panel carries no operations"
                                            .to_string(),
                                    );
                                }
                                Some(operation) if undo_preview_pending.is_some() => {
                                    let _ = operation;
                                    notice =
                                        Some("an undo preview is already in flight".to_string());
                                }
                                Some(operation) if operation.recoverable != "recoverable" => {
                                    // Never send an intent the evidence refuses:
                                    // the honest answer is the settled state itself.
                                    let recovery = operation.recoverable.clone();
                                    notice = Some(match recovery.as_str() {
                                        "kept" => "already settled, nothing to undo".to_string(),
                                        "already-undone" => {
                                            "undo operations cannot themselves be undone"
                                                .to_string()
                                        }
                                        _ => {
                                            format!("not recoverable, nothing to undo ({recovery})")
                                        }
                                    });
                                }
                                Some(operation) => {
                                    let line = undo_preview_intent(&app.session_id, &operation.id);
                                    if line.is_some() {
                                        undo_preview_pending = Some(operation.id.clone());
                                        notice = Some(format!(
                                            "undo preview requested for {}",
                                            operation.path
                                        ));
                                    } else {
                                        notice = Some(
                                            "undo preview intent would not validate, nothing sent"
                                                .to_string(),
                                        );
                                    }
                                    emit(&mut protocol_out, line)?;
                                }
                            }
                        }
                        DocumentsKey::Ignored => {}
                    }
                    redraw = true;
                    continue;
                }
                if let Some(at) = runs_panel_scroll.as_mut() {
                    // j/k move the selection cursor exactly like the tools
                    // panel (r45: the row cursor the inspector enters from);
                    // Up/Down/PgUp/PgDn scroll. Enter opens the read-only
                    // run inspector for the row under the cursor, the TS
                    // openSelected runs interaction; while the inspector is
                    // open Enter and Esc walk back to the list first, the
                    // TS detail-first precedence.
                    let run_count = app
                        .runs_panel
                        .as_ref()
                        .map(|panel| panel.rows.len())
                        .unwrap_or(0);
                    match key.code {
                        KeyCode::Esc | KeyCode::Char('R') => {
                            if runs_inspect.is_some() {
                                runs_inspect = None;
                            } else {
                                runs_panel_scroll = None;
                                runs_selected = None;
                            }
                        }
                        KeyCode::Char('k') => {
                            if runs_inspect.is_none() && run_count > 0 {
                                let current = runs_selected.unwrap_or(0).min(run_count - 1);
                                runs_selected = Some(current.saturating_sub(1));
                            }
                        }
                        KeyCode::Char('j') => {
                            if runs_inspect.is_none() && run_count > 0 {
                                let current = runs_selected.unwrap_or(0).min(run_count - 1);
                                runs_selected = Some((current + 1).min(run_count - 1));
                            }
                        }
                        KeyCode::Enter => {
                            if runs_inspect.is_some() {
                                // The TS inspector is read-only: Enter on
                                // it returns to the list, never a mutation.
                                runs_inspect = None;
                            } else if run_count > 0 {
                                let current = runs_selected.unwrap_or(0).min(run_count - 1);
                                runs_selected = Some(current);
                                if let Some(run) = app
                                    .runs_panel
                                    .as_ref()
                                    .and_then(|panel| panel.rows.get(current))
                                {
                                    runs_inspect = Some(run.run_id.clone());
                                    *at = 0;
                                }
                            }
                        }
                        KeyCode::Up => {
                            *at = at.saturating_sub(1);
                        }
                        KeyCode::Down => {
                            let ascii = std::env::var("NOMO_TUI_SYMBOLS").as_deref() == Ok("ascii");
                            let rows = if runs_inspect.is_some() {
                                1
                            } else {
                                slash::runs_panel_lines_selected(&app, ascii, runs_selected).len()
                            };
                            *at = (*at + 1).min(rows.saturating_sub(1));
                        }
                        KeyCode::PageUp => {
                            *at = at.saturating_sub(8);
                        }
                        KeyCode::PageDown => {
                            let ascii = std::env::var("NOMO_TUI_SYMBOLS").as_deref() == Ok("ascii");
                            let rows =
                                slash::runs_panel_lines_selected(&app, ascii, runs_selected).len();
                            *at = (*at + 8).min(rows.saturating_sub(1));
                        }
                        _ => {}
                    }
                    redraw = true;
                    continue;
                }
                if let Some(at) = tools_panel_scroll.as_mut() {
                    // j/k move the selection cursor like the documents
                    // panel; Up/Down/PgUp/PgDn scroll. Enter expands or
                    // collapses the selected row's schema view.
                    let count =
                        slash::tools_panel_render(&app, None, None, tools_filter.as_deref()).2;
                    match key.code {
                        KeyCode::Esc | KeyCode::Char('T') => {
                            tools_panel_scroll = None;
                            tools_selected = None;
                            tools_expanded = None;
                        }
                        KeyCode::Char('k') => {
                            if count > 0 {
                                let current = tools_selected.unwrap_or(0).min(count - 1);
                                tools_selected = Some(current.saturating_sub(1));
                            }
                        }
                        KeyCode::Char('j') => {
                            if count > 0 {
                                let current = tools_selected.unwrap_or(0).min(count - 1);
                                tools_selected = Some((current + 1).min(count - 1));
                            }
                        }
                        KeyCode::Enter => {
                            if count > 0 {
                                let current = tools_selected.unwrap_or(0).min(count - 1);
                                tools_selected = Some(current);
                                tools_expanded = if tools_expanded == Some(current) {
                                    None
                                } else {
                                    Some(current)
                                };
                            }
                        }
                        KeyCode::Up => {
                            *at = at.saturating_sub(1);
                        }
                        KeyCode::Down => {
                            let rows = slash::tools_panel_render(
                                &app,
                                None,
                                None,
                                tools_filter.as_deref(),
                            )
                            .0
                            .len();
                            *at = (*at + 1).min(rows.saturating_sub(1));
                        }
                        KeyCode::PageUp => {
                            *at = at.saturating_sub(8);
                        }
                        KeyCode::PageDown => {
                            let rows = slash::tools_panel_render(
                                &app,
                                None,
                                None,
                                tools_filter.as_deref(),
                            )
                            .0
                            .len();
                            *at = (*at + 8).min(rows.saturating_sub(1));
                        }
                        _ => {}
                    }
                    redraw = true;
                    continue;
                }
                if let Some(at) = health_panel_scroll.as_mut() {
                    match key.code {
                        KeyCode::Esc | KeyCode::Char('h') => health_panel_scroll = None,
                        KeyCode::Up | KeyCode::Char('k') => {
                            *at = at.saturating_sub(1);
                        }
                        KeyCode::Down | KeyCode::Char('j') => {
                            let ascii = std::env::var("NOMO_TUI_SYMBOLS").as_deref() == Ok("ascii");
                            let rows = slash::health_panel_lines(&app, ascii).len();
                            *at = (*at + 1).min(rows.saturating_sub(1));
                        }
                        KeyCode::PageUp => {
                            *at = at.saturating_sub(8);
                        }
                        KeyCode::PageDown => {
                            let ascii = std::env::var("NOMO_TUI_SYMBOLS").as_deref() == Ok("ascii");
                            let rows = slash::health_panel_lines(&app, ascii).len();
                            *at = (*at + 8).min(rows.saturating_sub(1));
                        }
                        _ => {}
                    }
                    redraw = true;
                    continue;
                }
                if let Some(at) = memory_panel_scroll.as_mut() {
                    match key.code {
                        KeyCode::Esc | KeyCode::Char('M') => memory_panel_scroll = None,
                        KeyCode::Up | KeyCode::Char('k') => {
                            *at = at.saturating_sub(1);
                        }
                        KeyCode::Down | KeyCode::Char('j') => {
                            let rows = slash::memory_panel_render(&app).len();
                            *at = (*at + 1).min(rows.saturating_sub(1));
                        }
                        KeyCode::PageUp => {
                            *at = at.saturating_sub(8);
                        }
                        KeyCode::PageDown => {
                            let rows = slash::memory_panel_render(&app).len();
                            *at = (*at + 8).min(rows.saturating_sub(1));
                        }
                        _ => {}
                    }
                    redraw = true;
                    continue;
                }
                if let Some(at) = context_panel_scroll.as_mut() {
                    match key.code {
                        KeyCode::Esc | KeyCode::Char('C') => context_panel_scroll = None,
                        KeyCode::Up | KeyCode::Char('k') => {
                            *at = at.saturating_sub(1);
                        }
                        KeyCode::Down | KeyCode::Char('j') => {
                            let rows = slash::context_panel_render(&app).len();
                            *at = (*at + 1).min(rows.saturating_sub(1));
                        }
                        KeyCode::PageUp => {
                            *at = at.saturating_sub(8);
                        }
                        KeyCode::PageDown => {
                            let rows = slash::context_panel_render(&app).len();
                            *at = (*at + 8).min(rows.saturating_sub(1));
                        }
                        _ => {}
                    }
                    redraw = true;
                    continue;
                }
                if let Some(at) = policy_panel_scroll.as_mut() {
                    match key.code {
                        KeyCode::Esc | KeyCode::Char('Y') => policy_panel_scroll = None,
                        KeyCode::Up | KeyCode::Char('k') => {
                            *at = at.saturating_sub(1);
                        }
                        KeyCode::Down | KeyCode::Char('j') => {
                            let rows = slash::policy_panel_render(&app).len();
                            *at = (*at + 1).min(rows.saturating_sub(1));
                        }
                        KeyCode::PageUp => {
                            *at = at.saturating_sub(8);
                        }
                        KeyCode::PageDown => {
                            let rows = slash::policy_panel_render(&app).len();
                            *at = (*at + 8).min(rows.saturating_sub(1));
                        }
                        _ => {}
                    }
                    redraw = true;
                    continue;
                }
                if let Some(at) = projects_panel_scroll.as_mut() {
                    match key.code {
                        KeyCode::Esc | KeyCode::Char('J') => projects_panel_scroll = None,
                        KeyCode::Up | KeyCode::Char('k') => {
                            *at = at.saturating_sub(1);
                        }
                        KeyCode::Down | KeyCode::Char('j') => {
                            let rows = slash::projects_panel_render(&app).len();
                            *at = (*at + 1).min(rows.saturating_sub(1));
                        }
                        KeyCode::PageUp => {
                            *at = at.saturating_sub(8);
                        }
                        KeyCode::PageDown => {
                            let rows = slash::projects_panel_render(&app).len();
                            *at = (*at + 8).min(rows.saturating_sub(1));
                        }
                        _ => {}
                    }
                    redraw = true;
                    continue;
                }
                if review.open {
                    use review::Action;
                    match review.key(key.code, &app) {
                        Action::Close => explorer = None,
                        Action::Stay => {}
                        Action::Fetch(id) => {
                            if diff_pending.is_some() || document_read_pending.is_some() {
                                review.message = "Wait for the previous document request.".into();
                            } else if let Some(line) = protocol::documents_diff_intent(&id) {
                                writeln!(protocol_out, "{line}")?;
                                protocol_out.flush()?;
                                review.loading = Some(id);
                            } else {
                                review.message = "Invalid operation ID".into();
                            }
                        }
                        Action::Project => {
                            project_review_token = None;
                            emit(&mut protocol_out,protocol::project_review_intent(None))?;
                            review.open = false;
                            explorer = None;
                        }
                        Action::Undo(id) => {
                            if undo_preview_pending.is_some() || edit_pending.is_some() {
                                review.message = "Wait for the current edit or undo preview.".into();
                            } else if let Some(line) = undo_preview_intent(&app.session_id, &id) {
                                emit(&mut protocol_out, Some(line))?;
                                undo_preview_pending = Some(id);
                                review.open = false;
                                explorer = None;
                            } else {
                                review.message = "Cannot load undo preview.".into();
                            }
                        }
                        Action::Check(path) => {
                            if document_read_pending.is_some() || edit_pending.is_some() || editing.is_some() {
                                review.message = "Finish the current edit first.".into();
                            } else if let Some(line) = protocol::document_read_intent(&app.session_id, &path) {
                                writeln!(protocol_out, "{line}")?;
                                protocol_out.flush()?;
                                review.checking = Some(path);
                            } else {
                                review.message = "Cannot read this document.".into();
                            }
                        }
                        Action::Timeline(id) => {
                            let mut view = views::Explorer::new(views::Page::Timeline);
                            view.locate(id);
                            explorer = Some(view);
                        }
                        Action::Draft(context) => {
                            composer_draft_key = draft_key_for(&app);
                            let existing = draft_store.get_or_empty(Some(&composer_draft_key));
                            match review::compose(&mut composer, existing, &context) {
                                Ok(()) => {
                                    review.open = false;
                                    review.pinned = None;
                                    explorer = None;
                                    direct = false;
                                    suggestions_dismissed = true;
                                }
                                Err(msg) => review.message = msg.into(),
                            }
                        }
                    }
                    redraw = true;
                    continue;
                }
                if let Some(view) = explorer.as_mut() {
                    if key.code==KeyCode::Char('D') && view.selected_pr().is_some(){
                        patch_reader=Some(patch_reader::Reader::github(view.selected_pr().unwrap()));
                        redraw=true;
                        continue;
                    }
                    if view.git_page() && key.code == KeyCode::Char('P') {
                        if pr_job.is_none() {
                            pr_job = std::thread::Builder::new().name("orbit-pr".into()).spawn(orbit::pull_requests).ok();
                            app.github_pulls = vec![if pr_job.is_some() {"Loading pull requests…"} else {"Cannot start gh"}.into()];
                        }
                        redraw = true;
                        continue;
                    }
                    if view.git_page() && matches!(key.code, KeyCode::Char('W' | '0')) {
                        let target = view.worktree(&app);
                        if git_job.is_some() {
                            notice = Some("Local Git is refreshing".into());
                        } else if key.code == KeyCode::Char('0') || target.is_some() {
                            git_target = if key.code == KeyCode::Char('0') {
                                None
                            } else {
                                target
                            };
                            next_git = std::time::Instant::now();
                            notice = Some("Git view only · session directory unchanged".into());
                        } else {
                            notice = Some("Select a worktree first".into());
                        }
                        redraw = true;
                        continue;
                    }
                    if key.code == KeyCode::Char('G') && view.undo_seq().is_some() {
                        suspend_editor_tty()?;
                        editing_external = true;
                        emit(&mut protocol_out, protocol::project_git_intent())?;
                        explorer = None;
                        continue;
                    }
                    if matches!(key.code, KeyCode::Char('E' | 'D')) && view.undo_seq().is_some() {
                        suspend_editor_tty()?;
                        editing_external = true;
                        emit(&mut protocol_out, protocol::project_editor_intent(None, view.undo_seq(), key.code == KeyCode::Char('D')))?;
                        explorer = None;
                        continue;
                    }
                    if key.code == KeyCode::Char('U') && view.undo_seq().is_some() {
                        emit(&mut protocol_out, protocol::project_undo_intent(view.undo_seq().unwrap()))?;
                        explorer = None;
                    } else if key.code == KeyCode::Char('r') {
                        review.show(view.selection(&app));
                    } else if key.code == KeyCode::Char('f') {
                        review.pinned = view.event(&app);
                        notice = Some(
                            if review.pinned.is_some() {
                                "Event pinned to review"
                            } else {
                                "Event cleared"
                            }
                            .into(),
                        );
                    } else if key.code == KeyCode::Char('l') {
                        explorer = None;
                        ledger_panel = Some(ledger::Ledger::default());
                    } else if view.key(key.code) {
                        explorer = None;
                    }
                    redraw = true;
                    continue;
                }
                if let Some(panel) = ledger_panel.as_mut() {
                    if panel.key(key.code, &app) { ledger_panel = None; }
                    redraw = true;
                    continue;
                }
                // The /todos panel captures every key while it is open
                // (r41): j/k scroll, Esc or 'x' closes. Read-only, the
                // checklist is a projection of what the agent wrote, never
                // operator state, so there is nothing to toggle.
                if let Some(at) = todos_panel_scroll.as_mut() {
                    match key.code {
                        KeyCode::Esc | KeyCode::Char('x') => todos_panel_scroll = None,
                        KeyCode::Up | KeyCode::Char('k') => {
                            *at = at.saturating_sub(1);
                        }
                        KeyCode::Down | KeyCode::Char('j') => {
                            let rows = slash::todos_panel_lines(&app, symbols.ascii).len();
                            *at = (*at + 1).min(rows.saturating_sub(1));
                        }
                        KeyCode::PageUp => {
                            *at = at.saturating_sub(8);
                        }
                        KeyCode::PageDown => {
                            let rows = slash::todos_panel_lines(&app, symbols.ascii).len();
                            *at = (*at + 8).min(rows.saturating_sub(1));
                        }
                        _ => {}
                    }
                    redraw = true;
                    continue;
                }
                if let Some(at) = usage_panel_scroll.as_mut() {
                    match key.code {
                        KeyCode::Esc | KeyCode::Char('u') => usage_panel_scroll = None,
                        KeyCode::Up => {
                            *at = at.saturating_sub(1);
                        }
                        KeyCode::Down => {
                            let rows = slash::usage_panel_lines(&app, symbols.ascii).len();
                            *at = (*at + 1).min(rows.saturating_sub(1));
                        }
                        KeyCode::PageUp => {
                            *at = at.saturating_sub(8);
                        }
                        KeyCode::PageDown => {
                            let rows = slash::usage_panel_lines(&app, symbols.ascii).len();
                            *at = (*at + 8).min(rows.saturating_sub(1));
                        }
                        _ => {}
                    }
                    redraw = true;
                    continue;
                }
                // Esc or Enter closes a read-only detail. For /status,
                // page by its wrapped, painted rows, not Chat's budget.
                if detail_panel.as_ref().is_some_and(|(title,_,_)|title=="Thinking effort") {
                    let count = slash::EFFORTS.len();
                    match key.code {
                        KeyCode::Esc => detail_panel = None,
                        KeyCode::Enter => {
                            send_effort(&mut protocol_out, &app.session_id, effort_index, &mut session_patches_pending)?;
                            detail_panel = None;
                        }
                        KeyCode::Up | KeyCode::Down => {
                            effort_index = (effort_index + if key.code == KeyCode::Up {count-1} else {1}) % count;
                            detail_panel = Some(("Thinking effort".into(), effort_rows(effort_index), 0));
                        }
                        _ => {}
                    }
                    redraw = true;
                    continue;
                }
                if let Some((title, content, scroll)) = &detail_panel {
                    if matches!(title.as_str(), "Recovery conflict" | "Confirm recovery?") {
                        let page = (size.1 as usize).saturating_sub(9).max(1);
                        let last = content.len().saturating_sub(page);
                        if let Some(choice) = recovery_choice {
                            if key.code == KeyCode::Char('Y') && content.len() > page {
                                notice = Some("Enlarge the terminal to see the full confirmation.".into());
                            } else if key.code == KeyCode::Char('Y') {
                                if let Some(token) = project_review_token.take() {
                                    emit(&mut protocol_out, protocol::project_recover_intent(&token, choice))?;
                                }
                                detail_panel = None;
                                recovery_choice = None;
                                notice = Some("Checking current file and backup…".into());
                            } else if key.code == KeyCode::Esc {
                                recovery_choice = None;
                                let rows = project_review_rows(&project_review_message, size.0 as usize, &symbols, false);
                                let end = rows.len().saturating_sub(page);
                                detail_panel = Some(("Recovery conflict".into(), rows, end));
                            }
                        } else if key.code == KeyCode::Esc {
                            if let Some(token) = project_review_token.take() {
                                emit(&mut protocol_out, protocol::project_recover_intent(&token, "later"))?;
                            }
                            detail_panel = None;
                        } else if matches!(key.code, KeyCode::Char('[' | ']' | 'b' | 'f')) {
                            let action = match key.code {
                                KeyCode::Char('b') => "fileBack",
                                KeyCode::Char('f') => "fileNext",
                                KeyCode::Char('[') => "previous",
                                _ => "next",
                            };
                            if let Some(token) = project_review_token.take() {
                                emit(&mut protocol_out, protocol::project_recover_intent(&token, action))?;
                            }
                            detail_panel = None;
                        } else if (project_review_message.starts_with("RESULT ") && key.code == KeyCode::Char('A'))
                            || (!project_review_message.starts_with("RESULT ") && matches!(key.code, KeyCode::Char('k' | 'r'))) {
                            if size.0 < 34 || size.1 < 11 {
                                notice = Some("Enlarge the terminal to review this conflict.".into());
                            } else if *scroll < last {
                                notice = Some("Scroll to the end of the recovery diff first.".into());
                            } else {
                                let keep = key.code == KeyCode::Char('k');
                                notice = None;
                                recovery_choice = Some(if project_review_message.starts_with("RESULT ") { "commit" } else if keep { "keep" } else { "restore" });
                                let rows = recovery_confirmation(&project_review_message, keep, size.0 as usize, &symbols);
                                detail_panel = Some(("Confirm recovery?".into(), rows, 0));
                            }
                        } else if let Some((_, _, offset)) = detail_panel.as_mut() {
                            *offset = match key.code {
                                KeyCode::Down => offset.saturating_add(1).min(last),
                                KeyCode::Up => offset.saturating_sub(1),
                                KeyCode::PageDown => offset.saturating_add(page).min(last),
                                KeyCode::PageUp => offset.saturating_sub(page),
                                KeyCode::End => last,
                                KeyCode::Home => 0,
                                _ => *offset,
                            };
                        }
                        redraw = true;
                        continue;
                    }
                    if title == "Project diff" && !project_undo && matches!(key.code, KeyCode::Char('E' | 'D')) {
                        if let Some(token) = project_review_token.take() {
                            suspend_editor_tty()?;
                            editing_external = true;
                            emit(&mut protocol_out, protocol::project_editor_intent(Some(&token), None, key.code == KeyCode::Char('D')))?;
                            detail_panel = None;
                        }
                        continue;
                    }
                    if title == "Project diff"
                        && key.code == KeyCode::Char('c')
                        && !project_undo
                        && project_review_token.is_some()
                    {
                        composer_draft_key = draft_key_for(&app);
                        let existing = draft_store.get_or_empty(Some(&composer_draft_key));
                        let draft = review::project_prompt(&project_review_message, review.pinned.as_deref());
                        match review::compose(&mut composer, existing, &draft) {
                            Ok(()) => {
                                project_review_token = None;
                                detail_panel = None;
                                review.pinned = None;
                                direct = false;
                                suggestions_dismissed = true;
                            }
                            Err(msg) => notice = Some(msg.into()),
                        }
                        redraw = true;
                        continue;
                    }
                    if title == "Project diff"
                        && (key.code == KeyCode::Char('A')
                            || (key.code == KeyCode::Char('B') && project_all_token.is_some()))
                        && project_review_token.is_some()
                    {
                        let visible = (size.1 as usize).saturating_sub(8).max(1);
                        if size.0 < 30 || size.1 < 10 {
                            notice = Some("Enlarge the terminal to review this change.".into());
                        } else if scroll.saturating_add(visible) < content.len() {
                            notice = Some("Scroll to the end of the diff before applying.".into());
                        } else {
                            confirming_all = key.code == KeyCode::Char('B');
                            let confirm = if project_undo {
                                vec!["Y  Restore all reviewed files    Esc  Cancel".into()]
                            } else if confirming_all {
                                let mut rows = vec!["Y  Write ALL reviewed files    Esc  Cancel".into()];
                                rows.extend(project_review_message.lines()
                                    .filter_map(|line| line.strip_prefix("--- a/"))
                                    .map(|path| format!("  • {}", rail::sanitize_text(path))));
                                rows.push("On failure NOMO restores completed writes unless files changed.".into());
                                rows
                            } else {
                                let mut rows = content.iter()
                                    .take_while(|line| !line.starts_with("--- a/"))
                                    .cloned()
                                    .collect::<Vec<_>>();
                                rows.push("Y  Confirm write    Esc  Cancel".into());
                                rows
                            };
                            detail_panel = Some(("Apply to original?".into(), confirm, 0));
                        }
                        redraw = true;
                        continue;
                    }
                    if title == "Apply to original?" && key.code == KeyCode::Char('Y') {
                        let token = if confirming_all {
                            project_review_token = None;
                            project_all_token.take()
                        } else {
                            project_review_token.take()
                        };
                        if let Some(token) = token {
                            emit(&mut protocol_out, protocol::project_apply_intent(&token))?;
                            notice = Some(if confirming_all { "Applying reviewed files…" } else { "Applying reviewed file…" }.into());
                        }
                        detail_panel = None;
                        redraw = true;
                        continue;
                    }
                    let close = matches!(key.code, KeyCode::Esc | KeyCode::Enter);
                    if close {
                        project_review_token = None;
                        detail_panel = None;
                    } else if let Some((title, content, detail_scroll)) = detail_panel.as_mut() {
                        let (start, page, last) = if title == "status" {
                            let layout = render::StatusDetail::new(
                                size.0 as usize,
                                size.1 as usize,
                                content,
                                &symbols,
                            );
                            let last = layout.last_start();
                            ((*detail_scroll).min(last), layout.page_rows, last)
                        } else if matches!(title.as_str(), "Project diff" | "Project changes" | "Apply to original?") {
                            let page = (size.1 as usize).saturating_sub(8).max(1);
                            let last = content.len().saturating_sub(page);
                            ((*detail_scroll).min(last), page, last)
                        } else {
                            let page = body_budget_with_bands_and_draft(
                                size.0 as usize,
                                size.1 as usize,
                                band_rows,
                                draft_rows_for(&composer, size.0 as usize, size.1 as usize),
                            )
                            .max(4);
                            (*detail_scroll, page, content.len().saturating_sub(1))
                        };
                        match key.code {
                            KeyCode::Up => *detail_scroll = start.saturating_sub(1),
                            KeyCode::Down => *detail_scroll = start.saturating_add(1).min(last),
                            KeyCode::PageUp => *detail_scroll = start.saturating_sub(page),
                            KeyCode::PageDown => {
                                *detail_scroll = start.saturating_add(page).min(last)
                            }
                            _ => {}
                        }
                    }
                    redraw = true;
                    continue;
                }
                // The model browser captures every key while it is open.
                if let Some(panel) = model_picker.as_mut() {
                    // One provider-scoped slice per frame, shared with the
                    // paint path through `picker_catalog`. Session scope is
                    // honest emptiness when no provider matches; it never
                    // falls back to the full catalog.
                    let (providers, rows) = {
                        let catalog = picker_catalog(&app, panel);
                        let providers = render::provider_entries(&catalog);
                        if panel.provider >= providers.len() {
                            panel.provider = 0;
                        }
                        let rows = render::model_rows_for_provider(&catalog, panel.provider);
                        (providers, rows)
                    };
                    let filtered = panel.filtered(&rows);
                    // Selection always lands on a selectable row after
                    // filtering or a provider switch.
                    panel.clamp(&filtered);
                    match key.code {
                        // Tab and Shift+Tab move focus between the panes,
                        // exactly like TS cycleModelPickerPane.
                        KeyCode::Tab | KeyCode::BackTab => panel.toggle_pane(),
                        KeyCode::Esc => {
                            // Esc clears a models-side query first, then
                            // closes, exactly like TS.
                            if panel.focused == render::PickerPane::Models
                                && !panel.filter.is_empty()
                            {
                                panel.clear_filter();
                            } else {
                                model_picker = None;
                            }
                        }
                        KeyCode::Up => match panel.focused {
                            render::PickerPane::Providers => panel.move_provider(-1, &providers),
                            render::PickerPane::Models => panel.move_up(&filtered),
                        },
                        KeyCode::Down => match panel.focused {
                            render::PickerPane::Providers => panel.move_provider(1, &providers),
                            render::PickerPane::Models => panel.move_down(&filtered),
                        },
                        KeyCode::Home => match panel.focused {
                            render::PickerPane::Providers => panel.select_provider(0, &providers),
                            render::PickerPane::Models => panel.move_home(&filtered),
                        },
                        KeyCode::End => match panel.focused {
                            render::PickerPane::Providers => {
                                let last = providers.len().saturating_sub(1);
                                panel.select_provider(last, &providers)
                            }
                            render::PickerPane::Models => panel.move_end(&filtered),
                        },
                        KeyCode::PageUp => match panel.focused {
                            render::PickerPane::Providers => {
                                let page = providers.len().min(8);
                                if !providers.is_empty() {
                                    let next = panel.provider.saturating_sub(page.max(1));
                                    panel.select_provider(next, &providers);
                                }
                            }
                            render::PickerPane::Models => panel.move_page(-1, &filtered, 8),
                        },
                        KeyCode::PageDown => match panel.focused {
                            render::PickerPane::Providers => {
                                let page = providers.len().min(8);
                                if !providers.is_empty() {
                                    let next =
                                        (panel.provider + page.max(1)).min(providers.len() - 1);
                                    panel.select_provider(next, &providers);
                                }
                            }
                            render::PickerPane::Models => panel.move_page(1, &filtered, 8),
                        },
                        // Symmetric pane switching: Left always lands on
                        // providers, Right always lands on models.
                        KeyCode::Left => panel.focused = render::PickerPane::Providers,
                        KeyCode::Right => panel.focused = render::PickerPane::Models,
                        KeyCode::Backspace if panel.focused == render::PickerPane::Models => {
                            panel.backspace()
                        }
                        KeyCode::Enter => match panel.focused {
                            // Enter on a provider opens its model list; there
                            // is no asynchronous load in the rust client, the
                            // snapshot already carries the catalog. A provider
                            // with no models has nothing to focus.
                            render::PickerPane::Providers => {
                                if !rows.is_empty() {
                                    panel.focused = render::PickerPane::Models;
                                }
                            }
                            render::PickerPane::Models => {
                                // Enter on a non-selectable row (or an empty
                                // list) is an honest no-op: the picker stays
                                // open instead of closing on nothing.
                                if let Some(model) = panel.chosen_model(&filtered) {
                                    let id = model.to_string();
                                    if panel.scope == render::ModelPickerScope::Session {
                                        // The server owns every refusal:
                                        // settle state, provider identity,
                                        // catalog membership. The client
                                        // correlates the outcome through the
                                        // in-flight key.
                                        let key_out = next_idempotency_key();
                                        let line = protocol::session_model_select_intent(
                                            &app.session_id,
                                            &id,
                                            &key_out,
                                        );
                                        if line.is_some() {
                                            model_select_pending
                                                .insert(key_out.clone(), id.clone());
                                        } else {
                                            notice = Some(
                                                "cannot select a model: no active session"
                                                    .to_string(),
                                            );
                                        }
                                        emit(&mut protocol_out, line)?;
                                    } else {
                                        app.pending_model = Some(id.clone());
                                        notice = Some(format!("next sessions will use model {id}"));
                                    }
                                    model_picker = None;
                                }
                            }
                        },
                        KeyCode::Char(ch)
                            if panel.focused == render::PickerPane::Models
                                && matches!(
                                    key.modifiers,
                                    KeyModifiers::NONE | KeyModifiers::SHIFT
                                ) =>
                        {
                            panel.type_char(ch);
                        }
                        _ => {}
                    }
                    redraw = true;
                    continue;
                }
                // The palette panel captures every key while it is open.
                if let Some(panel) = palette_panel.as_mut() {
                    match key.code {
                        KeyCode::Esc => palette_panel = None,
                        KeyCode::Up => {
                            let count = panel.filtered(&app.palette).len();
                            panel.move_up(count);
                        }
                        KeyCode::Down => {
                            let count = panel.filtered(&app.palette).len();
                            panel.move_down(count);
                        }
                        KeyCode::Backspace => panel.backspace(),
                        KeyCode::Enter => {
                            let filtered = panel.filtered(&app.palette);
                            if let Some(command) = filtered.get(panel.selected) {
                                // Inject into the composer for confirmation ,
                                // never execute blind. The composer submit
                                // path applies slash interception from there.
                                let mut buffer = Composer::new();
                                buffer.set(&format!("/{}", command.command));
                                composer = Some(buffer);
                            }
                            palette_panel = None;
                        }
                        KeyCode::Char(ch)
                            if matches!(
                                key.modifiers,
                                KeyModifiers::NONE | KeyModifiers::SHIFT
                            ) =>
                        {
                            panel.type_char(ch);
                        }
                        _ => {}
                    }
                    redraw = true;
                    continue;
                }
                // The help panel captures every key while it is open.
                if let Some(at) = help_scroll.as_mut() {
                    let columns = size.0 as usize;
                    let rows = size.1 as usize;
                    let page = render::help_page_rows(rows);
                    match key.code {
                        KeyCode::Esc | KeyCode::Char('?') => help_scroll = None,
                        KeyCode::Up | KeyCode::Char('k') => {
                            *at = render::help_scrolled(columns, rows, *at, true, 1);
                        }
                        KeyCode::Down | KeyCode::Char('j') => {
                            *at = render::help_scrolled(columns, rows, *at, false, 1);
                        }
                        KeyCode::PageUp => {
                            *at = render::help_scrolled(columns, rows, *at, true, page);
                        }
                        KeyCode::PageDown => {
                            *at = render::help_scrolled(columns, rows, *at, false, page);
                        }
                        _ => {}
                    }
                    redraw = true;
                    continue;
                }
                // The approvals panel captures every key while it is open.
                if approvals_panel.is_some() {
                    let pending = app.pending_approvals();
                    let count = pending.len();
                    let panel = approvals_panel.as_mut().expect("checked");
                    if let Some(reason) = panel.reason.as_mut() {
                        // Reason input owns keys inside the panel:
                        // Enter = approve with reason, Ctrl+D = deny with
                        // reason, Esc = cancel back to the panel.
                        match key.code {
                            KeyCode::Esc => panel.reason = None,
                            KeyCode::Enter => {
                                let typed = reason.text.clone();
                                let _ = reason;
                                decide_with_reason(
                                    &mut protocol_out,
                                    panel,
                                    &pending,
                                    "approved",
                                    &typed,
                                )?;
                            }
                            KeyCode::Char('d') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                                let typed = reason.text.clone();
                                let _ = reason;
                                decide_with_reason(
                                    &mut protocol_out,
                                    panel,
                                    &pending,
                                    "denied",
                                    &typed,
                                )?;
                            }
                            KeyCode::Backspace => reason.backspace(),
                            KeyCode::Delete => reason.delete(),
                            KeyCode::Left => reason.left(),
                            KeyCode::Right => reason.right(),
                            KeyCode::Home => reason.cursor = 0,
                            KeyCode::End => reason.cursor = reason.text.len(),
                            KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                                reason.clear()
                            }
                            KeyCode::Char(ch)
                                if matches!(
                                    key.modifiers,
                                    KeyModifiers::NONE | KeyModifiers::SHIFT
                                ) =>
                            {
                                reason.insert_char(ch);
                            }
                            _ => {}
                        }
                    } else {
                        match key.code {
                            KeyCode::Esc => approvals_panel = None,
                            KeyCode::Up | KeyCode::Char('k') => panel.move_up(count),
                            KeyCode::Down | KeyCode::Char('j') => panel.move_down(count),
                            KeyCode::Char('a') | KeyCode::Char('d') => {
                                if let Some(hold) = pending.get(panel.selected) {
                                    let decision = if key.code == KeyCode::Char('a') {
                                        "approved"
                                    } else {
                                        "denied"
                                    };
                                    let line = approval_decide_intent(
                                        &hold.hold_id,
                                        decision,
                                        APPROVAL_OPERATOR,
                                        None,
                                    );
                                    emit(&mut protocol_out, line)?;
                                }
                            }
                            KeyCode::Char('r') if count > 0 => {
                                panel.reason = Some(Composer::new());
                            }
                            _ => {}
                        }
                    }
                    redraw = true;
                    continue;
                }
                // The sessions browser captures every key while it is open,
                // mirroring the TS sessions-tab contract (r45): movement is
                // the arrows or Ctrl+P/N because printable characters type
                // into the filter exactly like the TS type-to-filter tab; g
                // folds the section under the cursor, [ and ] jump section
                // headings; Enter folds a heading or inspects a conversation
                // and the second Enter opens it in Chat; Esc walks back
                // inspector, filter, panel in that precedence exactly like
                // the TS detail/filter/chat ladder.
                if browser.is_some() {
                    let panel = browser.as_mut().expect("checked above");
                    match key.code {
                        KeyCode::Esc => {
                            if panel.inspecting.is_some() {
                                panel.inspecting = None;
                            } else if !panel.filter.is_empty() {
                                panel.filter.clear();
                                panel.cursor = 0;
                                panel.inspecting = None;
                                notice = Some("Filter cleared.".to_string());
                            } else {
                                browser = None;
                            }
                        }
                        KeyCode::Up => {
                            panel.inspecting = None;
                            panel.move_cursor(-1, &app);
                        }
                        KeyCode::Down => {
                            panel.inspecting = None;
                            panel.move_cursor(1, &app);
                        }
                        KeyCode::Char('p') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                            panel.inspecting = None;
                            panel.move_cursor(-1, &app);
                        }
                        KeyCode::Char('n') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                            panel.inspecting = None;
                            panel.move_cursor(1, &app);
                        }
                        KeyCode::PageUp | KeyCode::Left => {
                            panel.inspecting = None;
                            panel.move_cursor(-8, &app);
                        }
                        KeyCode::PageDown | KeyCode::Right => {
                            panel.inspecting = None;
                            panel.move_cursor(8, &app);
                        }
                        KeyCode::Home => {
                            panel.inspecting = None;
                            panel.cursor = 0;
                        }
                        KeyCode::End => {
                            panel.inspecting = None;
                            let rows = panel.rows(&app);
                            panel.cursor = rows.len().saturating_sub(1);
                        }
                        KeyCode::Enter => {
                            panel.clamp_cursor(&app);
                            let rows = panel.rows(&app);
                            match rows.get(panel.cursor) {
                                Some(slash::BrowserRow::Section { id, .. }) => {
                                    // TS exactly: Enter on a heading folds
                                    // the group instead of opening whatever
                                    // conversation the operator came for.
                                    let key_name = format!("section:{}", id.word());
                                    let word = id.word();
                                    if panel.collapsed.contains(&key_name) {
                                        panel.collapsed.remove(&key_name);
                                        notice = Some(format!("Opened {word}."));
                                    } else {
                                        panel.collapsed.insert(key_name);
                                        notice = Some(format!("Collapsed {word}."));
                                    }
                                    panel.inspecting = None;
                                }
                                Some(slash::BrowserRow::Entry(entry)) => {
                                    let entry_id = entry.id.clone();
                                    match panel.inspecting.as_deref() {
                                        // The narrow-layout TS contract:
                                        // first Enter shows the inspector,
                                        // second Enter opens the
                                        // conversation in Chat.
                                        Some(current) if current == entry_id => {
                                            emit(
                                                &mut protocol_out,
                                                session_select_intent(&entry_id),
                                            )?;
                                            browser = None;
                                        }
                                        _ => {
                                            panel.inspecting = Some(entry_id);
                                        }
                                    }
                                }
                                None => {}
                            }
                        }
                        KeyCode::Char('g')
                            if matches!(
                                key.modifiers,
                                KeyModifiers::NONE | KeyModifiers::SHIFT
                            ) =>
                        {
                            // g folds the section under the cursor only when
                            // the cursor is on a heading, exactly TS
                            // toggleSessionGroup; on a conversation row g is
                            // a filter character like every other letter.
                            let rows = panel.rows(&app);
                            if let Some(slash::BrowserRow::Section { id, .. }) =
                                rows.get(panel.cursor)
                            {
                                let key_name = format!("section:{}", id.word());
                                if panel.collapsed.contains(&key_name) {
                                    panel.collapsed.remove(&key_name);
                                } else {
                                    panel.collapsed.insert(key_name);
                                }
                                panel.inspecting = None;
                            } else {
                                panel.filter.push('g');
                                panel.cursor = 0;
                                panel.inspecting = None;
                                notice = Some(format!(
                                    "Filter: {} (Esc clears, Backspace deletes)",
                                    panel.filter
                                ));
                            }
                        }
                        KeyCode::Char('[') if key.modifiers == KeyModifiers::NONE => {
                            panel.cycle_section(-1, &app);
                        }
                        KeyCode::Char(']') if key.modifiers == KeyModifiers::NONE => {
                            panel.cycle_section(1, &app);
                        }
                        KeyCode::Backspace => {
                            if !panel.filter.is_empty() {
                                panel.filter.pop();
                                panel.cursor = 0;
                                panel.inspecting = None;
                                notice = Some(if panel.filter.is_empty() {
                                    "Filter cleared.".to_string()
                                } else {
                                    format!(
                                        "Filter: {} (Esc clears, Backspace deletes)",
                                        panel.filter
                                    )
                                });
                            }
                        }
                        KeyCode::Char(ch)
                            if matches!(
                                key.modifiers,
                                KeyModifiers::NONE | KeyModifiers::SHIFT
                            ) && !ch.is_control() =>
                        {
                            // Type-to-filter exactly like the TS sessions
                            // tab: every other printable character narrows
                            // the list, the selection resets to the top.
                            panel.filter.push(ch);
                            panel.cursor = 0;
                            panel.inspecting = None;
                            notice = Some(format!(
                                "Filter: {} (Esc clears, Backspace deletes)",
                                panel.filter
                            ));
                        }
                        _ => {}
                    }
                    redraw = true;
                    continue;
                }
                // The search input captures every key while it is open.
                if let Some(buffer) = search_input.as_mut() {
                    match key.code {
                        KeyCode::Esc => {
                            // Esc cancels the input; an active search survives
                            // (it clears on its own Esc in the global keys).
                            search_input = None;
                        }
                        KeyCode::Enter => {
                            let query = buffer.text.trim().to_string();
                            search_input = None;
                            let (state_out, notice_text) =
                                search::Search::run(&app.transcript, &query);
                            if let Some(active) = state_out {
                                search_hits = active.matches.iter().copied().collect();
                                viewport.search = Some(active.target_seq());
                                search_state = Some(active);
                            } else {
                                search_state = None;
                                search_hits.clear();
                            }
                            notice = Some(notice_text);
                        }
                        KeyCode::Backspace => buffer.backspace(),
                        KeyCode::Left => buffer.left(),
                        KeyCode::Right => buffer.right(),
                        KeyCode::Home => buffer.cursor = 0,
                        KeyCode::End => buffer.cursor = buffer.text.len(),
                        KeyCode::Char(ch)
                            if matches!(
                                key.modifiers,
                                KeyModifiers::NONE | KeyModifiers::SHIFT
                            ) =>
                        {
                            let before = buffer.text.len();
                            buffer.insert_char(ch);
                            if buffer.text.len() != before {
                                suggestions_dismissed = false;
                                suggestion_selection = 0;
                            }
                        }
                        _ => {}
                    }
                    redraw = true;
                    continue;
                }
                if let Some(buffer) = composer.as_mut() {
                    let history = if matches!(key.code, KeyCode::Up | KeyCode::Down) {
                        prompt_history.for_session(&app.session_id)
                    } else {
                        Vec::new()
                    };
                    let nav_active = history_active(buffer, &history);
                    // Never let an invisible suggestion eat Esc, arrows,
                    // Tab or Enter, even when NIB took the last menu row.
                    let menu_open = painted_overlays.slash_visible
                        && editing.is_none()
                        && !suggestions_dismissed
                        && !suggestion_cache.is_empty()
                        && suggestion_cache_draft == buffer.text;
                    let selected =
                        suggestion_selection.min(suggestion_cache.len().saturating_sub(1));
                    // Ctrl+] / Ctrl+Alt+] arm a one-shot character jump. A
                    // plain printable key consumes it; any other key cancels
                    // the jump and then keeps its normal composer behavior,
                    // exactly the TypeScript editor state machine. Crossterm
                    // reports legacy Ctrl+] as Ctrl+5, so both spellings are
                    // accepted here.
                    let control_bracket = key.modifiers.contains(KeyModifiers::CONTROL)
                        && matches!(key.code, KeyCode::Char(']') | KeyCode::Char('5'));
                    if buffer.pending_character_jump().is_some() {
                        if control_bracket {
                            buffer.cancel_character_jump();
                            redraw = true;
                            continue;
                        }
                        if let KeyCode::Char(ch) = key.code {
                            if key.modifiers == KeyModifiers::NONE {
                                buffer.character_jump(ch);
                                redraw = true;
                                continue;
                            }
                        }
                        buffer.cancel_character_jump();
                    }
                    // The kill ring concatenates only consecutive kill keys.
                    // Every other composer key breaks the direction chain;
                    // every key except Alt+Y invalidates the yank-pop range.
                    let kill_key = (key.modifiers.contains(KeyModifiers::CONTROL)
                        && matches!(
                            key.code,
                            KeyCode::Char('w') | KeyCode::Char('u') | KeyCode::Char('k')
                        ))
                        || (key.modifiers.contains(KeyModifiers::ALT)
                            && matches!(key.code, KeyCode::Char('d')));
                    if !kill_key {
                        buffer.break_kill_chain();
                    }
                    let yank_pop_key = key.modifiers.contains(KeyModifiers::ALT)
                        && matches!(key.code, KeyCode::Char('y'));
                    if !yank_pop_key {
                        buffer.invalidate_yank();
                    }
                    match key.code {
                        KeyCode::Esc if menu_open => {
                            suggestions_dismissed = true;
                        }
                        KeyCode::Up if menu_open => {
                            suggestion_selection = selected.saturating_sub(1);
                        }
                        KeyCode::Down if menu_open => {
                            suggestion_selection =
                                (selected + 1).min(suggestion_cache.len().saturating_sub(1));
                        }
                        KeyCode::Tab if menu_open => {
                            if let Some((command, _)) = suggestion_cache.get(selected) {
                                buffer.set(command);
                            }
                            suggestions_dismissed = true;
                            suggestion_selection = 0;
                        }
                        KeyCode::Esc => {
                            // The failed run's rail names Escape, so Escape is
                            // what dismisses it - exactly the TypeScript runner:
                            // the key keeps its normal meaning and the dismissal
                            // only removes the rail's call to action.
                            if let Some(failed) = render::failed_run_rail_row(
                                &app,
                                dismissed_run_error
                                    .as_ref()
                                    .filter(|(session, _)| session == &app.session_id)
                                    .map(|(_, seq)| *seq),
                            ) {
                                dismissed_run_error = Some((app.session_id.clone(), failed.seq));
                            }

                            if editing.is_some() {
                                editing = None;
                                notice =
                                    Some("edit cancelled - the document is unchanged".to_string());
                                composer = None;
                                suggestions_dismissed = false;
                                suggestion_selection = 0;
                            } else if app.has_active_session() && app.status == "running" {
                                // Escape cancels the active run exactly the
                                // TypeScript shouldCancelActiveRun cascade:
                                // the composer keeps the text, cancelling
                                // never costs the draft.
                                notice = Some(request_stop(&mut protocol_out, &app, size.0)?);
                            } else {
                                navigation = true;
                                composer = None;
                                suggestions_dismissed = false;
                                suggestion_selection = 0;
                            }
                        }
                        KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                            if app.has_active_session() && app.status == "running" {
                                // Ctrl+C prefers the run over the text,
                                // exactly the TypeScript order: cancel first,
                                // the composer keeps everything.
                                notice = Some(request_stop(&mut protocol_out, &app, size.0)?);
                            } else if !buffer.text.is_empty() {
                                // Clear-first exactly like TS: the text
                                // drops, the draft save rides the loop sync,
                                // no success notice.
                                buffer.set("");
                                suggestions_dismissed = false;
                                suggestion_selection = 0;
                            } else {
                                composer = None;
                                suggestions_dismissed = false;
                                suggestion_selection = 0;
                            }
                        }
                        KeyCode::Char('j') | KeyCode::Char('\n')
                            if key.modifiers.contains(KeyModifiers::CONTROL) =>
                        {
                            let before = buffer.text.len();
                            buffer.insert_char('\n');
                            if buffer.text.len() != before {
                                suggestions_dismissed = false;
                                suggestion_selection = 0;
                            }
                        }
                        KeyCode::Enter
                            if key.modifiers.intersects(
                                KeyModifiers::ALT | KeyModifiers::SHIFT | KeyModifiers::CONTROL,
                            ) =>
                        {
                            let before = buffer.text.len();
                            buffer.insert_char('\n');
                            if buffer.text.len() != before {
                                suggestions_dismissed = false;
                                suggestion_selection = 0;
                            }
                        }
                        KeyCode::Enter if editing.is_some() => {
                            // While editing a document the composer is the
                            // editor: Enter inserts a newline, never submits.
                            let before = buffer.text.len();
                            buffer.insert_char('\n');
                            if buffer.text.len() != before {
                                suggestions_dismissed = false;
                                suggestion_selection = 0;
                            }
                        }
                        KeyCode::Enter
                            if key.modifiers.is_empty()
                                && buffer.cursor == buffer.text.len()
                                && buffer.text.ends_with('\\') =>
                        {
                            // Readline's universal continuation fallback: a
                            // trailing backslash plus Enter removes the
                            // backslash and inserts the newline instead of
                            // submitting. Backspace and insertion are two
                            // editor mutations, matching WorkspaceInput.
                            buffer.backspace();
                            buffer.insert_char('\n');
                            suggestions_dismissed = false;
                            suggestion_selection = 0;
                        }
                        // A bare slash normally passes through as a prompt.
                        // Don't send it just because the suggestions no longer
                        // fit. Esc on a visible menu still opts into literal input.
                        KeyCode::Enter
                            if !menu_open
                                && !suggestions_dismissed
                                && buffer.text.trim() == "/" =>
                        {
                            notice = Some("Type a command after /.".to_string());
                        }
                        KeyCode::Enter => {
                            // Enter runs the selected suggestion when the
                            // menu is open, then submits through the normal
                            // slash dispatch: one code path, no shadow
                            // command executor.
                            if menu_open {
                                if let Some((command, _)) = suggestion_cache.get(selected) {
                                    buffer.set(command);
                                }
                            }
                            suggestions_dismissed = false;
                            suggestion_selection = 0;
                            let prompt = buffer.text.trim().to_string();
                            let session_busy = app.has_active_session()
                                && !fresh_start_armed
                                && matches!(app.status.as_str(), "running" | "queued");
                            let queue_full = session_busy && queued_prompt.is_some();
                            // A refused follow-up is not a submission. Keep the
                            // original editor (including cursor and whitespace)
                            // and its saved draft, just as Ctrl+Q does.
                            let keep_draft =
                                queue_full && !prompt.is_empty() && !prompt.starts_with('/');
                            if !keep_draft {
                                composer = None;
                            }
                            // Submission clears the saved value, not the key.
                            // Slash commands never touch the draft store.
                            if !keep_draft && !prompt.starts_with('/') {
                                draft_set_keyed(
                                    &mut draft_store,
                                    &composer_draft_key,
                                    String::new(),
                                );
                                draft_dirty = true;
                            }
                            if !prompt.is_empty() {
                                match slash::interpret(&prompt, &app, fresh_start_armed) {
                                    SlashAction::Passthrough => {
                                        // Only one follow-up can wait for the active run.
                                        if session_busy {
                                            if queue_full {
                                                notice = Some(
                                                    "A prompt is already queued. Restore or cancel it before queueing another."
                                                        .to_string(),
                                                );
                                            } else {
                                                let capped: String =
                                                    take_utf16_units(&prompt, 32000);
                                                if capped.len() < prompt.len() {
                                                    notice = Some(
                                                        "the prompt exceeds 32000 characters, only the cap was queued"
                                                            .to_string(),
                                                    );
                                                } else {
                                                    notice = Some(
                                                        "Run is active. The prompt is queued and sends when it stops."
                                                            .to_string(),
                                                    );
                                                }
                                                queued_prompt = Some(capped);
                                                prompt_history.push(
                                                    HistoryOwner::Session(app.session_id.clone()),
                                                    prompt,
                                                );
                                            }
                                        } else {
                                            let key = next_idempotency_key();
                                            // Plan mode prepends the TS
                                            // verbatim prefix at send time
                                            // exactly like workspace.ts:8690:
                                            // the composer draft never carries
                                            // it, and the transcript records
                                            // the prompt as sent, prefix
                                            // included, exactly like TS.
                                            let outgoing = if app.plan_mode() {
                                                format!("{}{}", slash::PLAN_PROMPT_PREFIX, prompt)
                                            } else {
                                                prompt.clone()
                                            };
                                            // The armed fresh-start flag routes
                                            // this prompt to session.create even
                                            // while a session is active.
                                            let submit_to_active =
                                                app.has_active_session() && !fresh_start_armed;
                                            let line = if submit_to_active {
                                                prompt_submit_intent(
                                                    &app.session_id,
                                                    &outgoing,
                                                    &key,
                                                )
                                            } else {
                                                session_create_intent(
                                                    &outgoing,
                                                    &key,
                                                    app.pending_model.as_deref(),
                                                    pending_project.as_deref(),
                                                    pending_agent.as_deref(),
                                                )
                                            };
                                            match line {
                                                Some(_) => {
                                                    let owner = if submit_to_active {
                                                        HistoryOwner::Session(
                                                            app.session_id.clone(),
                                                        )
                                                    } else {
                                                        HistoryOwner::Creating {
                                                            key,
                                                            from: app.session_id.clone(),
                                                        }
                                                    };
                                                    fresh_start_armed = false;
                                                    prompt_history.push(owner, prompt);
                                                    emit(&mut protocol_out, line)?;
                                                }
                                                None => {
                                                    // The wire would refuse
                                                    // the shape (an over-cap
                                                    // prompt survives the
                                                    // composer budget only
                                                    // through the queue-restore
                                                    // merge): dropping the text
                                                    // here was silent data loss,
                                                    // the composer closed before
                                                    // the validation ran. Hand
                                                    // the draft back instead.
                                                    let mut restored = Composer::new();
                                                    restored.set(&prompt);
                                                    composer = Some(restored);
                                                    notice = Some(
                                                        "the prompt exceeds 32000 characters and stays in the composer - shorten it or cancel with Esc"
                                                            .to_string(),
                                                    );
                                                }
                                            }
                                        }
                                    }
                                    SlashAction::Notice(text) => notice = Some(text),
                                    SlashAction::ArmFreshStart(text) => {
                                        fresh_start_armed = true;
                                        notice = Some(text);
                                    }
                                    SlashAction::OpenSessions => {
                                        browser = Some(slash::SessionBrowser::new(&app));
                                        approvals_panel = None;
                                        help_scroll = None;
                                        usage_panel_scroll = None;
                                        palette_panel = None;
                                        detail_panel = None;
                                    }
                                    SlashAction::OpenApprovals => {
                                        approvals_panel = Some(ApprovalsPanel::new());
                                        browser = None;
                                        help_scroll = None;
                                        usage_panel_scroll = None;
                                        palette_panel = None;
                                        detail_panel = None;
                                    }
                                    SlashAction::StopRun => {
                                        notice =
                                            Some(request_stop(&mut protocol_out, &app, size.0)?);
                                    }
                                    SlashAction::ScrollBottom => {
                                        viewport.offset = 0;
                                        notice = Some("bottom, following the tail".to_string());
                                    }
                                    SlashAction::ClosePanels => {
                                        browser = None;
                                        approvals_panel = None;
                                        help_scroll = None;
                                        usage_panel_scroll = None;
                                        palette_panel = None;
                                        detail_panel = None;
                                        notice = Some("chat".to_string());
                                    }
                                    SlashAction::OpenHelp => {
                                        help_scroll = Some(0);
                                        browser = None;
                                        approvals_panel = None;
                                        palette_panel = None;
                                        detail_panel = None;
                                    }
                                    SlashAction::Quit => quit = true,
                                    SlashAction::Effort(choice) => {
                                        if !app.has_active_session() || fresh_start_armed {
                                            notice = Some("Start a conversation before setting its effort".into());
                                        } else if let Some(index) = choice {
                                            send_effort(&mut protocol_out, &app.session_id, index, &mut session_patches_pending)?;
                                        } else {
                                            effort_index = slash::EFFORTS.iter().position(|v| Some(*v) == app.effort.as_deref()).unwrap_or(0);
                                            detail_panel = Some(("Thinking effort".into(), effort_rows(effort_index), 0));
                                        }
                                    }
                                    SlashAction::OpenModels => {
                                        model_picker = Some(conversation_picker(&app, fresh_start_armed));
                                        browser = None;
                                        approvals_panel = None;
                                        help_scroll = None;
                                        usage_panel_scroll = None;
                                        palette_panel = None;
                                        detail_panel = None;
                                        project_panel_open = false;
                                    }
                                    SlashAction::SetModel { id, notice: note } => {
                                        if app.has_active_session() && !fresh_start_armed {
                                            let key = next_idempotency_key();
                                            let line = protocol::session_model_select_intent(&app.session_id, &id, &key);
                                            if line.is_some() { model_select_pending.insert(key, id); }
                                            emit(&mut protocol_out, line)?;
                                        } else {
                                            app.pending_model = Some(id);
                                            notice = Some(note);
                                        }
                                    }
                                    SlashAction::OpenStatus => {
                                        detail_panel = Some((
                                            "status".to_string(),
                                            slash::status_lines(&app, queued_prompt.as_deref()),
                                            0,
                                        ));
                                        browser = None;
                                        approvals_panel = None;
                                        help_scroll = None;
                                        usage_panel_scroll = None;
                                        palette_panel = None;
                                    }
                                    SlashAction::OpenUsage => {
                                        // The session-scoped wire usage panel
                                        // supersedes the flat usage detail; when
                                        // no usagePanel rides the wire yet, the
                                        // flat detail still shows the snapshot
                                        // usage object instead of an empty panel.
                                        browser = None;
                                        approvals_panel = None;
                                        help_scroll = None;
                                        palette_panel = None;
                                        if app.usage_panel.is_some() {
                                            detail_panel = None;
                                            usage_panel_scroll = Some(0);
                                        } else {
                                            detail_panel = Some((
                                                "usage".to_string(),
                                                slash::usage_lines(&app),
                                                0,
                                            ));
                                            usage_panel_scroll = None;
                                        }
                                    }
                                    SlashAction::OpenConfig => {
                                        // The resolved paths and flags, the
                                        // flat detail panel exactly like the
                                        // TypeScript detail surface. Secret
                                        // values never print - the rows are
                                        // composed with the redaction inside.
                                        browser = None;
                                        approvals_panel = None;
                                        help_scroll = None;
                                        palette_panel = None;
                                        usage_panel_scroll = None;
                                        detail_panel =
                                            Some(("config".to_string(), slash::config_lines(), 0));
                                    }
                                    SlashAction::OpenTodos => {
                                        todos_panel_scroll = Some(0);
                                        browser = None;
                                        approvals_panel = None;
                                        help_scroll = None;
                                        palette_panel = None;
                                        detail_panel = None;
                                    }
                                    SlashAction::ExpandActivity => {
                                        // TS exactly: /expand sets expanded
                                        // in one direction only, Ctrl+O is
                                        // the cycle; no collapse command.
                                        app.activity_mode =
                                            crate::state::ToolActivityMode::Expanded;
                                        notice = Some("Agent activity: expanded.".to_string());
                                    }
                                    SlashAction::SearchTranscript { query } => {
                                        // TS workspace.ts:9463 exactly, plus
                                        // the honesty line the trimmed wire
                                        // window requires. The detail panel
                                        // pages (PgUp/PgDn) exactly like the
                                        // TS detail surface; the notice is
                                        // the TS verbatim one.
                                        detail_panel = Some((
                                            format!("find: {query}"),
                                            slash::search_result_lines(&app, &query),
                                            0,
                                        ));
                                        browser = None;
                                        approvals_panel = None;
                                        help_scroll = None;
                                        usage_panel_scroll = None;
                                        palette_panel = None;
                                        notice = Some(slash::SEARCH_NOTICE.to_string());
                                    }
                                    SlashAction::ApproveHold { hold_id, reason } => {
                                        // The same wire intent the a key
                                        // emits, with the reason the slash
                                        // form carries. TS routes through a
                                        // confirmation overlay first; the rust
                                        // client's EVERY approval decision
                                        // surface (a/d keys, the panel, the
                                        // reason composer) sends the intent
                                        // directly, so the slash form follows
                                        // the client's own discipline, the
                                        // divergence is recorded in the wave
                                        // decision log.
                                        let line = approval_decide_intent(
                                            &hold_id,
                                            "approved",
                                            APPROVAL_OPERATOR,
                                            reason.as_deref(),
                                        );
                                        emit(&mut protocol_out, line)?;
                                    }
                                    SlashAction::DenyHold { hold_id, reason } => {
                                        let line = approval_decide_intent(
                                            &hold_id,
                                            "denied",
                                            APPROVAL_OPERATOR,
                                            reason.as_deref(),
                                        );
                                        emit(&mut protocol_out, line)?;
                                    }
                                    SlashAction::OpenHistory => {
                                        // TS editTarget parity exactly like
                                        // /edit and /export document: the
                                        // surviving documents-panel
                                        // selection's path filters the
                                        // listing, no selection means the
                                        // whole workspace exactly like TS's
                                        // empty documentPath.
                                        let count = app
                                            .documents_panel
                                            .as_ref()
                                            .map(|panel| panel.operations.len())
                                            .unwrap_or(0);
                                        let path = documents_selected.and_then(|selected| {
                                            app.documents_panel
                                                .as_ref()
                                                .and_then(|panel| {
                                                    panel
                                                        .operations
                                                        .get(selected.min(count.saturating_sub(1)))
                                                })
                                                .map(|operation| operation.path.clone())
                                        });
                                        detail_panel = Some((
                                            "history".to_string(),
                                            slash::history_lines(&app, path.as_deref()),
                                            0,
                                        ));
                                        browser = None;
                                        approvals_panel = None;
                                        help_scroll = None;
                                        usage_panel_scroll = None;
                                        palette_panel = None;
                                    }
                                    SlashAction::OpenKeybindings { query } => {
                                        detail_panel = Some((
                                            "keybindings".to_string(),
                                            slash::keybinding_lines(query.as_deref()),
                                            0,
                                        ));
                                        browser = None;
                                        approvals_panel = None;
                                        help_scroll = None;
                                        usage_panel_scroll = None;
                                        palette_panel = None;
                                    }
                                    SlashAction::ThemeCommand { argument } => {
                                        let current =
                                            if symbols.ascii { "ascii" } else { "unicode" };
                                        match slash::theme_command(
                                            argument.as_deref(),
                                            current,
                                            ui_theme.name.id(),
                                        ) {
                                            slash::ThemeOutcome::Detail(rows) => {
                                                detail_panel = Some(("theme".to_string(), rows, 0));
                                                browser = None;
                                                approvals_panel = None;
                                                help_scroll = None;
                                                usage_panel_scroll = None;
                                                palette_panel = None;
                                            }
                                            slash::ThemeOutcome::Notice(text) => {
                                                notice = Some(text)
                                            }
                                            slash::ThemeOutcome::Switch {
                                                color,
                                                preset,
                                                notice: note,
                                            } => {
                                                if let Some(color) = color {
                                                    if let Some(theme) =
                                                        theme::ColorTheme::parse(color)
                                                    {
                                                        ui_theme = theme::UiTheme::new(
                                                            theme,
                                                            ui_theme.color,
                                                        );
                                                    }
                                                }
                                                if let Some(preset) = preset {
                                                    symbols = if preset == "ascii" {
                                                        render::ASCII_SYMBOLS
                                                    } else {
                                                        render::UNICODE_SYMBOLS
                                                    };
                                                }
                                                notice = Some(note);
                                            }
                                            slash::ThemeOutcome::Reset { notice: note } => {
                                                symbols = symbols_from_env();
                                                ui_theme = theme::UiTheme::from_env();
                                                notice = Some(note);
                                            }
                                            slash::ThemeOutcome::Save => {
                                                let note = match theme::saved_theme_path() {
                                                    Some(path) => match theme::write_saved_theme(
                                                        &path,
                                                        ui_theme.name,
                                                    ) {
                                                        Ok(()) => format!(
                                                            "color theme {} saved as the launch default; NOMO_TUI_THEME overrides it",
                                                            ui_theme.name.id()
                                                        ),
                                                        Err(error) => {
                                                            format!("could not save color theme: {error}")
                                                        }
                                                    },
                                                    None => "could not save color theme: no TUI state directory".to_string(),
                                                };
                                                notice = Some(note);
                                            }
                                            slash::ThemeOutcome::Forget => {
                                                let note = match theme::saved_theme_path() {
                                                    Some(path) => match theme::forget_saved_theme(&path) {
                                                        Ok(()) => format!(
                                                            "saved color theme removed; {} stays active for this session",
                                                            ui_theme.name.id()
                                                        ),
                                                        Err(error) => format!(
                                                            "could not remove saved color theme: {error}"
                                                        ),
                                                    },
                                                    None => "no saved color theme to remove".to_string(),
                                                };
                                                notice = Some(note);
                                            }
                                        }
                                    }
                                    SlashAction::EnterPlanMode => {
                                        app.set_plan_mode();
                                        notice = Some(slash::PLAN_MODE_NOTICE.to_string());
                                    }
                                    SlashAction::PetCommand { argument } => {
                                        // Exactly the TypeScript /pet: a
                                        // display choice only, never a prompt,
                                        // never the draft. Every real choice is
                                        // remembered for this workspace; bare
                                        // or unknown input only reports.
                                        let choice =
                                            argument.as_deref().unwrap_or("").to_lowercase();
                                        match choice.as_str() {
                                            "on" | "auto" => {
                                                app.pet_enabled = true;
                                                app.pet_placement = crate::pet::PetPlacement::Auto;
                                                pet_preference_write(
                                                    app.pet_enabled,
                                                    app.pet_placement,
                                                );
                                                notice = Some(
                                                    "Pet is on. Alt+N hides it again.".to_string(),
                                                );
                                            }
                                            "off" => {
                                                app.pet_enabled = false;
                                                app.pet_placement = crate::pet::PetPlacement::Off;
                                                pet_preference_write(
                                                    app.pet_enabled,
                                                    app.pet_placement,
                                                );
                                                notice = Some(
                                                    "Pet is off. Alt+N shows it again.".to_string(),
                                                );
                                            }
                                            "dock" | "perch" => {
                                                app.pet_enabled = true;
                                                app.pet_placement = if choice == "dock" {
                                                    crate::pet::PetPlacement::Dock
                                                } else {
                                                    crate::pet::PetPlacement::Perch
                                                };
                                                pet_preference_write(
                                                    app.pet_enabled,
                                                    app.pet_placement,
                                                );
                                                notice = Some(
                                                    if choice == "dock" {
                                                        "Pet docks on the composer rail when the terminal has room."
                                                    } else {
                                                        "Pet perches in the header when the header has room."
                                                    }
                                                    .to_string(),
                                                );
                                            }
                                            _ => {
                                                let state_word = if app.pet_enabled {
                                                    let place = match app.pet_placement {
                                                        crate::pet::PetPlacement::Auto => "auto",
                                                        crate::pet::PetPlacement::Dock => "dock",
                                                        crate::pet::PetPlacement::Perch => "perch",
                                                        crate::pet::PetPlacement::Off => "off",
                                                    };
                                                    format!("on ({place})")
                                                } else {
                                                    "off".to_string()
                                                };
                                                notice = Some(format!(
                                                    "Pet is {state_word}. Use /pet on or /pet off; /pet dock or /pet perch chooses the spot."
                                                ));
                                            }
                                        }
                                    }
                                    SlashAction::OpenDiscover => {
                                        detail_panel = Some((
                                            "discover".to_string(),
                                            slash::discover_lines(&symbols),
                                            0,
                                        ));
                                        browser = None;
                                        approvals_panel = None;
                                        help_scroll = None;
                                        usage_panel_scroll = None;
                                        palette_panel = None;
                                    }
                                    SlashAction::OpenConnect(argument) => {
                                        connect_overlay = Some(connect::Connect::open(&argument));
                                    }
                                    SlashAction::OpenLearned => {
                                        // Server-mined surface: the wire
                                        // panel rows render verbatim in the
                                        // detail viewer; honest absence
                                        // wording lives inside the rows.
                                        detail_panel = Some((
                                            "learned".to_string(),
                                            slash::learned_lines(&app),
                                            0,
                                        ));
                                        browser = None;
                                        approvals_panel = None;
                                        help_scroll = None;
                                        usage_panel_scroll = None;
                                        palette_panel = None;
                                    }
                                    SlashAction::HarnessAdmin { verb, target } => {
                                        let digest = match target.as_deref() {
                                            Some(target) => slash::resolve_harness_target(
                                                app.harness_proposals.as_ref(),
                                                &app.session_id,
                                                verb,
                                                target,
                                            )
                                            .map(Some),
                                            None => Ok(None),
                                        };
                                        match digest {
                                            Ok(digest) => match {
                                                let key = protocol::next_idempotency_key();
                                                harness_pending = Some(key.clone());
                                                protocol::harness_admin_intent(
                                                    &app.session_id,
                                                    verb,
                                                    digest.as_deref(),
                                                    &key,
                                                )
                                            } {
                                                Some(line) => {
                                                    protocol_out.write_all(line.as_bytes())?;
                                                    protocol_out.write_all(b"\n")?;
                                                    protocol_out.flush()?;
                                                }
                                                None => {
                                                    notice = Some(
                                                        "Select a conversation first".to_string(),
                                                    )
                                                }
                                            },
                                            Err(problem) => notice = Some(problem.to_string()),
                                        }
                                        palette_panel = None;
                                    }
                                    SlashAction::HarnessStyle { command, value } => {
                                        // start and use approve what was on
                                        // screen, so they send its digest.
                                        let value = if matches!(command, "start" | "use") {
                                            app.harness_style
                                                .as_ref()
                                                .and_then(|shown| shown.items.first())
                                                .map(|item| item.digest.clone())
                                                .filter(|digest| !digest.is_empty())
                                        } else {
                                            value
                                        };
                                        if matches!(command, "start" | "use") && value.is_none() {
                                            notice = Some("Run /harness style first".to_string());
                                        } else {
                                            let key = protocol::next_idempotency_key();
                                            harness_pending = Some(key.clone());
                                            match protocol::harness_style_intent(
                                                &app.session_id,
                                                command,
                                                value.as_deref(),
                                                &key,
                                            ) {
                                                Some(line) => {
                                                    protocol_out.write_all(line.as_bytes())?;
                                                    protocol_out.write_all(b"\n")?;
                                                    protocol_out.flush()?;
                                                }
                                                None => {
                                                    notice = Some(
                                                        "Select a conversation first".to_string(),
                                                    )
                                                }
                                            }
                                        }
                                        palette_panel = None;
                                    }
                                    SlashAction::OpenHarnessScores => {
                                        detail_panel = Some((
                                            "harness scores".to_string(),
                                            slash::harness_scores_detail_lines(&app),
                                            0,
                                        ));
                                        browser = None;
                                        approvals_panel = None;
                                        help_scroll = None;
                                        usage_panel_scroll = None;
                                        palette_panel = None;
                                    }
                                    SlashAction::ReviewChanges => {
                                        palette_panel = None;
                                        explorer = Some(views::Explorer::new(views::Page::Timeline));
                                        review.show(None);
                                    }
                                    SlashAction::Explore(page) => {
                                        palette_panel = None;
                                        explorer = Some(views::Explorer::new(page));
                                    }
                                    SlashAction::OpenLedger => {
                                        // Workspace evidence surface: the wire
                                        // chains are the only verification
                                        // truth; honest absence wording lives
                                        // inside the panel itself.
                                        browser = None;
                                        approvals_panel = None;
                                        help_scroll = None;
                                        usage_panel_scroll = None;
                                        palette_panel = None;
                                        detail_panel = None;
                                        model_picker = None;
                                        project_panel_open = false;
                                        ledger_panel = Some(ledger::Ledger::default());
                                    }
                                    SlashAction::OpenRuns => {
                                        // Workspace-scoped run states: the
                                        // wire rows are the only derived
                                        // truth; honest absence wording
                                        // lives inside the panel itself.
                                        browser = None;
                                        approvals_panel = None;
                                        help_scroll = None;
                                        usage_panel_scroll = None;
                                        ledger_panel = None;
                                        palette_panel = None;
                                        detail_panel = None;
                                        model_picker = None;
                                        project_panel_open = false;
                                        runs_panel_scroll = Some(0);
                                    }
                                    SlashAction::OpenHealth => {
                                        // Workspace-scoped subsystem
                                        // verdicts: the wire checks are
                                        // the only aggregated truth;
                                        // honest unmeasured wording lives
                                        // inside the panel itself.
                                        browser = None;
                                        approvals_panel = None;
                                        help_scroll = None;
                                        usage_panel_scroll = None;
                                        ledger_panel = None;
                                        runs_panel_scroll = None;
                                        palette_panel = None;
                                        detail_panel = None;
                                        model_picker = None;
                                        project_panel_open = false;
                                        health_panel_scroll = Some(0);
                                    }
                                    SlashAction::OpenTools { filter } => {
                                        // Session-scoped catalog: the wire
                                        // rows are the only redacted truth;
                                        // the filter rides into the panel
                                        // state so T re-opens unfiltered
                                        // while /tools TEXT filters.
                                        browser = None;
                                        approvals_panel = None;
                                        help_scroll = None;
                                        usage_panel_scroll = None;
                                        ledger_panel = None;
                                        runs_panel_scroll = None;
                                        health_panel_scroll = None;
                                        palette_panel = None;
                                        detail_panel = None;
                                        model_picker = None;
                                        project_panel_open = false;
                                        tools_filter = filter;
                                        tools_selected = None;
                                        tools_expanded = None;
                                        tools_panel_scroll = Some(0);
                                    }
                                    SlashAction::OpenMemory => {
                                        // Workspace memory facts: the wire
                                        // counts and rows are the only
                                        // truth; honest absence wording
                                        // lives inside the panel itself.
                                        browser = None;
                                        approvals_panel = None;
                                        help_scroll = None;
                                        usage_panel_scroll = None;
                                        ledger_panel = None;
                                        runs_panel_scroll = None;
                                        health_panel_scroll = None;
                                        tools_panel_scroll = None;
                                        palette_panel = None;
                                        detail_panel = None;
                                        model_picker = None;
                                        project_panel_open = false;
                                        context_panel_scroll = None;
                                        policy_panel_scroll = None;
                                        projects_panel_scroll = None;
                                        memory_panel_scroll = Some(0);
                                    }
                                    SlashAction::OpenContext => {
                                        // Session-scoped context facts:
                                        // the wire is the only truth;
                                        // optional numerics print unknown
                                        // inside the panel, never zero.
                                        browser = None;
                                        approvals_panel = None;
                                        help_scroll = None;
                                        usage_panel_scroll = None;
                                        ledger_panel = None;
                                        runs_panel_scroll = None;
                                        health_panel_scroll = None;
                                        tools_panel_scroll = None;
                                        palette_panel = None;
                                        detail_panel = None;
                                        model_picker = None;
                                        project_panel_open = false;
                                        memory_panel_scroll = None;
                                        policy_panel_scroll = None;
                                        projects_panel_scroll = None;
                                        context_panel_scroll = Some(0);
                                    }
                                    SlashAction::OpenPolicy => {
                                        // /policy and /permissions both
                                        // land here, the TS redirect: one
                                        // consent surface, never two.
                                        browser = None;
                                        approvals_panel = None;
                                        help_scroll = None;
                                        usage_panel_scroll = None;
                                        ledger_panel = None;
                                        runs_panel_scroll = None;
                                        health_panel_scroll = None;
                                        tools_panel_scroll = None;
                                        palette_panel = None;
                                        detail_panel = None;
                                        model_picker = None;
                                        project_panel_open = false;
                                        memory_panel_scroll = None;
                                        context_panel_scroll = None;
                                        projects_panel_scroll = None;
                                        policy_panel_scroll = Some(0);
                                    }
                                    SlashAction::OpenProjects => {
                                        // Workspace project rows: the wire
                                        // is the only truth; honest absence
                                        // wording lives inside the panel.
                                        browser = None;
                                        approvals_panel = None;
                                        help_scroll = None;
                                        usage_panel_scroll = None;
                                        ledger_panel = None;
                                        runs_panel_scroll = None;
                                        health_panel_scroll = None;
                                        tools_panel_scroll = None;
                                        palette_panel = None;
                                        detail_panel = None;
                                        model_picker = None;
                                        project_panel_open = false;
                                        memory_panel_scroll = None;
                                        context_panel_scroll = None;
                                        policy_panel_scroll = None;
                                        projects_panel_scroll = Some(0);
                                    }
                                    SlashAction::ProjectSelection { argument } => {
                                        // Client-local selection, never a
                                        // server mutation: it rides only
                                        // into the next session.create.
                                        match argument {
                                            None => {
                                                let current =
                                                    pending_project.as_deref().unwrap_or("none");
                                                let discovery = app
                                                    .session_create_input
                                                    .as_ref()
                                                    .and_then(|input| input.projects.as_ref())
                                                    .map(|rows| {
                                                        rows.iter()
                                                            .map(|row| row.id.clone())
                                                            .collect::<Vec<_>>()
                                                            .join(", ")
                                                    });
                                                notice = Some(match discovery {
                                                    Some(ids) if !ids.is_empty() => format!(
                                                        "project selection is {current} (client-local, new sessions only); known ids: {ids}; /project ID selects, /project off clears"
                                                    ),
                                                    _ => format!(
                                                        "project selection is {current} (client-local, new sessions only); /project ID selects, /project off clears"
                                                    ),
                                                });
                                            }
                                            Some(value) if value == "off" => {
                                                pending_project = None;
                                                notice = Some(
                                                    "project selection cleared (client-local, new sessions only)"
                                                        .to_string(),
                                                );
                                            }
                                            Some(value) => {
                                                pending_project = Some(value.clone());
                                                notice = Some(format!(
                                                    "project selection set to {value} (client-local, applies to NEW sessions only)"
                                                ));
                                            }
                                        }
                                    }
                                    SlashAction::AgentSelection { argument } => {
                                        // Same client-local discipline as
                                        // the project selection.
                                        match argument {
                                            None => {
                                                let current =
                                                    pending_agent.as_deref().unwrap_or("none");
                                                let discovery = app
                                                    .session_create_input
                                                    .as_ref()
                                                    .and_then(|input| input.agents.as_ref())
                                                    .map(|rows| {
                                                        rows.iter()
                                                            .map(|row| row.id.clone())
                                                            .collect::<Vec<_>>()
                                                            .join(", ")
                                                    });
                                                notice = Some(match discovery {
                                                    Some(ids) if !ids.is_empty() => format!(
                                                        "agent selection is {current} (client-local, new sessions only); known ids: {ids}; /agent ID selects, /agent off clears"
                                                    ),
                                                    _ => format!(
                                                        "agent selection is {current} (client-local, new sessions only); /agent ID selects, /agent off clears"
                                                    ),
                                                });
                                            }
                                            Some(value) if value == "off" => {
                                                pending_agent = None;
                                                notice = Some(
                                                    "agent selection cleared (client-local, new sessions only)"
                                                        .to_string(),
                                                );
                                            }
                                            Some(value) => {
                                                pending_agent = Some(value.clone());
                                                notice = Some(format!(
                                                    "agent selection set to {value} (client-local, applies to NEW sessions only)"
                                                ));
                                            }
                                        }
                                    }
                                    SlashAction::OpenDocuments => {
                                        browser = None;
                                        approvals_panel = None;
                                        help_scroll = None;
                                        usage_panel_scroll = None;
                                        ledger_panel = None;
                                        runs_panel_scroll = None;
                                        health_panel_scroll = None;
                                        tools_panel_scroll = None;
                                        palette_panel = None;
                                        detail_panel = None;
                                        model_picker = None;
                                        project_panel_open = false;
                                        documents_panel_scroll = Some(0);
                                    }
                                    SlashAction::OpenUndo => {
                                        // /undo in this wave opens the
                                        // documents panel where the undo
                                        // flow lives, no separate flow.
                                        browser = None;
                                        approvals_panel = None;
                                        help_scroll = None;
                                        usage_panel_scroll = None;
                                        ledger_panel = None;
                                        runs_panel_scroll = None;
                                        health_panel_scroll = None;
                                        tools_panel_scroll = None;
                                        palette_panel = None;
                                        detail_panel = None;
                                        model_picker = None;
                                        project_panel_open = false;
                                        documents_panel_scroll = Some(0);
                                        notice = Some(
                                            "select an operation with j/k, then u for its undo preview"
                                                .to_string(),
                                        );
                                    }
                                    SlashAction::StageProject(target) => {
                                        project_review_token = None;
                                        emit(&mut protocol_out, protocol::stage_project_intent(&target))?;
                                    }
                                    SlashAction::ProjectReview(index) => {
                                        project_review_token = None;
                                        emit(
                                            &mut protocol_out,
                                            protocol::project_review_intent(index),
                                        )?;
                                    }
                                    action @ SlashAction::OpenDiff
                                    | action @ SlashAction::DiffNext => {
                                        // The diff review mirrors the TS
                                        // workspace.ts /diff + /diff-next
                                        // exactly: the open-operation list
                                        // derives client-side from the r20
                                        // documents rows (open_operations,
                                        // the same predicate workspace.ts
                                        // openOperations uses), the first
                                        // open operation is index 0, and the
                                        // lazy payload re-queries per
                                        // operation. The viewer closes other
                                        // panels exactly like the documents
                                        // panel does.
                                        let is_next = matches!(action, SlashAction::DiffNext);
                                        if app.session_id.is_empty() {
                                            notice = Some("Select a conversation.".to_string());
                                        } else {
                                            let open: Vec<(String, String, String)> = app
                                                .documents_panel
                                                .as_ref()
                                                .map(|panel| {
                                                    state::open_operations(&panel.operations)
                                                        .iter()
                                                        .map(|operation| {
                                                            (
                                                                operation.id.clone(),
                                                                operation.path.clone(),
                                                                operation.kind.clone(),
                                                            )
                                                        })
                                                        .collect()
                                                })
                                                .unwrap_or_default();
                                            if open.is_empty() && is_next {
                                                // TS verbatim: diff-next with
                                                // nothing outstanding is the
                                                // thrown error text.
                                                notice = Some(
                                                    "No outstanding changes to step through."
                                                        .to_string(),
                                                );
                                            } else if open.is_empty() {
                                                browser = None;
                                                approvals_panel = None;
                                                help_scroll = None;
                                                usage_panel_scroll = None;
                                                ledger_panel = None;
                                                runs_panel_scroll = None;
                                                health_panel_scroll = None;
                                                tools_panel_scroll = None;
                                                palette_panel = None;
                                                detail_panel = None;
                                                model_picker = None;
                                                project_panel_open = false;
                                                documents_panel_scroll = None;
                                                diff_pending = None;
                                                diff_viewer = Some(DiffViewer {
                                                    index: 0,
                                                    id: String::new(),
                                                    path: String::new(),
                                                    kind: String::new(),
                                                    view: None,
                                                    empty: true,
                                                });
                                            } else {
                                                let count = open.len();
                                                let index = if is_next {
                                                    // TS verbatim: diffIndex
                                                    // starts at 0 when no diff was
                                                    // open, then advances modulo
                                                    // the open list. The rust index
                                                    // carries in the viewer.
                                                    let current = diff_viewer
                                                        .as_ref()
                                                        .map(|viewer| viewer.index)
                                                        .unwrap_or(0);
                                                    (current + 1) % count
                                                } else {
                                                    0
                                                };
                                                browser = None;
                                                approvals_panel = None;
                                                help_scroll = None;
                                                usage_panel_scroll = None;
                                                ledger_panel = None;
                                                runs_panel_scroll = None;
                                                health_panel_scroll = None;
                                                tools_panel_scroll = None;
                                                palette_panel = None;
                                                detail_panel = None;
                                                model_picker = None;
                                                project_panel_open = false;
                                                documents_panel_scroll = None;
                                                let (id, path, kind) = open[index].clone();
                                                // A different operation is a
                                                // different document: cursor and
                                                // staged flags never carry over
                                                // (TS resets diffView). The lazy
                                                // payload re-queries per operation.
                                                diff_pending = Some(id.clone());
                                                diff_viewer = Some(DiffViewer {
                                                    index,
                                                    id: id.clone(),
                                                    path,
                                                    kind,
                                                    view: None,
                                                    empty: false,
                                                });
                                                match crate::protocol::documents_diff_intent(&id) {
                                                    Some(line) => {
                                                        if let Err(error) =
                                                            protocol_out.write_all(line.as_bytes())
                                                        {
                                                            return Err(error.into());
                                                        }
                                                        if let Err(error) =
                                                            protocol_out.write_all(b"\n")
                                                        {
                                                            return Err(error.into());
                                                        }
                                                        if let Err(error) = protocol_out.flush() {
                                                            return Err(error.into());
                                                        }
                                                    }
                                                    None => {
                                                        diff_pending = None;
                                                        notice = Some(
                                                            "the diff intent would not validate"
                                                                .to_string(),
                                                        );
                                                    }
                                                }
                                                if is_next {
                                                    // TS parity notice, index 1-based.
                                                    notice = Some(format!(
                                                        "Diff {} of {}.",
                                                        index + 1,
                                                        count
                                                    ));
                                                }
                                            }
                                        }
                                    }
                                    SlashAction::OpenSettings => {
                                        browser = None;
                                        approvals_panel = None;
                                        help_scroll = None;
                                        usage_panel_scroll = None;
                                        ledger_panel = None;
                                        runs_panel_scroll = None;
                                        health_panel_scroll = None;
                                        tools_panel_scroll = None;
                                        documents_panel_scroll = None;
                                        palette_panel = None;
                                        detail_panel = None;
                                        model_picker = None;
                                        project_panel_open = false;
                                        settings_open = true;
                                    }
                                    SlashAction::PatchSettings { key, raw } => {
                                        // TS parity: a direct patch without
                                        // opening the panel. Key validation
                                        // client-side when the rows ride the
                                        // wire, an unknown key is a notice
                                        // rather than a guaranteed rejection.
                                        let rows = slash::settings_row_infos(&app);
                                        let row = rows.iter().find(|row| row.key == key);
                                        match row {
                                            Some(row) => {
                                                let numeric = row.numeric;
                                                match emit_settings_patch(
                                                    &mut protocol_out,
                                                    &mut settings_patches_pending,
                                                    &key,
                                                    numeric,
                                                    &raw,
                                                ) {
                                                    Ok(Some(problem)) => notice = Some(problem),
                                                    Ok(None) => {
                                                        notice = Some(format!(
                                                            "settings patch sent for {key}"
                                                        ))
                                                    }
                                                    Err(error) => return Err(error),
                                                }
                                            }
                                            None if app.settings_panel.is_some() => {
                                                let known: Vec<&str> = rows
                                                    .iter()
                                                    .map(|row| row.key.as_str())
                                                    .collect();
                                                notice = Some(format!(
                                                    "unknown setting {key}, the wire carries: {}",
                                                    known.join(", ")
                                                ));
                                            }
                                            None => {
                                                // No settings surface yet:
                                                // the server is the single
                                                // authority, the value type
                                                // is the parse's best honest
                                                // guess and the registry
                                                // rejects a mismatch with its
                                                // own message.
                                                match emit_settings_patch(
                                                    &mut protocol_out,
                                                    &mut settings_patches_pending,
                                                    &key,
                                                    raw.parse::<f64>().is_ok(),
                                                    &raw,
                                                ) {
                                                    Ok(Some(problem)) => notice = Some(problem),
                                                    Ok(None) => {
                                                        notice = Some(format!(
                                                            "settings patch sent for {key}"
                                                        ))
                                                    }
                                                    Err(error) => return Err(error),
                                                }
                                            }
                                        }
                                    }
                                    SlashAction::ApplyPreset { level } => match level {
                                        Some(level) => {
                                            match emit_preset_patch(
                                                &mut protocol_out,
                                                &mut settings_patches_pending,
                                                &level,
                                            ) {
                                                Ok(Some(problem)) => notice = Some(problem),
                                                Ok(None) => {
                                                    notice = Some(format!(
                                                        "preset {level} sent: all numeric limits"
                                                    ))
                                                }
                                                Err(error) => return Err(error),
                                            }
                                        }
                                        None => {
                                            let current = slash::current_preset_name(&app);
                                            let glyph =
                                                crate::icons::preset_icon(&current, &symbols);
                                            let section =
                                                crate::icons::section_icon("presets", &symbols);
                                            notice = Some(format!(
                                                    "{section} preset {glyph} {current}: levels {}; /preset LEVEL applies all numeric limits",
                                                    slash::HARNESS_PRESET_LEVELS.join(", ")
                                                ));
                                        }
                                    },
                                    SlashAction::RenameSession { title } => {
                                        // The active session is the only
                                        // honest target, TS parity. The
                                        // title is free text verbatim.
                                        if app.session_id.is_empty() || !app.has_active_session() {
                                            notice =
                                                Some("no active session to rename".to_string());
                                        } else {
                                            let mut patch = serde_json::Map::new();
                                            patch.insert(
                                                "title".to_string(),
                                                serde_json::Value::String(title.clone()),
                                            );
                                            let key_out = next_idempotency_key();
                                            match session_patch_intent(
                                                &app.session_id.clone(),
                                                &patch,
                                                &key_out,
                                            ) {
                                                Some(line) => {
                                                    protocol_out.write_all(line.as_bytes())?;
                                                    protocol_out.write_all(b"\n")?;
                                                    protocol_out.flush()?;
                                                    session_patches_pending
                                                        .insert(key_out, SessionPatchKind::Rename);
                                                    notice =
                                                        Some(format!("renaming to \"{title}\"…"));
                                                }
                                                None => {
                                                    notice = Some(
                                                        "the rename intent would not validate, nothing sent"
                                                            .to_string(),
                                                    );
                                                }
                                            }
                                        }
                                    }
                                    SlashAction::ArchiveSession => {
                                        // TS parity: no confirmation, the
                                        // archive applies directly and the
                                        // flow ends in the session browser
                                        // (opened at acceptance).
                                        if app.session_id.is_empty() || !app.has_active_session() {
                                            notice =
                                                Some("no active session to archive".to_string());
                                        } else {
                                            let mut patch = serde_json::Map::new();
                                            patch.insert(
                                                "archived".to_string(),
                                                serde_json::Value::Bool(true),
                                            );
                                            let key_out = next_idempotency_key();
                                            match session_patch_intent(
                                                &app.session_id.clone(),
                                                &patch,
                                                &key_out,
                                            ) {
                                                Some(line) => {
                                                    protocol_out.write_all(line.as_bytes())?;
                                                    protocol_out.write_all(b"\n")?;
                                                    protocol_out.flush()?;
                                                    session_patches_pending
                                                        .insert(key_out, SessionPatchKind::Archive);
                                                }
                                                None => {
                                                    notice = Some(
                                                        "the archive intent would not validate, nothing sent"
                                                            .to_string(),
                                                    );
                                                }
                                            }
                                        }
                                    }
                                    SlashAction::RevokeAgent { agent_id } => {
                                        // The confirmation facts derive
                                        // from the wire session rows exactly
                                        // like the TS handler derives them
                                        // from allViews: the sessions using
                                        // the agent, the latest one in wire
                                        // order (TS sessions.at(-1) over the
                                        // same ordering) and the distinct
                                        // workspace count. Facts absent on
                                        // the wire (runId) ride Option,
                                        // never a fabricated "none".
                                        let mut using: Vec<&crate::protocol::WireSession> = app
                                            .sessions
                                            .iter()
                                            .filter(|session| {
                                                session.agent.as_deref() == Some(agent_id.as_str())
                                            })
                                            .collect();
                                        // interpret() already refused the
                                        // no-session case, so `using` is
                                        // never empty here unless the wire
                                        // changed between command and
                                        // dispatch; in that race the honest
                                        // outcome is the TS refusal, never
                                        // a fabricated overlay.
                                        if let Some(latest) = using.pop() {
                                            let workspace_count = {
                                                let mut distinct: Vec<&str> = using
                                                    .iter()
                                                    .map(|session| session.workspace.as_str())
                                                    .collect();
                                                distinct.push(latest.workspace.as_str());
                                                distinct.sort();
                                                distinct.dedup();
                                                distinct.len()
                                            };
                                            revoke_overlay = Some(RevokeConfirmation::new(
                                                agent_id,
                                                latest.workspace.clone(),
                                                latest.run_id.clone(),
                                                using.len() + 1,
                                                workspace_count,
                                            ));
                                        } else {
                                            notice = Some(
                                                "No local Workbench session uses that agent identity."
                                                    .to_string(),
                                            );
                                        }
                                    }
                                    SlashAction::ShareSession => {
                                        // TS verbatim refusal when no
                                        // session is active. Otherwise the
                                        // complete transcript pages in
                                        // first: the digest must cover
                                        // everything the server would
                                        // export, and the client's retained
                                        // window may be smaller than the
                                        // server's trimmed view. A scrollback
                                        // page already in flight must answer
                                        // first: page responses carry no
                                        // request identity, so overlapping
                                        // chains could interleave.
                                        if app.session_id.is_empty() || !app.has_active_session() {
                                            notice = Some("Select a conversation.".to_string());
                                        } else if share_state.is_some() {
                                            notice =
                                                Some("a share preview is already open".to_string());
                                        } else if app.paging_in_flight.is_some() {
                                            notice = Some(
                                                "transcript paging is in flight, try again in a moment"
                                                    .to_string(),
                                            );
                                        } else {
                                            let line = transcript_page_intent(
                                                &app.session_id,
                                                None,
                                                Some(500),
                                            );
                                            match line {
                                                Some(_) => {
                                                    emit(&mut protocol_out, line)?;
                                                    share_state = Some(ShareState {
                                                        session_id: app.session_id.clone(),
                                                        phase: SharePhase::Paging {
                                                            events: Vec::new(),
                                                            next_before: None,
                                                            deadline_ms: now_millis() + 45_000,
                                                            retained_window: app.has_more,
                                                        },
                                                    });
                                                    notice = Some(
                                                        "reading the full transcript before sharing"
                                                            .to_string(),
                                                    );
                                                }
                                                None => {
                                                    notice = Some(
                                                        "the transcript page intent would not validate, nothing sent"
                                                            .to_string(),
                                                    );
                                                }
                                            }
                                        }
                                    }
                                    SlashAction::CompactSession => {
                                        // The tail seq the operator last
                                        // saw is the honest drift anchor:
                                        // events that arrive after this
                                        // point are ones they never read.
                                        if app.session_id.is_empty() || !app.has_active_session() {
                                            notice =
                                                Some("no active session to compact".to_string());
                                        } else if diff_viewer.is_some() {
                                            notice = Some(
                                                "Close Diff before reviewing compaction."
                                                    .to_string(),
                                            );
                                        } else if pet_card_open {
                                            notice = Some(
                                                "Close the NIB card before reviewing compaction."
                                                    .to_string(),
                                            );
                                        } else if compact_overlay.is_some() {
                                            notice = Some(
                                                "a compact confirmation is already open"
                                                    .to_string(),
                                            );
                                        } else {
                                            compact_review_painted = false;
                                            compact_yielding = false;
                                            compact_overlay = Some(CompactState {
                                                session_id: app.session_id.clone(),
                                                confirmed_tail_seq: app.latest_wire_seq,
                                                label: app
                                                    .session_label(&app.session_id)
                                                    .to_string(),
                                                in_flight: false,
                                            });
                                        }
                                    }
                                    SlashAction::FilterRows { text } => {
                                        // TS semantics exactly: set or clear,
                                        // selection resets to the top, the
                                        // detail overlay closes.
                                        match text {
                                            Some(value) => {
                                                app.filter = value.clone();
                                                notice = Some(format!("filtering by {value}"));
                                            }
                                            None => {
                                                app.filter.clear();
                                                notice = Some("filter cleared".to_string());
                                            }
                                        }
                                        documents_selected = None;
                                        detail_panel = None;
                                    }
                                    SlashAction::Verify => {
                                        // Verification is continuous server-
                                        // side (r22 wire truth): the honest
                                        // rust surface re-opens the ledger
                                        // panel and reports the counts the
                                        // wire already carries - never a
                                        // fabricated fresh verification.
                                        ledger_panel = Some(ledger::Ledger::default());
                                        documents_panel_scroll = None;
                                        usage_panel_scroll = None;
                                        let counts: Vec<String> = app
                                            .ledger_chains
                                            .as_ref()
                                            .map(|chains| {
                                                chains
                                                    .iter()
                                                    .map(|chain| {
                                                        format!(
                                                            "{}: {}/{} verified{}",
                                                            chain.workspace,
                                                            chain.verified,
                                                            chain.entries,
                                                            if chain.corrupt > 0 {
                                                                format!(
                                                                    " · {} CORRUPT",
                                                                    chain.corrupt
                                                                )
                                                            } else {
                                                                String::new()
                                                            }
                                                        )
                                                    })
                                                    .collect()
                                            })
                                            .unwrap_or_default();
                                        if counts.is_empty() {
                                            notice = Some(
                                                "no ledger chains on the wire yet - verification is continuous server-side"
                                                    .to_string(),
                                            );
                                        } else {
                                            notice = Some(format!(
                                                "Verified chains ride the wire - {} · third parties recheck exports with packages/verifier/verify-ledger.mjs",
                                                counts.join(" · ")
                                            ));
                                        }
                                    }
                                    SlashAction::EditDocument => {
                                        // TS editTarget parity: the edit
                                        // reads the surviving documents-panel
                                        // selection's path. No selection is
                                        // the honest notice, never a guess.
                                        if app.session_id.is_empty() || !app.has_active_session() {
                                            notice = Some("no active session".to_string());
                                        } else if editing.is_some() || edit_confirmation.is_some() || review.checking.is_some() {
                                            notice = Some("an edit is already open".to_string());
                                        } else {
                                            let count = app
                                                .documents_panel
                                                .as_ref()
                                                .map(|panel| panel.operations.len())
                                                .unwrap_or(0);
                                            let path = documents_selected.and_then(|selected| {
                                                app.documents_panel
                                                    .as_ref()
                                                    .and_then(|panel| {
                                                        panel.operations.get(
                                                            selected.min(count.saturating_sub(1)),
                                                        )
                                                    })
                                                    .map(|operation| operation.path.clone())
                                            });
                                            match path {
                                                None => {
                                                    notice = Some(
                                                        "select a document in the documents panel first"
                                                            .to_string(),
                                                    );
                                                }
                                                Some(path) => {
                                                    match crate::protocol::document_read_intent(
                                                        &app.session_id.clone(),
                                                        &path,
                                                    ) {
                                                        Some(line) => {
                                                            if let Err(error) = protocol_out
                                                                .write_all(line.as_bytes())
                                                            {
                                                                return Err(error.into());
                                                            }
                                                            if let Err(error) =
                                                                protocol_out.write_all(b"\n")
                                                            {
                                                                return Err(error.into());
                                                            }
                                                            if let Err(error) = protocol_out.flush()
                                                            {
                                                                return Err(error.into());
                                                            }
                                                            document_read_pending =
                                                                Some(path.clone());
                                                            notice = Some(format!(
                                                                "reading {path} - the editor opens when content arrives"
                                                            ));
                                                        }
                                                        None => {
                                                            notice = Some(
                                                                "the read intent would not validate".to_string(),
                                                            );
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    SlashAction::ExportDocument => {
                                        // TS editTarget parity: the export
                                        // reads the surviving documents-panel
                                        // selection. No selection ever made
                                        // is the honest refusal, mirroring
                                        // TS's "Select a document first."
                                        if app.session_id.is_empty() || !app.has_active_session() {
                                            notice =
                                                Some("no active session to export".to_string());
                                        } else {
                                            let count = app
                                                .documents_panel
                                                .as_ref()
                                                .map(|panel| panel.operations.len())
                                                .unwrap_or(0);
                                            let path = documents_selected.and_then(|selected| {
                                                app.documents_panel
                                                    .as_ref()
                                                    .and_then(|panel| {
                                                        panel.operations.get(
                                                            selected.min(count.saturating_sub(1)),
                                                        )
                                                    })
                                                    .map(|operation| operation.path.clone())
                                            });
                                            match path {
                                                None => {
                                                    notice = Some(
                                                        "select a document in the documents panel first"
                                                            .to_string(),
                                                    );
                                                }
                                                Some(path) => {
                                                    match emit_export(
                                                        &mut protocol_out,
                                                        &mut export_pending,
                                                        "document",
                                                        &app.session_id.clone(),
                                                        Some(&path),
                                                        None,
                                                    ) {
                                                        Ok(Some(problem)) => notice = Some(problem),
                                                        Ok(None) => {
                                                            notice = Some(format!(
                                                                "exporting document {path}, server writes host-side"
                                                            ))
                                                        }
                                                        Err(error) => return Err(error),
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    SlashAction::RewindOperations { operation_ids } => {
                                        if app.session_id.is_empty() || !app.has_active_session() {
                                            notice =
                                                Some("no active session to rewind".to_string());
                                        } else if app.status == "running" || app.status == "queued"
                                        {
                                            // The workbench refuses recovery
                                            // while a run is live, the honest
                                            // client mirrors it before sending.
                                            notice = Some(
                                                "wait for the agent to stop before recovery"
                                                    .to_string(),
                                            );
                                        } else {
                                            let job_id = format!("job-{}", next_idempotency_key());
                                            let key_out = next_idempotency_key();
                                            match crate::protocol::recovery_plan_intent(
                                                &app.session_id.clone(),
                                                &job_id,
                                                &operation_ids,
                                                &key_out,
                                            ) {
                                                Some(line) => {
                                                    if let Err(error) =
                                                        protocol_out.write_all(line.as_bytes())
                                                    {
                                                        return Err(error.into());
                                                    }
                                                    if let Err(error) =
                                                        protocol_out.write_all(b"\n")
                                                    {
                                                        return Err(error.into());
                                                    }
                                                    if let Err(error) = protocol_out.flush() {
                                                        return Err(error.into());
                                                    }
                                                    recovery_pending
                                                        .insert(key_out, job_id.clone());
                                                    recovery_overlay = Some(RecoveryState {
                                                        session_id: app.session_id.clone(),
                                                        job_id,
                                                        plan_digest: None,
                                                        plan: None,
                                                        outcome: None,
                                                        status: None,
                                                        in_flight: false,
                                                        read_only: false,
                                                    });
                                                }
                                                None => {
                                                    notice = Some(
                                                        "the recovery plan intent would not validate, nothing sent"
                                                            .to_string(),
                                                    );
                                                }
                                            }
                                        }
                                    }
                                    SlashAction::RecoveryStatus { job_id } => {
                                        let resolved =
                                            job_id.clone().or_else(|| recovery_notice_job.clone());
                                        match resolved {
                                            None => {
                                                notice = Some(
                                                    "select a conversation and use /recovery job-ID".to_string(),
                                                );
                                            }
                                            Some(job) => {
                                                if app.session_id.is_empty()
                                                    || !app.has_active_session()
                                                {
                                                    notice = Some("no active session".to_string());
                                                } else {
                                                    match crate::protocol::recovery_status_intent(
                                                        &app.session_id.clone(),
                                                        &job,
                                                    ) {
                                                        Some(line) => {
                                                            if let Err(error) = protocol_out
                                                                .write_all(line.as_bytes())
                                                            {
                                                                return Err(error.into());
                                                            }
                                                            if let Err(error) =
                                                                protocol_out.write_all(b"\n")
                                                            {
                                                                return Err(error.into());
                                                            }
                                                            if let Err(error) = protocol_out.flush()
                                                            {
                                                                return Err(error.into());
                                                            }
                                                            recovery_overlay =
                                                                Some(RecoveryState {
                                                                    session_id: app
                                                                        .session_id
                                                                        .clone(),
                                                                    job_id: job,
                                                                    plan_digest: None,
                                                                    plan: None,
                                                                    outcome: None,
                                                                    status: None,
                                                                    in_flight: false,
                                                                    read_only: true,
                                                                });
                                                        }
                                                        None => {
                                                            notice = Some(
                                                                "the recovery status intent would not validate".to_string(),
                                                            );
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    SlashAction::ShowQueue => {
                                        // TS /queue parity: the detail
                                        // surface. The rust mirror is the
                                        // notice surface, the queued text
                                        // itself, never a summary of it.
                                        match queued_prompt.as_ref() {
                                            Some(queued) => {
                                                detail_panel = Some((
                                            "QUEUED MESSAGE".to_string(),
                                            vec![
                                                format!("Pending: {queued}"),
                                                String::new(),
                                                "The queued prompt sends when the active run stops.".to_string(),
                                                "Use /cancel to discard it.".to_string(),
                                            ],
                                            0,
                                        ));
                                                browser = None;
                                                approvals_panel = None;
                                                help_scroll = None;
                                                usage_panel_scroll = None;
                                                palette_panel = None;
                                            }
                                            None => {
                                                detail_panel = Some((
                                            "QUEUED MESSAGE".to_string(),
                                            vec![
                                                "No queued prompt.".to_string(),
                                                String::new(),
                                                "Submit while a run is active and the prompt queues.".to_string(),
                                            ],
                                            0,
                                        ));
                                                browser = None;
                                                approvals_panel = None;
                                                help_scroll = None;
                                                usage_panel_scroll = None;
                                                palette_panel = None;
                                            }
                                        }
                                    }
                                    SlashAction::CancelQueue => {
                                        // TS /cancel parity exactly: the
                                        // wording rides verbatim.
                                        if queued_prompt.take().is_some() {
                                            notice = Some("Queued prompt cancelled.".to_string());
                                        } else {
                                            notice = Some("no queued prompt to cancel".to_string());
                                        }
                                    }
                                    SlashAction::ResumeSession { target } => {
                                        match target {
                                            None => {
                                                // TS parity: bare /resume
                                                // opens the browser with the
                                                // guidance notice.
                                                browser = Some(slash::SessionBrowser::new(&app));
                                                notice = Some(
                                                    "Enter opens a conversation. Use /resume NUMBER or /resume ID to open it directly."
                                                        .to_string(),
                                                );
                                            }
                                            Some(target) => {
                                                // TS rows: the sessions list
                                                // reversed; numeric index or
                                                // exact id, never substring.
                                                let rows: Vec<&crate::protocol::WireSession> =
                                                    app.sessions.iter().rev().collect();
                                                let selected = rows
                                                    .iter()
                                                    .find(|session| session.id == target)
                                                    .copied()
                                                    .or_else(|| {
                                                        target
                                                            .parse::<usize>()
                                                            .ok()
                                                            .and_then(|n| n.checked_sub(1))
                                                            .and_then(|index| {
                                                                rows.get(index).copied()
                                                            })
                                                    });
                                                match selected {
                                                    None => {
                                                        notice = Some(
                                                            "/resume conversation-number-or-ID"
                                                                .to_string(),
                                                        );
                                                    }
                                                    Some(session) => {
                                                        emit(
                                                            &mut protocol_out,
                                                            session_select_intent(&session.id),
                                                        )?;
                                                        notice = Some(format!(
                                                            "resumed {}",
                                                            app.session_label(&session.id)
                                                        ));
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    SlashAction::OpenSession { target } => {
                                        let rows: Vec<&crate::protocol::WireSession> =
                                            app.sessions.iter().rev().collect();
                                        let selected = rows
                                            .iter()
                                            .find(|session| session.id == target)
                                            .copied()
                                            .or_else(|| {
                                                target
                                                    .parse::<usize>()
                                                    .ok()
                                                    .and_then(|n| n.checked_sub(1))
                                                    .and_then(|index| rows.get(index).copied())
                                            });
                                        match selected {
                                            None => {
                                                notice = Some(
                                                    "/open conversation-number-or-ID".to_string(),
                                                );
                                            }
                                            Some(session) => {
                                                emit(
                                                    &mut protocol_out,
                                                    session_select_intent(&session.id),
                                                )?;
                                            }
                                        }
                                    }
                                    SlashAction::BranchSession { seq } => {
                                        if app.session_id.is_empty() || !app.has_active_session() {
                                            notice =
                                                Some("select a conversation to branch".to_string());
                                        } else if matches!(
                                            app.status.as_str(),
                                            "running" | "queued"
                                        ) {
                                            // TS throws "Wait for cancellation
                                            // to finish" while running, the
                                            // workbench refuses with its own
                                            // wording too; mirroring the honest
                                            // client gate first.
                                            notice = Some(
                                                "Wait for the active run to settle before branching."
                                                    .to_string(),
                                            );
                                        } else if branch_pending.is_some() {
                                            notice =
                                                Some("a branch is already in flight".to_string());
                                        } else {
                                            // TS parity: one key per branch
                                            // INTENT, minted here; retries
                                            // reuse it through the operator's
                                            // own repeated command, and the
                                            // workbench dedupes by key+payload.
                                            let key = next_idempotency_key();
                                            match crate::protocol::session_branch_intent(
                                                &app.session_id.clone(),
                                                seq,
                                                &key,
                                            ) {
                                                Some(line) => {
                                                    if let Err(error) =
                                                        protocol_out.write_all(line.as_bytes())
                                                    {
                                                        return Err(error.into());
                                                    }
                                                    if let Err(error) =
                                                        protocol_out.write_all(b"\n")
                                                    {
                                                        return Err(error.into());
                                                    }
                                                    if let Err(error) = protocol_out.flush() {
                                                        return Err(error.into());
                                                    }
                                                    branch_pending = Some((key, false));
                                                }
                                                None => {
                                                    notice = Some(
                                                        "the branch intent would not validate, nothing sent"
                                                            .to_string(),
                                                    );
                                                }
                                            }
                                        }
                                    }
                                    SlashAction::RetrySession { seq } => {
                                        if let Err(error) = dispatch_session_branch(
                                            &app,
                                            seq,
                                            &mut notice,
                                            &mut branch_pending,
                                            &mut protocol_out,
                                        ) {
                                            return Err(error.into());
                                        }
                                    }
                                    SlashAction::ExportSession { kind } => {
                                        if app.session_id.is_empty() || !app.has_active_session() {
                                            notice =
                                                Some("no active session to export".to_string());
                                        } else {
                                            match emit_export(
                                                &mut protocol_out,
                                                &mut export_pending,
                                                &kind,
                                                &app.session_id.clone(),
                                                None,
                                                None,
                                            ) {
                                                Ok(Some(problem)) => notice = Some(problem),
                                                Ok(None) => {
                                                    notice = Some(format!(
                                                        "exporting {kind}, server writes host-side"
                                                    ))
                                                }
                                                Err(error) => return Err(error),
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        // Alt+Up or Shift+Up restores the queued prompt into
                        // the composer, the TS binding exactly: prepended
                        // before the current draft, blank-line joined, queue
                        // cleared. It must outrank the history arm below
                        // (which ignores modifiers) or Alt+Up on an empty
                        // composer would never reach here. Nothing queued is
                        // the TS no-op: the key is consumed, nothing changes.
                        KeyCode::Up
                            if key
                                .modifiers
                                .intersects(KeyModifiers::ALT | KeyModifiers::SHIFT)
                                && !key.modifiers.contains(KeyModifiers::CONTROL) =>
                        {
                            if let Some(queued) = queued_prompt.take() {
                                let merged =
                                    crate::state::queue_restore_merge(&queued, &buffer.text);
                                buffer.set(&merged);
                                notice =
                                    Some("Queued prompt restored to the composer.".to_string());
                                suggestions_dismissed = false;
                                suggestion_selection = 0;
                            }
                        }
                        KeyCode::Up if key.modifiers.contains(KeyModifiers::CONTROL) => {
                            buffer.paragraph_up()
                        }
                        KeyCode::Down if key.modifiers.contains(KeyModifiers::CONTROL) => {
                            buffer.paragraph_down()
                        }
                        KeyCode::Up
                            if (buffer.text.is_empty() || nav_active)
                                && !key.modifiers.intersects(
                                    KeyModifiers::ALT | KeyModifiers::SHIFT | KeyModifiers::CONTROL,
                                ) =>
                        {
                            if !history.is_empty() {
                                history_up(buffer, &history);
                                suggestions_dismissed = false;
                                suggestion_selection = 0;
                            }
                        }
                        KeyCode::Down
                            if nav_active
                                && !key.modifiers.intersects(
                                    KeyModifiers::ALT | KeyModifiers::SHIFT | KeyModifiers::CONTROL,
                                ) =>
                        {
                            if buffer.history_index.is_some() {
                                history_down(buffer, &history);
                                suggestions_dismissed = false;
                                suggestion_selection = 0;
                            }
                        }
                        KeyCode::Up => buffer.line_up(),
                        KeyCode::Down => buffer.line_down(),
                        KeyCode::Backspace
                            if key.modifiers.contains(KeyModifiers::CONTROL)
                                || key.modifiers.contains(KeyModifiers::ALT) =>
                        {
                            if buffer.kill_word_backward() {
                                suggestions_dismissed = false;
                                suggestion_selection = 0;
                            }
                        }
                        KeyCode::Delete if key.modifiers.contains(KeyModifiers::ALT) => {
                            if buffer.kill_word_forward() {
                                suggestions_dismissed = false;
                                suggestion_selection = 0;
                            }
                        }
                        KeyCode::Char('w') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                            if buffer.kill_word_backward() {
                                suggestions_dismissed = false;
                                suggestion_selection = 0;
                            }
                        }
                        KeyCode::Char('d') if key.modifiers.contains(KeyModifiers::ALT) => {
                            if buffer.kill_word_forward() {
                                suggestions_dismissed = false;
                                suggestion_selection = 0;
                            }
                        }
                        KeyCode::Backspace => {
                            let edited = buffer.cursor > 0;
                            buffer.backspace();
                            if edited {
                                suggestions_dismissed = false;
                                suggestion_selection = 0;
                            }
                        }
                        KeyCode::Delete => {
                            let edited = buffer.cursor < buffer.text.len();
                            buffer.delete();
                            if edited {
                                suggestions_dismissed = false;
                                suggestion_selection = 0;
                            }
                        }
                        KeyCode::Char('d') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                            let edited = buffer.cursor < buffer.text.len();
                            buffer.delete();
                            if edited {
                                suggestions_dismissed = false;
                                suggestion_selection = 0;
                            }
                        }
                        KeyCode::Left
                            if key.modifiers.contains(KeyModifiers::ALT)
                                || key.modifiers.contains(KeyModifiers::CONTROL) =>
                        {
                            buffer.word_left()
                        }
                        KeyCode::Right
                            if key.modifiers.contains(KeyModifiers::ALT)
                                || key.modifiers.contains(KeyModifiers::CONTROL) =>
                        {
                            buffer.word_right()
                        }
                        KeyCode::Char('b') if key.modifiers.contains(KeyModifiers::ALT) => {
                            buffer.word_left()
                        }
                        KeyCode::Char('f') if key.modifiers.contains(KeyModifiers::ALT) => {
                            buffer.word_right()
                        }
                        KeyCode::Left => buffer.left(),
                        KeyCode::Right => buffer.right(),
                        KeyCode::Home => buffer.home(),
                        KeyCode::End => buffer.end(),
                        KeyCode::Char('a') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                            buffer.home()
                        }
                        KeyCode::Char('e') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                            buffer.end()
                        }
                        KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                            if buffer.kill_to_start() {
                                suggestions_dismissed = false;
                                suggestion_selection = 0;
                            }
                        }
                        KeyCode::Char('k') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                            if buffer.kill_to_end() {
                                suggestions_dismissed = false;
                                suggestion_selection = 0;
                            }
                        }
                        KeyCode::Char('t') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                            if buffer.transpose() {
                                suggestions_dismissed = false;
                                suggestion_selection = 0;
                            }
                        }
                        KeyCode::Char('s')
                            if key.modifiers.contains(KeyModifiers::CONTROL)
                                && !key.modifiers.contains(KeyModifiers::SHIFT)
                                && editing.is_none() =>
                        {
                            // The single-slot stash, exactly the TypeScript
                            // workspace-runner Ctrl+S: a non-empty draft is
                            // stashed away, an empty draft restores the slot,
                            // and the draft sync persists either side because
                            // the buffer text is the store's source of truth.
                            if !buffer.text.is_empty() {
                                stash = Some((buffer.text.clone(), buffer.cursor));
                                buffer.text.clear();
                                buffer.cursor = 0;
                                suggestions_dismissed = false;
                                suggestion_selection = 0;
                                notice = Some("Stashed. Ctrl+S restores the prompt.".to_string());
                            } else if let Some((text, cursor)) = stash.take() {
                                buffer.insert_str(&text);
                                buffer.cursor = cursor.min(buffer.text.len());
                                suggestions_dismissed = false;
                                suggestion_selection = 0;
                                notice = Some("Restored the stashed prompt.".to_string());
                            } else {
                                // TS verbatim.
                                notice =
                                    Some("Nothing stashed. Type first, then Ctrl+S.".to_string());
                            }
                        }
                        KeyCode::Char('r')
                            if key.modifiers.contains(KeyModifiers::CONTROL)
                                && !key.modifiers.contains(KeyModifiers::SHIFT)
                                && editing.is_none()
                                && buffer.text.is_empty() =>
                        {
                            // The empty-input half of the TypeScript
                            // search-history shortcut: prefill the find
                            // command exactly like workspace-runner. The
                            // non-empty half rotates matching prompt-history
                            // entries, and the rust client keeps no prompt
                            // history store yet - documented divergence, the
                            // key is intentionally inert with text present.
                            buffer.insert_str("/find ");
                            suggestions_dismissed = false;
                            suggestion_selection = 0;
                            notice = Some("Type search text and press Enter.".to_string());
                        }
                        KeyCode::Char('l') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                            // The workspace-level repaint, exactly the
                            // TypeScript Ctrl+L: the first press redraws, the
                            // second inside 2 s arms a fresh start like the
                            // /clear command.
                            let now = std::time::Instant::now();
                            if last_ctrl_l.is_some_and(|at| {
                                now.duration_since(at) <= Duration::from_millis(2000)
                            }) {
                                last_ctrl_l = None;
                                match slash::interpret("/clear", &app, fresh_start_armed) {
                                    SlashAction::ArmFreshStart(text) => {
                                        fresh_start_armed = true;
                                        notice = Some(text);
                                    }
                                    SlashAction::Notice(text) => {
                                        notice = Some(text);
                                    }
                                    _ => {}
                                }
                            } else {
                                last_ctrl_l = Some(now);
                            }
                        }
                        KeyCode::Char(ch)
                            if key.modifiers.contains(KeyModifiers::CONTROL)
                                && key.modifiers.contains(KeyModifiers::SHIFT)
                                && matches!(ch, 'z' | 'Z') =>
                        {
                            if buffer.redo_edit() {
                                suggestions_dismissed = false;
                                suggestion_selection = 0;
                            }
                        }
                        KeyCode::Char(ch)
                            if key.modifiers.contains(KeyModifiers::CONTROL)
                                && matches!(ch, '_' | '-' | '7') =>
                        {
                            // Enhanced terminals can report Ctrl+_ or Ctrl+-
                            // directly; in legacy bytes Ctrl+_ arrives as
                            // Ctrl+7 (0x1f) through crossterm.
                            if buffer.undo_edit() {
                                suggestions_dismissed = false;
                                suggestion_selection = 0;
                            }
                        }
                        KeyCode::Char(']') | KeyCode::Char('5')
                            if key.modifiers.contains(KeyModifiers::CONTROL) =>
                        {
                            let direction = if key.modifiers.contains(KeyModifiers::ALT) {
                                render::CharacterJumpDirection::Backward
                            } else {
                                render::CharacterJumpDirection::Forward
                            };
                            buffer.begin_character_jump(direction);
                        }
                        KeyCode::Char('y') if key.modifiers.contains(KeyModifiers::ALT) => {
                            if buffer.yank_pop() {
                                suggestions_dismissed = false;
                                suggestion_selection = 0;
                            }
                        }
                        KeyCode::Char('y') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                            if buffer.yank() {
                                suggestions_dismissed = false;
                                suggestion_selection = 0;
                            }
                        }
                        // Ctrl+S saves the edited document: unchanged
                        // content is the honest no-op notice (TS parity),
                        // otherwise the unified-diff confirmation opens.
                        KeyCode::Char('s')
                            if key.modifiers.contains(KeyModifiers::CONTROL)
                                && editing.is_some() =>
                        {
                            let (path, original, revision) =
                                editing.as_ref().expect("checked").clone();
                            let edited = buffer.text.clone();
                            if edited == original {
                                notice = Some("Document unchanged.".to_string());
                            } else {
                                composer = None;
                                edit_confirmation = Some((path, original, edited, revision));
                            }
                        }
                        // Alt+Shift+C copies the composer buffer, the TS
                        // copy-prompt binding. Ctrl+Y stays readline yank.
                        // The clipboard ladder runs on a detached thread: the
                        // spawn must never freeze the UI loop, and the outcome
                        // arrives through copy_rx above.
                        KeyCode::Char('C') | KeyCode::Char('c')
                            if key.modifiers.contains(KeyModifiers::ALT)
                                && key.modifiers.contains(KeyModifiers::SHIFT)
                                && !key.modifiers.contains(KeyModifiers::CONTROL) =>
                        {
                            if buffer.text.is_empty() {
                                notice = Some(clipboard::NOTICE_EMPTY.to_string());
                            } else {
                                let text = buffer.text.clone();
                                let sender = copy_tx.clone();
                                std::thread::spawn(move || {
                                    let outcome = clipboard::copy_detached(text);
                                    // A dead receiver means the UI is gone;
                                    // the copy itself already happened.
                                    let _ = sender.send((outcome, CopyKind::Prompt));
                                });
                                // No intermediate notice: TS shows none either.
                                // The outcome notice arrives within the 2s
                                // ladder budget in the worst case, typically
                                // in milliseconds.
                            }
                        }
                        // Ctrl+Q queues the draft while a run is active ,
                        // the TS binding exactly, one queued prompt maximum.
                        // TS gates the binding on workbench.running(): with no
                        // run active the key is a no-op there, so here the idle
                        // case is the same honest notice rather than a queue
                        // that flushes the next frame and reads as a hidden
                        // submit.
                        KeyCode::Char('q') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                            let draft = buffer.text.trim().to_string();
                            let run_active = app.has_active_session()
                                && matches!(app.status.as_str(), "running" | "queued");
                            if draft.is_empty() {
                                notice = Some("Type a prompt before queueing it.".to_string());
                            } else if !run_active {
                                notice = Some(
                                    "No run is active - press Enter to send the prompt."
                                        .to_string(),
                                );
                            } else if queued_prompt.is_some() {
                                notice = Some(
                                    "A prompt is already queued. Restore or cancel it before queueing another."
                                        .to_string(),
                                );
                            } else {
                                let capped: String = take_utf16_units(&draft, 32000);
                                queued_prompt = Some(capped);
                                composer = None;
                                suggestions_dismissed = false;
                                suggestion_selection = 0;
                                notice = Some(
                                    "Run is active. The prompt is queued and sends when it stops."
                                        .to_string(),
                                );
                            }
                        }
                        KeyCode::Char(ch)
                            if matches!(
                                key.modifiers,
                                KeyModifiers::NONE | KeyModifiers::SHIFT
                            ) =>
                        {
                            let before = buffer.text.len();
                            buffer.insert_char(ch);
                            if buffer.text.len() != before {
                                suggestions_dismissed = false;
                                suggestion_selection = 0;
                            }
                        }
                        _ => {}
                    }
                    redraw = true;
                    continue;
                }
                match key.code {
                    KeyCode::F(5) => {
                        // The TypeScript retry shortcut exactly: the guards
                        // speak first, then the same dispatch /retry rides.
                        if let Err(error) = retry_shortcut(
                            &app,
                            &mut notice,
                            &mut branch_pending,
                            &mut protocol_out,
                        ) {
                            return Err(error.into());
                        }
                        redraw = true;
                    }
                    KeyCode::Char('r')
                        if key.modifiers.contains(KeyModifiers::ALT)
                            && !key.modifiers.contains(KeyModifiers::CONTROL) =>
                    {
                        // Alt+R is the TypeScript meta-spelling of retry.
                        if let Err(error) = retry_shortcut(
                            &app,
                            &mut notice,
                            &mut branch_pending,
                            &mut protocol_out,
                        ) {
                            return Err(error.into());
                        }
                        redraw = true;
                    }
                    KeyCode::Char('t') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                        // The TypeScript show-todos shortcut exactly, the
                        // same effect as typing /todos; inside the composer
                        // Ctrl+T stays readline transpose, so this arm only
                        // exists on the closed-composer surface.
                        todos_panel_scroll = Some(0);
                        browser = None;
                        approvals_panel = None;
                        help_scroll = None;
                        usage_panel_scroll = None;
                        palette_panel = None;
                        detail_panel = None;
                        redraw = true;
                    }
                    KeyCode::Char('l') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                        // The TypeScript Ctrl+L ladder exactly: one press
                        // repaints, the second inside 2 s arms a fresh
                        // start like typing /clear.
                        let now = std::time::Instant::now();
                        if last_ctrl_l
                            .is_some_and(|at| now.duration_since(at) <= Duration::from_millis(2000))
                        {
                            last_ctrl_l = None;
                            match slash::interpret("/clear", &app, fresh_start_armed) {
                                SlashAction::ArmFreshStart(text) => {
                                    fresh_start_armed = true;
                                    notice = Some(text);
                                }
                                SlashAction::Notice(text) => {
                                    notice = Some(text);
                                }
                                _ => {}
                            }
                        } else {
                            last_ctrl_l = Some(now);
                        }
                        redraw = true;
                    }
                    // Only without type-to-compose, where nothing else opens the
                    // composer by key.
                    KeyCode::Char('i') | KeyCode::Enter if !type_to_compose => {
                        let key = draft_key_for(&app);
                        let mut buffer = Composer::new();
                        let restored = draft_store.drafts().get(&key).cloned().unwrap_or_default();
                        if !restored.is_empty() {
                            buffer.insert_str(&restored);
                        }
                        composer_draft_key = key;
                        composer = Some(buffer);
                        suggestions_dismissed = false;
                        suggestion_selection = 0;
                        redraw = true;
                    }
                    KeyCode::Char('q') => break,
                    KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                        if app.has_active_session() && app.status == "running" {
                            // Ctrl+C prefers cancelling the active run over
                            // quitting, exactly the TypeScript
                            // shouldCancelActiveRun order.
                            notice = Some(request_stop(&mut protocol_out, &app, size.0)?);
                            redraw = true;
                        } else {
                            // Empty hands: the first press arms the exit,
                            // the second inside 800 ms quits, exactly the
                            // TypeScript signalQuitAction double-press.
                            let now = std::time::Instant::now();
                            let double = last_ctrl_c.is_some_and(|at| {
                                now.duration_since(at) <= Duration::from_millis(800)
                            });
                            if double {
                                break;
                            }
                            last_ctrl_c = Some(now);
                            notice = Some("Press Ctrl+C again to exit.".to_string());
                            redraw = true;
                        }
                    }
                    KeyCode::Char('d') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                        // The composer is closed here, so Ctrl+D is free of
                        // the readline delete-char-forward binding: empty
                        // input exits on the second press within 800 ms,
                        // exactly the TypeScript quit shortcut.
                        let now = std::time::Instant::now();
                        let double = last_ctrl_d
                            .is_some_and(|at| now.duration_since(at) <= Duration::from_millis(800));
                        if double {
                            break;
                        }
                        last_ctrl_d = Some(now);
                        notice = Some("Press Ctrl+D again to exit.".to_string());
                        redraw = true;
                    }
                    // r41: Ctrl+O cycles the tool-activity mode exactly like
                    // TS nextToolActivityMode (compact, details, expanded,
                    // wrapping). TS gates the cycle on a run being active;
                    // the rust client cycles unconditionally, divergence
                    // recorded, because a mode the operator cannot reach
                    // while idle is a mode they discover too late.
                    KeyCode::Char('o')
                        if key.modifiers.contains(KeyModifiers::CONTROL)
                            && key.modifiers.contains(KeyModifiers::SHIFT) =>
                    {
                        // Ctrl+Shift+O exactly the TypeScript hideToolActivity
                        // toggle: tool rows leave the narrative, the notice
                        // names the state change, nothing else is filtered.
                        app.hide_tool_activity = !app.hide_tool_activity;
                        notice = Some(if app.hide_tool_activity {
                            "Tool activity hidden - Ctrl+Shift+O shows it again.".to_string()
                        } else {
                            "Tool activity visible.".to_string()
                        });
                        redraw = true;
                    }
                    KeyCode::Char('o') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                        app.activity_mode = app.activity_mode.next();
                        notice = Some(format!("Agent activity: {}.", app.activity_mode.word()));
                        redraw = true;
                    }
                    // Alt+N toggles the pet exactly like the TypeScript
                    // binding and the /pet command; the choice persists.
                    KeyCode::Char('n') if key.modifiers.contains(KeyModifiers::ALT) => {
                        // Exactly the TypeScript Alt+N: the toggle resets the
                        // placement to the automatic spot or off, the choice
                        // persists, and a write that cannot land is not worth
                        // a notice - the live choice stays either way.
                        app.pet_enabled = !app.pet_enabled;
                        app.pet_placement = if app.pet_enabled {
                            crate::pet::PetPlacement::Auto
                        } else {
                            crate::pet::PetPlacement::Off
                        };
                        pet_preference_write(app.pet_enabled, app.pet_placement);
                        notice = Some(
                            if app.pet_enabled {
                                "Pet is on. /pet off hides it."
                            } else {
                                "Pet is off. /pet on shows it."
                            }
                            .to_string(),
                        );
                        redraw = true;
                    }
                    KeyCode::Char('/') => {
                        search_input = Some(Composer::new());
                        composer = None;
                        redraw = true;
                    }
                    KeyCode::Char('n') if search_state.is_some() => {
                        if let Some(active) = search_state.as_mut() {
                            active.next();
                            viewport.search = Some(active.target_seq());
                            notice = Some(active.describe());
                        }
                        redraw = true;
                    }
                    KeyCode::Char('N') if search_state.is_some() => {
                        if let Some(active) = search_state.as_mut() {
                            active.previous();
                            viewport.search = Some(active.target_seq());
                            notice = Some(active.describe());
                        }
                        redraw = true;
                    }
                    KeyCode::Esc if search_state.is_some() => {
                        search_state = None;
                        search_hits.clear();
                        notice = Some("search cleared".to_string());
                        redraw = true;
                    }
                    KeyCode::Char('o') => {
                        browser = Some(slash::SessionBrowser::new(&app));
                        approvals_panel = None;
                        help_scroll = None;
                        usage_panel_scroll = None;
                        palette_panel = None;
                        detail_panel = None;
                        project_panel_open = false;
                        redraw = true;
                    }
                    KeyCode::Char('A') => {
                        approvals_panel = Some(ApprovalsPanel::new());
                        browser = None;
                        help_scroll = None;
                        usage_panel_scroll = None;
                        palette_panel = None;
                        detail_panel = None;
                        project_panel_open = false;
                        redraw = true;
                    }
                    KeyCode::Char('m') => {
                        model_picker = Some(conversation_picker(&app, fresh_start_armed));
                        browser = None;
                        approvals_panel = None;
                        help_scroll = None;
                        usage_panel_scroll = None;
                        palette_panel = None;
                        detail_panel = None;
                        project_panel_open = false;
                        composer = None;
                        search_input = None;
                        redraw = true;
                    }
                    KeyCode::Char('p') if key.modifiers.contains(KeyModifiers::ALT) => {
                        // TS Alt+P: the session-scoped picker, restricted to
                        // the provider that created the session. Without an
                        // active session the refusal is the TS verbatim one.
                        if app.has_active_session() {
                            let provider_id = app
                                .sessions
                                .iter()
                                .find(|row| row.id == app.session_id)
                                .and_then(|row| row.provider.as_deref());
                            let scoped = render::session_scoped_catalog(
                                app.model_catalog.as_deref().unwrap_or(&[]),
                                provider_id,
                            );
                            model_picker = Some(render::ModelPicker::for_catalog(
                                render::ModelPickerScope::Session,
                                &scoped,
                                &app.model,
                            ));
                            browser = None;
                            approvals_panel = None;
                            help_scroll = None;
                            usage_panel_scroll = None;
                            palette_panel = None;
                            detail_panel = None;
                            project_panel_open = false;
                            composer = None;
                            search_input = None;
                        } else {
                            notice = Some(
                                "Start or resume a conversation before choosing its model."
                                    .to_string(),
                            );
                        }
                        redraw = true;
                    }
                    // Alt+Shift+P toggles plan mode exactly like the TS
                    // binding (KEYBINDING_ROWS session group). The toggle
                    // restores the previous mode, accept included, with the
                    // same notices as TS. The arm must precede the bare 'P'
                    // project-offer arm
                    // below: match arms test in order, and an unguarded
                    // char arm would swallow the chord first. SHIFT is not
                    // required in the guard: most terminals fold the shift
                    // into the uppercase char and report ALT alone.
                    KeyCode::Char('P') if key.modifiers.contains(KeyModifiers::ALT) => {
                        let mode = app.toggle_plan_mode();
                        notice = Some(
                            match mode {
                                crate::state::Mode::Plan => slash::PLAN_MODE_NOTICE,
                                crate::state::Mode::Accept => slash::ACCEPT_RESTORED_NOTICE,
                                crate::state::Mode::Normal => slash::NORMAL_MODE_NOTICE,
                            }
                            .to_string(),
                        );
                        redraw = true;
                    }
                    // Shift+Tab cycles normal -> accept -> plan exactly like
                    // the TS binding (workspace.ts:16304).
                    KeyCode::BackTab => {
                        let mode = app.cycle_mode();
                        notice = Some(
                            match mode {
                                crate::state::Mode::Plan => slash::PLAN_MODE_NOTICE,
                                crate::state::Mode::Accept => slash::ACCEPT_MODE_NOTICE,
                                crate::state::Mode::Normal => slash::NORMAL_MODE_CYCLE_NOTICE,
                            }
                            .to_string(),
                        );
                        redraw = true;
                    }
                    KeyCode::Char('P') => {
                        if app.project_offer.is_some() {
                            project_panel_open = true;
                            browser = None;
                            approvals_panel = None;
                            help_scroll = None;
                            usage_panel_scroll = None;
                            palette_panel = None;
                            detail_panel = None;
                            composer = None;
                            search_input = None;
                        } else {
                            notice = Some("no project offer pending".to_string());
                        }
                        redraw = true;
                    }
                    KeyCode::Char('u') => {
                        // Usage surface: the wire records panel when it rides
                        // the snapshot, the flat usage detail otherwise, an
                        // operator with no records still sees the measured
                        // run tokens instead of an empty panel.
                        browser = None;
                        approvals_panel = None;
                        help_scroll = None;
                        palette_panel = None;
                        project_panel_open = false;
                        model_picker = None;
                        if app.usage_panel.is_some() {
                            detail_panel = None;
                            usage_panel_scroll = Some(0);
                        } else {
                            detail_panel = Some(("usage".to_string(), slash::usage_lines(&app), 0));
                            usage_panel_scroll = None;
                        }
                        redraw = true;
                    }
                    KeyCode::Char('l') => {
                        // Ledger evidence surface: workspace chains with
                        // verification-output counts. Unlike usage there is
                        // no flat fallback, the wire chains are the only
                        // verified truth, and honest absence wording lives
                        // inside the panel itself.
                        browser = None;
                        approvals_panel = None;
                        help_scroll = None;
                        usage_panel_scroll = None;
                        palette_panel = None;
                        detail_panel = None;
                        project_panel_open = false;
                        model_picker = None;
                        runs_panel_scroll = None;
                        health_panel_scroll = None;
                        tools_panel_scroll = None;
                        ledger_panel = Some(ledger::Ledger::default());
                        redraw = true;
                    }
                    KeyCode::Char('D') => {
                        // Documents surface: managed workspace documents and
                        // operation history with recovery state. Read-only in
                        // this wave. Uppercase because lowercase d denies
                        // approval holds, the binding is documented in the
                        // crate header.
                        browser = None;
                        approvals_panel = None;
                        help_scroll = None;
                        usage_panel_scroll = None;
                        ledger_panel = None;
                        palette_panel = None;
                        detail_panel = None;
                        project_panel_open = false;
                        model_picker = None;
                        runs_panel_scroll = None;
                        health_panel_scroll = None;
                        tools_panel_scroll = None;
                        documents_panel_scroll = Some(0);
                        redraw = true;
                    }
                    KeyCode::Char('S') => {
                        // Harness settings surface: run limits and
                        // selections, read-only. Uppercase because lowercase
                        // s stops the active run.
                        browser = None;
                        approvals_panel = None;
                        help_scroll = None;
                        usage_panel_scroll = None;
                        ledger_panel = None;
                        documents_panel_scroll = None;
                        palette_panel = None;
                        detail_panel = None;
                        project_panel_open = false;
                        model_picker = None;
                        runs_panel_scroll = None;
                        health_panel_scroll = None;
                        tools_panel_scroll = None;
                        settings_open = true;
                        redraw = true;
                    }
                    KeyCode::Char('R') => {
                        // Runs surface: workspace-scoped run states exactly
                        // as the server derives them. Uppercase like D/S
                        // because lowercase r types a decision reason in
                        // the approvals flow; honest absence wording lives
                        // inside the panel itself.
                        browser = None;
                        approvals_panel = None;
                        help_scroll = None;
                        usage_panel_scroll = None;
                        ledger_panel = None;
                        palette_panel = None;
                        detail_panel = None;
                        project_panel_open = false;
                        model_picker = None;
                        runs_panel_scroll = Some(0);
                        redraw = true;
                    }
                    KeyCode::Char('h') => {
                        // Health surface: workspace-scoped subsystem
                        // verdicts exactly as the server aggregates them.
                        // Lowercase h was verified free in this wave: help
                        // lives on '?', and no other binding anywhere in
                        // the keymap claims h. The keymap comment block at
                        // the crate header documents the binding.
                        browser = None;
                        approvals_panel = None;
                        help_scroll = None;
                        usage_panel_scroll = None;
                        ledger_panel = None;
                        runs_panel_scroll = None;
                        palette_panel = None;
                        detail_panel = None;
                        project_panel_open = false;
                        model_picker = None;
                        health_panel_scroll = Some(0);
                        redraw = true;
                    }
                    KeyCode::Char('T') => {
                        // Tools surface: the session-scoped catalog exactly
                        // as the server projects it. Uppercase T was
                        // verified free in this wave: lowercase t is
                        // unbound, but shift-t reads louder as an
                        // operator-surface key and matches the D/S/R
                        // panel-binding pattern; nothing anywhere in the
                        // keymap claims T. The keymap comment block at the
                        // crate header documents the binding.
                        browser = None;
                        approvals_panel = None;
                        help_scroll = None;
                        usage_panel_scroll = None;
                        ledger_panel = None;
                        runs_panel_scroll = None;
                        health_panel_scroll = None;
                        palette_panel = None;
                        detail_panel = None;
                        project_panel_open = false;
                        model_picker = None;
                        documents_panel_scroll = None;
                        settings_open = false;
                        tools_filter = None;
                        tools_selected = None;
                        tools_expanded = None;
                        tools_panel_scroll = Some(0);
                        redraw = true;
                    }
                    KeyCode::Char('M') => {
                        // Memory surface: workspace-scoped memory facts.
                        // Uppercase M was verified free in this wave; the
                        // keymap comment block at the crate header
                        // documents the binding.
                        browser = None;
                        approvals_panel = None;
                        help_scroll = None;
                        usage_panel_scroll = None;
                        ledger_panel = None;
                        runs_panel_scroll = None;
                        health_panel_scroll = None;
                        palette_panel = None;
                        detail_panel = None;
                        project_panel_open = false;
                        model_picker = None;
                        documents_panel_scroll = None;
                        settings_open = false;
                        tools_panel_scroll = None;
                        context_panel_scroll = None;
                        policy_panel_scroll = None;
                        projects_panel_scroll = None;
                        memory_panel_scroll = Some(0);
                        redraw = true;
                    }
                    KeyCode::Char('C') => {
                        // Context surface: session-scoped context facts
                        // like the usage panel. Uppercase C was verified
                        // free in this wave; the crate header documents it.
                        browser = None;
                        approvals_panel = None;
                        help_scroll = None;
                        usage_panel_scroll = None;
                        ledger_panel = None;
                        runs_panel_scroll = None;
                        health_panel_scroll = None;
                        palette_panel = None;
                        detail_panel = None;
                        project_panel_open = false;
                        model_picker = None;
                        documents_panel_scroll = None;
                        settings_open = false;
                        tools_panel_scroll = None;
                        memory_panel_scroll = None;
                        policy_panel_scroll = None;
                        projects_panel_scroll = None;
                        context_panel_scroll = Some(0);
                        redraw = true;
                    }
                    KeyCode::Char('Y') => {
                        // Policy surface: workspace-scoped connector
                        // consent, the same panel /policy and /permissions
                        // open. Uppercase Y was verified free in this wave;
                        // the crate header documents it.
                        browser = None;
                        approvals_panel = None;
                        help_scroll = None;
                        usage_panel_scroll = None;
                        ledger_panel = None;
                        runs_panel_scroll = None;
                        health_panel_scroll = None;
                        palette_panel = None;
                        detail_panel = None;
                        project_panel_open = false;
                        model_picker = None;
                        documents_panel_scroll = None;
                        settings_open = false;
                        tools_panel_scroll = None;
                        memory_panel_scroll = None;
                        context_panel_scroll = None;
                        projects_panel_scroll = None;
                        policy_panel_scroll = Some(0);
                        redraw = true;
                    }
                    KeyCode::Char('J') => {
                        // Projects surface: workspace-scoped project rows.
                        // Uppercase J was verified free in this wave;
                        // lowercase j scrolls, so shift-j carries the
                        // surface exactly like the D/S/R/T pattern.
                        browser = None;
                        approvals_panel = None;
                        help_scroll = None;
                        usage_panel_scroll = None;
                        ledger_panel = None;
                        runs_panel_scroll = None;
                        health_panel_scroll = None;
                        palette_panel = None;
                        detail_panel = None;
                        project_panel_open = false;
                        model_picker = None;
                        documents_panel_scroll = None;
                        settings_open = false;
                        tools_panel_scroll = None;
                        memory_panel_scroll = None;
                        context_panel_scroll = None;
                        policy_panel_scroll = None;
                        projects_panel_scroll = Some(0);
                        redraw = true;
                    }
                    KeyCode::Char('?') => {
                        help_scroll = Some(0);
                        browser = None;
                        approvals_panel = None;
                        palette_panel = None;
                        detail_panel = None;
                        project_panel_open = false;
                        redraw = true;
                    }
                    KeyCode::Char('p') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                        palette_panel = Some(PalettePanel::new());
                        browser = None;
                        approvals_panel = None;
                        help_scroll = None;
                        usage_panel_scroll = None;
                        detail_panel = None;
                        project_panel_open = false;
                        redraw = true;
                    }
                    KeyCode::Char('s') => {
                        notice = Some(request_stop(&mut protocol_out, &app, size.0)?);
                        redraw = true;
                    }
                    KeyCode::Char('[') | KeyCode::Char(']') => {
                        let forward = key.code == KeyCode::Char(']');
                        if let Some(target) = app.cycle_target(forward) {
                            emit(&mut protocol_out, session_select_intent(&target))?;
                        }
                    }
                    KeyCode::Char('a') | KeyCode::Char('d') => {
                        let pending = app.pending_approvals();
                        if let Some(first) = pending.first() {
                            let decision = if key.code == KeyCode::Char('a') {
                                "approved"
                            } else {
                                "denied"
                            };
                            let line = approval_decide_intent(
                                &first.hold_id,
                                decision,
                                APPROVAL_OPERATOR,
                                None,
                            );
                            emit(&mut protocol_out, line)?;
                        }
                    }
                    KeyCode::Up | KeyCode::Char('k') => {
                        viewport.offset = (viewport.offset + 1).min(viewport.max_scroll);
                        redraw = true;
                    }
                    KeyCode::Down | KeyCode::Char('j') => {
                        viewport.offset = viewport.offset.saturating_sub(1);
                        redraw = true;
                    }
                    KeyCode::PageUp => {
                        viewport.offset =
                            (viewport.offset + viewport.page).min(viewport.max_scroll);
                        redraw = true;
                    }
                    KeyCode::PageDown => {
                        viewport.offset = viewport.offset.saturating_sub(viewport.page);
                        redraw = true;
                    }
                    KeyCode::Home | KeyCode::Char('g') => {
                        viewport.offset = viewport.max_scroll;
                        redraw = true;
                    }
                    KeyCode::End | KeyCode::Char('G') => {
                        viewport.offset = 0;
                        redraw = true;
                    }
                    KeyCode::Esc => {
                        // Every overlay above already consumed the escape it
                        // owns; reaching the global match means nothing owns
                        // it, exactly the TypeScript !hasEscapeOwner case.
                        // The failed run's rail names Escape, so the first
                        // escape dismisses the rail; only then can the key
                        // cancel the active run. The states never overlap -
                        // a running session never shows the rail.
                        let failed_seq = render::failed_run_rail_row(
                            &app,
                            dismissed_run_error
                                .as_ref()
                                .filter(|(session, _)| session == &app.session_id)
                                .map(|(_, seq)| *seq),
                        )
                        .map(|row| row.seq);
                        if let Some(seq) = failed_seq {
                            dismissed_run_error = Some((app.session_id.clone(), seq));
                            redraw = true;
                        } else if app.has_active_session() && app.status == "running" {
                            notice = Some(request_stop(&mut protocol_out, &app, size.0)?);
                            redraw = true;
                        }
                    }
                    _ => {}
                }
            }
            Event::Resize(columns, rows) => {
                // A shrink/grow can coalesce into the old size while the
                // tty still lost cells. Do not compare the review against a
                // stale Ratatui diff buffer on that same-size redraw.
                if (columns, rows) == size && (compact_overlay.is_some() || compact_overlap) {
                    // In this fullscreen terminal resize resets the diff
                    // buffer without a cursor-position request to the tty.
                    terminal.resize(ratatui::layout::Rect::new(0, 0, columns, rows))?;
                }
                compact_review_painted = false;
                compact_yielding = false;
                compact_front_complete = false;
                // Capture at the old, rail-adjusted width. The next frame
                // resolves the new rail and body budget before clamping.
                if viewport.anchor.is_none() {
                    viewport.anchor =
                        viewport.capture(&app, body_width, &symbols, ui_theme, &mut markdown_cache);
                }
                if let Some((title, content, scroll)) = detail_panel.as_mut() {
                    if matches!(title.as_str(), "Recovery conflict" | "Confirm recovery?") {
                        recovery_choice = None;
                        *title = "Recovery conflict".into();
                        *content = project_review_rows(&project_review_message, columns as usize, &symbols, false);
                        *scroll = 0;
                    } else if matches!(title.as_str(), "Project diff" | "Project changes" | "Apply to original?") {
                        let actionable = project_review_token.is_some();
                        *title = if actionable { "Project diff" } else { "Project changes" }.into();
                        *content = project_review_rows(&project_review_message, columns as usize, &symbols, actionable && !project_undo);
                        if project_undo && actionable {
                            content.push("A  Review undo    Esc  Cancel".into());
                        }
                        *scroll = 0;
                    }
                }
                size = (columns, rows);

                redraw = true;
            }
            _ => {}
        }
    }

    // The final draft flush, exactly the TypeScript beforeExit save: the
    // 500 ms cadence already wrote most edits through, this catches the
    // tail so a quit never loses the last keystrokes. The failure surfaces
    // on stderr after the restore, never silently.
    let draft_save_error = if draft_dirty {
        draft_store.save().err()
    } else {
        None
    };
    // Restore the terminal before printing anything: the guard owns restore.
    drop(guard);
    if let Some(error) = draft_save_error {
        eprintln!("nomo-tui: draft save failed on exit: {error}");
    }

    for line in exit_stderr_lines(server_gone, exit_error.as_deref()) {
        eprintln!("{line}");
    }
    Ok(())
}

/// The stderr lines the process prints after the terminal is restored.
/// Extracted so the message path is testable without a PTY: the operator
/// must never see the TUI vanish unexplained, and the composition is the
/// whole contract. stderr, never stdout, the protocol stream stays clean
/// NDJSON. Exit code stays 0 for a server close: a server shutdown is not a
/// client failure.
pub fn exit_stderr_lines(server_gone: bool, exit_error: Option<&str>) -> Vec<String> {
    let mut lines = Vec::new();
    if server_gone {
        lines.push("nomo-tui: server closed the connection".to_string());
    }
    if let Some(error) = exit_error {
        lines.push(format!("nomo-tui: {error}"));
    }
    lines
}

/// How long a notice stays on screen, the TypeScript toast defaultTtl
/// exactly (toast.ts DEFAULT_TOAST_LIMITS). Sticky danger/pending notices do
/// not exist yet - see the divergence note where the band renders.
const NOTICE_TTL_MS: u64 = 4000;

fn main() {
    // catch_unwind converts a UI panic into a reportable exit: the unwinding
    // already dropped TerminalGuard (terminal restored), so the captured
    // panic text can print to a clean stderr the operator can copy.
    let outcome = std::panic::catch_unwind(run);
    if let Some(panic_text) = take_panic() {
        eprintln!("nomo-tui: panic: {panic_text}");
    }
    match outcome {
        Ok(Ok(())) => {}
        Ok(Err(error)) => {
            eprintln!("nomo-tui: {error}");
            std::process::exit(1);
        }
        Err(_) => std::process::exit(2),
    }
}
