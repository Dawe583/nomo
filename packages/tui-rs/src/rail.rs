//! The operational content of the right-edge chat rail, ported 1:1 from the
//! TypeScript sources of truth:
//!
//! - `chatRailLines` / `runSummaryFromEvents` / `subagentActivityFromEvents`
//!   (packages/cli/src/tui/workspace.ts:1981-2368, verified 2026-12-11)
//! - the TODO block (packages/cli/src/tui/todo.ts)
//! - the SUBAGENTS block (packages/cli/src/tui/subagents.ts)
//! - the RUN receipt (packages/cli/src/tui/run-timeline.ts:413-470)
//! - the approval countdown (workspace.ts:820-940) and the composer rail tone
//!   (workspace.ts:2593-2613)
//!
//! Every function is pure: inputs are state slices plus width/height/now, the
//! output is row strings. Nothing here renders, reads the clock, or touches
//! the terminal.
//!
//! Honest-degradation contract (what the Rust wire actually carries):
//!
//! - Todos: `todo.updated` events are tool-kind rows and ARE retained in
//!   `state.transcript` with their payload (state.rs `retain_payload`), so the
//!   structured checklist and the markdown fallback are fully implementable.
//! - Subagents: `WireSession` carries id/title/model/status/parent_id but NO
//!   createdAt/updatedAt timestamps, and the client only retains the focused
//!   session's transcript, never a child's. Durations and per-child activity
//!   lines are therefore parameters the wire cannot currently fill:
//!   `RailSubagent::from_wire` leaves them absent and the card honestly
//!   renders title + state only, exactly the TS shape for a child that
//!   reports nothing. `subagent_activity_from_events` is implemented and
//!   correct for the day child transcripts arrive.
//! - Run receipt: `run.status` and `usage` events are skipped from transcript
//!   rows (state.rs `is_skipped_event`), so `state.transcript` alone can never
//!   prove an outcome or a token count. `run_summary_from_events` is
//!   implemented over `RailEvent`, which converts from BOTH `TranscriptRow`
//!   and the raw `WireTranscriptEvent`; integration needs a small retained
//!   run-events buffer fed before the skip filter (documented in the porting
//!   report). Over transcript rows alone the function honestly yields nothing.
//! - Approvals: `WireApproval.expires_at` IS on the wire, so the countdown is
//!   fully implementable.
#![allow(dead_code)] // wired into render.rs by the integrator

use crate::protocol::WireTranscriptEvent;
use crate::render::{fit, parse_iso_ms, Symbols};
use crate::state::TranscriptRow;
use std::sync::LazyLock;

// ---------------------------------------------------------------------------
// Small text helpers (the TS layout.ts sanitizeText/stripAnsi pair, reduced to
// what the rail reads)
// ---------------------------------------------------------------------------

static ANSI_RE: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new("\x1b\\[[0-9;:]*[A-Za-z]|\x1b\\][^\x07]*\x07").unwrap()
});

fn strip_ansi_regex() -> &'static regex::Regex {
    &ANSI_RE
}

/// The TS stripAnsi: terminal control sequences removed, never interpreted.
pub fn strip_ansi(value: &str) -> String {
    strip_ansi_regex().replace_all(value, "").into_owned()
}

/// The TS sanitizeText: control characters become spaces so one row of text
//  can never inject a terminal control or a second line.
pub fn sanitize_text(value: &str) -> String {
    value
        .chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect()
}

/// sanitize+strip, then collapse every whitespace run, exactly the cleanup
/// the TS rail applies to titles and todo texts before fitting.
fn clean_inline(value: &str) -> String {
    let stripped = sanitize_text(&strip_ansi(value));
    let mut out = String::with_capacity(stripped.len());
    let mut pending_space = false;
    for ch in stripped.chars() {
        if ch.is_whitespace() {
            pending_space = !out.is_empty();
        } else {
            if pending_space {
                out.push(' ');
                pending_space = false;
            }
            out.push(ch);
        }
    }
    out.trim().to_string()
}

// ---------------------------------------------------------------------------
// TODO block (todo.ts)
// ---------------------------------------------------------------------------

/// Widest gauge the rail draws beside the heading (todo.ts TODO_BAR_MAX).
pub const TODO_BAR_MAX: usize = 10;
/// Below this many cells a gauge is noise, so the heading keeps the count.
const TODO_BAR_MIN: usize = 4;
/// The rail needs a wide, tall Chat; below this it collapses to a chip.
pub const CHAT_RAIL_MIN_WIDTH: usize = 100;
pub const CHAT_RAIL_MIN_HEIGHT: usize = 20;
/// Below this width the chip keeps only the count, never the heading word.
pub const TODO_CHIP_MIN_WIDTH: usize = 72;
/// Workbench todo-tool contract caps (todo-tool.ts:68-69).
pub const TODO_MAX_ITEMS: usize = 50;
pub const TODO_MAX_TEXT: usize = 200;

/// The state the `todo_write` tool records for a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TodoStatus {
    Pending,
    InProgress,
    Completed,
}

impl TodoStatus {
    fn parse(value: &str) -> Option<Self> {
        match value {
            "pending" => Some(Self::Pending),
            "in_progress" => Some(Self::InProgress),
            "completed" => Some(Self::Completed),
            _ => None,
        }
    }
}

/// A checklist item read from a structured event or a real assistant message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TodoItem {
    pub done: bool,
    pub text: String,
    /// Present only for a structured row; markdown carries no state but done.
    pub status: Option<TodoStatus>,
}

/// The rows a `todo.updated` event carries, or None when the payload is not
/// one this renderer understands. Fail closed exactly like TS
/// todoItemsFromEventPayload: one malformed row rejects the whole event.
pub fn todo_items_from_event_payload(payload: &serde_json::Value) -> Option<Vec<TodoItem>> {
    let record = payload.as_object()?;
    let items = record.get("items")?.as_array()?;
    if items.is_empty() || items.len() > TODO_MAX_ITEMS {
        return None;
    }
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let row = item.as_object()?;
        if row
            .keys()
            .any(|key| key != "text" && key != "status")
        {
            return None;
        }
        let text = row.get("text")?.as_str()?;
        let status = TodoStatus::parse(row.get("status")?.as_str()?)?;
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
            done: status == TodoStatus::Completed,
            text: clean.to_string(),
            status: Some(status),
        });
    }
    Some(out)
}

/// Done and total counts, or None when the conversation has no checklist.
pub fn todo_progress(todos: &[TodoItem]) -> Option<(usize, usize)> {
    if todos.is_empty() {
        return None;
    }
    Some((todos.iter().filter(|item| item.done).count(), todos.len()))
}

/// A progress gauge exactly the TS todoProgressBar: filled `━`, the head `╸`
/// where the work currently stands, and empty `─`. A finished or untouched
/// checklist has no head.
pub fn todo_progress_bar(done: usize, total: usize, width: usize) -> String {
    if width == 0 || total == 0 {
        return String::new();
    }
    let safe_done = done.min(total);
    if safe_done >= total {
        return "━".repeat(width);
    }
    // The head always needs one cell of its own, so the fill can never reach
    // the last column while work remains.
    let filled = ((safe_done as f64 / total as f64) * width as f64)
        .round()
        .max(0.0) as usize;
    let filled = filled.min(width - 1);
    if filled == 0 {
        return "─".repeat(width);
    }
    format!(
        "{}╸{}",
        "━".repeat(filled),
        "─".repeat(width - filled - 1)
    )
}

/// The one-row chip exactly the TS todoChip: `full` keeps the heading word,
/// `count` drops it for a narrow terminal.
pub fn todo_chip(todos: &[TodoItem], full: bool) -> String {
    let Some((done, total)) = todo_progress(todos) else {
        return String::new();
    };
    if full {
        format!("TODO {done}/{total}")
    } else {
        format!("{done}/{total}")
    }
}

/// The row the model marked `in_progress`, if it marked one. The only source
/// of the live marker: nothing here may promote a row the model did not.
pub fn todo_active_item(todos: &[TodoItem]) -> Option<&str> {
    todos
        .iter()
        .find(|item| item.status == Some(TodoStatus::InProgress))
        .map(|item| item.text.as_str())
}

fn rail_heading_row(done: usize, total: usize, width: usize, symbols: &Symbols) -> String {
    let heading = format!("TODO {done}/{total}");
    let room = width.saturating_sub(heading.chars().count() + 1);
    if room < TODO_BAR_MIN {
        return fit(&heading, width, symbols);
    }
    let gauge = todo_progress_bar(done, total, TODO_BAR_MAX.min(room));
    fit(&format!("{heading} {gauge}"), width, symbols)
}

fn rail_item_row(
    item: &TodoItem,
    width: usize,
    indicator: Option<&str>,
    symbols: &Symbols,
) -> String {
    let text = clean_inline(&item.text);
    // Exactly the TS railItemRow: the check mark names the finished state in
    // a glyph that survives without colour; the live marker prints only for a
    // row the model itself marked in progress. No per-item duration exists
    // anywhere, so none is shown.
    if item.done {
        return fit(&format!("[x] ✓ {text}"), width, symbols);
    }
    if item.status == Some(TodoStatus::InProgress) {
        return match indicator {
            Some(marker) if !marker.is_empty() => {
                fit(&format!("[ ] {marker} {text}"), width, symbols)
            }
            _ => fit(&format!("[~] {text}"), width, symbols),
        };
    }
    fit(&format!("[ ] {text}"), width, symbols)
}

/// The fixed-width TODO block exactly the TS todoRailLines: heading with its
/// gauge, item rows, then an explicit count of the items the row budget hid.
pub fn todo_rail_lines(
    todos: &[TodoItem],
    width: usize,
    maximum_rows: usize,
    indicator: Option<&str>,
    symbols: &Symbols,
) -> Vec<String> {
    let width = width.max(1);
    let Some((done, total)) = todo_progress(todos) else {
        return Vec::new();
    };
    if maximum_rows < 1 {
        return Vec::new();
    }
    let mut rows = vec![rail_heading_row(done, total, width, symbols)];
    let item_budget = maximum_rows - 1;
    if item_budget < 1 {
        return rows;
    }
    if todos.len() <= item_budget {
        for item in todos {
            rows.push(rail_item_row(item, width, indicator, symbols));
        }
        return rows;
    }
    // One row is spent naming what did not fit, so a cut rail can never pass
    // as a complete one.
    let shown = item_budget.saturating_sub(1);
    for item in &todos[..shown] {
        rows.push(rail_item_row(item, width, indicator, symbols));
    }
    rows.push(fit(&format!("+{} more", todos.len() - shown), width, symbols));
    rows
}

