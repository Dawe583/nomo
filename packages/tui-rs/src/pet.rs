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
//! sprite atlas, caption, perch rows, mini row, dock row, reaction line,
//! speech bubble, startup splash, accessible card lines and the
//! dock/perch/mini layout decisions. Terminal image escapes and workspace
//! preference persistence remain integration concerns and are deliberately
//! not reproduced here: the Rust port has no raster graphics, so wherever
//! TypeScript branches to its Kitty image form the port keeps the text form,
//! and the on/off preference file is the integrator's IO, not this module's.
//! Width accounting mirrors the small range table in TypeScript `layout.ts`,
//! because exact TypeScript parity is the contract for this module; it does
//! not use the wider `unicode-width` table used by `render.rs`.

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

/// The dock mark. Exactly the TypeScript `PET_DOCK_MARK`: U+25A6 is one cell
/// wide and reads without colour.
pub const PET_DOCK_MARK: char = '\u{25a6}';

/// The ASCII-tier dock mark. TypeScript uses U+25A6 in every preset; the Rust
/// port degrades it to `#`, the closest ASCII crosshatch, because this
/// module's contract requires an honest ASCII form for every visual.
pub const PET_DOCK_MARK_ASCII: char = '#';

/// Cells the dock needs at its narrowest: the mark, a gap and "approve".
/// Exactly the TypeScript `PET_DOCK_MIN_WIDTH`.
pub const PET_DOCK_MIN_WIDTH: usize = 1 + 1 + 7;

/// The narrowest column count that still holds the three-row splash card.
/// Exactly the TypeScript `PET_SPLASH_MIN_WIDTH`.
pub const PET_SPLASH_MIN_WIDTH: usize = 30;

/// Rows the splash card occupies. Exactly the TypeScript `PET_SPLASH_ROWS`.
pub const PET_SPLASH_ROWS: usize = 3;

/// The narrowest column count that still holds a speech bubble. Exactly the
/// TypeScript `PET_BUBBLE_MIN_WIDTH`.
pub const PET_BUBBLE_MIN_WIDTH: usize = 20;

/// Rows a speech bubble can occupy: the line, then its wrapped tail. Exactly
/// the TypeScript `PET_BUBBLE_ROWS`.
pub const PET_BUBBLE_ROWS: usize = 2;

/// The narrowest terminal height at which the composer bubble may draw.
/// Exactly `COMPOSER_PET_BUBBLE_MIN_HEIGHT` in TypeScript `workspace.ts`:
/// below sixteen rows the composer, the transcript and the review keys come
/// first.
pub const COMPOSER_PET_BUBBLE_MIN_HEIGHT: usize = 16;

/// The dock caption's cell budget. Exactly `COMPOSER_PET_DOCK_MAX` in
/// TypeScript `workspace.ts`: capped so a long provider name cannot crowd
/// the hint or the status chips beside it.
pub const COMPOSER_PET_DOCK_MAX: usize = 24;

/// The narrowest terminal that may dock the pet in the composer. Exactly the
/// `terminalWidth >= 56` gate in TypeScript `workspace.ts`.
pub const PET_DOCK_ELIGIBLE_WIDTH: usize = 56;

/// The shortest terminal that may dock the pet in the composer. Exactly the
/// `terminalHeight >= 18` gate in TypeScript `workspace.ts`.
pub const PET_DOCK_ELIGIBLE_HEIGHT: usize = 18;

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

/// A state plus the signal that decided it, exactly the TypeScript
/// `PetDecision` interface. The accessible card prints the evidence verbatim;
/// every evidence string is a fixed description of an observed signal, never
/// a clock reading.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct PetDecision {
    state: PetState,
    evidence: &'static str,
}

