//! NIB, the animated NOMO pet.
//!
//! This module is a dependency-free Rust port of the pure animation and text
//! portion of `packages/cli/src/tui/pet.ts`. The TypeScript module is the
//! specification: pose generation, state precedence, captions, reaction text,
//! animation cadences and frame measurements are intentionally the same
//! algorithms rather than lookalikes.
//!
//! The four TypeScript invariants are preserved. Every pose is a pure function
//! of a frame counter; the sprite is plain text without colour or a graphics
//! protocol; state is derived only from observed run signals, never elapsed
//! time; and the silhouette itself reports the phase of the run. `error` and
//! `cancelled` never animate, while `done` performs its short sparkle once and
//! then returns to the settled frame.
//!
//! Scope split from the TypeScript file: this port covers the pure pet model,
//! sprite atlas, caption, perch rows, mini row and reaction line. Terminal
//! image escapes, workspace preference persistence, splash/card helpers and
//! header/dock/bubble placement are integration or persistence concerns and
//! are deliberately not reproduced here. Width accounting mirrors the small
//! range table in TypeScript `layout.ts`, because exact TypeScript parity is
//! the contract for this module; it does not use the wider `unicode-width`
//! table used by `render.rs`.

// ---------------------------------------------------------------------------
// Public constants and state types
// ---------------------------------------------------------------------------

/// Sprite width in terminal cells. Exactly the TypeScript `PET_WIDTH`.
pub const PET_WIDTH: usize = 9;

/// Sprite height in rows. Exactly the TypeScript `PET_HEIGHT`.
pub const PET_HEIGHT: usize = 5;

/// Rows a full perch needs: the sprite plus its caption row. Exactly the
/// TypeScript `PET_PERCH_ROWS`.
pub const PET_PERCH_ROWS: usize = PET_HEIGHT + 1;

/// Cells the one-line mini pet needs: the mark, a gap and the longest short
/// word. Exactly the TypeScript `PET_MINI_WIDTH`.
pub const PET_MINI_WIDTH: usize = 3 + 1 + 7;

/// The shared workspace motion budget. Exactly `MOTION_TICK_MS` from
/// TypeScript `motion.ts`: one animation tick every 100 ms.
pub const MOTION_TICK_MS: u64 = 100;

/// One border breathe step for a pending approval, in milliseconds. Exactly
/// the TypeScript `PET_APPROVAL_BREATHE_MS`.
pub const PET_APPROVAL_BREATHE_MS: u64 = 1200;

/// The longest reaction line, in cells. Exactly the TypeScript
/// `PET_REACTION_MAX_WIDTH`; longer facts are truncated by `pet_reaction`.
pub const PET_REACTION_MAX_WIDTH: usize = 40;

/// Ticks per approval breathe step: twelve ticks are the 1200 ms cadence.
const BREATHE_TICKS: u64 = PET_APPROVAL_BREATHE_MS / MOTION_TICK_MS;
/// Ticks a waiting face holds before it swaps.
const WAITING_HOLD_TICKS: u64 = 5;
/// Ticks the tool mark holds before it swaps.
const TOOL_HOLD_TICKS: u64 = 2;
/// The full two-step typing cycle.
const TOOL_CYCLE: u64 = TOOL_HOLD_TICKS * 2;
/// Steps in the streaming cycle: the star row and the bounce share it.
const STREAMING_CYCLE: u64 = 7;
/// The bound on the atlas period scan. Every animating state repeats inside
/// it, exactly as in TypeScript.
const PET_ATLAS_MAX_STEPS: usize = 240;

/// The nine lifecycle states drawn by NIB.
///
/// Exactly the TypeScript `PetState` union, in declaration order. The order is
/// also the order of [`PET_WORDS`] and [`PET_SHORTS`].
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum PetState {
    /// No active run signal.
    Idle,
    /// The run is queued, paused, or active with nothing in flight.
    Waiting,
    /// A turn is running before any model output is visible.
    Thinking,
    /// The model is producing message deltas.
    Streaming,
    /// A real tool event or tool request is in flight.
    Tool,
    /// A human approval decision is pending.
    Approval,
    /// The run failed.
    Error,
    /// The run completed successfully.
    Done,
    /// The run was cancelled.
    Cancelled,
}

impl PetState {
    /// Every state in the TypeScript union's declaration order.
    pub const ALL: [Self; 9] = [
        Self::Idle,
        Self::Waiting,
        Self::Thinking,
        Self::Streaming,
        Self::Tool,
        Self::Approval,
        Self::Error,
        Self::Done,
        Self::Cancelled,
    ];

    /// The TypeScript state spelling, for protocol or diagnostics output.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Waiting => "waiting",
            Self::Thinking => "thinking",
            Self::Streaming => "streaming",
            Self::Tool => "tool",
            Self::Approval => "approval",
            Self::Error => "error",
            Self::Done => "done",
            Self::Cancelled => "cancelled",
        }
    }

    const fn index(self) -> usize {
        match self {
            Self::Idle => 0,
            Self::Waiting => 1,
            Self::Thinking => 2,
            Self::Streaming => 3,
            Self::Tool => 4,
            Self::Approval => 5,
            Self::Error => 6,
            Self::Done => 7,
            Self::Cancelled => 8,
        }
    }
}

/// Caption words in [`PetState`] declaration order.
///
/// Exactly the TypeScript `PET_WORD` record. Text carries the meaning so the
/// moving sprite is never the only state signal. Use [`pet_word`] rather than
/// indexing this table directly.
pub const PET_WORDS: [&str; 9] = [
    "idle",
    "waiting",
    "thinking",
    "writing",
    "tool",
    "approval",
    "error",
    "done",
    "cancelled",
];

/// Short state words in [`PetState`] declaration order.
///
/// Exactly the TypeScript `PET_SHORT` record, used by captions that do not fit
/// the long word and by the one-line mini form. Use [`pet_short`] rather than
/// indexing this table directly.
pub const PET_SHORTS: [&str; 9] = [
    "idle", "wait", "think", "write", "tool", "approve", "error", "done", "stop",
];

/// The full caption word for one state.
///
/// Exactly `PET_WORD[state]` in TypeScript.
pub const fn pet_word(state: PetState) -> &'static str {
    PET_WORDS[state.index()]
}

/// The shortened caption word for one state.
///
/// Exactly `PET_SHORT[state]` in TypeScript.
pub const fn pet_short(state: PetState) -> &'static str {
    PET_SHORTS[state.index()]
}

/// The three silhouettes NIB can occupy.
///
/// Exactly the TypeScript `PetPoseKind` union: a seated pet before output, a
/// working pet while output or a tool is active, and a closed report card for
/// a final outcome.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum PetPoseKind {
    /// Rounded, narrow body with two legs meeting at the floor.
    Sit,
    /// Square, full-width body standing on two straight legs.
    Work,
    /// Closed card with no legs, resting on a shadow line.
    Report,
}