// ---------------------------------------------------------------------------
// Checklist derivation (workspace.ts chatEventSummary + extractTodos)
// ---------------------------------------------------------------------------

/// The markdown checklist of one assistant text, exactly the TS extractTodos
/// line loop: checkbox rows outside code fences, text capped at 200 chars.
fn extract_todos_from_text(text: &str) -> Vec<TodoItem> {
    let checkbox_re = regex::Regex::new(r"^\s*[-*+]\s*\[( |x|X)\]\s+(.+)$").unwrap();
    let fence_re = regex::Regex::new(r"^\s{0,3}(`{3,}|~{3,})(.*)$").unwrap();
    let mut checklist = Vec::new();
    let mut fence: Option<String> = None;
    for line in text.split('\n') {
        if let Some(marker) = fence_re.captures(line) {
            let marks = marker.get(1).map(|m| m.as_str()).unwrap_or("");
            let tail = marker.get(2).map(|m| m.as_str()).unwrap_or("");
            let closes = match &fence {
                None => true,
                Some(open) => {
                    marks.starts_with(open.chars().next().unwrap_or('`'))
                        && marks.len() >= open.len()
                        && tail.trim().is_empty()
                }
            };
            if closes {
                fence = if fence.is_some() {
                    None
                } else {
                    Some(marks.to_string())
                };
                continue;
            }
        }
        if fence.is_some() {
            continue;
        }
        if let Some(found) = checkbox_re.captures(line) {
            let done = found.get(1).map(|m| m.as_str()).unwrap_or(" ") != " ";
            let raw = found.get(2).map(|m| m.as_str()).unwrap_or("").trim();
            let text: String = raw.chars().take(200).collect();
            checklist.push(TodoItem {
                done,
                text,
                status: None,
            });
        }
    }
    checklist
}

/// The checklist the transcript proves, exactly the TS chatEventSummary scan
/// (workspace.ts:1840-1917): a user message resets everything, a structured
/// `todo.updated` outranks any markdown, and markdown speaks only when no
/// structured record owns the run.
///
/// Consumes `state.transcript` rows directly: `todo.updated` is a tool-kind
/// wire event, so it survives the skip filter with its payload retained.
pub fn todos_from_transcript(rows: &[TranscriptRow]) -> Vec<TodoItem> {
    let mut todos: Vec<TodoItem> = Vec::new();
    let mut structured = false;
    let mut structured_run: Option<String> = None;
    for row in rows {
        if row.kind == "user" {
            todos.clear();
            structured = false;
            structured_run = None;
        }
        if row.kind == "tool" && row.wire_type == "todo.updated" {
            // A payload this renderer cannot read is ignored whole, and the
            // markdown fallback stays in charge, exactly like TS.
            if let Some(payload) = &row.payload {
                if let Some(items) = todo_items_from_event_payload(payload) {
                    todos = items;
                    structured = true;
                    structured_run = row.run_id.clone();
                }
            }
        }
        if (row.wire_type.is_empty() || row.wire_type == "message.completed")
            && row.kind == "assistant"
        {
            let structured_owns_run = structured
                && (structured_run.is_none()
                    || row.run_id.is_none()
                    || structured_run == row.run_id);
            if structured_owns_run {
                continue;
            }
            let checklist = extract_todos_from_text(&row.text);
            if !checklist.is_empty() {
                structured = false;
                structured_run = None;
                todos = checklist;
            }
        }
    }
    todos
}

// ---------------------------------------------------------------------------
// Task header labels (workspace.ts:1981-2037)
// ---------------------------------------------------------------------------

/// The task header exactly the TS taskHeaderLabel: phase, title, the real
/// checklist gauge and count, elapsed seconds, and a provider-reported token
/// rate - every part omitted rather than guessed when its source is absent.
pub fn task_header_label(
    phase: &str,
    title: Option<&str>,
    todos: Option<(usize, usize)>,
    elapsed_seconds: Option<f64>,
    bar_width: Option<usize>,
    tokens_per_second: Option<&str>,
) -> String {
    let mut parts: Vec<String> = Vec::new();
    let phase = sanitize_text(&strip_ansi(phase)).trim().to_string();
    if !phase.is_empty() {
        parts.push(phase);
    }
    let title = clean_inline(title.unwrap_or(""));
    if !title.is_empty() {
        parts.push(title);
    }
    if let Some((done, total)) = todos {
        if total > 0 {
            let requested = bar_width.unwrap_or(8);
            let gauge = todo_progress_bar(done, total, TODO_BAR_MAX.min(requested));
            let count = format!("{done}/{total}");
            parts.push(if gauge.is_empty() {
                count
            } else {
                format!("{gauge} {count}")
            });
        }
    }
    if let Some(seconds) = elapsed_seconds {
        if seconds.is_finite() && seconds >= 0.0 {
            parts.push(format!("{}s", seconds.floor() as u64));
        }
    }
    let rate = sanitize_text(&strip_ansi(tokens_per_second.unwrap_or("")))
        .trim()
        .to_string();
    if !rate.is_empty() {
        parts.push(format!("tok/s {rate}"));
    }
    parts.join(" · ")
}

/// The compact task header exactly the TS compactTaskHeaderLabel: the phase
/// word and the real checklist count, for example `Working 3/7`.
pub fn compact_task_header_label(phase: &str, todos: Option<(usize, usize)>) -> String {
    let phase = clean_inline(phase);
    let progress = match todos {
        Some((done, total)) if total > 0 => format!("{done}/{total}"),
        _ => String::new(),
    };
    if phase.is_empty() {
        return progress;
    }
    if progress.is_empty() {
        phase
    } else {
        format!("{phase} {progress}")
    }
}

// ---------------------------------------------------------------------------
// SUBAGENTS block (subagents.ts)
// ---------------------------------------------------------------------------

/// The state a child's latest recorded tool event proves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubagentActivityState {
    Running,
    Completed,
    Failed,
}

impl SubagentActivityState {
    fn glyph(self) -> &'static str {
        match self {
            Self::Running => "⠋",
            Self::Completed => "✓",
            Self::Failed => "✗",
        }
    }
}

/// The child session fields the rail reads, mirroring the TS SubagentSession.
///
/// `created_at_ms`/`updated_at_ms` and the `last_*` activity fields are
/// absent on the Rust wire today: `WireSession` carries no timestamps and the
/// client never retains a child transcript. `from_wire` fills what exists and
/// leaves the rest honestly absent, so the card renders its two-row form.
#[derive(Clone, Debug, Default)]
pub struct RailSubagent {
    pub id: String,
    pub title: Option<String>,
    pub model: Option<String>,
    pub status: Option<String>,
    pub created_at_ms: Option<i64>,
    pub updated_at_ms: Option<i64>,
    pub last_event_type: Option<String>,
    pub last_tool: Option<String>,
    pub last_target: Option<String>,
    pub last_state: Option<SubagentActivityState>,
}

impl RailSubagent {
    /// The honest wire projection: identity, title, model, status and nothing
    /// else, because the wire carries nothing else.
    pub fn from_wire(session: &crate::protocol::WireSession) -> Self {
        Self {
            id: session.id.clone(),
            title: session.title.clone(),
            model: Some(session.model.clone()).filter(|m| !m.is_empty()),
            status: Some(session.status.clone()).filter(|s| !s.is_empty()),
            ..Self::default()
        }
    }
}

/// The children of a session exactly as the TS rail reads them
/// (workspace.ts:13639-13649): sessions whose parentId is the focused one.
pub fn child_subagents(
    sessions: &[crate::protocol::WireSession],
    session_id: &str,
) -> Vec<RailSubagent> {
    sessions
        .iter()
        .filter(|session| session.parent_id.as_deref() == Some(session_id))
        .map(RailSubagent::from_wire)
        .collect()
}

/// The activity state a child proves, or None when it proves none - exactly
/// the TS subagentActivityState: a stated state wins, a started event with no
/// result yet is running, a result is completed, and a bare tool name with no
/// event type is not enough because the state would then be a guess.
pub fn subagent_activity_state(entry: &RailSubagent) -> Option<SubagentActivityState> {
    if let Some(state) = entry.last_state {
        return Some(state);
    }
    match entry
        .last_event_type
        .as_deref()
        .unwrap_or("")
        .trim()
        .to_lowercase()
        .as_str()
    {
        "tool.started" => Some(SubagentActivityState::Running),
        "tool.result" => Some(SubagentActivityState::Completed),
        _ => None,
    }
}

/// One activity line exactly the TS subagentActivityLine, only when the
/// child's transcript proves both a tool and its state.
pub fn subagent_activity_line(
    entry: &RailSubagent,
    width: usize,
    symbols: &Symbols,
) -> Option<String> {
    let tool = sanitize_text(&strip_ansi(entry.last_tool.as_deref().unwrap_or("")))
        .trim()
        .to_string();
    let state = subagent_activity_state(entry)?;
    if tool.is_empty() {
        return None;
    }
    let target_raw = sanitize_text(&strip_ansi(entry.last_target.as_deref().unwrap_or("")));
    let target = target_raw
        .split('\n')
        .next()
        .unwrap_or("")
        .trim()
        .to_string();
    let line = if target.is_empty() {
        format!("  {} {}", state.glyph(), tool)
    } else {
        format!("  {} {} {}", state.glyph(), tool, target)
    };
    Some(fit(&line, width.max(1), symbols))
}

/// The rows one child card costs exactly the TS subagentCardRows: title,
/// state, and the activity line when the child really reports one.
pub fn subagent_card_rows(entry: &RailSubagent, symbols: &Symbols) -> usize {
    if subagent_activity_line(entry, 1, symbols).is_none() {
        2
    } else {
        3
    }
}

/// The word the rail prints for a child state, exactly the TS
/// subagentStateWord. Failure and cancellation keep their own words rather
/// than being folded into done, because "done" over a failed child would be
/// a lie.
pub fn subagent_state_word(status: Option<&str>) -> &'static str {
    match status.unwrap_or("").to_lowercase().as_str() {
        "running" => "running",
        "queued" => "queued",
        "paused" => "paused",
        "stopping" => "stopping",
        "failed" | "error" => "failed",
        "cancelled" | "canceled" => "cancelled",
        _ => "done",
    }
}

/// A single session's reported state is not a result. The workbench can
/// return to idle on a budget limit, and unknown leaves the outcome open.
/// Share this projection between the full card and its compact heading.
fn singleton_state_word(status: Option<&str>) -> &'static str {
    let raw = status.unwrap_or_default();
    match subagent_state_word(status) {
        "done" if raw.eq_ignore_ascii_case("idle") => "idle",
        "done" if !raw.eq_ignore_ascii_case("done") && !raw.eq_ignore_ascii_case("completed") => {
            "unknown"
        }
        word => word,
    }
}