/// Map the existing run signals to one pet state and the evidence for it.
///
/// Exactly the TypeScript `petDecision` precedence: approval, tool, streaming,
/// thinking, waiting, terminal, idle. In particular a still-running session
/// waits before terminal error/cancelled/failed status is considered. The
/// TypeScript has a later unreachable `tool.result -> done` arm because an
/// earlier arm always claims `tool.result` as `tool`; that precedence quirk
/// is preserved rather than repaired, because the TypeScript file is the
/// parity specification.
fn pet_decision(signal: &crate::render::PetSignal, status: &str) -> PetDecision {
    let event_type = signal.last_event_type;
    let kind_user = signal.last_event_kind_user;
    let running = status == "running";

    let decided = |state: PetState, evidence: &'static str| PetDecision { state, evidence };

    if signal.approval {
        return decided(PetState::Approval, "approval pending");
    }
    if event_type == Some("tool.started") {
        return decided(PetState::Tool, "event=tool.started");
    }
    if event_type == Some("tool.result") {
        return decided(PetState::Tool, "event=tool.result");
    }
    if event_type == Some("message.completed") && signal.tool_calls_present {
        return decided(PetState::Tool, "event=message.completed asked for tools");
    }
    if event_type == Some("message.delta") {
        return decided(PetState::Streaming, "event=message.delta");
    }
    if running && event_type.is_none() {
        return decided(PetState::Thinking, "status=running before any output");
    }
    if running && event_type == Some("run.status") {
        return decided(PetState::Thinking, "status=running at run start");
    }
    if running && kind_user {
        return decided(PetState::Thinking, "status=running after the prompt");
    }
    if status == "queued" {
        return decided(PetState::Waiting, "status=queued");
    }
    if status == "paused" {
        return decided(PetState::Waiting, "status=paused");
    }
    // A run that is still active but whose last visible step is already
    // settled has nothing in flight to report, so it waits rather than
    // looking busy.
    if running {
        return decided(PetState::Waiting, "status=running with nothing in flight");
    }
    if signal.error {
        return decided(PetState::Error, "the last event reported an error");
    }
    if event_type == Some("run.error") {
        return decided(PetState::Error, "event=run.error");
    }
    if status == "failed" {
        return decided(PetState::Error, "status=failed");
    }
    if status == "cancelled" {
        return decided(PetState::Cancelled, "status=cancelled");
    }
    // An unconfirmed outcome is never reported as done.
    if status == "unknown" {
        return decided(PetState::Idle, "status=unknown");
    }
    if event_type == Some("message.completed") {
        return decided(PetState::Done, "event=message.completed");
    }
    if event_type == Some("tool.result") {
        return decided(PetState::Done, "event=tool.result");
    }
    decided(PetState::Idle, "no run signal")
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
// Dock forms and the dock eligibility decision
// ---------------------------------------------------------------------------

/// The dock mark for one symbol tier. Unicode tiers use the TypeScript
/// `PET_DOCK_MARK` U+25A6 exactly; the ASCII tier degrades to `#` because
/// this module's contract requires an honest ASCII form. TypeScript uses
/// U+25A6 in every preset, which is the one deliberate divergence, and it is
/// confined to the ASCII tier.
fn dock_mark(ascii: bool) -> char {
    if ascii {
        PET_DOCK_MARK_ASCII
    } else {
        PET_DOCK_MARK
    }
}

/// The one-line dock form: the dock mark and the state word, right aligned.
///
/// Exactly the TypeScript `renderPetDock`: one row and never more, the same
/// word the caption prints, and `None` rather than a clipped line when the
/// width cannot hold the mark, a gap and the shortest word for the state.
/// `frame` is accepted only for the shared integration contract and is
/// intentionally unused, exactly like the TypeScript `_motion` parameter: a
/// single line sharing a row with real status text must not flicker. `ascii`
/// selects the degraded mark documented at [`dock_mark`].
pub fn render_pet_dock(state: PetState, width: usize, frame: u64, ascii: bool) -> Option<String> {
    let _ = frame;
    if width < PET_DOCK_MIN_WIDTH {
        return None;
    }
    let mark = dock_mark(ascii);
    let long = format!("{} {}", mark, pet_word(state));
    let text = if visible_length(&long) <= width {
        long
    } else {
        format!("{} {}", mark, pet_short(state))
    };
    if visible_length(&text) > width {
        return None;
    }
    Some(right_align(&text, width))
}

/// The dock caption: the pet's real reaction, or its state word when idle.
///
/// Exactly the TypeScript `composerPetDockCaption` in `workspace.ts`: the
/// reaction is derived from the drawn state and the real tool and provider
/// names, the `NIB:` prefix is stripped, and the text is capped so a long
/// provider name cannot crowd the hint or the status chips beside it. The
/// TypeScript default width of [`COMPOSER_PET_DOCK_MAX`] is explicit in Rust.
/// Pass `width` below the mark's width and the output exceeds it, exactly
/// like TypeScript; the caller never does because the dock is gated on
/// [`pet_dock_eligible`]. `ascii` degrades the mark like [`render_pet_dock`],
/// the same deliberate divergence from the fixed TypeScript glyph.
pub fn composer_pet_dock_caption(
    state: PetState,
    context: PetContext<'_>,
    width: usize,
    ascii: bool,
) -> String {
    let prefix = format!("{} ", dock_mark(ascii));
    let reaction = pet_reaction(state, context);
    let stripped = reaction
        .strip_prefix("NIB:")
        .map(str::trim_start)
        .unwrap_or(reaction.as_str());
    let room = width.saturating_sub(visible_length(&prefix)).max(1);
    format!("{}{}", prefix, fit(stripped, room))
}

/// Whether the terminal may dock the pet in the composer.
///
/// Exactly the `terminalWidth >= 56 && terminalHeight >= 18` gate in
/// TypeScript `workspace.ts`.
pub fn pet_dock_eligible(width: usize, height: usize) -> bool {
    width >= PET_DOCK_ELIGIBLE_WIDTH && height >= PET_DOCK_ELIGIBLE_HEIGHT
}

/// Where NIB is asked to live, exactly the TypeScript `PetPlacement` union.
///
/// `Auto` picks the composer dock where it fits and the header otherwise, so
/// a terminal never spends a row on the pet. `Dock` and `Perch` are explicit
/// requests that still fall back when the requested surface is too small;
/// `Off` is the same display toggle as `NOMO_TUI_PET=0`. The persisted
/// preference file and its normalization are the integrator's IO and stay
/// out of this module; callers pass an already normalized placement, where
/// an enabled pet never carries `Off` semantics it did not ask for.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum PetPlacement {
    /// The product default: dock where it fits, header otherwise.
    #[default]
    Auto,
    /// Explicitly the composer dock.
    Dock,
    /// Explicitly the header perch.
    Perch,
    /// The pet is not drawn anywhere.
    Off,
}