/// The pose a state is drawn in.
///
/// Exactly the TypeScript `petPoseKind`: idle/waiting/thinking sit,
/// streaming/tool/approval work, and done/error/cancelled report.
pub const fn pet_pose_kind(state: PetState) -> PetPoseKind {
    match state {
        PetState::Idle | PetState::Waiting | PetState::Thinking => PetPoseKind::Sit,
        PetState::Streaming | PetState::Tool | PetState::Approval => PetPoseKind::Work,
        PetState::Done | PetState::Error | PetState::Cancelled => PetPoseKind::Report,
    }
}

/// Symbol presets understood by the TypeScript pet.
///
/// Exactly the TypeScript `SymbolPreset` union restricted to the data the pet
/// consumes. `Unicode` is the TypeScript default; Rust has no default
/// arguments, so callers pass the preset explicitly.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum PetSymbolPreset {
    /// Plus, dash and vertical-bar frame glyphs; the only spinner that stays
    /// inside ASCII.
    Ascii,
    /// Rounded Unicode frame glyphs and the braille spinner.
    #[default]
    Unicode,
    /// Square classic frame glyphs and the braille spinner.
    Classic,
    /// Nerd-font icon preset. The pet still uses its rounded frame and the
    /// braille spinner, exactly as TypeScript does, because the nerd spinner
    /// is outside the pet's permitted glyph ranges.
    Nerd,
}

// ---------------------------------------------------------------------------
// Run-signal state derivation
// ---------------------------------------------------------------------------

/// State derivation consumes [`crate::render::PetSignal`], the integration
/// crate's compact mirror of the TypeScript signal fields. The TypeScript
/// interface carries optional strings and booleans; `render.rs` has already
/// resolved those into booleans, a static event-type string and a separate
/// session status, so this module deliberately does not define a duplicate
/// signal type. There is no clock here on purpose.

struct PetDecision {
    state: PetState,
    #[allow(dead_code)]
    evidence: &'static str,
}

/// Map the existing run signals to one pet state and the evidence for it.
///
/// Exactly the TypeScript `petDecision` precedence: approval, tool, streaming,
/// thinking, waiting, terminal, idle. In particular a still-running session
/// waits before terminal error/cancelled/failed status is considered. The
/// TypeScript has a later unreachable `tool.result -> done` arm because an
/// earlier arm always claims `tool.result` as `tool`; that precedence quirk is
/// preserved rather than repaired, because the TypeScript file is the parity
/// specification.
fn pet_decision(signal: &crate::render::PetSignal, status: &str) -> PetDecision {
    let event_type = signal.last_event_type;
    let kind_user = signal.last_event_kind_user;
    let running = status == "running";

    if signal.approval {
        return PetDecision {
            state: PetState::Approval,
            evidence: "approval pending",
        };
    }
    if event_type == Some("tool.started") {
        return PetDecision {
            state: PetState::Tool,
            evidence: "event=tool.started",
        };
    }
    if event_type == Some("tool.result") {
        return PetDecision {
            state: PetState::Tool,
            evidence: "event=tool.result",
        };
    }
    if event_type == Some("message.completed") && signal.tool_calls_present {
        return PetDecision {
            state: PetState::Tool,
            evidence: "event=message.completed asked for tools",
        };
    }
    if event_type == Some("message.delta") {
        return PetDecision {
            state: PetState::Streaming,
            evidence: "event=message.delta",
        };
    }
    if running && event_type.is_none() {
        return PetDecision {
            state: PetState::Thinking,
            evidence: "status=running before any output",
        };
    }
    if running && event_type == Some("run.status") {
        return PetDecision {
            state: PetState::Thinking,
            evidence: "status=running at run start",
        };
    }
    if running && kind_user {
        return PetDecision {
            state: PetState::Thinking,
            evidence: "status=running after the prompt",
        };
    }
    if status == "queued" {
        return PetDecision {
            state: PetState::Waiting,
            evidence: "status=queued",
        };
    }
    if status == "paused" {
        return PetDecision {
            state: PetState::Waiting,
            evidence: "status=paused",
        };
    }
    // A run that is still active but whose last visible step is already
    // settled has nothing in flight to report, so it waits rather than
    // looking busy.
    if running {
        return PetDecision {
            state: PetState::Waiting,
            evidence: "status=running with nothing in flight",
        };
    }
    if signal.error {
        return PetDecision {
            state: PetState::Error,
            evidence: "the last event reported an error",
        };
    }
    if event_type == Some("run.error") {
        return PetDecision {
            state: PetState::Error,
            evidence: "event=run.error",
        };
    }
    if status == "failed" {
        return PetDecision {
            state: PetState::Error,
            evidence: "status=failed",
        };
    }
    if status == "cancelled" {
        return PetDecision {
            state: PetState::Cancelled,
            evidence: "status=cancelled",
        };
    }
    // An unconfirmed outcome is never reported as done.
    if status == "unknown" {
        return PetDecision {
            state: PetState::Idle,
            evidence: "status=unknown",
        };
    }
    if event_type == Some("message.completed") {
        return PetDecision {
            state: PetState::Done,
            evidence: "event=message.completed",
        };
    }
    if event_type == Some("tool.result") {
        return PetDecision {
            state: PetState::Done,
            evidence: "event=tool.result",
        };
    }
    PetDecision {
        state: PetState::Idle,
        evidence: "no run signal",
    }
}

/// Derive the pet state from observed run signals.
///
/// Exactly the exported TypeScript `petStateFrom`, adapted to the Rust
/// integration contract: `signal` is [`crate::render::PetSignal`] and `status`
/// is the session status string the TypeScript interface carried as
/// `signal.status`. The precedence is unchanged: approval, tool, streaming,
/// thinking, waiting, terminal, idle. No timestamp, duration, heartbeat or
/// inference from elapsed time is used.
pub fn pet_state_from(signal: &crate::render::PetSignal, status: &str) -> PetState {
    pet_decision(signal, status).state
}

// ---------------------------------------------------------------------------
// Width and fitting, mirrored from TypeScript layout.ts
// ---------------------------------------------------------------------------

fn cell_width(point: char) -> usize {
    let code = point as u32;
    if (0x0300..=0x036f).contains(&code)
        || (0x1ab0..=0x1aff).contains(&code)
        || (0x1dc0..=0x1dff).contains(&code)
        || (0x20d0..=0x20ff).contains(&code)
        || (0xfe00..=0xfe0f).contains(&code)
    {
        return 0;
    }
    if (0x1100..=0x115f).contains(&code)
        || (0x2e80..=0xa4cf).contains(&code)
        || (0xa960..=0xa97f).contains(&code)
        || (0xac00..=0xd7a3).contains(&code)
        || (0xf900..=0xfaff).contains(&code)
        || (0xfe10..=0xfe19).contains(&code)
        || (0xfe30..=0xfe6f).contains(&code)
        || (0xff00..=0xff60).contains(&code)
        || (0xffe0..=0xffe6).contains(&code)
        || (0x1f300..=0x1f64f).contains(&code)
        || (0x1f680..=0x1f8ff).contains(&code)
        || (0x1f900..=0x1f9ff).contains(&code)
        || (0x1fa70..=0x1faff).contains(&code)
        || (0x20000..=0x3fffd).contains(&code)
    {
        return 2;
    }
    if (0x2600..=0x27bf).contains(&code)
        || (0x1f000..=0x1f2ff).contains(&code)
        || (0x1f0a0..=0x1f0f5).contains(&code)
    {
        return 2;
    }
    1
}