/// Elapsed seconds measured from the child's own timestamps, exactly the TS
/// subagentDurationSeconds: a running child measures to the supplied clock, a
/// finished one to its last recorded update, and missing timestamps yield
/// None rather than a number the rail would have had to guess.
pub fn subagent_duration_seconds(entry: &RailSubagent, now_ms: Option<i64>) -> Option<u64> {
    let started = entry.created_at_ms?;
    let running = subagent_state_word(entry.status.as_deref()) == "running";
    let ended = if running {
        now_ms?
    } else {
        entry.updated_at_ms?
    };
    if ended < started {
        return None;
    }
    Some(((ended - started) as f64 / 1000.0).floor() as u64)
}

/// Exactly the TS formatSubagentDuration.
pub fn format_subagent_duration(seconds: u64) -> String {
    if seconds < 60 {
        return format!("{seconds}s");
    }
    let minutes = seconds / 60;
    let rest = seconds % 60;
    if rest == 0 {
        format!("{minutes}m")
    } else {
        format!("{minutes}m {rest}s")
    }
}

fn subagent_title_row(entry: &RailSubagent, width: usize, symbols: &Symbols) -> String {
    let title = sanitize_text(&strip_ansi(entry.title.as_deref().unwrap_or("")))
        .trim()
        .to_string();
    let model = sanitize_text(&strip_ansi(entry.model.as_deref().unwrap_or("")))
        .trim()
        .to_string();
    let name = if title.is_empty() {
        entry.id.chars().take(8).collect::<String>()
    } else {
        title
    };
    let row = if model.is_empty() {
        format!("▸ {name}")
    } else {
        format!("▸ {name} · {model}")
    };
    fit(&row, width, symbols)
}

fn subagent_state_row(
    entry: &RailSubagent,
    state: &str,
    width: usize,
    now_ms: Option<i64>,
    symbols: &Symbols,
) -> String {
    let seconds = subagent_duration_seconds(entry, now_ms);
    let row = match seconds {
        Some(value) => format!("  {state} · {}", format_subagent_duration(value)),
        None => format!("  {state}"),
    };
    fit(&row, width, symbols)
}

fn subagent_card(
    entry: &RailSubagent,
    state: &str,
    width: usize,
    now_ms: Option<i64>,
    symbols: &Symbols,
) -> Vec<String> {
    let mut rows = vec![
        subagent_title_row(entry, width, symbols),
        subagent_state_row(entry, state, width, now_ms, symbols),
    ];
    if let Some(activity) = subagent_activity_line(entry, width, symbols) {
        rows.push(activity);
    }
    rows
}

/// The fixed-width SUBAGENTS block exactly the TS subagentRailLines: heading,
/// one card per real child, then an explicit count of the children the budget
/// hid. Every card reaches its title and state before any card gains an
/// activity row, and a card is never cut between its title and its state.
pub fn subagent_rail_lines(
    entries: &[RailSubagent],
    width: usize,
    maximum_rows: usize,
    now_ms: Option<i64>,
    symbols: &Symbols,
) -> Vec<String> {
    let width = width.max(1);
    if entries.is_empty() || maximum_rows < 1 {
        return Vec::new();
    }
    let mut rows = vec![fit(&format!("SUBAGENTS {}", entries.len()), width, symbols)];
    let entry_budget = maximum_rows - 1;
    if entry_budget < 1 {
        return rows;
    }
    let cards: Vec<Vec<String>> = entries
        .iter()
        .map(|entry| {
            let state = if entries.len() == 1 {
                singleton_state_word(entry.status.as_deref())
            } else {
                subagent_state_word(entry.status.as_deref())
            };
            subagent_card(entry, state, width, now_ms, symbols)
        })
        .collect();
    let full: usize = cards.iter().map(|card| card.len()).sum();
    if full <= entry_budget {
        for card in &cards {
            rows.extend(card.iter().cloned());
        }
        return rows;
    }
    // Every card reaches its title and state before any card gains an
    // activity row, so the block never spends a row on a tool line while
    // another child is still unlisted.
    let base = entries.len() * 2;
    if base <= entry_budget {
        let mut extra = entry_budget - base;
        for card in &cards {
            rows.push(card[0].clone());
            rows.push(card[1].clone());
            if card.len() == 3 && extra > 0 {
                rows.push(card[2].clone());
                extra -= 1;
            }
        }
        return rows;
    }
    // Not every child fits: one row is reserved for the explicit hidden
    // count, and a card is never cut between its title and its state.
    let room = entry_budget.saturating_sub(1);
    let mut used = 0usize;
    let mut shown = 0usize;
    for card in &cards {
        if used + 2 > room {
            break;
        }
        rows.push(card[0].clone());
        rows.push(card[1].clone());
        used += 2;
        if card.len() == 3 && used < room {
            rows.push(card[2].clone());
            used += 1;
        }
        shown += 1;
    }
    rows.push(fit(
        &format!("+{} more", entries.len() - shown),
        width,
        symbols,
    ));
    rows
}

// ---------------------------------------------------------------------------
// Subagent activity derivation (workspace.ts:2170-2249)
// ---------------------------------------------------------------------------

/// Redact secrets exactly the intent of the TS redactToolDetail
/// (run-activity.ts:11-40). The Rust regex crate has no backreferences, so
/// the private-key block matches any END line of the same shape rather than
/// the opening label repeated - a strictly wider redaction, never a narrower
/// one.
pub fn redact_tool_detail(value: &str) -> String {
    static KEY_BLOCK: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
            r"(?i)-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----[\s\S]*?(?:-----END [A-Z0-9 ]*PRIVATE KEY-----|$)",
        )
        .unwrap()
    });
    static TOKENS: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"\b(?:sk-[A-Za-z0-9_-]{12,}|gh[pousr]_[A-Za-z0-9_]{12,}|xox[baprs]-[A-Za-z0-9-]{12,})\b").unwrap()
    });
    static ASSIGNMENT: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
            r#"(?i)\b((?:api[_-]?key|private[_-]?key|access[_-]?token|refresh[_-]?token|token|credential|secret|password|authorization)(?:\\?["'])?\s*[:=]\s*)(?:"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|[^\s,;&}]+)"#,
        )
        .unwrap()
    });
    // Authorization headers carry a scheme before the credential. The
    // generic assignment branch used to mask only the scheme word, leaving
    // the token after it in plain text; mask the whole field value first,
    // stopping at a closing quote so a JSON neighbour stays readable.
    static AUTHORIZATION: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
            r#"(?i)\b(authorization(?:\\?["'])?\s*[:=]\s*)(?:"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|[^\r\n]*)"#,
        )
        .unwrap()
    });
    static BEARER: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(?i)\bBearer\s+[A-Za-z0-9._~+/-]+=*").unwrap()
    });
    static QUERY: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(?i)([?&](?:api[_-]?key|private[_-]?key|token|secret|password)=)[^&\s]+")
            .unwrap()
    });
    let key_block = &*KEY_BLOCK;
    let tokens = &*TOKENS;
    let assignment = &*ASSIGNMENT;
    let authorization = &*AUTHORIZATION;
    let bearer = &*BEARER;
    let query = &*QUERY;
    let mut text = strip_ansi(value);
    text = key_block
        .replace_all(&text, "[redacted private key block]")
        .into_owned();
    // The TS splits on newlines, sanitizes per line, and rejoins - control
    // characters never survive into the rail.
    text = text
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .split('\n')
        .map(sanitize_text)
        .collect::<Vec<_>>()
        .join("\n");
    text = tokens.replace_all(&text, "[redacted]").into_owned();
    text = authorization.replace_all(&text, "$1[redacted]").into_owned();
    text = assignment.replace_all(&text, "$1[redacted]").into_owned();
    text = bearer.replace_all(&text, "Bearer [redacted]").into_owned();
    query.replace_all(&text, "$1[redacted]").into_owned()
}

const TOOL_PATH_KEYS: [&str; 6] = ["path", "file_path", "filename", "file", "uri", "target_file"];
const TOOL_COMMAND_KEYS: [&str; 3] = ["command", "cmd", "script"];

fn tool_argument_text<'a>(args: Option<&'a serde_json::Value>, keys: &[&str]) -> Option<&'a str> {
    let record = args?.as_object()?;
    for key in keys {
        if let Some(value) = record.get(*key).and_then(|v| v.as_str()) {
            return Some(value);
        }
    }
    None
}

/// The recorded path, else the recorded command, of a tool call - exactly the
/// TS toolActivityTarget.
fn tool_activity_target(args: Option<&serde_json::Value>) -> Option<String> {
    if let Some(path) = tool_argument_text(args, &TOOL_PATH_KEYS) {
        let line = redact_tool_detail(path)
            .split('\n')
            .next()
            .unwrap_or("")
            .trim()
            .to_string();
        return Some(line).filter(|s| !s.is_empty());
    }
    let command = tool_argument_text(args, &TOOL_COMMAND_KEYS)?;
    let line = redact_tool_detail(command)
        .split('\n')
        .next()
        .unwrap_or("")
        .trim()
        .to_string();
    Some(line).filter(|s| !s.is_empty())
}

/// A tool result that reports its own failure exactly the TS toolResultFailed.
pub(crate) fn tool_result_failed(payload: Option<&serde_json::Value>) -> bool {
    let Some(payload) = payload else { return false };
    if payload.get("isError").and_then(|v| v.as_bool()) == Some(true) {
        return true;
    }
    if payload
        .get("result")
        .and_then(|r| r.get("isError"))
        .and_then(|v| v.as_bool())
        == Some(true)
    {
        return true;
    }
    let status = payload
        .get("status")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_lowercase();
    status == "failed" || status == "error"
}