/// Whether the pet lives in the composer dock this frame.
///
/// Exactly the `petDocked` derivation in TypeScript `workspace.ts`: the chat
/// base must be visible, the placement must not be `Off` or an explicit
/// `Perch`, and the terminal must pass [`pet_dock_eligible`].
pub fn pet_docked(placement: PetPlacement, width: usize, height: usize, chat_visible: bool) -> bool {
    chat_visible
        && placement != PetPlacement::Off
        && placement != PetPlacement::Perch
        && pet_dock_eligible(width, height)
}

// ---------------------------------------------------------------------------
// The speech bubble
// ---------------------------------------------------------------------------

/// Split a reaction into at most two lines that each fit `width` cells,
/// exactly the TypeScript `wrapBubble`.
///
/// Words are kept whole until the first line is full; the remainder is fitted
/// to the same width, so a very long tool name is truncated rather than
/// allowed to widen the bubble or push the composer off the frame.
fn wrap_bubble(text: &str, width: usize) -> Vec<String> {
    if visible_length(text) <= width {
        return vec![text.to_string()];
    }
    let words: Vec<&str> = text.split(' ').filter(|word| !word.is_empty()).collect();
    let mut first = String::new();
    let mut count = 0usize;
    let mut index = 0usize;
    while index < words.len() {
        let candidate = if count == 0 {
            words[index].to_string()
        } else {
            format!("{} {}", first, words[index])
        };
        if visible_length(&candidate) > width {
            break;
        }
        first = candidate;
        count += 1;
        index += 1;
    }
    if count == 0 {
        return vec![fit(text, width)];
    }
    let rest = words[index..].join(" ");
    if rest.is_empty() {
        return vec![first];
    }
    vec![first, fit(&rest, width)]
}

/// The speech bubble: the reaction wrapped in parentheses, one or two rows.
///
/// Exactly the TypeScript `renderPetBubble`. Each row is exactly `width`
/// cells so the caller can reserve it without the bubble ever reflowing the
/// composer. Below [`PET_BUBBLE_MIN_WIDTH`] the bubble returns `None`
/// instead of squeezing the line or borrowing a row from the input. The
/// bubble is static text in TypeScript as well, so there is no motion input:
/// parentheses and words, nothing that could flicker. Every glyph is already
/// ASCII, so the ASCII tier is identical by construction.
pub fn render_pet_bubble(
    state: PetState,
    context: PetContext<'_>,
    width: usize,
) -> Option<Vec<String>> {
    if width < PET_BUBBLE_MIN_WIDTH {
        return None;
    }
    let inner = width - 4;
    let lines = wrap_bubble(&pet_reaction(state, context), inner);
    Some(
        lines
            .iter()
            .map(|line| right_align(&format!("( {} )", line), width))
            .collect(),
    )
}

/// The inputs the composer bubble decision reads, exactly the TypeScript
/// `ComposerPetBubbleInput` in `workspace.ts`.
///
/// In the TypeScript frame the `enabled` flag is computed as
/// `chatVisible && petEnabled && (petDocked || petPlace.kind === "mini")`:
/// the bubble is drawn above the composer only where the pet itself is on
/// screen. `approval` and `confirmation` are the human-held states whose
/// banners keep their rows ahead of the bubble.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ComposerPetBubbleInput<'a> {
    /// The drawn pet state.
    pub state: PetState,
    /// The observed tool and provider facts.
    pub context: PetContext<'a>,
    /// The composer width in cells.
    pub width: usize,
    /// The terminal height in rows.
    pub height: usize,
    /// False when the pet is off or not on screen; the bubble never draws.
    pub enabled: bool,
    /// True while a hold is waiting on this session.
    pub approval: bool,
    /// True while a review owns the keyboard.
    pub confirmation: bool,
}

/// The NIB bubble above the composer, or no rows at all.
///
/// Exactly the TypeScript `composerPetBubble` in `workspace.ts`: drawn only
/// where the frame can afford the two rows and nothing is waiting on a
/// human. An approval banner and its decision keys keep their rows, below
/// [`COMPOSER_PET_BUBBLE_MIN_HEIGHT`] rows the composer, the transcript and
/// the review keys come first, and an idle pet draws none, so the bubble is
/// never a permanent row of furniture.
pub fn composer_pet_bubble(input: ComposerPetBubbleInput<'_>) -> Vec<String> {
    if !input.enabled {
        return Vec::new();
    }
    if input.approval || input.confirmation {
        return Vec::new();
    }
    if input.width < PET_BUBBLE_MIN_WIDTH {
        return Vec::new();
    }
    if input.height < COMPOSER_PET_BUBBLE_MIN_HEIGHT {
        return Vec::new();
    }
    if input.state == PetState::Idle {
        return Vec::new();
    }
    render_pet_bubble(input.state, input.context, input.width).unwrap_or_default()
}