fn visible_length(value: &str) -> usize {
    value.chars().map(cell_width).sum()
}

fn is_regional_indicator(point: char) -> bool {
    (0x1f1e6..=0x1f1ff).contains(&(point as u32))
}

fn is_emoji_modifier(point: char) -> bool {
    (0x1f3fb..=0x1f3ff).contains(&(point as u32))
}

/// A deliberately small grapheme approximation. Full UAX-29 segmentation is
/// not available in std; this covers the cases relevant to observable pet
/// text: combining marks, variation selectors, keycaps, emoji modifiers,
/// regional-indicator pairs and zero-width-joiner continuations. The generated
/// sprite and captions never contain multi-scalar clusters, so their output is
/// byte exact regardless.
fn graphemes(value: &str) -> Vec<String> {
    let mut clusters: Vec<String> = Vec::new();
    let mut join_next = false;
    let mut regional_run = 0usize;
    for point in value.chars() {
        if let Some(current) = clusters.last_mut() {
            if join_next
                || cell_width(point) == 0
                || is_emoji_modifier(point)
                || point == '\u{200d}'
                || (is_regional_indicator(point) && regional_run % 2 == 1)
            {
                current.push(point);
                if is_regional_indicator(point) {
                    regional_run += 1;
                } else if cell_width(point) != 0 {
                    regional_run = 0;
                }
                join_next = point == '\u{200d}';
                continue;
            }
        }
        regional_run = usize::from(is_regional_indicator(point));
        join_next = false;
        clusters.push(point.to_string());
    }
    clusters
}

/// TypeScript `fit` with right-side truncation. ANSI stripping is unnecessary
/// on every reachable pet path: reaction facts pass through `sanitize_text`
/// first, which replaces ESC with `?`, and captions/sprite content are fixed.
fn fit(value: &str, width: usize) -> String {
    if width == 0 {
        return String::new();
    }
    if visible_length(value) <= width {
        return value.to_string();
    }
    if width == 1 {
        return ".".to_string();
    }
    let mut kept = String::new();
    let mut used = 0usize;
    for point in graphemes(value) {
        let cells = visible_length(&point);
        if used + cells > width - 1 {
            break;
        }
        kept.push_str(&point);
        used += cells;
    }
    kept.push('.');
    kept
}

fn pad(value: &str, width: usize) -> String {
    let fitted = fit(value, width);
    let missing = width.saturating_sub(visible_length(&fitted));
    let mut out = fitted;
    out.push_str(&" ".repeat(missing));
    out
}

fn centered(text: &str, width: usize) -> String {
    let fitted = fit(text, width);
    let left = width
        .saturating_sub(visible_length(&fitted))
        .saturating_div(2);
    pad(&format!("{}{}", " ".repeat(left), fitted), width)
}

fn right_align(text: &str, width: usize) -> String {
    format!(
        "{}{}",
        " ".repeat(width.saturating_sub(visible_length(text))),
        text
    )
}

// ---------------------------------------------------------------------------
// Glyph sets, pose templates and the animation core
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct PetGlyphs {
    tl: &'static str,
    tr: &'static str,
    bl: &'static str,
    br: &'static str,
    h: &'static str,
    v: &'static str,
    tee: &'static str,
    mark: &'static str,
}

fn pet_glyphs(preset: PetSymbolPreset) -> PetGlyphs {
    match preset {
        PetSymbolPreset::Ascii => PetGlyphs {
            tl: "+",
            tr: "+",
            bl: "+",
            br: "+",
            h: "-",
            v: "|",
            tee: "+",
            mark: ",#,",
        },
        PetSymbolPreset::Unicode | PetSymbolPreset::Nerd => PetGlyphs {
            tl: "╭",
            tr: "╮",
            bl: "╰",
            br: "╯",
            h: "─",
            v: "│",
            tee: "┬",
            mark: "▄█▄",
        },
        PetSymbolPreset::Classic => PetGlyphs {
            tl: "┌",
            tr: "┐",
            bl: "└",
            br: "┘",
            h: "─",
            v: "│",
            tee: "┬",
            mark: "▄█▄",
        },
    }
}

const ASCII_SPINNER: [&str; 4] = ["|", "/", "-", "\\"];
const BRAILLE_SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

fn pet_spinner(preset: PetSymbolPreset) -> &'static [&'static str] {
    match preset {
        PetSymbolPreset::Ascii => &ASCII_SPINNER,
        PetSymbolPreset::Unicode | PetSymbolPreset::Classic | PetSymbolPreset::Nerd => {
            &BRAILLE_SPINNER
        }
    }
}

/// The five-row pose templates, verbatim from the TypeScript `POSE_ROWS`
/// record. Tokens: 1 to 4 are corners, `~` horizontal edge, `:` vertical edge,
/// `5` a tee carrying a leg, and `@` a content slot.
const SIT_POSE_ROWS: [&str; PET_HEIGHT] = [
    " 1~~~~~2 ",
    " :@@@@@: ",
    " :@@@@@: ",
    " 3~5~5~4 ",
    "   3~4   ",
];
const WORK_POSE_ROWS: [&str; PET_HEIGHT] = [
    "1~~~~~~~2",
    ":@@@@@@@:",
    ":@@@@@@@:",
    "3~5~~~5~4",
    "  :   :  ",
];
const REPORT_POSE_ROWS: [&str; PET_HEIGHT] = [
    " 1~~~~~2 ",
    " :@@@@@: ",
    " :@@@@@: ",
    " 3~~~~~4 ",
    "  ~~~~~  ",
];

fn pose_templates(pose: PetPoseKind) -> &'static [&'static str; PET_HEIGHT] {
    match pose {
        PetPoseKind::Sit => &SIT_POSE_ROWS,
        PetPoseKind::Work => &WORK_POSE_ROWS,
        PetPoseKind::Report => &REPORT_POSE_ROWS,
    }
}

fn expand_row(template: &str, glyphs: PetGlyphs, horizontal: &str) -> String {
    let mut row = String::new();
    for token in template.chars() {
        match token {
            '1' => row.push_str(glyphs.tl),
            '2' => row.push_str(glyphs.tr),
            '3' => row.push_str(glyphs.bl),
            '4' => row.push_str(glyphs.br),
            '5' => row.push_str(glyphs.tee),
            '~' => row.push_str(horizontal),
            ':' => row.push_str(glyphs.v),
            _ => row.push(token),
        }
    }
    row
}