/// The latest real tool event in a child's own transcript exactly the TS
/// subagentActivityFromEvents, or None. A result event usually carries no
/// arguments of its own, so its target is recovered from the started event
/// with the same call id.
///
/// NOTE (honest omission): the Rust client retains only the focused session's
/// transcript, so no caller can currently pass a child's rows. The function is
/// correct and tested for the day child transcripts arrive on the wire; it is
/// never fed parent events, because that would report work the rail cannot
/// see.
pub fn subagent_activity_from_events(
    rows: &[TranscriptRow],
) -> Option<(String, String, Option<String>, SubagentActivityState)> {
    if rows.is_empty() {
        return None;
    }
    let tool_events: Vec<&TranscriptRow> = rows
        .iter()
        .filter(|row| {
            row.kind == "tool"
                && (row.wire_type == "tool.started" || row.wire_type == "tool.result")
        })
        .collect();
    let latest = tool_events.last()?;
    let payload = latest.payload.as_ref();
    let tool = payload
        .and_then(|p| p.get("tool"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if tool.is_empty() {
        return None;
    }
    let call_id = payload
        .and_then(|p| p.get("callId"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let mut started: Option<&TranscriptRow> = None;
    if latest.wire_type == "tool.started" {
        started = Some(latest);
    } else if !call_id.is_empty() {
        for event in tool_events.iter().rev() {
            if event.wire_type == "tool.started"
                && event
                    .payload
                    .as_ref()
                    .and_then(|p| p.get("callId"))
                    .and_then(|v| v.as_str())
                    == Some(call_id)
            {
                started = Some(event);
                break;
            }
        }
    }
    let args = payload
        .and_then(|p| p.get("arguments"))
        .filter(|v| v.is_object())
        .or_else(|| {
            started
                .and_then(|row| row.payload.as_ref())
                .and_then(|p| p.get("arguments"))
                .filter(|v| v.is_object())
        });
    let target = tool_activity_target(args);
    let state = if latest.wire_type == "tool.started" {
        SubagentActivityState::Running
    } else if tool_result_failed(payload) {
        SubagentActivityState::Failed
    } else {
        SubagentActivityState::Completed
    };
    Some((latest.wire_type.clone(), tool, target, state))
}

// ---------------------------------------------------------------------------
// RUN receipt (workspace.ts runSummaryFromEvents + run-timeline.ts)
// ---------------------------------------------------------------------------

/// How a settled run ended, as the run's own terminal event reported it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunOutcome {
    Done,
    Failed,
    Cancelled,
}

impl RunOutcome {
    pub fn word(self) -> &'static str {
        match self {
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }
}

/// The measured cost of one settled run exactly the TS RunSummary: every
/// field optional because every field is measured, and None prints as `n/a`
/// rather than a zero that would read as a measurement.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RunSummary {
    pub outcome: Option<RunOutcome>,
    pub ms: Option<u64>,
    pub tokens: Option<u64>,
    pub tools: Option<u64>,
    pub files: Option<u64>,
    pub tests: Option<bool>, // true = passed, false = failed
}

/// The minimal event shape the receipt derivation reads. Converts from both
/// `TranscriptRow` (retained state) and `WireTranscriptEvent` (the raw stream
/// before the skip filter), so the integrator can feed either.
#[derive(Clone, Copy)]
pub struct RailEvent<'a> {
    pub kind: &'a str,
    pub wire_type: &'a str,
    pub run_id: Option<&'a str>,
    pub at: &'a str,
    pub payload: Option<&'a serde_json::Value>,
}

impl<'a> From<&'a TranscriptRow> for RailEvent<'a> {
    fn from(row: &'a TranscriptRow) -> Self {
        Self {
            kind: &row.kind,
            wire_type: &row.wire_type,
            run_id: row.run_id.as_deref(),
            at: &row.at,
            payload: row.payload.as_ref(),
        }
    }
}

impl<'a> From<&'a WireTranscriptEvent> for RailEvent<'a> {
    fn from(event: &'a WireTranscriptEvent) -> Self {
        Self {
            kind: &event.kind,
            wire_type: event.event_type.as_deref().unwrap_or(""),
            run_id: event.run_id.as_deref(),
            at: &event.at,
            payload: event.payload.as_ref(),
        }
    }
}

/// How a tool result text states a test outcome exactly the TS
/// runTestsVerdict, or None when it does not. Only an explicit report counts:
/// a runner that prints neither word leaves the metric unmeasured.
pub fn run_tests_verdict(text: &str) -> Option<bool> {
    static COUNTED: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(?i)\b(\d+)\s+(?:tests?\s+)?(?:failed|failing)\b").unwrap()
    });
    static FAIL_WORD: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"\bFAIL\b").unwrap());
    static FAILED: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(?i)\b(?:tests?\s+)?(?:failed|failing)\b").unwrap()
    });
    static ALL_PASSED: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"(?i)\ball\s+tests?\s+passed\b").unwrap());
    static N_PASSED: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"\b\d+\s+(?:tests?\s+)?passed\b").unwrap());
    static PASS_WORD: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"\bPASS\b").unwrap());
    let value = sanitize_text(&strip_ansi(text));
    if let Some(caps) = COUNTED.captures(&value) {
        if caps
            .get(1)
            .and_then(|m| m.as_str().parse::<u64>().ok())
            .unwrap_or(0)
            > 0
        {
            return Some(false);
        }
    }
    if FAIL_WORD.is_match(&value) {
        return Some(false);
    }
    if FAILED.is_match(&value) {
        return Some(false);
    }
    if ALL_PASSED.is_match(&value) {
        return Some(true);
    }
    if N_PASSED.is_match(&value) {
        return Some(true);
    }
    if PASS_WORD.is_match(&value) {
        return Some(true);
    }
    None
}

/// Terminal run statuses exactly the TS TERMINAL_RUN_STATUSES map.
fn terminal_run_status(status: &str) -> Option<RunOutcome> {
    match status.to_lowercase().as_str() {
        "idle" | "done" | "completed" => Some(RunOutcome::Done),
        "failed" | "error" => Some(RunOutcome::Failed),
        "cancelled" | "canceled" | "stopped" => Some(RunOutcome::Cancelled),
        _ => None,
    }
}

/// Write and edit tool kinds exactly the TS isFileWriteTool: the card-kind
/// verbs plus any namespaced tool whose last name token is write/edit/patch.
fn is_file_write_tool(tool_name: &str) -> bool {
    let key = tool_name.trim().to_lowercase();
    // The TS TOOL_CARD_KINDS write/edit entries (workspace.ts:11690-11705).
    if matches!(
        key.as_str(),
        "write"
            | "write_file"
            | "create_file"
            | "edit"
            | "edit_file"
            | "replace_in_file"
            | "str_replace"
            | "apply_patch"
    ) {
        return true;
    }
    // A namespaced tool keeps its operation as the last token, for example
    // void_workspace_write, so a write is counted even when the name is not
    // one of the bare verbs the card map knows.
    let operation = key
        .split(|ch: char| !ch.is_ascii_alphanumeric())
        .filter(|part| !part.is_empty())
        .last();
    matches!(operation, Some("write") | Some("edit") | Some("patch"))
}

/// Extract recorded text output exactly the TS toolOutputText.
pub(crate) fn tool_output_text(value: &serde_json::Value) -> Vec<String> {
    if let Some(text) = value.as_str() {
        return vec![text.to_string()];
    }
    if let Some(items) = value.as_array() {
        return items.iter().flat_map(tool_output_text).collect();
    }
    let Some(record) = value.as_object() else {
        return Vec::new();
    };
    if let Some(content) = record.get("content").and_then(|v| v.as_array()) {
        let texts: Vec<String> = content
            .iter()
            .filter_map(|block| {
                block
                    .as_object()
                    .and_then(|item| item.get("text"))
                    .and_then(|v| v.as_str())
                    .map(str::to_string)
            })
            .collect();
        if !texts.is_empty() {
            return texts;
        }
    }
    ["stdout", "output", "text", "message", "stderr"]
        .iter()
        .filter_map(|key| record.get(*key).and_then(|v| v.as_str()))
        .map(str::to_string)
        .collect()
}