// ---------------------------------------------------------------------------
// The startup splash
// ---------------------------------------------------------------------------

/// The keys the splash names, exactly the TypeScript `PET_SPLASH_KEYS`.
/// Every one of them exists in the workspace help, so the card cannot
/// promise a binding the product does not have.
const PET_SPLASH_KEYS: &str = "/help  /pet  /exit";

/// The ASCII brand mark, exactly the TypeScript `PET_SPLASH_MARK`: the ascii
/// preset's halfBottom+full+halfBottom, so the splash carries an identity
/// without colour.
const PET_SPLASH_MARK: &str = ",#,";

/// TypeScript `rule` from `layout.ts`: the glyph repeated to fill exactly
/// `width` cells, trailing spaces when the width is not a multiple. The
/// glyphs this module passes are fixed one-cell ASCII characters, so the
/// TypeScript sanitizing step is unnecessary here.
fn rule(width: usize, glyph: &str) -> String {
    let glyph_width = visible_length(glyph);
    if glyph_width == 0 {
        return " ".repeat(width);
    }
    let repeats = width / glyph_width;
    let mut out = glyph.repeat(repeats);
    out.push_str(&" ".repeat(width - repeats * glyph_width));
    out
}

/// TypeScript `box` from `layout.ts` with the ASCII frame, the only frame
/// either pet call site ever passes: the splash passes it explicitly and the
/// card overlay in `workspace.ts` relies on the same default. Plus corners,
/// dash edges and vertical-bar sides in every tier, which is why neither the
/// splash nor the card needs an ASCII degradation path.
pub fn ascii_box(title: &str, content: &[String], width: usize) -> Vec<String> {
    if width < 3 {
        let mut rows = Vec::with_capacity(content.len() + 2);
        rows.push(rule(width, "+"));
        for _ in content {
            rows.push(rule(width, "|"));
        }
        rows.push(rule(width, "+"));
        return rows;
    }
    let inner = width - 2;
    let title_text = if title.is_empty() || inner < 3 {
        String::new()
    } else {
        format!(" {} ", fit(title, inner - 2))
    };
    let mut rows = Vec::with_capacity(content.len() + 2);
    rows.push(format!(
        "+{}{}+",
        title_text,
        rule(inner.saturating_sub(visible_length(&title_text)), "-")
    ));
    for line in content {
        rows.push(format!("|{}|", pad(line, inner)));
    }
    rows.push(format!("+{}+", rule(inner, "-")));
    rows
}

/// The startup splash: a static three-row ASCII card naming the pet, its
/// mark and the keys that reach it.
///
/// Exactly the TypeScript `renderPetSplash`. The card carries no telemetry:
/// no clock, no counters, no usage figures and no version numbers. It is
/// drawn with the ASCII frame and mark so it renders identically under every
/// symbol preset, and it returns `None` below the width where the title and
/// the keys still fit on one line each. There is no motion input because
/// nothing in the card moves, in either implementation.
pub fn render_pet_splash(width: usize) -> Option<Vec<String>> {
    if width < PET_SPLASH_MIN_WIDTH {
        return None;
    }
    Some(ascii_box(
        "NIB is awake",
        &[format!("{}  {}", PET_SPLASH_MARK, PET_SPLASH_KEYS)],
        width,
    ))
}

/// The startup splash frame: the three-row NIB card, centred on the
/// terminal.
///
/// Exactly the geometry of TypeScript `renderPetSplashFrame` in
/// `workspace.ts`. Returns `None` below the width the card needs, and the
/// caller then draws the normal frame rather than a clipped card. The frame
/// is blank outside the card: a splash that painted the workspace behind
/// itself would have to be redrawn row by row, and the point of this one is
/// that it costs nothing.
///
/// Two deliberate Rust adaptations. The TypeScript joins the rows with
/// newlines into one string; the port returns the rows themselves because
/// the crate's frame lifecycle is row based. And a zero-row terminal yields
/// an empty frame rather than the TypeScript minimum of one row, because an
/// integer row count of zero is honest geometry, not input noise.
pub fn render_pet_splash_frame(columns: usize, rows: usize) -> Option<Vec<String>> {
    let card = render_pet_splash(columns)?;
    let top = rows.saturating_sub(card.len()) / 2;
    Some(
        (0..rows)
            .map(|row| match row.checked_sub(top).and_then(|index| card.get(index)) {
                None => " ".repeat(columns),
                Some(line) => {
                    let lead = columns.saturating_sub(visible_length(line)) / 2;
                    pad(&format!("{}{}", " ".repeat(lead), line), columns)
                }
            })
            .collect(),
    )
}

// ---------------------------------------------------------------------------
// The accessible card
// ---------------------------------------------------------------------------