fn slot_width(template: &str) -> usize {
    let Some(start) = template.find('@') else {
        return 0;
    };
    template[start..].chars().take_while(|ch| *ch == '@').count()
}

fn fill_slot(row: &str, content: &str) -> String {
    let Some(start) = row.find('@') else {
        return row.to_string();
    };
    let width = row[start..].chars().take_while(|ch| *ch == '@').count();
    let end = start + width;
    let mut out = String::with_capacity(row.len() + content.len());
    out.push_str(&row[..start]);
    out.push_str(&pad(fit(content, width).as_str(), width));
    out.push_str(&row[end..]);
    out
}

/// The idle blink: open, open, closed, open. Ported verbatim even though the
/// current TypeScript rhythm indexes the open frame through `BLINK[0]`.
const BLINK: [&str; 4] = [" o o ", " o o ", " - - ", " o o "];
const IDLE_RHYTHM: u64 = 24;

fn idle_closed(step: u64) -> bool {
    matches!(step % IDLE_RHYTHM, 3 | 9 | 15 | 16)
}

fn breathe_weight_is_heavy(step: u64) -> bool {
    matches!((step / BREATHE_TICKS) % 4, 1 | 2)
}

fn heavy_horizontal(preset: PetSymbolPreset) -> &'static str {
    match preset {
        PetSymbolPreset::Ascii => "=",
        PetSymbolPreset::Unicode | PetSymbolPreset::Classic | PetSymbolPreset::Nerd => "━",
    }
}

fn travel(position: u64, width: usize) -> String {
    let mut cells = vec!['.'; width];
    if width != 0 {
        let index = (position % width as u64) as usize;
        cells[index] = '*';
    }
    cells.into_iter().collect()
}

const IDLE_SLEEP_CYCLE: u64 = 24;
const IDLE_SLEEP_FIRST: u64 = 16;
const IDLE_SLEEP_LAST: u64 = 19;

fn idle_sleeping(state: PetState, step: u64) -> bool {
    state == PetState::Idle
        && (IDLE_SLEEP_FIRST..=IDLE_SLEEP_LAST).contains(&(step % IDLE_SLEEP_CYCLE))
}

const LISTEN_CYCLE: u64 = 20;
const LISTEN_FIRST: u64 = 12;
const LISTEN_LAST: u64 = 15;

fn listening(state: PetState, step: u64) -> bool {
    state == PetState::Waiting && (LISTEN_FIRST..=LISTEN_LAST).contains(&(step % LISTEN_CYCLE))
}

fn ear_twitch(step: u64) -> bool {
    step % 8 == 3
}

fn tail_wag(step: u64) -> bool {
    (step / 2) % 2 == 1
}

const DONE_CYCLE: u64 = 40;
/// The done flourish, verbatim from TypeScript `DONE_FLOURISH`.
const DONE_FLOURISH: [&str; 3] = [" *_* ", "  *  ", "  .  "];

fn done_flourish(step: u64) -> Option<&'static str> {
    let phase = step % DONE_CYCLE;
    if phase == 0 || phase > DONE_FLOURISH.len() as u64 {
        None
    } else {
        Some(DONE_FLOURISH[(phase - 1) as usize])
    }
}

fn work_bounce(state: PetState, step: u64) -> bool {
    if state != PetState::Streaming && state != PetState::Tool {
        return false;
    }
    let cycle = if state == PetState::Streaming {
        STREAMING_CYCLE
    } else {
        TOOL_CYCLE
    };
    step % cycle >= cycle - 2
}

fn with_cell(row: &str, index: usize, glyph: char) -> String {
    let mut cells: Vec<char> = row.chars().collect();
    if index >= cells.len() {
        return row.to_string();
    }
    cells[index] = glyph;
    cells.into_iter().collect()
}

fn listening_body(width: usize) -> String {
    pad(fit("^  _", width).as_str(), width)
}

fn sit_body(state: PetState, step: u64, width: usize) -> String {
    if idle_sleeping(state, step) {
        return centered("z", width);
    }
    if listening(state, step) {
        return listening_body(width);
    }
    let mut row = pad(fit(body_row(state, step).as_str(), width).as_str(), width);
    if width != 0 {
        if ear_twitch(step) {
            row = with_cell(&row, 0, '^');
        }
        if tail_wag(step) {
            row = with_cell(&row, width - 1, '~');
        }
    }
    row
}

fn work_face(state: PetState, step: u64, preset: PetSymbolPreset, width: usize) -> String {
    let base = pad(
        fit(eyes_row(state, step, preset, false).as_str(), width).as_str(),
        width,
    );
    if !work_bounce(state, step) {
        return base;
    }
    centered("^   ^", width)
}

fn eyes_row(state: PetState, step: u64, preset: PetSymbolPreset, sleeping: bool) -> String {
    match state {
        PetState::Idle => {
            if sleeping || idle_closed(step) {
                " - - ".to_string()
            } else {
                BLINK[0].to_string()
            }
        }
        PetState::Waiting => {
            if (step / WAITING_HOLD_TICKS) % 2 == 0 {
                " o o ".to_string()
            } else {
                " O O ".to_string()
            }
        }
        PetState::Thinking => {
            let frames = pet_spinner(preset);
            let glyph = frames[(step % frames.len() as u64) as usize];
            format!(" {} . ", glyph)
        }
        PetState::Streaming => " >   < ".to_string(),
        PetState::Tool => " =   = ".to_string(),
        PetState::Approval => " !   ! ".to_string(),
        PetState::Done => " + + ".to_string(),
        PetState::Error => " x x ".to_string(),
        PetState::Cancelled => " - - ".to_string(),
    }
}

fn body_row(state: PetState, step: u64) -> String {
    match state {
        PetState::Idle => "  .  ".to_string(),
        PetState::Waiting => "  _  ".to_string(),
        PetState::Thinking => "  .  ".to_string(),
        PetState::Streaming => travel(step, STREAMING_CYCLE as usize),
        PetState::Tool => {
            if (step / TOOL_HOLD_TICKS) % 2 == 0 {
                "  ===  ".to_string()
            } else {
                "  ###  ".to_string()
            }
        }
        PetState::Approval => "   !   ".to_string(),
        PetState::Done => done_flourish(step).unwrap_or("  _  ").to_string(),
        PetState::Error => "  !  ".to_string(),
        PetState::Cancelled => "  -  ".to_string(),
    }
}