/// The receipt for the run a conversation just finished exactly the TS
/// runSummaryFromEvents, or None when the run has not settled.
///
/// The window is the events that carry the session's current run id. A window
/// whose first event is not the run's own user message is incomplete (the
/// view trims its oldest events), so the counts are left unmeasured instead
/// of being understated.
///
/// WIRE NOTE: over `state.transcript` rows this can never produce a summary,
/// because run.status and usage events never become rows. Feed raw wire
/// events retained ahead of the skip filter; the function itself is faithful.
pub fn run_summary_from_events(events: &[RailEvent], run_id: Option<&str>) -> Option<RunSummary> {
    let run_id = run_id.filter(|id| !id.is_empty())?;
    let window: Vec<&RailEvent> = events
        .iter()
        .filter(|event| event.run_id == Some(run_id))
        .collect();
    if window.is_empty() {
        return None;
    }
    let mut outcome: Option<RunOutcome> = None;
    for event in &window {
        if event.wire_type != "run.status" {
            continue;
        }
        let status = event
            .payload
            .and_then(|p| p.get("status"))
            .and_then(|v| v.as_str())
            .and_then(terminal_run_status);
        if status.is_some() {
            outcome = status;
        }
    }
    let outcome = outcome?;
    let started_at = parse_iso_ms(window.first()?.at);
    let settled_at = parse_iso_ms(window.last()?.at);
    let ms = match (started_at, settled_at) {
        (Some(start), Some(end)) if end >= start => Some((end - start) as u64),
        _ => None,
    };
    // A complete window starts with the prompt that opened the run. Anything
    // else means the oldest events were trimmed, so a count would be a floor
    // presented as a total.
    let complete = window.first()?.kind == "user";
    if !complete {
        return Some(RunSummary {
            outcome: Some(outcome),
            ms,
            ..RunSummary::default()
        });
    }
    let mut tokens: u64 = 0;
    let mut token_records = 0usize;
    let mut tools: u64 = 0;
    let mut paths: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut tests: Option<bool> = None;
    for event in &window {
        if event.kind == "usage" {
            // The harness reviewer spends on its own account after the turn
            // settles, so its usage is a separate record and not part of this
            // run's cost.
            let Some(payload) = event.payload else {
                continue;
            };
            if payload.get("source").and_then(|v| v.as_str()) == Some("harness") {
                continue;
            }
            let total = payload
                .get("total_tokens")
                .and_then(|v| v.as_u64());
            if let Some(total) = total {
                tokens += total;
                token_records += 1;
            }
            continue;
        }
        if event.kind != "tool" {
            continue;
        }
        if event.wire_type == "tool.started" {
            tools += 1;
            let tool_name = event
                .payload
                .and_then(|p| p.get("tool"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if !is_file_write_tool(tool_name) {
                continue;
            }
            let args = event.payload.and_then(|p| p.get("arguments"));
            if let Some(path) = tool_argument_text(args, &TOOL_PATH_KEYS) {
                let line = redact_tool_detail(path)
                    .split('\n')
                    .next()
                    .unwrap_or("")
                    .trim()
                    .to_string();
                if !line.is_empty() {
                    paths.insert(line);
                }
            }
            continue;
        }
        if event.wire_type != "tool.result" {
            continue;
        }
        let text = event
            .payload
            .and_then(|p| p.get("result"))
            .map(|result| tool_output_text(result).join("\n"))
            .unwrap_or_default();
        if let Some(verdict) = run_tests_verdict(&text) {
            tests = Some(verdict);
        }
    }
    Some(RunSummary {
        outcome: Some(outcome),
        ms,
        tokens: if token_records == 0 { None } else { Some(tokens) },
        tools: Some(tools),
        files: Some(paths.len() as u64),
        tests,
    })
}

/// A measured duration exactly the TS formatDuration: words, never the bar
/// alone; undefined is named, not blanked.
pub fn format_run_duration(ms: Option<u64>) -> Option<String> {
    let ms = ms?;
    if ms < 1000 {
        return Some(format!("{ms}ms"));
    }
    if ms < 60000 {
        // JS: Math.round(ms/100)/10 printed as a number - 2 prints as "2",
        // never "2.0".
        let tenths = (ms as f64 / 100.0).round() as u64;
        if tenths % 10 == 0 {
            return Some(format!("{}s", tenths / 10));
        }
        return Some(format!("{}.{}s", tenths / 10, tenths % 10));
    }
    let minutes = ms / 60000;
    let seconds = ((ms - minutes * 60000) as f64 / 1000.0).round() as u64;
    Some(format!("{minutes}m {seconds}s"))
}

fn summary_metric(label: &str, value: Option<String>) -> String {
    format!("{} {}", label, value.as_deref().unwrap_or("n/a"))
}

/// The RUN card exactly the TS runSummaryLines: a heading, then one measured
/// metric per row.
pub fn run_summary_lines(summary: &RunSummary, width: usize, symbols: &Symbols) -> Vec<String> {
    if width == 0 {
        return Vec::new();
    }
    // The outcome is the receipt itself: a summary without one is not a
    // receipt, and printing "done" would fabricate the one fact that matters.
    let Some(outcome) = summary.outcome.map(|o| o.word()) else {
        return Vec::new();
    };
    let rows = [
        format!("RUN {outcome}"),
        summary_metric("time", format_run_duration(summary.ms)),
        summary_metric("tokens", summary.tokens.map(|t| t.to_string())),
        summary_metric("tools", summary.tools.map(|t| t.to_string())),
        summary_metric("files", summary.files.map(|f| f.to_string())),
        summary_metric(
            "tests",
            summary
                .tests
                .map(|passed| if passed { "passed" } else { "failed" }.to_string()),
        ),
    ];
    rows.iter()
        .map(|row| fit(&sanitize_text(row), width, symbols))
        .collect()
}

/// The one-line receipt exactly the TS runSummaryRow, for the header slot
/// after the run settles.
pub fn run_summary_row(summary: &RunSummary, width: usize, symbols: &Symbols) -> String {
    let Some(outcome) = summary.outcome.map(|o| o.word()) else {
        return String::new();
    };
    let parts = [
        format!("RUN {outcome}"),
        summary_metric("time", format_run_duration(summary.ms)),
        summary_metric("tok", summary.tokens.map(|t| t.to_string())),
        summary_metric("tools", summary.tools.map(|t| t.to_string())),
        summary_metric("files", summary.files.map(|f| f.to_string())),
        summary_metric(
            "tests",
            summary
                .tests
                .map(|passed| if passed { "passed" } else { "failed" }.to_string()),
        ),
    ];
    fit(&sanitize_text(&parts.join(" · ")), width, symbols)
}

// ---------------------------------------------------------------------------
// Approval countdown (workspace.ts:820-940)
// ---------------------------------------------------------------------------

/// The window in which a hold is announced as about to close.
pub const EXPIRY_WARNING_SECONDS: u64 = 60;

/// How long a hold can still be answered, in seconds, or None when it has no
/// deadline - exactly the TS holdSecondsLeft. A hold without an expiry is a
/// hold whose deadline the server did not send; printing a countdown for it
/// would invent a number the terminal was never given.
pub fn hold_seconds_left(expires_at_ms: Option<u64>, now_ms: u64) -> Option<u64> {
    let expires = expires_at_ms?;
    let left = expires as i64 - now_ms as i64;
    Some(((left as f64) / 1000.0).round().max(0.0) as u64)
}

/// The trailing countdown on an approval row exactly the TS expirySuffix: a
/// hold with no deadline says so in a word, and a hold already past its
/// deadline says EXPIRED, because "0s left" reads like a value that is about
/// to change.
pub fn expiry_suffix(expires_at_ms: Option<u64>, now_ms: u64) -> String {
    match hold_seconds_left(expires_at_ms, now_ms) {
        None => "no deadline | ".to_string(),
        Some(0) => "EXPIRED | ".to_string(),
        Some(left) => format!("{left}s left | "),
    }
}

// ---------------------------------------------------------------------------
// Composer rail tone (workspace.ts:2593-2613)
// ---------------------------------------------------------------------------

/// The rail tone exactly the TS composerRailTone: an unanswered approval
/// outranks a failed run, a failed run outranks the focus accent, and an idle
/// rail stays muted. A tone is decoration; the label and the hint already say
/// the same thing in words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ComposerRailTone {
    Warning,
    Error,
    Accent,
    Muted,
}

pub fn composer_rail_tone(approval: bool, failed: bool, focused: bool) -> ComposerRailTone {
    if approval {
        return ComposerRailTone::Warning;
    }
    if failed {
        return ComposerRailTone::Error;
    }
    if focused {
        return ComposerRailTone::Accent;
    }
    ComposerRailTone::Muted
}

// ---------------------------------------------------------------------------
// The rail itself (workspace.ts chatRailLines:2261-2360)
// ---------------------------------------------------------------------------

/// The fixed right column of the Chat body exactly the TS chatRailLines:
/// TODO first, SUBAGENTS second, then the settled run's receipt.
///
/// The blocks share a fixed budget. The receipt is a fixed six row card, so
/// it is shown whole or not at all. The checklist and the child cards keep a
/// heading plus one real row each before anything else grows, then the rest
/// is handed out one row at a time in block order. A rule separates the
/// blocks.
pub struct ChatRailInput<'a> {
    pub todos: &'a [TodoItem],
    pub subagents: &'a [RailSubagent],
    pub run_summary: Option<&'a RunSummary>,
    pub width: usize,
    pub height: usize,
    pub now_ms: Option<i64>,
    pub indicator: Option<&'a str>,
}

/// Only an allocated, complete receipt may displace a decorative rule.
/// A settled run can also be present but yield its space to live work.
#[derive(Default)]
pub struct ChatRail {
    pub rows: Vec<String>,
    pub has_receipt: bool,
    pub(crate) released_brand_rows: usize,
    pub(crate) compact_child: Option<CompactChild>,
}

/// A single child's identity and status must survive together. Keep the
/// projection from the same input as the regular rail: its tail may already
/// be truncated before the renderer knows the final body height.
pub(crate) struct CompactChild {
    heading_with_state: String,
    title: String,
    state: String,
}

impl ChatRail {
    pub(crate) fn painted_row(&self, index: usize, height: usize) -> Option<&str> {
        if let Some(child) = &self.compact_child {
            // Keep both TODO rows. At five rows omit only the internal
            // divider; at four put the state in the static heading.
            match (height, index) {
                (4, 2) => return Some(&child.heading_with_state),
                (5, 2) => return Some("SUBAGENTS 1"),
                (4 | 5, 3) => return Some(&child.title),
                (5, 4) => return Some(&child.state),
                _ => {}
            }
        }
        self.rows.get(index).map(String::as_str)
    }
}

/// Try the compact wordmark for plain chat only when the entire settled
/// receipt would fit in the freed rows. Keep live-work rail priority and
/// every already-fitted receipt on the existing layout.
pub(crate) fn chat_rail_with_receipt_budget(
    input: &ChatRailInput,
    symbols: &Symbols,
    brand_rows: usize,
) -> ChatRail {
    let normal = chat_rail_lines(input, symbols);
    if brand_rows == 0
        || input.height == 0
        || normal.has_receipt
        || !input.todos.is_empty() || !input.subagents.is_empty()
        || !input.run_summary.is_some_and(|summary| summary.outcome == Some(RunOutcome::Done))
    {
        return normal;
    }
    let mut compact = chat_rail_lines(
        &ChatRailInput { height: input.height + brand_rows, ..*input }, symbols,
    );
    if !compact.has_receipt {
        return normal;
    }
    compact.released_brand_rows = brand_rows;
    compact
}