/// One `key=value` per signal field, exactly the shape of the TypeScript
/// `signalLine`.
///
/// The TypeScript interface carries optional fields and prints only the ones
/// present; the Rust integration signal resolves the three booleans from
/// real client state every frame, so they are never missing here and always
/// print, which is exactly what the TypeScript card prints when every field
/// is observed. Two compressions are documented rather than repaired:
/// `kind=user` prints only when the last event's kind actually was `user`,
/// because the compact signal cannot distinguish "no event" from "non-user
/// kind", and the card omits rather than fabricates; `event` prints only
/// when the compact signal carried a type at all.
fn signal_line(signal: &crate::render::PetSignal, status: &str) -> String {
    let yes_no = |flag: bool| if flag { "yes" } else { "no" };
    let mut parts: Vec<String> = vec![
        format!("approval={}", yes_no(signal.approval)),
        format!("status={}", sanitize_text(status)),
    ];
    if let Some(event_type) = signal.last_event_type {
        parts.push(format!("event={}", sanitize_text(event_type)));
    }
    if signal.last_event_kind_user {
        parts.push("kind=user".to_string());
    }
    parts.push(format!("tools={}", yes_no(signal.tool_calls_present)));
    parts.push(format!("error={}", yes_no(signal.error)));
    format!("signal: {}", parts.join(" "))
}

/// The accessible text card for the pet.
///
/// Exactly the TypeScript `petCardLines`: two lines. The first lists the
/// signals, the second names the drawn state and the signal that decided it.
/// Neither line carries a clock, a heartbeat, an elapsed time or a made up
/// figure: the card reports what the run said, and nothing else. `status` is
/// the session status string the TypeScript interface carried as
/// `signal.status`, split out by the same integration contract as
/// [`pet_state_from`].
pub fn pet_card_lines(
    state: PetState,
    signal: &crate::render::PetSignal,
    status: &str,
) -> [String; 2] {
    let decision = pet_decision(signal, status);
    let shown = pet_word(state);
    let reads = if decision.state == state {
        format!("reads: NIB {} from {}", shown, decision.evidence)
    } else {
        format!(
            "reads: NIB {} shown, signals read {} from {}",
            shown,
            pet_word(decision.state),
            decision.evidence
        )
    };
    [signal_line(signal, status), reads]
}

// ---------------------------------------------------------------------------
// The perch/mini/hidden layout decision and row attachment
// ---------------------------------------------------------------------------

/// The surfaces the header can offer the pet, exactly the `kind` union of
/// the TypeScript `PetLayout` interface.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum PetLayoutKind {
    /// The pet is not drawn; no columns are reserved.
    Hidden,
    /// The one-line mini form shares an existing header row.
    Mini,
    /// The full sprite plus caption perch at the header's right edge.
    Perch,
}

/// Where the pet can live without costing a row, exactly the TypeScript
/// `PetLayout` interface.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PetLayout {
    /// The surface the decision picked.
    pub kind: PetLayoutKind,
    /// Columns reserved at the right edge of the header. Zero when hidden.
    pub width: usize,
}

impl PetLayout {
    /// The hidden answer, exactly the TypeScript `HIDDEN` constant.
    pub const HIDDEN: Self = Self {
        kind: PetLayoutKind::Hidden,
        width: 0,
    };
}

/// Where the pet can live without costing a row.
///
/// Exactly the TypeScript `petLayout`. A perch needs six header rows, so it
/// only exists where the brand header already draws six (the `height >= 22`
/// gate). The mini form needs one existing row. Either form is dropped
/// rather than allowed to overwrite the identity it shares a row with,
/// which is what keeps the logo, composer, transcript and the review keys
/// visible on a 40x12 terminal. `header_width` is the widest already drawn
/// header row; the pet never borrows the column beside it.
///
/// The TypeScript image-mode branch is deliberately absent: the Rust port
/// has no raster graphics, so a perch is always the text sprite from
/// [`render_pet_rows`]. TypeScript substitutes Kitty image rows only when
/// the user opted in and the terminal passed every probe; every other frame
/// drew these same text rows, so the port loses nothing the product
/// guarantees.
pub fn pet_layout(
    width: usize,
    height: usize,
    header_width: usize,
    state: PetState,
    enabled: bool,
) -> PetLayout {
    if !enabled {
        return PetLayout::HIDDEN;
    }
    let room = width.saturating_sub(header_width).saturating_sub(1);
    if height >= 22 && width >= 64 {
        let block = room.min(PET_WIDTH.max(pet_caption_width(state, room)));
        if block >= PET_WIDTH {
            return PetLayout {
                kind: PetLayoutKind::Perch,
                width: block,
            };
        }
    }
    if room >= PET_MINI_WIDTH {
        return PetLayout {
            kind: PetLayoutKind::Mini,
            width: PET_MINI_WIDTH,
        };
    }
    PetLayout::HIDDEN
}