fn pose_row_at(
    state: PetState,
    step: u64,
    preset: PetSymbolPreset,
    pose: PetPoseKind,
    index: usize,
) -> String {
    let glyphs = pet_glyphs(preset);
    let templates = pose_templates(pose);
    let content_width = slot_width(templates[1]);
    let border = if state == PetState::Approval && breathe_weight_is_heavy(step) {
        heavy_horizontal(preset)
    } else {
        glyphs.h
    };
    let horizontal = if index == 0 || index == 3 {
        border
    } else {
        glyphs.h
    };
    let row = expand_row(templates[index], glyphs, horizontal);
    if index == 1 {
        let content = if pose == PetPoseKind::Work {
            work_face(state, step, preset, content_width)
        } else {
            eyes_row(
                state,
                step,
                preset,
                pose == PetPoseKind::Sit && idle_sleeping(state, step),
            )
        };
        return fill_slot(&row, &content);
    }
    if index == 2 {
        let content = if pose == PetPoseKind::Sit {
            sit_body(state, step, content_width)
        } else {
            body_row(state, step)
        };
        return fill_slot(&row, &content);
    }
    row
}

fn pose_rows(
    state: PetState,
    step: u64,
    preset: PetSymbolPreset,
    pose: PetPoseKind,
) -> [String; PET_HEIGHT] {
    [
        pose_row_at(state, step, preset, pose, 0),
        pose_row_at(state, step, preset, pose, 1),
        pose_row_at(state, step, preset, pose, 2),
        pose_row_at(state, step, preset, pose, 3),
        pose_row_at(state, step, preset, pose, 4),
    ]
}

fn step_for(state: PetState, frame: u64) -> u64 {
    if state != PetState::Idle {
        return frame;
    }
    // floor(frame * 2 / 5), written without multiplication so very large
    // frame counters cannot overflow. The two forms are algebraically equal
    // for every unsigned integer frame.
    (frame / 5) * 2 + ((frame % 5) * 2) / 5
}

fn is_static(state: PetState) -> bool {
    matches!(state, PetState::Error | PetState::Cancelled)
}

/// A frame counter plus the user's motion switches.
///
/// Exactly the subset of TypeScript `MotionContext` the pet consumes. The pet
/// is pure in `frame`; disabling motion or requesting reduced motion freezes
/// step zero rather than degrading the drawing.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MotionContext {
    /// The workspace motion frame counter, normally one tick per 100 ms.
    pub frame: u64,
    /// `NOMO_TUI_MOTION=0` sets this false in the TypeScript product.
    pub enabled: bool,
    /// Reduced motion holds the base frame even when animation is enabled.
    pub reduced: bool,
}

impl MotionContext {
    /// Construct a motion context, exactly like TypeScript `motionContext`.
    pub const fn new(frame: u64, enabled: bool, reduced: bool) -> Self {
        Self {
            frame,
            enabled,
            reduced,
        }
    }

    /// The common animated context for a frame: enabled and not reduced.
    pub const fn animated(frame: u64) -> Self {
        Self::new(frame, true, false)
    }
}

/// The sprite for one state at one frame.
///
/// Exactly the TypeScript `PetPose` interface. `rows` always contains exactly
/// [`PET_HEIGHT`] rows, each [`PET_WIDTH`] terminal cells wide when rendered
/// with the width table used by the TypeScript TUI.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PetPose {
    /// The state represented by this sprite.
    pub state: PetState,
    /// The silhouette this state is drawn in.
    pub pose: PetPoseKind,
    /// The animation step within this state's cadence. Zero when frozen.
    pub step: u64,
    /// True when this pose changes between frames.
    pub moving: bool,
    /// Exactly five rows of nine cells each.
    pub rows: [String; PET_HEIGHT],
}

/// Render the sprite for one state at one motion frame.
///
/// Exactly the TypeScript `petPose` algorithm: `moving` is false for disabled
/// or reduced motion and always false for `error` and `cancelled`; idle maps
/// motion frames to a four-steps-per-second cadence with
/// `floor(frame * 2 / 5)`, while all other states advance one step per frame.
///
/// Rust has no default arguments, so the TypeScript optional `preset` and
/// `pose` parameters are explicit here. Pass `pet_pose_kind(state)` for the
/// normal silhouette.
pub fn pet_pose(
    state: PetState,
    frame: u64,
    motion: MotionContext,
    preset: PetSymbolPreset,
    pose: PetPoseKind,
) -> PetPose {
    let moving = motion.enabled && !motion.reduced && !is_static(state);
    let step = if moving { step_for(state, frame) } else { 0 };
    PetPose {
        state,
        pose,
        step,
        moving,
        rows: pose_rows(state, step, preset, pose),
    }
}

/// Measure one full animation cycle in animation steps.
///
/// Exactly the TypeScript `petAtlasFrameCount`: the period is measured by
/// comparing rendered frames, not declared from the cadence constants. Static
/// states report one frame. The scan is bounded at the same 240 steps and the
/// returned period is the smallest one whose every frame repeats.
///
/// The TypeScript optional `pose` and `preset` arguments are explicit in Rust.
pub fn pet_atlas_frame_count(
    state: PetState,
    pose: PetPoseKind,
    preset: PetSymbolPreset,
) -> usize {
    if is_static(state) {
        return 1;
    }
    let frames: Vec<String> = (0..PET_ATLAS_MAX_STEPS)
        .map(|step| pose_rows(state, step as u64, preset, pose).join("\n"))
        .collect();
    let window = frames.len() / 2;
    for period in 1..=window {
        let mut repeats = true;
        for index in 0..frames.len() - period {
            if frames[index] != frames[index + period] {
                repeats = false;
                break;
            }
        }
        if repeats {
            return period;
        }
    }
    PET_ATLAS_MAX_STEPS
}

/// The ordered frames of one animation cycle, for an image sprite sheet.
///
/// Exactly the TypeScript `petAtlasFrames`: each entry is the same five rows
/// the ASCII renderer draws at that animation step. This is groundwork rather
/// than a second renderer; no clock, terminal capability or file is read.
pub fn pet_atlas_frames(
    state: PetState,
    pose: PetPoseKind,
    preset: PetSymbolPreset,
) -> Vec<[String; PET_HEIGHT]> {
    let count = pet_atlas_frame_count(state, pose, preset);
    (0..count)
        .map(|step| pose_rows(state, step as u64, preset, pose))
        .collect()
}

// ---------------------------------------------------------------------------
// Captions, perch rows, mini row and reaction text
// ---------------------------------------------------------------------------

/// The caption printed beneath the sprite.
///
/// Exactly the TypeScript `petCaption`: prefer `NIB <full word>`, fall back to
/// `NIB <short word>`, and finally truncate the short form to the available
/// cells. The caption is always present so the sprite never carries meaning
/// on its own. Rust accepts an integer cell width; fractional TypeScript
/// widths have no terminal-cell meaning.
pub fn pet_caption(state: PetState, width: usize) -> String {
    let long = format!("NIB {}", pet_word(state));
    if visible_length(&long) <= width {
        return long;
    }
    let short = format!("NIB {}", pet_short(state));
    if visible_length(&short) <= width {
        return short;
    }
    fit(&short, width.max(1))
}