pub fn chat_rail_lines(input: &ChatRailInput, symbols: &Symbols) -> ChatRail {
    let width = input.width.max(1);
    let maximum = input.height;
    if maximum < 1 {
        return ChatRail::default();
    }
    let has_todos = !input.todos.is_empty();
    let has_subagents = !input.subagents.is_empty();
    let has_summary = input.run_summary.is_some();
    // A block that cannot reach a heading and one real row is dropped whole
    // rather than printed as a heading with nothing under it.
    enum BlockKey {
        Todo,
        Sub,
        Run,
    }
    struct Block {
        key: BlockKey,
        need: usize,
        floor: usize,
    }
    let mut blocks: Vec<Block> = Vec::new();
    if has_todos {
        blocks.push(Block {
            key: BlockKey::Todo,
            need: input.todos.len() + 1,
            floor: 2,
        });
    }
    if has_subagents {
        // Each child keeps a title and a state row; its activity row is
        // counted only when the child really reports one, so the budget asks
        // for the rows the rail will print and no more.
        let need = input
            .subagents
            .iter()
            .map(|entry| subagent_card_rows(entry, symbols))
            .sum::<usize>()
            + 1;
        blocks.push(Block {
            key: BlockKey::Sub,
            need,
            floor: 3,
        });
    }
    if has_summary {
        blocks.push(Block {
            key: BlockKey::Run,
            need: 6,
            floor: 6,
        });
    }
    let shown: Vec<&Block> = blocks.iter().filter(|block| block.floor <= maximum).collect();
    if shown.is_empty() {
        return ChatRail::default();
    }
    let separators = shown.len().saturating_sub(1);
    let available = maximum.saturating_sub(separators);
    // The receipt is reserved first, but only when the other blocks still
    // keep their floor afterwards: the live work outranks its receipt.
    let floors: Vec<usize> = shown
        .iter()
        .map(|block| block.need.min(block.floor))
        .collect();
    let mut summary_rows = 0usize;
    if has_summary {
        let others: usize = floors[..floors.len() - 1].iter().sum();
        if available.saturating_sub(others) >= 6 {
            summary_rows = 6;
        }
    }
    let mut granted = floors.clone();
    if summary_rows > 0 {
        let last = granted.len() - 1;
        granted[last] = summary_rows;
    }
    let open = if summary_rows > 0 {
        granted.len() - 1
    } else {
        granted.len()
    };
    let mut left = available.saturating_sub(granted[..open].iter().sum::<usize>());
    if summary_rows > 0 {
        left = left.saturating_sub(summary_rows);
    }
    // Round robin in block order: every block reaches its floor first, then
    // each takes one row per pass. Nothing is starved and nothing overruns
    // its own need, so a short checklist never hides the whole subagent
    // block.
    while left > 0 {
        let mut handed = false;
        for index in 0..open {
            if left == 0 {
                break;
            }
            if granted[index] >= shown[index].need {
                continue;
            }
            granted[index] += 1;
            left -= 1;
            handed = true;
        }
        if !handed {
            break;
        }
    }
    let mut rows: Vec<String> = Vec::new();
    let mut has_receipt = false;
    let rule = fit(&"─".repeat(width), width, symbols);
    for (index, block) in shown.iter().enumerate() {
        let budget = granted[index];
        if budget == 0 {
            continue;
        }
        match block.key {
            BlockKey::Todo => {
                rows.extend(todo_rail_lines(
                    input.todos,
                    width,
                    budget,
                    input.indicator,
                    symbols,
                ));
            }
            BlockKey::Sub => {
                if !rows.is_empty() {
                    rows.push(rule.clone());
                }
                rows.extend(subagent_rail_lines(
                    input.subagents,
                    width,
                    budget,
                    input.now_ms,
                    symbols,
                ));
            }
            BlockKey::Run => {
                if summary_rows > 0 {
                    if !rows.is_empty() {
                        rows.push(rule.clone());
                    }
                    if let Some(summary) = input.run_summary {
                        let receipt = run_summary_lines(summary, width, symbols);
                        has_receipt = receipt.len() == summary_rows
                            && rows.len() + receipt.len() <= maximum;
                        rows.extend(receipt);
                    }
                }
            }
        }
    }
    rows.truncate(maximum);
    let compact_child = match input.subagents {
        [child] if input.todos.len() == 1 && !has_receipt && maximum >= 4 => {
            let state = singleton_state_word(child.status.as_deref());
            let sep = if symbols.ascii { "-" } else { "·" };
            Some(CompactChild {
                heading_with_state: format!("SUBAGENTS 1 {sep} {state}"),
                title: subagent_title_row(child, width, symbols),
                state: format!("  {state}"),
            })
        }
        _ => None,
    };
    ChatRail { rows, has_receipt, released_brand_rows: 0, compact_child }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::UNICODE_SYMBOLS;

    fn symbols() -> &'static Symbols {
        &UNICODE_SYMBOLS
    }

    fn row(seq: u64, kind: &str, wire_type: &str, text: &str) -> TranscriptRow {
        TranscriptRow {
            seq,
            kind: kind.to_string(),
            text: text.to_string(),
            wire_type: wire_type.to_string(),
            at: String::new(),
            run_id: None,
            payload: None,
            payload_capped: false,
        }
    }

    fn todo(text: &str, done: bool, status: Option<TodoStatus>) -> TodoItem {
        TodoItem {
            done,
            text: text.to_string(),
            status,
        }
    }

    // -- gauge ---------------------------------------------------------------

    #[test]
    fn progress_bar_proportions() {
        // Half done in ten cells: five filled, the head, four empty.
        assert_eq!(todo_progress_bar(1, 2, 10), "━━━━━╸────");
        // Nothing started: no head.
        assert_eq!(todo_progress_bar(0, 3, 6), "──────");
        // Finished: no head, the bar closes.
        assert_eq!(todo_progress_bar(3, 3, 6), "━━━━━━");
        // A zero-width or empty checklist draws nothing.
        assert_eq!(todo_progress_bar(1, 2, 0), "");
        assert_eq!(todo_progress_bar(1, 0, 8), "");
    }

    #[test]
    fn progress_bar_head_never_reaches_last_column() {
        // 9/10 in 10 cells would fill nine, and the head takes the tenth.
        let bar = todo_progress_bar(9, 10, 10);
        assert_eq!(bar.chars().count(), 10);
        assert!(bar.contains('╸'));
        assert!(!bar.ends_with('━'));
    }

    // -- todo block ------------------------------------------------------------

    #[test]
    fn todo_rail_full_block() {
        let todos = vec![
            todo("first", true, Some(TodoStatus::Completed)),
            todo("second", false, Some(TodoStatus::InProgress)),
            todo("third", false, Some(TodoStatus::Pending)),
        ];
        let rows = todo_rail_lines(&todos, 30, 4, None, symbols());
        assert_eq!(rows.len(), 4);
        assert!(rows[0].starts_with("TODO 1/3"));
        assert!(rows[0].contains('━') || rows[0].contains('─'));
        assert_eq!(rows[1], "[x] ✓ first");
        assert_eq!(rows[2], "[~] second");
        assert_eq!(rows[3], "[ ] third");
    }

    #[test]
    fn todo_rail_indicator_rides_in_progress_row() {
        let todos = vec![todo("working", false, Some(TodoStatus::InProgress))];
        let rows = todo_rail_lines(&todos, 30, 2, Some("⠋"), symbols());
        assert_eq!(rows[1], "[ ] ⠋ working");
    }

    #[test]
    fn todo_rail_hidden_count_is_explicit() {
        let todos: Vec<TodoItem> = (0..6)
            .map(|i| todo(&format!("task {i}"), false, None))
            .collect();
        // budget 4: heading + 2 items + the count row.
        let rows = todo_rail_lines(&todos, 30, 4, None, symbols());
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[3], "+4 more");
    }

    #[test]
    fn todo_rail_empty_or_zero_budget_renders_nothing() {
        assert!(todo_rail_lines(&[], 30, 5, None, symbols()).is_empty());
        let todos = vec![todo("x", false, None)];
        assert!(todo_rail_lines(&todos, 30, 0, None, symbols()).is_empty());
    }

    #[test]
    fn todo_rail_width_is_respected() {
        let todos = vec![todo(
            "a very long task description that will not fit the rail",
            false,
            None,
        )];
        let rows = todo_rail_lines(&todos, 12, 2, None, symbols());
        for row in &rows {
            assert!(row.chars().count() <= 12, "row overflow: {row:?}");
        }
    }

    // -- structured payload ----------------------------------------------------

    #[test]
    fn structured_payload_parses() {
        let payload = serde_json::json!({
            "items": [
                {"text": "alpha", "status": "completed"},
                {"text": "beta", "status": "in_progress"},
            ]
        });
        let items = todo_items_from_event_payload(&payload).unwrap();
        assert_eq!(items.len(), 2);
        assert!(items[0].done);
        assert_eq!(items[1].status, Some(TodoStatus::InProgress));
    }

    #[test]
    fn structured_payload_fails_closed() {
        // One bad row rejects the whole event.
        let bad = serde_json::json!({
            "items": [
                {"text": "alpha", "status": "completed"},
                {"text": "beta", "status": "bogus"},
            ]
        });
        assert!(todo_items_from_event_payload(&bad).is_none());
        // Unknown keys reject.
        let keys = serde_json::json!({"items": [{"text": "x", "status": "pending", "extra": 1}]});
        assert!(todo_items_from_event_payload(&keys).is_none());
        // Over the item cap rejects.
        let many: Vec<serde_json::Value> = (0..51)
            .map(|_| serde_json::json!({"text": "x", "status": "pending"}))
            .collect();
        let over = serde_json::json!({"items": many});
        assert!(todo_items_from_event_payload(&over).is_none());
    }

    // -- transcript derivation ---------------------------------------------------

    #[test]
    fn transcript_structured_todos_win_over_markdown() {
        let mut structured_row = row(2, "tool", "todo.updated", "");
        structured_row.payload = Some(serde_json::json!({
            "items": [{"text": "structured task", "status": "pending"}]
        }));
        structured_row.run_id = Some("r1".to_string());
        let mut assistant = row(3, "assistant", "message.completed", "- [ ] markdown task");
        assistant.run_id = Some("r1".to_string());
        let rows = vec![
            row(1, "user", "", "do things"),
            structured_row,
            assistant,
        ];
        let todos = todos_from_transcript(&rows);
        // Same run: the structured record owns it, markdown may not speak.
        assert_eq!(todos.len(), 1);
        assert_eq!(todos[0].text, "structured task");
    }

    #[test]
    fn transcript_markdown_fallback_when_no_structured() {
        let rows = vec![
            row(1, "user", "", "do things"),
            row(2, "assistant", "message.completed", "plan:\n- [ ] alpha\n- [x] beta"),
        ];
        let todos = todos_from_transcript(&rows);
        assert_eq!(todos.len(), 2);
        assert!(!todos[0].done);
        assert!(todos[1].done);
    }

    #[test]
    fn transcript_user_message_resets_checklist() {
        let rows = vec![
            row(1, "assistant", "message.completed", "- [ ] alpha"),
            row(2, "user", "", "new prompt"),
        ];
        assert!(todos_from_transcript(&rows).is_empty());
    }

    #[test]
    fn markdown_extraction_skips_code_fences() {
        let text = "```\n- [ ] inside fence\n```\n- [ ] outside";
        let todos = extract_todos_from_text(text);
        assert_eq!(todos.len(), 1);
        assert_eq!(todos[0].text, "outside");
    }

    // -- task headers ------------------------------------------------------------

    #[test]
    fn task_header_composes_parts() {
        let label = task_header_label(
            "Working",
            Some("fix the bug"),
            Some((3, 7)),
            Some(12.7),
            Some(8),
            Some("42"),
        );
        assert!(label.starts_with("Working · fix the bug · "));
        assert!(label.contains("3/7"));
        assert!(label.contains("12s"));
        assert!(label.ends_with("tok/s 42"));
    }

    #[test]
    fn task_header_omits_absent_parts() {
        let label = task_header_label("Working", None, None, None, None, None);
        assert_eq!(label, "Working");
    }

    #[test]
    fn compact_header_shape() {
        assert_eq!(compact_task_header_label("Working", Some((3, 7))), "Working 3/7");
        assert_eq!(compact_task_header_label("Working", None), "Working");
        assert_eq!(compact_task_header_label("", Some((1, 2))), "1/2");
    }

    // -- subagents ---------------------------------------------------------------

    fn subagent(id: &str, title: Option<&str>, status: &str) -> RailSubagent {
        RailSubagent {
            id: id.to_string(),
            title: title.map(str::to_string),
            status: Some(status.to_string()),
            ..RailSubagent::default()
        }
    }

    #[test]
    fn state_words_match_ts() {
        assert_eq!(subagent_state_word(Some("running")), "running");
        assert_eq!(subagent_state_word(Some("error")), "failed");
        assert_eq!(subagent_state_word(Some("canceled")), "cancelled");
        assert_eq!(subagent_state_word(Some("idle")), "done");
        assert_eq!(subagent_state_word(None), "done");
    }

    #[test]
    fn duration_format_matches_ts() {
        assert_eq!(format_subagent_duration(45), "45s");
        assert_eq!(format_subagent_duration(60), "1m");
        assert_eq!(format_subagent_duration(75), "1m 15s");
    }

    #[test]
    fn wire_child_card_is_two_honest_rows() {
        // The wire carries no timestamps and no child transcript: the card is
        // a title and a state, nothing fabricated.
        let child = subagent("abcdef123456", Some("researcher"), "running");
        assert_eq!(subagent_card_rows(&child, symbols()), 2);
        let rows = subagent_rail_lines(&[child], 30, 3, None, symbols());
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0], "SUBAGENTS 1");
        assert_eq!(rows[1], "▸ researcher");
        assert_eq!(rows[2], "  running");
    }

    #[test]
    fn untitled_child_uses_id_prefix() {
        let child = subagent("abcdef123456", None, "idle");
        let rows = subagent_rail_lines(&[child], 30, 3, None, symbols());
        assert_eq!(rows[1], "▸ abcdef12");
    }

    #[test]
    fn activity_line_only_when_proven() {
        let mut child = subagent("abcdef12", Some("worker"), "running");
        child.last_tool = Some("edit".to_string());
        child.last_event_type = Some("tool.started".to_string());
        child.last_target = Some("src/main.rs".to_string());
        assert_eq!(subagent_card_rows(&child, symbols()), 3);
        let rows = subagent_rail_lines(&[child], 30, 4, None, symbols());
        assert_eq!(rows.len(), 4);
        assert!(rows[3].contains('⠋'));
        assert!(rows[3].contains("edit src/main.rs"));
    }

    #[test]
    fn duration_measured_from_own_timestamps() {
        let mut child = subagent("x", None, "running");
        child.created_at_ms = Some(10_000);
        assert_eq!(subagent_duration_seconds(&child, Some(70_000)), Some(60));
        // A finished child measures to its own update, not the clock.
        child.status = Some("idle".to_string());
        child.updated_at_ms = Some(40_000);
        assert_eq!(subagent_duration_seconds(&child, Some(99_000)), Some(30));
        // Missing timestamps: no number is guessed.
        let bare = subagent("y", None, "running");
        assert_eq!(subagent_duration_seconds(&bare, Some(99_000)), None);
    }

    #[test]
    fn subagent_hidden_count_is_explicit() {
        let children: Vec<RailSubagent> = (0..5)
            .map(|i| subagent(&format!("child-{i}"), Some(&format!("w{i}")), "running"))
            .collect();
        // budget 4: heading + one card (2 rows) + hidden count.
        let rows = subagent_rail_lines(&children, 30, 4, None, symbols());
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0], "SUBAGENTS 5");
        assert_eq!(rows[3], "+4 more");
    }

    #[test]
    fn subagent_activity_from_events_reads_latest_tool() {
        let mut started = row(1, "tool", "tool.started", "");
        started.payload = Some(serde_json::json!({
            "tool": "edit",
            "callId": "c1",
            "arguments": {"path": "src/a.rs"}
        }));
        let mut result = row(2, "tool", "tool.result", "");
        result.payload = Some(serde_json::json!({"tool": "edit", "callId": "c1"}));
        let rows = vec![started, result];
        let (wire_type, tool, target, state) = subagent_activity_from_events(&rows).unwrap();
        assert_eq!(wire_type, "tool.result");
        assert_eq!(tool, "edit");
        // The result carries no arguments; the target is recovered from the
        // started event with the same call id.
        assert_eq!(target.as_deref(), Some("src/a.rs"));
        assert_eq!(state, SubagentActivityState::Completed);
    }

    #[test]
    fn subagent_activity_failure_is_proven() {
        let mut result = row(1, "tool", "tool.result", "");
        result.payload = Some(serde_json::json!({"tool": "bash", "isError": true}));
        let (_, _, _, state) = subagent_activity_from_events(&[result]).unwrap();
        assert_eq!(state, SubagentActivityState::Failed);
    }

    // -- run receipt -------------------------------------------------------------

    fn rail_event<'a>(
        kind: &'a str,
        wire_type: &'a str,
        run_id: Option<&'a str>,
        at: &'a str,
        payload: Option<&'a serde_json::Value>,
    ) -> RailEvent<'a> {
        RailEvent {
            kind,
            wire_type,
            run_id,
            at,
            payload,
        }
    }

    fn sample_run_events() -> (Vec<serde_json::Value>, Vec<RailEvent<'static>>) {
        // Payloads must outlive the events; build owned values first.
        let user_payload = serde_json::json!(null);
        let usage_payload = serde_json::json!({"total_tokens": 1500});
        let tool_started = serde_json::json!({"tool": "edit", "arguments": {"path": "src/a.rs"}});
        let bash_started = serde_json::json!({"tool": "bash", "arguments": {"command": "cargo test"}});
        let tool_result = serde_json::json!({"result": {"stdout": "test result: ok. 12 passed"}});
        let status = serde_json::json!({"status": "done"});
        let payloads = vec![
            user_payload,
            usage_payload,
            tool_started,
            bash_started,
            tool_result,
            status,
        ];
        let events = vec![
            rail_event("user", "", Some("r1"), "2026-12-11T10:00:00Z", None),
            rail_event("usage", "", Some("r1"), "2026-12-11T10:00:05Z", None),
            rail_event("tool", "tool.started", Some("r1"), "2026-12-11T10:00:06Z", None),
            rail_event("tool", "tool.started", Some("r1"), "2026-12-11T10:00:07Z", None),
            rail_event("tool", "tool.result", Some("r1"), "2026-12-11T10:00:09Z", None),
            rail_event("assistant", "run.status", Some("r1"), "2026-12-11T10:00:10Z", None),
        ];
        (payloads, events)
    }

    #[test]
    fn run_summary_measures_the_settled_run() {
        let (payloads, mut events) = sample_run_events();
        // Rewire payloads onto the events (kept separate for lifetimes).
        let events_with_payloads: Vec<RailEvent> = vec![
            RailEvent { payload: None, ..events.remove(0) },
            RailEvent { payload: Some(&payloads[1]), ..events.remove(0) },
            RailEvent { payload: Some(&payloads[2]), ..events.remove(0) },
            RailEvent { payload: Some(&payloads[3]), ..events.remove(0) },
            RailEvent { payload: Some(&payloads[4]), ..events.remove(0) },
            RailEvent { payload: Some(&payloads[5]), ..events.remove(0) },
        ];
        let summary = run_summary_from_events(&events_with_payloads, Some("r1")).unwrap();
        assert_eq!(summary.outcome, Some(RunOutcome::Done));
        assert_eq!(summary.ms, Some(10_000));
        assert_eq!(summary.tokens, Some(1500));
        assert_eq!(summary.tools, Some(2));
        assert_eq!(summary.files, Some(1));
        assert_eq!(summary.tests, Some(true));
    }

    #[test]
    fn run_summary_absent_without_terminal_status() {
        let events = vec![rail_event("user", "", Some("r1"), "2026-12-11T10:00:00Z", None)];
        assert!(run_summary_from_events(&events, Some("r1")).is_none());
        assert!(run_summary_from_events(&events, None).is_none());
        assert!(run_summary_from_events(&events, Some("other")).is_none());
    }

    #[test]
    fn run_summary_incomplete_window_hides_counts() {
        let status = serde_json::json!({"status": "failed"});
        // The window's first event is not the run's user message: the view
        // was trimmed, so counts would be a floor presented as a total.
        let events = vec![
            RailEvent {
                kind: "tool",
                wire_type: "tool.started",
                run_id: Some("r1"),
                at: "2026-12-11T10:00:00Z",
                payload: None,
            },
            RailEvent {
                kind: "assistant",
                wire_type: "run.status",
                run_id: Some("r1"),
                at: "2026-12-11T10:00:05Z",
                payload: Some(&status),
            },
        ];
        let summary = run_summary_from_events(&events, Some("r1")).unwrap();
        assert_eq!(summary.outcome, Some(RunOutcome::Failed));
        assert_eq!(summary.ms, Some(5000));
        assert_eq!(summary.tools, None);
        assert_eq!(summary.tokens, None);
    }

    #[test]
    fn tests_verdict_exact_reports_only() {
        assert_eq!(run_tests_verdict("12 passed"), Some(true));
        assert_eq!(run_tests_verdict("all tests passed"), Some(true));
        assert_eq!(run_tests_verdict("2 failed"), Some(false));
        assert_eq!(run_tests_verdict("FAIL src/x.rs"), Some(false));
        // A quiet exit is unmeasured, never assumed.
        assert_eq!(run_tests_verdict("build finished"), None);
    }

    #[test]
    fn file_write_tool_kinds() {
        assert!(is_file_write_tool("write"));
        assert!(is_file_write_tool("apply_patch"));
        assert!(is_file_write_tool("void_workspace_write"));
        assert!(is_file_write_tool("mcp__server__edit"));
        assert!(!is_file_write_tool("bash"));
        assert!(!is_file_write_tool("read"));
    }

    #[test]
    fn duration_format_matches_run_timeline() {
        assert_eq!(format_run_duration(Some(500)).as_deref(), Some("500ms"));
        assert_eq!(format_run_duration(Some(2000)).as_deref(), Some("2s"));
        assert_eq!(format_run_duration(Some(2350)).as_deref(), Some("2.4s"));
        assert_eq!(format_run_duration(Some(90_000)).as_deref(), Some("1m 30s"));
        assert_eq!(format_run_duration(None), None);
    }

    #[test]
    fn run_card_is_six_named_rows() {
        let summary = RunSummary {
            outcome: Some(RunOutcome::Done),
            ms: Some(10_000),
            tokens: Some(1500),
            tools: Some(2),
            files: Some(1),
            tests: Some(true),
        };
        let rows = run_summary_lines(&summary, 30, symbols());
        assert_eq!(rows.len(), 6);
        assert_eq!(rows[0], "RUN done");
        assert_eq!(rows[1], "time 10s");
        assert_eq!(rows[2], "tokens 1500");
        assert_eq!(rows[3], "tools 2");
        assert_eq!(rows[4], "files 1");
        assert_eq!(rows[5], "tests passed");
    }

    #[test]
    fn run_card_names_missing_metrics_na() {
        let summary = RunSummary {
            outcome: Some(RunOutcome::Failed),
            ..RunSummary::default()
        };
        let rows = run_summary_lines(&summary, 30, symbols());
        assert_eq!(rows[0], "RUN failed");
        assert_eq!(rows[1], "time n/a");
        assert_eq!(rows[5], "tests n/a");
    }

    // -- approvals ---------------------------------------------------------------

    #[test]
    fn hold_countdown_semantics() {
        assert_eq!(hold_seconds_left(Some(70_000), 10_000), Some(60));
        assert_eq!(hold_seconds_left(Some(5_000), 10_000), Some(0));
        assert_eq!(hold_seconds_left(None, 10_000), None);
        assert_eq!(expiry_suffix(Some(70_000), 10_000), "60s left | ");
        assert_eq!(expiry_suffix(Some(5_000), 10_000), "EXPIRED | ");
        assert_eq!(expiry_suffix(None, 10_000), "no deadline | ");
    }

    // -- rail tone -----------------------------------------------------------------

    #[test]
    fn rail_tone_priority() {
        assert_eq!(
            composer_rail_tone(true, true, true),
            ComposerRailTone::Warning
        );
        assert_eq!(composer_rail_tone(false, true, true), ComposerRailTone::Error);
        assert_eq!(composer_rail_tone(false, false, true), ComposerRailTone::Accent);
        assert_eq!(composer_rail_tone(false, false, false), ComposerRailTone::Muted);
    }

    // -- the rail allocator ----------------------------------------------------------

    #[test]
    fn rail_empty_when_nothing_to_carry() {
        let input = ChatRailInput {
            todos: &[],
            subagents: &[],
            run_summary: None,
            width: 30,
            height: 20,
            now_ms: None,
            indicator: None,
        };
        assert!(chat_rail_lines(&input, symbols()).rows.is_empty());
    }

    #[test]
    fn rail_zero_height_renders_nothing() {
        let todos = vec![todo("x", false, None)];
        let input = ChatRailInput {
            todos: &todos,
            subagents: &[],
            run_summary: None,
            width: 30,
            height: 0,
            now_ms: None,
            indicator: None,
        };
        assert!(chat_rail_lines(&input, symbols()).rows.is_empty());
    }

    #[test]
    fn rail_drops_block_that_cannot_reach_floor() {
        // Height 1: the todo block floor is 2, so nothing renders rather than
        // a heading with nothing under it.
        let todos = vec![todo("x", false, None)];
        let input = ChatRailInput {
            todos: &todos,
            subagents: &[],
            run_summary: None,
            width: 30,
            height: 1,
            now_ms: None,
            indicator: None,
        };
        assert!(chat_rail_lines(&input, symbols()).rows.is_empty());
    }

    #[test]
    fn rail_block_order_and_separator() {
        let todos = vec![todo("task", false, None)];
        let children = vec![subagent("kid1", Some("worker"), "running")];
        let summary = RunSummary {
            outcome: Some(RunOutcome::Done),
            ms: Some(5000),
            tokens: None,
            tools: Some(1),
            files: Some(1),
            tests: None,
        };
        let input = ChatRailInput {
            todos: &todos,
            subagents: &children,
            run_summary: Some(&summary),
            width: 30,
            height: 20,
            now_ms: None,
            indicator: None,
        };
        let ChatRail { rows, has_receipt, .. } = chat_rail_lines(&input, symbols());
        assert!(has_receipt);
        // Order: TODO rows, rule, SUBAGENTS rows, rule, RUN rows.
        let todo_at = rows.iter().position(|r| r.starts_with("TODO")).unwrap();
        let sub_at = rows.iter().position(|r| r.starts_with("SUBAGENTS")).unwrap();
        let run_at = rows.iter().position(|r| r.starts_with("RUN")).unwrap();
        assert!(todo_at < sub_at && sub_at < run_at);
        // Two separators between three blocks.
        let rules = rows
            .iter()
            .filter(|r| !r.is_empty() && r.chars().all(|ch| ch == '─'))
            .count();
        assert_eq!(rules, 2);
        // The receipt is shown whole or not at all.
        assert_eq!(rows.len() - run_at, 6);
    }

    #[test]
    fn singleton_child_retains_its_reported_state_when_the_board_grows() {
        let tasks = [todo("review", false, None)];
        for (status, expected) in [
            (Some("unknown"), "unknown"), (Some("idle"), "idle"), (None, "unknown"),
            (Some(""), "unknown"), (Some("unrecognized"), "unknown"),
            (Some("IDLE"), "idle"), (Some("done"), "done"), (Some("completed"), "done"),
            (Some("error"), "failed"), (Some("canceled"), "cancelled"),
            (Some("running"), "running"), (Some("paused"), "paused"),
            (Some("queued"), "queued"), (Some("stopping"), "stopping"),
        ] {
            let child = RailSubagent { status: status.map(str::to_owned), ..Default::default() };
            for count in [1, 0] {
                let panel = chat_rail_lines(&ChatRailInput {
                    todos: &tasks[..count], subagents: std::slice::from_ref(&child),
                    run_summary: None, width: 26, height: 6, now_ms: None, indicator: None,
                }, symbols());
                for height in [4, 5, 6] {
                    let row = if count == 0 || height == 4 { 2 } else { height - 1 };
                    let label = panel.painted_row(row, height).unwrap().trim();
                    assert_eq!(label.split_whitespace().last(), Some(expected),
                        "status={status:?}, todos={count}, rows={height}, label={label}");
                }
            }
        }
    }

    #[test]
    fn singleton_child_never_compacts_a_different_board_or_a_granted_receipt() {
        let tasks = [todo("SUBAGENTS 1", false, None), todo("more", false, None)];
        let kids = [subagent("a", Some("TODO 0/1"), "running"), subagent("b", None, "failed")];
        let summary = RunSummary { outcome: Some(RunOutcome::Done), ..Default::default() };
        for (n, m, height) in [(0, 1, 5), (1, 0, 5), (1, 2, 5), (2, 1, 5), (2, 2, 6), (1, 1, 13)] {
            let panel = chat_rail_lines(&ChatRailInput {
                todos: &tasks[..n], subagents: &kids[..m], run_summary: Some(&summary),
                width: 26, height, now_ms: None, indicator: None,
            }, symbols());
            assert_eq!(panel.has_receipt, height == 13);
            for painted in [4, 5] {
                for index in 0..painted {
                    assert_eq!(panel.painted_row(index, painted), panel.rows.get(index).map(String::as_str));
                }
            }
        }
    }

    #[test]
    fn rail_round_robin_growth() {
        // A short checklist never hides the subagent block: with height 8,
        // todo floor 2 + sub floor 3 = 5, separator 1, left 2 handed round
        // robin - todo first, then sub.
        let todos: Vec<TodoItem> = (0..5).map(|i| todo(&format!("t{i}"), false, None)).collect();
        let children: Vec<RailSubagent> = (0..3)
            .map(|i| subagent(&format!("k{i}"), Some(&format!("w{i}")), "running"))
            .collect();
        let input = ChatRailInput {
            todos: &todos,
            subagents: &children,
            run_summary: None,
            width: 30,
            height: 8,
            now_ms: None,
            indicator: None,
        };
        let rows = chat_rail_lines(&input, symbols()).rows;
        assert!(rows.len() <= 8);
        assert!(rows.iter().any(|r| r.starts_with("TODO")));
        assert!(rows.iter().any(|r| r.starts_with("SUBAGENTS")));
        // Both blocks present means the separator is too.
        assert!(rows.iter().any(|r| r.chars().all(|ch| ch == '─') && !r.is_empty()));
    }

    #[test]
    fn rail_receipt_yield_to_live_work() {
        // Height 9: todo floor 2 + sub floor 3 + separator×2 = 7; receipt
        // needs 6 more rows but only 2 remain - the receipt is dropped whole
        // rather than cut.
        let todos = vec![todo("task", false, None)];
        let children = vec![subagent("kid1", Some("worker"), "running")];
        let summary = RunSummary {
            outcome: Some(RunOutcome::Done),
            ..RunSummary::default()
        };
        let input = ChatRailInput {
            todos: &todos,
            subagents: &children,
            run_summary: Some(&summary),
            width: 30,
            height: 9,
            now_ms: None,
            indicator: None,
        };
        let ChatRail { rows, has_receipt, .. } = chat_rail_lines(&input, symbols());
        assert!(!has_receipt);
        assert!(!rows.iter().any(|r| r.starts_with("RUN")));
    }

    #[test]
    fn child_subagents_filter_matches_parent() {
        let sessions = vec![
            crate::protocol::WireSession {
                id: "parent".to_string(),
                workspace: "w".to_string(),
                model: "m".to_string(),
                title: None,
                run_id: None,
                archived: None,
                pinned: None,
                tags: None,
                status: "running".to_string(),
                provider: None,
                continuation_count: 0,
                run_token_count: 0,
                project: None,
                agent: None,
                parent_id: None,
            },
            crate::protocol::WireSession {
                id: "child".to_string(),
                workspace: "w".to_string(),
                model: "m".to_string(),
                title: Some("researcher".to_string()),
                run_id: None,
                archived: None,
                pinned: None,
                tags: None,
                status: "running".to_string(),
                provider: None,
                continuation_count: 0,
                run_token_count: 0,
                project: None,
                agent: None,
                parent_id: Some("parent".to_string()),
            },
        ];
        let children = child_subagents(&sessions, "parent");
        assert_eq!(children.len(), 1);
        assert_eq!(children[0].id, "child");
        assert!(child_subagents(&sessions, "child").is_empty());
    }

    #[test]
    fn redaction_hides_secret_shapes() {
        let redacted = redact_tool_detail("token=sk-abcdefghijklmnop");
        assert!(!redacted.contains("sk-abcdefghijklmnop"));
        let bearer = redact_tool_detail("Bearer abcdefghijklmnop");
        assert_eq!(bearer, "Bearer [redacted]");
        // A scheme prefix must never survive as the visible value: the
        // generic assignment branch masks only the scheme word, so an
        // Authorization field is masked whole before it runs.
        let basic = redact_tool_detail("Authorization: Basic dXNlcjpwYXNz");
        assert!(!basic.contains("dXNlcjpwYXNz"), "{basic}");
        let bearer_header = redact_tool_detail("Authorization: Bearer abc.def");
        assert!(!bearer_header.contains("abc.def"), "{bearer_header}");
        let digest = redact_tool_detail("Authorization: Digest username=\"u\", response=\"secret\"");
        assert!(!digest.contains("secret"), "{digest}");
        let json = redact_tool_detail("{\"authorization\": \"Basic abc\", \"trace\": \"keep\"}");
        assert!(!json.contains("Basic abc"), "{json}");
        assert!(json.contains("keep"), "a JSON neighbour stays readable: {json}");
        let plain = redact_tool_detail("X-Trace: keep");
        assert_eq!(plain, "X-Trace: keep", "non-auth headers are untouched");
    }
}