/// Put the pet at the right edge of a header row.
///
/// Exactly the TypeScript `attachPetRow` geometry on plain text: the header
/// row keeps its left edge and is padded to the remaining columns, so the
/// pet can never truncate the brand, the tab or the key hints beside it.
/// `render.rs` carries the styled integration variant used by the frame;
/// this pure form exists so the exact TypeScript width arithmetic is pinned
/// and reusable outside the styled pipeline.
pub fn attach_pet_row(row: &str, pet: &str, width: usize) -> String {
    let pet_width = visible_length(pet);
    let left_width = width.saturating_sub(pet_width).saturating_sub(1);
    let left = pad(row, left_width);
    pad(&format!("{} {}", left, pet), width)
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

    #[test]
    fn splash_card_is_exact_at_minimum_width() {
        let rows = render_pet_splash(PET_SPLASH_MIN_WIDTH).expect("width 30 holds the card");
        assert_eq!(rows.len(), PET_SPLASH_ROWS);
        assert_eq!(rows[0], "+ NIB is awake --------------+");
        assert_eq!(rows[1], "|,#,  /help  /pet  /exit     |");
        assert_eq!(rows[2], "+----------------------------+");
    }

    #[test]
    fn splash_rows_have_exact_width_at_every_size() {
        for width in [30, 31, 40, 80, 132] {
            let rows = render_pet_splash(width).expect("wide enough");
            assert_eq!(rows.len(), PET_SPLASH_ROWS);
            for row in rows {
                assert_eq!(visible_length(&row), width, "width {width}: {row:?}");
                assert!(row.chars().all(|point| point.is_ascii()), "ascii in any tier: {row:?}");
            }
        }
    }

    #[test]
    fn splash_returns_none_below_minimum_width() {
        for width in [0, 1, 2, 19, PET_SPLASH_MIN_WIDTH - 1] {
            assert_eq!(render_pet_splash(width), None, "width {width}");
        }
    }

    #[test]
    fn splash_frame_centers_the_card_on_blank_rows() {
        let rows = render_pet_splash_frame(30, 10).expect("width 30 holds the card");
        assert_eq!(rows.len(), 10);
        for row in rows.iter() {
            assert_eq!(visible_length(row), 30);
        }
        // top = floor((10 - 3) / 2) = 3: three blank rows, the card, then blank.
        assert!(rows[0].trim().is_empty());
        assert!(rows[1].trim().is_empty());
        assert!(rows[2].trim().is_empty());
        assert_eq!(rows[3], "+ NIB is awake --------------+");
        assert_eq!(rows[4], "|,#,  /help  /pet  /exit     |");
        assert_eq!(rows[5], "+----------------------------+");
        assert!(rows[6].trim().is_empty());
        assert!(rows[9].trim().is_empty());
    }

    #[test]
    fn splash_frame_clips_to_tiny_heights_and_refuses_narrow_widths() {
        let two = render_pet_splash_frame(30, 2).expect("width fits");
        assert_eq!(two.len(), 2);
        assert_eq!(two[0], "+ NIB is awake --------------+");
        assert_eq!(two[1], "|,#,  /help  /pet  /exit     |");
        let one = render_pet_splash_frame(30, 1).expect("width fits");
        assert_eq!(one.len(), 1);
        assert_eq!(render_pet_splash_frame(30, 0), Some(Vec::new()));
        assert_eq!(render_pet_splash_frame(29, 10), None);
        assert_eq!(render_pet_splash_frame(0, 10), None);
    }

    #[test]
    fn bubble_pins_exact_rows_for_short_reactions() {
        let rows = render_pet_bubble(PetState::Idle, PetContext::default(), 30).expect("fits");
        assert_eq!(rows, vec![format!("{}( NIB: idle )", " ".repeat(17))]);
        assert_eq!(visible_length(&rows[0]), 30);
    }

    #[test]
    fn bubble_wraps_long_reactions_to_two_exact_rows() {
        let rows = render_pet_bubble(
            PetState::Thinking,
            PetContext {
                provider: Some("anthropic"),
                tool: None,
            },
            PET_BUBBLE_MIN_WIDTH,
        )
        .expect("width 20 holds a bubble");
        assert_eq!(rows.len(), PET_BUBBLE_ROWS);
        assert_eq!(rows[0], "( NIB: waiting for )");
        assert_eq!(rows[1], format!("{}( anthropic )", " ".repeat(7)));
        for row in rows {
            assert_eq!(visible_length(&row), 20);
        }
    }

    #[test]
    fn bubble_truncates_long_facts_inside_the_width_cap() {
        let rows = render_pet_bubble(
            PetState::Tool,
            PetContext {
                tool: Some("supercalifragilisticexpialidocious"),
                provider: None,
            },
            24,
        )
        .expect("fits");
        assert!(rows.len() <= PET_BUBBLE_ROWS);
        for row in rows {
            assert_eq!(visible_length(&row), 24, "{row:?}");
        }
    }

    #[test]
    fn bubble_returns_none_below_minimum_width() {
        for width in [0, 1, 8, PET_BUBBLE_MIN_WIDTH - 1] {
            assert_eq!(
                render_pet_bubble(PetState::Streaming, PetContext::default(), width),
                None,
                "width {width}"
            );
        }
    }

    #[test]
    fn bubble_content_is_ascii_in_any_tier() {
        let rows = render_pet_bubble(PetState::Approval, PetContext::default(), 30).expect("fits");
        for row in rows {
            assert!(row.chars().all(|point| point.is_ascii()), "{row:?}");
        }
    }

    #[test]
    fn wrap_bubble_falls_back_to_fit_when_no_word_fits() {
        assert_eq!(wrap_bubble("superlongword", 5), vec!["supe.".to_string()]);
        assert_eq!(wrap_bubble("short", 5), vec!["short".to_string()]);
        assert_eq!(wrap_bubble("aa bb cc", 5), vec!["aa bb".to_string(), "cc".to_string()]);
    }

    #[test]
    fn composer_bubble_gates_on_state_geometry_and_humans() {
        let base = ComposerPetBubbleInput {
            state: PetState::Streaming,
            context: PetContext::default(),
            width: 40,
            height: 24,
            enabled: true,
            approval: false,
            confirmation: false,
        };
        assert!(!composer_pet_bubble(base).is_empty());
        assert!(composer_pet_bubble(ComposerPetBubbleInput { enabled: false, ..base }).is_empty());
        assert!(composer_pet_bubble(ComposerPetBubbleInput { approval: true, ..base }).is_empty());
        assert!(composer_pet_bubble(ComposerPetBubbleInput { confirmation: true, ..base }).is_empty());
        assert!(
            composer_pet_bubble(ComposerPetBubbleInput { state: PetState::Idle, ..base }).is_empty()
        );
        assert!(
            composer_pet_bubble(ComposerPetBubbleInput { width: PET_BUBBLE_MIN_WIDTH - 1, ..base })
                .is_empty()
        );
        assert!(
            composer_pet_bubble(ComposerPetBubbleInput {
                height: COMPOSER_PET_BUBBLE_MIN_HEIGHT - 1,
                ..base
            })
            .is_empty()
        );
        // The exact boundary rows still draw.
        assert!(
            !composer_pet_bubble(ComposerPetBubbleInput {
                width: PET_BUBBLE_MIN_WIDTH,
                height: COMPOSER_PET_BUBBLE_MIN_HEIGHT,
                ..base
            })
            .is_empty()
        );
    }

    #[test]
    fn dock_pins_exact_strings_in_both_tiers() {
        assert_eq!(
            render_pet_dock(PetState::Approval, 12, 0, false),
            Some("  \u{25a6} approval".to_string())
        );
        assert_eq!(
            render_pet_dock(PetState::Approval, 12, 0, true),
            Some("  # approval".to_string())
        );
        // The long word falls back to the short one at the flat minimum.
        assert_eq!(
            render_pet_dock(PetState::Approval, 9, 0, false),
            Some("\u{25a6} approve".to_string())
        );
        assert_eq!(
            render_pet_dock(PetState::Cancelled, 9, 0, false),
            Some("   \u{25a6} stop".to_string())
        );
        // The flat minimum wins even where a short word would fit.
        assert_eq!(render_pet_dock(PetState::Idle, 8, 0, false), None);
        assert_eq!(render_pet_dock(PetState::Idle, 0, 0, false), None);
    }

    #[test]
    fn dock_mark_is_one_cell_in_the_width_table() {
        assert_eq!(visible_length("\u{25a6}"), 1);
        assert_eq!(visible_length(&format!("{}", PET_DOCK_MARK)), 1);
    }

    #[test]
    fn dock_caption_strips_prefix_caps_and_degrades() {
        assert_eq!(
            composer_pet_dock_caption(PetState::Idle, PetContext::default(), COMPOSER_PET_DOCK_MAX, false),
            "\u{25a6} idle"
        );
        assert_eq!(
            composer_pet_dock_caption(PetState::Idle, PetContext::default(), COMPOSER_PET_DOCK_MAX, true),
            "# idle"
        );
        assert_eq!(
            composer_pet_dock_caption(
                PetState::Thinking,
                PetContext {
                    provider: Some("anthropic"),
                    tool: None,
                },
                COMPOSER_PET_DOCK_MAX,
                false
            ),
            "\u{25a6} waiting for anthropic"
        );
        let long = composer_pet_dock_caption(
            PetState::Thinking,
            PetContext {
                provider: Some("a-provider-name-far-too-long-for-the-dock"),
                tool: None,
            },
            COMPOSER_PET_DOCK_MAX,
            false,
        );
        assert_eq!(visible_length(&long), COMPOSER_PET_DOCK_MAX, "{long:?}");
        assert!(long.ends_with('.'));
        assert!(!long.contains("NIB:"));
    }

    #[test]
    fn dock_eligibility_matches_the_workspace_gate() {
        assert!(pet_dock_eligible(56, 18));
        assert!(!pet_dock_eligible(55, 18));
        assert!(!pet_dock_eligible(56, 17));
        assert!(!pet_dock_eligible(0, 0));
    }

    #[test]
    fn pet_docked_follows_placement_geometry_and_visibility() {
        assert!(pet_docked(PetPlacement::Auto, 56, 18, true));
        assert!(pet_docked(PetPlacement::Dock, 56, 18, true));
        assert!(!pet_docked(PetPlacement::Perch, 80, 24, true));
        assert!(!pet_docked(PetPlacement::Off, 80, 24, true));
        assert!(!pet_docked(PetPlacement::Auto, 56, 18, false));
        assert!(!pet_docked(PetPlacement::Auto, 55, 18, true));
        assert!(!pet_docked(PetPlacement::Auto, 56, 17, true));
    }

    #[test]
    fn card_lines_report_observed_signals_and_evidence() {
        let lines = pet_card_lines(
            PetState::Approval,
            &crate::render::PetSignal {
                approval: true,
                ..crate::render::PetSignal::default()
            },
            "running",
        );
        assert_eq!(lines[0], "signal: approval=yes status=running tools=no error=no");
        assert_eq!(lines[1], "reads: NIB approval from approval pending");
    }

    #[test]
    fn card_lines_name_events_kind_and_drawn_state_mismatch() {
        let lines = pet_card_lines(
            PetState::Done,
            &crate::render::PetSignal {
                last_event_type: Some("tool.started"),
                last_event_kind_user: true,
                tool_calls_present: true,
                error: true,
                ..crate::render::PetSignal::default()
            },
            "running",
        );
        assert_eq!(
            lines[0],
            "signal: approval=no status=running event=tool.started kind=user tools=yes error=yes"
        );
        // The drawn state disagrees with the derived one, so the card says so.
        assert_eq!(lines[1], "reads: NIB done shown, signals read tool from event=tool.started");
    }

    #[test]
    fn card_evidence_tracks_state_transitions() {
        let default = crate::render::PetSignal::default();
        let cases: [(crate::render::PetSignal, &str, PetState, &str); 4] = [
            (default, "running", PetState::Thinking, "status=running before any output"),
            (
                crate::render::PetSignal {
                    last_event_type: Some("message.delta"),
                    ..crate::render::PetSignal::default()
                },
                "running",
                PetState::Streaming,
                "event=message.delta",
            ),
            (
                crate::render::PetSignal {
                    last_event_type: Some("tool.started"),
                    ..crate::render::PetSignal::default()
                },
                "running",
                PetState::Tool,
                "event=tool.started",
            ),
            (
                crate::render::PetSignal {
                    last_event_type: Some("message.completed"),
                    ..crate::render::PetSignal::default()
                },
                "idle",
                PetState::Done,
                "event=message.completed",
            ),
        ];
        for (signal, status, state, evidence) in cases {
            assert_eq!(pet_state_from(&signal, status), state);
            let lines = pet_card_lines(state, &signal, status);
            assert_eq!(
                lines[1],
                format!("reads: NIB {} from {}", pet_word(state), evidence),
                "{status}"
            );
        }
    }

    #[test]
    fn layout_decisions_match_geometry_exactly() {
        // The wide terminal perches; the block is the sprite width when the
        // caption is shorter than the sprite.
        let perch = pet_layout(64, 22, 0, PetState::Done, true);
        assert_eq!(perch.kind, PetLayoutKind::Perch);
        assert_eq!(perch.width, PET_WIDTH);
        // A longer caption widens the block up to the caption width.
        let wide = pet_layout(80, 24, 20, PetState::Approval, true);
        assert_eq!(wide.kind, PetLayoutKind::Perch);
        assert_eq!(wide.width, 12);
        // One row or one column short of the perch gates drops to the mini.
        assert_eq!(pet_layout(64, 21, 0, PetState::Done, true).kind, PetLayoutKind::Mini);
        assert_eq!(pet_layout(63, 22, 0, PetState::Done, true).kind, PetLayoutKind::Mini);
        let mini = pet_layout(63, 22, 0, PetState::Done, true);
        assert_eq!(mini.width, PET_MINI_WIDTH);
        // A wide header eats the room either form needs.
        assert_eq!(pet_layout(64, 22, 60, PetState::Done, true), PetLayout::HIDDEN);
        // The 40x12 terminal keeps every row for the product.
        assert_eq!(pet_layout(40, 12, 30, PetState::Done, true), PetLayout::HIDDEN);
        // Disabled is always hidden, however wide.
        assert_eq!(pet_layout(132, 40, 0, PetState::Done, false), PetLayout::HIDDEN);
    }

    #[test]
    fn layout_never_exceeds_available_room() {
        for width in [0, 1, 10, 30, 63, 64, 65, 80, 200] {
            for height in [0, 11, 21, 22, 23, 40] {
                for occupied in [0, 20, 63, 300] {
                    let layout = pet_layout(width, height, occupied, PetState::Approval, true);
                    if layout.kind != PetLayoutKind::Hidden {
                        let room = width.saturating_sub(occupied).saturating_sub(1);
                        assert!(
                            layout.width <= room,
                            "{width}x{height} occupied {occupied}: {:?}",
                            layout
                        );
                    } else {
                        assert_eq!(layout.width, 0);
                    }
                }
            }
        }
    }

    #[test]
    fn attach_pet_row_keeps_left_edge_and_exact_width() {
        assert_eq!(attach_pet_row("tab", "mini", 12), "tab     mini");
        // A row too long for the remaining columns is truncated, never the pet.
        assert_eq!(attach_pet_row("averylongheaderrow", "mini", 12), "averyl. mini");
        for row in ["", "x", "tab", "a very long header row indeed"] {
            for width in [0, 1, 5, 12, 40] {
                let attached = attach_pet_row(row, ",#, idle", width);
                assert_eq!(
                    visible_length(&attached),
                    width,
                    "{row:?} at {width}: {attached:?}"
                );
            }
        }
        assert_eq!(attach_pet_row("tab", "mini", 0), "");
    }
}