/// The cell width the caption wants at `room` columns.
///
/// This is exactly the `visibleLength(petCaption(...))` input used by
/// TypeScript `petLayout`: the caption is first computed at
/// `max(PET_WIDTH, room)`, then measured. Callers combine this width with
/// their own `PET_WIDTH` and available-room clamps exactly as the TypeScript
/// layout does. It is not an unconstrained ideal width, because TypeScript's
/// caption choice itself depends on the room under consideration.
pub fn pet_caption_width(state: PetState, room: usize) -> usize {
    visible_length(&pet_caption(state, room.max(PET_WIDTH)))
}

fn render_pet_rows_with(
    state: PetState,
    width: usize,
    motion: MotionContext,
    preset: PetSymbolPreset,
) -> Vec<String> {
    let block = width.max(PET_WIDTH);
    let pose = pet_pose(
        state,
        motion.frame,
        motion,
        preset,
        pet_pose_kind(state),
    );
    let mut rows: Vec<String> = pose
        .rows
        .iter()
        .map(|row| right_align(row, block))
        .collect();
    rows.push(right_align(&pet_caption(state, block), block));
    rows
}

/// The full perch block: five sprite rows and one caption row, each right
/// aligned to `width` cells.
///
/// Exactly the content and geometry of TypeScript `renderPetRows`, with the
/// Rust integration contract's explicit `frame` and `ascii` arguments.
/// `frame` is the shared 100 ms motion tick. The wrapper treats the frame as
/// motion-enabled; reduced or disabled motion remains an integration concern
/// and can freeze the pure renderer by passing a frozen frame (normally zero),
/// which is byte-identical to TypeScript's frozen base frame. `width` is
/// clamped upward to [`PET_WIDTH`] so the sprite is never truncated.
pub fn render_pet_rows(state: PetState, width: usize, frame: u64, ascii: bool) -> Vec<String> {
    let preset = if ascii {
        PetSymbolPreset::Ascii
    } else {
        PetSymbolPreset::Unicode
    };
    render_pet_rows_with(
        state,
        width,
        MotionContext::animated(frame),
        preset,
    )
}

fn render_pet_mini_with(state: PetState, preset: PetSymbolPreset) -> String {
    format!("{} {}", pet_glyphs(preset).mark, pet_short(state))
}

/// The one-line mini form: the brand mark and the short state word.
///
/// Exactly the TypeScript `renderPetMini` content. TypeScript's mini form does
/// not animate, so `frame` is accepted only for the shared integration
/// contract and is intentionally unused. `ascii` selects `,#,`; otherwise the
/// Unicode/classic/nerd pet mark `▄█▄` is used.
pub fn render_pet_mini(state: PetState, frame: u64, ascii: bool) -> String {
    let _ = frame;
    render_pet_mini_with(
        state,
        if ascii {
            PetSymbolPreset::Ascii
        } else {
            PetSymbolPreset::Unicode
        },
    )
}

fn is_unprintable(point: char) -> bool {
    let code = point as u32;
    code <= 0x001f
        || (0x007f..=0x009f).contains(&code)
        || (0x200b..=0x200f).contains(&code)
        || (0x202a..=0x202e).contains(&code)
        || (0x2060..=0x2069).contains(&code)
        || code == 0xfeff
}

/// TypeScript `sanitizeText`: every terminal-control or invisible formatting
/// code point becomes a visible question mark, never disappears silently.
fn sanitize_text(value: &str) -> String {
    value
        .chars()
        .map(|point| if is_unprintable(point) { '?' } else { point })
        .collect()
}

fn is_js_whitespace(point: char) -> bool {
    matches!(
        point,
        '\t'
            | '\n'
            | '\u{000b}'
            | '\u{000c}'
            | '\r'
            | ' '
            | '\u{00a0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200a}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202f}'
            | '\u{205f}'
            | '\u{3000}'
            | '\u{feff}'
    )
}

/// A context fact, stripped of control characters and collapsed to one line,
/// exactly the TypeScript `cleanFact`.
fn clean_fact(value: Option<&str>) -> String {
    let Some(value) = value else {
        return String::new();
    };
    let sanitized = sanitize_text(value);
    let mut out = String::new();
    let mut in_space = true; // trim leading whitespace as collapse proceeds
    for point in sanitized.chars() {
        if is_js_whitespace(point) {
            if !in_space && !out.is_empty() {
                out.push(' ');
                in_space = true;
            }
        } else {
            out.push(point);
            in_space = false;
        }
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

fn tool_reaction(tool: &str) -> String {
    let mut parts = tool.split(' ');
    let head = parts.next().unwrap_or("");
    let rest = parts.collect::<Vec<_>>().join(" ");
    let lowered = head.to_lowercase();
    let verb = match lowered.as_str() {
        "read" => "reading",
        "edit" | "write" => "editing",
        "bash" | "shell" => "running",
        "grep" | "glob" | "search" | "websearch" => "searching",
        "webfetch" => "fetching",
        "task" => "delegating",
        _ => "using",
    };
    if rest.is_empty() {
        if verb == "using" {
            format!("using {}...", head)
        } else {
            format!("{}...", verb)
        }
    } else {
        format!("{} {}...", verb, rest)
    }
}

/// The run facts a reaction may read, besides the state itself.
///
/// Exactly the TypeScript `PetContext`: both fields are observed values, not
/// estimates. `tool` is the name a real tool event carried and `provider` is
/// the configured provider name. Borrowed strings avoid copying integration
/// state.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PetContext<'a> {
    /// The tool name from a real tool event, for example `"read parser"`.
    pub tool: Option<&'a str>,
    /// The provider name from the session configuration.
    pub provider: Option<&'a str>,
}

/// One short line naming what the run is actually doing.
///
/// Exactly the TypeScript `petReaction`, including the tool verb table:
/// read→reading, edit/write→editing, bash/shell→running,
/// grep/glob/search/websearch→searching, webfetch→fetching, task→delegating,
/// and unknown tools→using. Control characters in facts are replaced with
/// visible question marks and whitespace is collapsed before the line is
/// truncated to [`PET_REACTION_MAX_WIDTH`] cells.
///
/// Dependency-free divergence: truncating facts containing exotic
/// multi-codepoint grapheme clusters uses the small cluster approximation
/// documented at `graphemes`, not JavaScript's full `Intl.Segmenter`. Ordinary
/// text, CJK, emoji scalar values and all fixed pet captions are exact.
pub fn pet_reaction(state: PetState, context: PetContext<'_>) -> String {
    let tool = clean_fact(context.tool);
    let provider = clean_fact(context.provider);
    let text = match state {
        PetState::Idle => "idle".to_string(),
        PetState::Waiting => "waiting to start".to_string(),
        PetState::Thinking => {
            if provider.is_empty() {
                "waiting for provider".to_string()
            } else {
                format!("waiting for {}", provider)
            }
        }
        PetState::Streaming => "writing...".to_string(),
        PetState::Tool => {
            if tool.is_empty() {
                "using a tool...".to_string()
            } else {
                tool_reaction(&tool)
            }
        }
        PetState::Approval => "needs approval".to_string(),
        PetState::Error => "failed".to_string(),
        PetState::Done => "done".to_string(),
        PetState::Cancelled => "cancelled".to_string(),
    };
    fit(&format!("NIB: {}", text), PET_REACTION_MAX_WIDTH)
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    const TOP_SIT: &str = " ╭─────╮ ";
    const LEGS_SIT: &str = " ╰─┬─┬─╯ ";
    const FLOOR_SIT: &str = "   ╰─╯   ";
    const REPORT_BASE: &str = " ╰─────╯ ";
    const REPORT_SHADOW: &str = "  ─────  ";

    fn animated_rows(state: PetState, frame: u64) -> [String; PET_HEIGHT] {
        pet_pose(
            state,
            frame,
            MotionContext::animated(frame),
            PetSymbolPreset::Unicode,
            pet_pose_kind(state),
        )
        .rows
    }

    fn sit_rows(face: &str, body: &str) -> [String; PET_HEIGHT] {
        [
            TOP_SIT.to_string(),
            format!(" │{}│ ", face),
            format!(" │{}│ ", body),
            LEGS_SIT.to_string(),
            FLOOR_SIT.to_string(),
        ]
    }

    fn work_rows(face: &str, body: &str) -> [String; PET_HEIGHT] {
        [
            "╭───────╮".to_string(),
            format!("│{}│", face),
            format!("│{}│", body),
            "╰─┬───┬─╯".to_string(),
            "  │   │  ".to_string(),
        ]
    }

    fn report_rows(face: &str, body: &str) -> [String; PET_HEIGHT] {
        [
            TOP_SIT.to_string(),
            format!(" │{}│ ", face),
            format!(" │{}│ ", body),
            REPORT_BASE.to_string(),
            REPORT_SHADOW.to_string(),
        ]
    }

    #[test]
    fn every_state_has_exact_tick_zero_frame() {
        assert_eq!(
            animated_rows(PetState::Idle, 0),
            sit_rows(" o o ", "  .  ")
        );
        assert_eq!(
            animated_rows(PetState::Waiting, 0),
            sit_rows(" o o ", "  _  ")
        );
        assert_eq!(
            animated_rows(PetState::Thinking, 0),
            sit_rows(" ⠋ . ", "  .  ")
        );
        assert_eq!(
            animated_rows(PetState::Streaming, 0),
            work_rows(" >   < ", "*......")
        );
        assert_eq!(
            animated_rows(PetState::Tool, 0),
            work_rows(" =   = ", "  ===  ")
        );
        assert_eq!(
            animated_rows(PetState::Approval, 0),
            work_rows(" !   ! ", "   !   ")
        );
        assert_eq!(
            animated_rows(PetState::Done, 0),
            report_rows(" + + ", "  _  ")
        );
        assert_eq!(
            animated_rows(PetState::Error, 0),
            report_rows(" x x ", "  !  ")
        );
        assert_eq!(
            animated_rows(PetState::Cancelled, 0),
            report_rows(" - - ", "  -  ")
        );
    }

    #[test]
    fn frames_have_exact_geometry() {
        for state in PetState::ALL {
            let rows = animated_rows(state, 0);
            assert_eq!(rows.len(), PET_HEIGHT);
            for row in rows {
                assert_eq!(visible_length(&row), PET_WIDTH, "{}: {:?}", state.as_str(), row);
            }
        }
    }

    #[test]
    fn animation_steps_move_and_repeat() {
        let streaming0 = animated_rows(PetState::Streaming, 0);
        let streaming1 = animated_rows(PetState::Streaming, 1);
        assert_ne!(streaming0, streaming1);
        assert_eq!(streaming0, animated_rows(PetState::Streaming, 7));

        assert_ne!(
            animated_rows(PetState::Waiting, 0),
            animated_rows(PetState::Waiting, 5)
        );
        assert_ne!(
            animated_rows(PetState::Tool, 0),
            animated_rows(PetState::Tool, 2)
        );
        assert_ne!(
            animated_rows(PetState::Approval, 0),
            animated_rows(PetState::Approval, 12)
        );
        assert_ne!(
            animated_rows(PetState::Idle, 0),
            animated_rows(PetState::Idle, 8)
        );
    }

    #[test]
    fn done_sparkles_once_then_holds_settled_frame() {
        let settled = animated_rows(PetState::Done, 0);
        assert_ne!(settled, animated_rows(PetState::Done, 1));
        assert_ne!(settled, animated_rows(PetState::Done, 2));
        assert_ne!(settled, animated_rows(PetState::Done, 3));
        assert_eq!(settled, animated_rows(PetState::Done, 4));
        assert_eq!(settled, animated_rows(PetState::Done, 39));
        assert_eq!(settled, animated_rows(PetState::Done, 40));
    }

    #[test]
    fn terminal_states_never_animate() {
        for state in [PetState::Error, PetState::Cancelled] {
            let pose = pet_pose(
                state,
                100,
                MotionContext::animated(100),
                PetSymbolPreset::Unicode,
                pet_pose_kind(state),
            );
            assert!(!pose.moving);
            assert_eq!(pose.step, 0);
            assert_eq!(pose.rows, animated_rows(state, 0));
        }
    }

    #[test]
    fn reduced_or_disabled_motion_freezes_step_zero() {
        for motion in [
            MotionContext::new(37, false, false),
            MotionContext::new(37, true, true),
        ] {
            let pose = pet_pose(
                PetState::Streaming,
                37,
                motion,
                PetSymbolPreset::Unicode,
                PetPoseKind::Work,
            );
            assert!(!pose.moving);
            assert_eq!(pose.step, 0);
            assert_eq!(pose.rows, animated_rows(PetState::Streaming, 0));
        }
    }

    #[test]
    fn captions_fall_back_and_truncate_exactly() {
        assert_eq!(pet_caption(PetState::Done, 9), "NIB done");
        assert_eq!(pet_caption(PetState::Cancelled, 9), "NIB stop");
        assert_eq!(pet_caption(PetState::Approval, 9), "NIB appr.");
        assert_eq!(pet_caption(PetState::Approval, 7), "NIB ap.");
        assert_eq!(pet_caption(PetState::Approval, 1), ".");
        assert_eq!(pet_caption(PetState::Approval, 0), ".");
    }

    #[test]
    fn caption_width_matches_typescript_layout_measurement() {
        assert_eq!(pet_caption_width(PetState::Done, 12), 8);
        assert_eq!(pet_caption_width(PetState::Cancelled, 9), 8);
        assert_eq!(pet_caption_width(PetState::Approval, 20), 12);
        assert_eq!(pet_caption_width(PetState::Approval, 9), 9);
    }

    #[test]
    fn perch_rows_are_right_aligned_and_include_caption() {
        let rows = render_pet_rows(PetState::Done, 12, 0, false);
        assert_eq!(rows.len(), PET_PERCH_ROWS);
        assert_eq!(rows[0], "    ╭─────╮ ");
        assert_eq!(rows[5], "    NIB done");
        for row in rows {
            assert_eq!(visible_length(&row), 12);
        }
    }

    #[test]
    fn state_derivation_precedence_matches_typescript() {
        assert_eq!(
            pet_state_from(
                &crate::render::PetSignal {
                    approval: true,
                    last_event_type: Some("tool.started"),
                    error: true,
                    ..crate::render::PetSignal::default()
                },
                "running"
            ),
            PetState::Approval
        );
        assert_eq!(
            pet_state_from(
                &crate::render::PetSignal {
                    last_event_type: Some("tool.result"),
                    error: true,
                    ..crate::render::PetSignal::default()
                },
                "failed"
            ),
            PetState::Tool
        );
        assert_eq!(
            pet_state_from(
                &crate::render::PetSignal {
                    last_event_type: Some("message.completed"),
                    tool_calls_present: true,
                    error: true,
                    ..crate::render::PetSignal::default()
                },
                "idle"
            ),
            PetState::Tool
        );
        assert_eq!(
            pet_state_from(
                &crate::render::PetSignal {
                    last_event_type: Some("message.delta"),
                    error: true,
                    ..crate::render::PetSignal::default()
                },
                "idle"
            ),
            PetState::Streaming
        );
        assert_eq!(
            pet_state_from(
                &crate::render::PetSignal {
                    error: true,
                    ..crate::render::PetSignal::default()
                },
                "running"
            ),
            PetState::Thinking
        );
        assert_eq!(
            pet_state_from(
                &crate::render::PetSignal {
                    last_event_kind_user: true,
                    error: true,
                    ..crate::render::PetSignal::default()
                },
                "running"
            ),
            PetState::Thinking
        );
        assert_eq!(
            pet_state_from(
                &crate::render::PetSignal {
                    error: true,
                    ..crate::render::PetSignal::default()
                },
                "queued"
            ),
            PetState::Waiting
        );
        assert_eq!(
            pet_state_from(
                &crate::render::PetSignal {
                    last_event_type: Some("run.status"),
                    error: true,
                    ..crate::render::PetSignal::default()
                },
                "running"
            ),
            PetState::Thinking
        );
        assert_eq!(
            pet_state_from(
                &crate::render::PetSignal {
                    last_event_type: Some("message.notice"),
                    error: true,
                    ..crate::render::PetSignal::default()
                },
                "running"
            ),
            PetState::Waiting
        );
        assert_eq!(
            pet_state_from(
                &crate::render::PetSignal {
                    last_event_type: Some("run.status"),
                    error: true,
                    ..crate::render::PetSignal::default()
                },
                "idle"
            ),
            PetState::Error
        );
        assert_eq!(
            pet_state_from(
                &crate::render::PetSignal {
                    error: true,
                    ..crate::render::PetSignal::default()
                },
                "cancelled"
            ),
            PetState::Error
        );
        assert_eq!(
            pet_state_from(
                &crate::render::PetSignal {
                    last_event_type: Some("message.completed"),
                    ..crate::render::PetSignal::default()
                },
                "unknown"
            ),
            PetState::Idle
        );
        assert_eq!(
            pet_state_from(
                &crate::render::PetSignal {
                    last_event_type: Some("message.completed"),
                    ..crate::render::PetSignal::default()
                },
                "idle"
            ),
            PetState::Done
        );
    }

    #[test]
    fn measured_atlas_periods_match_typescript_cycles() {
        assert_eq!(
            pet_atlas_frame_count(
                PetState::Streaming,
                PetPoseKind::Work,
                PetSymbolPreset::Unicode
            ),
            7
        );
        assert_eq!(
            pet_atlas_frame_count(PetState::Tool, PetPoseKind::Work, PetSymbolPreset::Unicode),
            4
        );
        assert_eq!(
            pet_atlas_frame_count(
                PetState::Approval,
                PetPoseKind::Work,
                PetSymbolPreset::Unicode
            ),
            48
        );
        assert_eq!(
            pet_atlas_frame_count(PetState::Done, PetPoseKind::Report, PetSymbolPreset::Unicode),
            40
        );
        assert_eq!(
            pet_atlas_frame_count(PetState::Error, PetPoseKind::Report, PetSymbolPreset::Unicode),
            1
        );
        assert_eq!(
            pet_atlas_frame_count(
                PetState::Cancelled,
                PetPoseKind::Report,
                PetSymbolPreset::Unicode
            ),
            1
        );
    }

    #[test]
    fn mini_uses_exact_preset_mark_and_short_word() {
        assert_eq!(render_pet_mini(PetState::Approval, 0, false), "▄█▄ approve");
        assert_eq!(render_pet_mini(PetState::Approval, 0, true), ",#, approve");
        assert_eq!(render_pet_mini(PetState::Cancelled, 99, false), "▄█▄ stop");
    }

    #[test]
    fn reaction_matches_state_tool_and_provider() {
        assert_eq!(pet_reaction(PetState::Idle, PetContext::default()), "NIB: idle");
        assert_eq!(
            pet_reaction(
                PetState::Thinking,
                PetContext {
                    provider: Some("anthropic"),
                    tool: None,
                }
            ),
            "NIB: waiting for anthropic"
        );
        assert_eq!(
            pet_reaction(
                PetState::Tool,
                PetContext {
                    tool: Some("read parser"),
                    provider: None,
                }
            ),
            "NIB: reading parser..."
        );
        assert_eq!(
            pet_reaction(
                PetState::Tool,
                PetContext {
                    tool: Some("mystery thing"),
                    provider: None,
                }
            ),
            "NIB: using thing..."
        );
        assert_eq!(
            pet_reaction(PetState::Approval, PetContext::default()),
            "NIB: needs approval"
        );
    }

    #[test]
    fn reaction_sanitizes_controls_and_truncates() {
        let reaction = pet_reaction(
            PetState::Thinking,
            PetContext {
                provider: Some("very long provider name\nwith control \u{1b} bytes"),
                tool: None,
            },
        );
        assert_eq!(visible_length(&reaction), PET_REACTION_MAX_WIDTH);
        assert!(reaction.ends_with('.'));
        assert!(!reaction.contains('\n'));
        assert!(!reaction.contains('\u{1b}'));
    }

    #[test]
    fn ascii_pose_and_spinner_are_exact() {
        let rows = pet_pose(
            PetState::Thinking,
            1,
            MotionContext::animated(1),
            PetSymbolPreset::Ascii,
            PetPoseKind::Sit,
        )
        .rows;
        assert_eq!(rows[0], " +-----+ ");
        assert_eq!(rows[1], " | / . | ");
    }
}
