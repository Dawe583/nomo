//! Transient toast stack: a pure state machine plus exact-width row rendering,
//! ported from the TypeScript source of truth `packages/cli/src/tui/toast.ts`
//! and the stack layout in `packages/cli/src/tui/workspace.ts` (TOAST_STACK_*
//! constants, `toastStackVisible`, `toastStackWidth`, `toastStackRows`).
//!
//! A toast queue never blocks the operator and never hides a safety state.
//! The queue caps its visible length, keeps sticky safety toasts past every
//! timer, and keeps every state legible as plain text: colour is decoration,
//! never signal, because the tone is always printed as a bracketed word.
//!
//! Determinism: nothing in this module reads a clock. Every time-dependent
//! decision takes an explicit `now_ms`, so tests and frame renders agree.
//!
//! ## Documented divergences from the TypeScript
//!
//! - **Row width**: TS `toastStackRows` returns rows padded to the full frame
//!   width with leading spaces (right alignment baked in). Here rows are
//!   content rows of exactly [`toast_stack_width`] cells; right-aligning them
//!   inside the frame is the integrator's job.
//! - **Icon storage**: TS `Toast.icon` is a free-form field, but every caller
//!   uses `toastIcon(tone)`. Rust derives the icon from [`ToastKind`] and the
//!   active symbol preset, so a hand-built entry cannot misalign width math.
//! - **Life-bar math**: TS uses floating point `ceil(remaining * 4)`. Rust
//!   uses exact integer ceil-division, mathematically identical for all
//!   realistic millisecond values and free of float rounding at boundaries.
//! - **Sanitization**: TS `sanitizeText` turns control characters into visible
//!   marks. Rust reuses the crate-wide [`fit`]/[`pad`] discipline, which maps
//!   newlines to the preset's newline glyph and other controls to spaces.
//! - **Negative ttl**: TS accepts a negative ttl as "use the default". Rust
//!   mirrors this with a signed `ttl_ms` parameter on [`ToastStack::push`];
//!   stored entries always carry the resolved non-negative ttl.

use crate::render::{char_cells, pad, Symbols};
use crate::theme::Tone;

// ---------------------------------------------------------------------------
// Constants (exact TS values)
// ---------------------------------------------------------------------------

/// The most toasts the stack shows at once (`TOAST_STACK_MAX`).
pub const TOAST_STACK_MAX: usize = 3;
/// Narrowest terminal that may carry the stack (`TOAST_STACK_MIN_COLUMNS`).
pub const TOAST_STACK_MIN_COLUMNS: usize = 60;
/// Shortest terminal that may carry the stack (`TOAST_STACK_MIN_ROWS`).
pub const TOAST_STACK_MIN_ROWS: usize = 18;
/// The narrowest stack that still reads as a message rather than a stub.
pub const TOAST_STACK_MIN_WIDTH: usize = 24;
/// The widest one toast may become, so it stays a notice, not a panel.
pub const TOAST_STACK_MAX_WIDTH: usize = 48;
/// Cells the remaining-life bar spends in front of the message.
pub const TOAST_STACK_BAR_CELLS: usize = 4;

/// Queue cap from TS `DEFAULT_TOAST_LIMITS.max`: four lines fit above the
/// prompt on an 80x24 terminal without pushing input off screen.
pub const DEFAULT_MAX_QUEUED: usize = 4;
/// Default lifetime from TS `DEFAULT_TOAST_LIMITS.defaultTtl`: four seconds
/// matches a readable glance, not a stare.
pub const DEFAULT_TTL_MS: u64 = 4000;

// ---------------------------------------------------------------------------
// Kinds and tones
// ---------------------------------------------------------------------------

/// The five TS `ToastTone` values.
///
/// Tone mapping to the crate theme ([`ToastKind::tone`]): `Info` →
/// [`Tone::Info`], `Success` → [`Tone::Success`], `Warning` →
/// [`Tone::Warning`], `Danger` → [`Tone::Error`], `Pending` →
/// [`Tone::Warning`]. Pending shares the warning colour because the palette
/// has no pending slot, exactly as in TS; the bracketed `[PENDING]` text
/// marker stays authoritative in every mode.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ToastKind {
    Info,
    Success,
    Warning,
    Danger,
    Pending,
}

impl ToastKind {
    /// The theme tone this kind paints in. Foreground only, never signal:
    /// the bracketed label is always printed alongside.
    pub fn tone(self) -> Tone {
        match self {
            ToastKind::Info => Tone::Info,
            ToastKind::Success => Tone::Success,
            ToastKind::Warning => Tone::Warning,
            ToastKind::Danger => Tone::Error,
            ToastKind::Pending => Tone::Warning,
        }
    }

    /// The uppercase bracketed label, the tone carrier that never depends
    /// on colour (`[INFO]`, `[SUCCESS]`, `[WARNING]`, `[DANGER]`, `[PENDING]`).
    pub fn label(self) -> &'static str {
        match self {
            ToastKind::Info => "INFO",
            ToastKind::Success => "SUCCESS",
            ToastKind::Warning => "WARNING",
            ToastKind::Danger => "DANGER",
            ToastKind::Pending => "PENDING",
        }
    }

    /// The single-cell leading icon. Unicode values are the exact TS
    /// `TOAST_ICONS` table; the ASCII tier degrades honestly: `●` → `*`,
    /// `◉` → `o`, `×` → `x`. `i` and `!` are already ASCII.
    ///
    /// TS note: the pictographs that would be obvious close/danger choices
    /// (U+2715, U+2716) count as two cells and would misalign every fitted
    /// line; U+00D7 and U+25CF are one cell everywhere, so they survive here.
    pub fn icon(self, ascii: bool) -> char {
        match (self, ascii) {
            (ToastKind::Info, _) => 'i',
            (ToastKind::Success, false) => '●',
            (ToastKind::Success, true) => '*',
            (ToastKind::Warning, _) => '!',
            (ToastKind::Danger, false) => '×',
            (ToastKind::Danger, true) => 'x',
            (ToastKind::Pending, false) => '◉',
            (ToastKind::Pending, true) => 'o',
        }
    }

    /// Tones that carry a pending operator obligation. The cap may not evict
    /// these while any droppable toast remains.
    pub fn is_safety(self) -> bool {
        matches!(self, ToastKind::Danger | ToastKind::Pending)
    }

    /// Normal toasts are expendable under pressure; warnings keep their slot
    /// because they also carry risk, just not an open obligation.
    pub fn is_droppable(self) -> bool {
        matches!(self, ToastKind::Info | ToastKind::Success)
    }
}

// ---------------------------------------------------------------------------
// Entries and the stack state machine
// ---------------------------------------------------------------------------

/// One raised toast. `ttl_ms == 0` is sticky: it never expires, exactly the
/// TS `ttl 0` rule. Entries are immutable once raised; re-raising the same
/// id replaces the entry and moves it to the front.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ToastEntry {
    /// Stable per event kind, so repeating the event updates the existing
    /// toast rather than stacking a new one on every keypress.
    pub id: String,
    pub kind: ToastKind,
    pub message: String,
    /// Milliseconds timestamp the toast was raised at, caller supplied.
    pub created_ms: u64,
    /// Milliseconds the toast stays visible. 0 means it never expires.
    pub ttl_ms: u64,
}

impl ToastEntry {
    /// A sticky toast carries an open obligation such as a pending approval,
    /// so no timer may ever clear it.
    pub fn is_sticky(&self) -> bool {
        self.ttl_ms == 0
    }
}

/// The toast queue: newest first at index 0, capped, with safety-aware
/// eviction. Pure state; rendering lives in [`toast_stack_rows`].
#[derive(Clone, Debug)]
pub struct ToastStack {
    entries: Vec<ToastEntry>,
    max_queued: usize,
    default_ttl_ms: u64,
}

impl Default for ToastStack {
    fn default() -> Self {
        Self::new()
    }
}

impl ToastStack {
    /// A queue with the TS default limits: cap 4, default ttl 4000 ms.
    pub fn new() -> Self {
        Self::with_limits(DEFAULT_MAX_QUEUED, DEFAULT_TTL_MS)
    }

    /// A queue with explicit limits, the TS `ToastLimits` shape.
    pub fn with_limits(max_queued: usize, default_ttl_ms: u64) -> Self {
        Self {
            entries: Vec::new(),
            max_queued,
            default_ttl_ms,
        }
    }

    /// Raise a toast, or replace the one with the same id. Newest first:
    /// one run state means one toast, and the newest report moves to the
    /// front where the operator is looking.
    ///
    /// `ttl_ms` mirrors the TS rule exactly: negative asks for the default
    /// without knowing it, 0 stays sticky, positive stays explicit.
    ///
    /// Cap eviction (exact TS): evict from the oldest end. A safety toast
    /// (danger/pending) at the cap boundary yields its eviction to the
    /// oldest droppable (info/success) toast instead, so a pending approval
    /// is never dropped silently by chatter. When nothing droppable remains,
    /// the cap applies as written rather than growing the queue.
    pub fn push(
        &mut self,
        id: impl Into<String>,
        kind: ToastKind,
        message: impl Into<String>,
        now_ms: u64,
        ttl_ms: i64,
    ) {
        let ttl_ms = if ttl_ms < 0 {
            self.default_ttl_ms
        } else {
            ttl_ms as u64
        };
        let raised = ToastEntry {
            id: id.into(),
            kind,
            message: message.into(),
            created_ms: now_ms,
            ttl_ms,
        };
        self.entries.retain(|entry| entry.id != raised.id);
        self.entries.insert(0, raised);
        let cap = self.max_queued;
        while self.entries.len() > cap {
            // Cap 0 means every raise evicts itself; the loop still
            // terminates because each pass removes exactly one entry.
            let oldest_is_safety = self
                .entries
                .last()
                .map(|entry| entry.kind.is_safety())
                .unwrap_or(false);
            if oldest_is_safety {
                let victim = self
                    .entries
                    .iter()
                    .rposition(|entry| entry.kind.is_droppable());
                match victim {
                    Some(index) => {
                        self.entries.remove(index);
                    }
                    None => {
                        self.entries.pop();
                    }
                }
            } else {
                self.entries.pop();
            }
        }
    }

    /// Age out positive-ttl toasts. Sticky toasts carry open obligations, so
    /// a timer must never clear them. The deadline comparison is strict: a
    /// toast whose age equals its ttl exactly has expired.
    pub fn expire(&mut self, now_ms: u64) {
        self.entries.retain(|entry| {
            entry.ttl_ms == 0 || now_ms.saturating_sub(entry.created_ms) < entry.ttl_ms
        });
    }

    /// Dismiss one toast by id, the operator's keyboard or click exit.
    pub fn dismiss(&mut self, id: &str) {
        self.entries.retain(|entry| entry.id != id);
    }

    /// Dismiss the newest toast, the TS Ctrl+B chord: a sticky notice has no
    /// timer, so the chord is its keyboard exit.
    pub fn dismiss_newest(&mut self) {
        if !self.entries.is_empty() {
            self.entries.remove(0);
        }
    }

    /// Every queued toast, newest first. Index 0 is the TS `active` toast.
    pub fn entries(&self) -> &[ToastEntry] {
        &self.entries
    }

    /// The toast currently on screen, the TS `host.active`.
    pub fn newest(&self) -> Option<&ToastEntry> {
        self.entries.first()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

// ---------------------------------------------------------------------------
// Geometry (exact TS constants and math)
// ---------------------------------------------------------------------------

/// Whether a frame may carry the transient toast stack at all.
///
/// Below this size the composer and the review keys own every row, and a
/// toast that pushed either off the frame would cost more than it delivered.
/// TS floors its inputs; integer terminal sizes make that a no-op here.
pub fn toast_stack_visible(columns: usize, rows: usize) -> bool {
    columns >= TOAST_STACK_MIN_COLUMNS && rows >= TOAST_STACK_MIN_ROWS
}

/// The width of one right-aligned toast row, or 0 when none can be drawn.
///
/// Exact TS: a frame narrower than `MIN_WIDTH + 2` drops the stack instead
/// of drawing a stub; otherwise the row is the frame minus two cells of
/// right margin, capped at `MAX_WIDTH`.
pub fn toast_stack_width(frame_width: usize) -> usize {
    if frame_width < TOAST_STACK_MIN_WIDTH + 2 {
        return 0;
    }
    TOAST_STACK_MAX_WIDTH.min(frame_width - 2)
}

// ---------------------------------------------------------------------------
// Glyphs
// ---------------------------------------------------------------------------

/// The three one-cell glyphs a toast row is composed from.
///
/// [`ToastGlyphs::from_symbols`] resolves the preset exactly like the TS
/// caller does (`getSymbols(preset).progress` plus the preset's close):
/// unicode fills with `█` and shades empty with `░`, ascii uses `#` and `-`;
/// close is `×` or ASCII `x`. The Rust `Symbols` struct carries no dedicated
/// progress cells, so the filled glyph reuses `scroll_thumb` — `█` in
/// unicode, `#` in ascii, exactly the TS preset values — and the empty and
/// close glyphs key off `symbols.ascii`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ToastGlyphs {
    pub filled: char,
    pub empty: char,
    pub close: char,
}

impl ToastGlyphs {
    pub fn from_symbols(symbols: &Symbols) -> Self {
        if symbols.ascii {
            ToastGlyphs {
                filled: symbols.scroll_thumb,
                empty: '-',
                close: 'x',
            }
        } else {
            ToastGlyphs {
                filled: symbols.scroll_thumb,
                empty: '░',
                close: '×',
            }
        }
    }

    /// The TS corruption guard: a glyph that is not exactly one terminal
    /// cell degrades to a readable ASCII mark rather than misaligning every
    /// fitted line. Single-cell glyphs pass through unchanged.
    fn validated(self) -> Self {
        ToastGlyphs {
            filled: if char_cells(self.filled) == 1 {
                self.filled
            } else {
                '#'
            },
            empty: if char_cells(self.empty) == 1 {
                self.empty
            } else {
                '-'
            },
            close: if char_cells(self.close) == 1 {
                self.close
            } else {
                'x'
            },
        }
    }
}

// ---------------------------------------------------------------------------
// Row rendering
// ---------------------------------------------------------------------------

/// One composed toast row. `text` is exactly [`toast_stack_width`] cells
/// wide for the frame width it was rendered at: life bar (4 cells), space,
/// the fitted message, space, close glyph. The integrator right-aligns it
/// and may paint it with `tone`; `id` is carried so a click on this row can
/// dismiss the right toast.
#[derive(Clone, Debug)]
pub struct ToastRow {
    pub id: String,
    pub kind: ToastKind,
    pub tone: Tone,
    pub text: String,
}

/// Cells of the life bar still lit for one toast at `now_ms`.
///
/// Exact TS semantics in integer math: a sticky toast (ttl 0) carries a full
/// bar because it has no deadline to measure; otherwise the lit cells are
/// `ceil(remaining / ttl * BAR_CELLS)` with the remaining clamped into
/// `[0, ttl]`. Ceil means any measurable life lights at least one cell, and
/// an exactly-half-spent toast lights exactly half the bar.
pub fn life_filled_cells(entry: &ToastEntry, now_ms: u64) -> usize {
    if entry.ttl_ms == 0 {
        return TOAST_STACK_BAR_CELLS;
    }
    let ttl = entry.ttl_ms;
    let elapsed = now_ms
        .saturating_sub(entry.created_ms)
        .min(ttl);
    let remaining = ttl - elapsed;
    let bar = TOAST_STACK_BAR_CELLS as u64;
    ((remaining * bar + ttl - 1) / ttl) as usize
}

/// The transient notice stack: the newest few toasts as exact-width content
/// rows, newest first.
///
/// Each row carries a thin bar of the life the toast has left, so a notice
/// about to fade says so instead of vanishing mid-read. Rows are exactly
/// `toast_stack_width(frame_width)` cells wide; right alignment inside the
/// frame is the integrator's job (TS baked leading spaces into the row —
/// see the module divergence note). Returns an empty vec when the stack is
/// empty or the frame is too narrow for a readable message.
pub fn toast_stack_rows(
    stack: &ToastStack,
    frame_width: usize,
    now_ms: u64,
    max_visible: Option<usize>,
    glyphs: ToastGlyphs,
    symbols: &Symbols,
) -> Vec<ToastRow> {
    let toast_width = toast_stack_width(frame_width);
    if toast_width == 0 || stack.is_empty() {
        return Vec::new();
    }
    let maximum = max_visible.unwrap_or(TOAST_STACK_MAX).max(1);
    let glyphs = glyphs.validated();
    // Layout: bar (4) + ' ' + message + ' ' + close (1) == toast_width,
    // so the message budget is the width minus BAR_CELLS and three singles.
    let message_width = toast_width.saturating_sub(TOAST_STACK_BAR_CELLS + 3).max(1);
    stack
        .entries
        .iter()
        .take(maximum)
        .map(|entry| {
            let message = format!(
                "{} [{}] {}",
                entry.kind.icon(symbols.ascii),
                entry.kind.label(),
                entry.message
            );
            // fit/pad sanitize control characters on the way, so one toast
            // can never claim two lines or corrupt the row geometry.
            let fitted = pad(&message, message_width, symbols);
            let filled_cells = life_filled_cells(entry, now_ms);
            let mut row = String::new();
            for _ in 0..filled_cells {
                row.push(glyphs.filled);
            }
            for _ in filled_cells..TOAST_STACK_BAR_CELLS {
                row.push(glyphs.empty);
            }
            row.push(' ');
            row.push_str(&fitted);
            row.push(' ');
            row.push(glyphs.close);
            ToastRow {
                id: entry.id.clone(),
                kind: entry.kind,
                tone: entry.kind.tone(),
                text: row,
            }
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::{visible_len, ASCII_SYMBOLS, UNICODE_SYMBOLS};

    fn stack() -> ToastStack {
        ToastStack::new()
    }

    fn raise(stack: &mut ToastStack, id: &str, kind: ToastKind, at: u64) {
        stack.push(id, kind, format!("message {id}"), at, 4000);
    }

    // -- ordering and replacement ------------------------------------------

    #[test]
    fn stacking_order_is_newest_first() {
        let mut stack = stack();
        raise(&mut stack, "a", ToastKind::Info, 1_000);
        raise(&mut stack, "b", ToastKind::Success, 2_000);
        raise(&mut stack, "c", ToastKind::Warning, 3_000);
        let ids: Vec<&str> = stack.entries().iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["c", "b", "a"]);
        assert_eq!(stack.newest().unwrap().id, "c");
    }

    #[test]
    fn re_raise_by_id_replaces_and_moves_to_front() {
        let mut stack = stack();
        raise(&mut stack, "a", ToastKind::Info, 1_000);
        raise(&mut stack, "b", ToastKind::Success, 2_000);
        stack.push("a", ToastKind::Danger, "updated", 3_000, 4000);
        assert_eq!(stack.len(), 2);
        let first = &stack.entries()[0];
        assert_eq!(first.id, "a");
        assert_eq!(first.kind, ToastKind::Danger);
        assert_eq!(first.message, "updated");
        assert_eq!(first.created_ms, 3_000);
    }

    #[test]
    fn negative_ttl_means_default_and_zero_is_sticky() {
        let mut stack = stack();
        stack.push("d", ToastKind::Info, "defaulted", 0, -1);
        stack.push("s", ToastKind::Info, "sticky", 0, 0);
        assert_eq!(stack.entries()[0].ttl_ms, 0);
        assert!(stack.entries()[0].is_sticky());
        assert_eq!(stack.entries()[1].ttl_ms, DEFAULT_TTL_MS);
    }

    // -- cap and eviction ----------------------------------------------------

    #[test]
    fn queue_caps_at_max_queued() {
        let mut stack = stack();
        for index in 0..6 {
            raise(&mut stack, &format!("t{index}"), ToastKind::Info, index * 1_000);
        }
        assert_eq!(stack.len(), DEFAULT_MAX_QUEUED);
        assert_eq!(stack.newest().unwrap().id, "t5");
        // Oldest evicted first: t0 and t1 are gone.
        assert!(stack.entries().iter().all(|e| e.id != "t0"));
        assert!(stack.entries().iter().all(|e| e.id != "t1"));
    }

    #[test]
    fn safety_toast_at_boundary_evicts_oldest_droppable_instead() {
        let mut stack = stack();
        raise(&mut stack, "info", ToastKind::Info, 1_000);
        raise(&mut stack, "danger", ToastKind::Danger, 2_000);
        raise(&mut stack, "warn", ToastKind::Warning, 3_000);
        raise(&mut stack, "success", ToastKind::Success, 4_000);
        // Queue is full: [success, warn, danger, info]. Raising once more
        // puts danger (a safety tone) at the eviction boundary after the
        // oldest normal pops... push a fifth: oldest is info (droppable,
        // not safety) so it pops normally first.
        raise(&mut stack, "extra", ToastKind::Info, 5_000);
        assert_eq!(stack.len(), 4);
        assert!(stack.entries().iter().all(|e| e.id != "info"));
        // Now the oldest end is the danger toast. One more raise must evict
        // a droppable (success) rather than the safety toast.
        raise(&mut stack, "last", ToastKind::Info, 6_000);
        assert_eq!(stack.len(), 4);
        assert!(stack.entries().iter().any(|e| e.id == "danger"));
        assert!(stack.entries().iter().all(|e| e.id != "success"));
    }

    #[test]
    fn warnings_are_not_droppable_but_pop_when_oldest() {
        let mut stack = stack();
        raise(&mut stack, "warn", ToastKind::Warning, 1_000);
        raise(&mut stack, "d1", ToastKind::Danger, 2_000);
        raise(&mut stack, "d2", ToastKind::Danger, 3_000);
        raise(&mut stack, "d3", ToastKind::Danger, 4_000);
        // Full: [d3, d2, d1, warn]. Next raise: oldest is a warning, which
        // is neither safety nor droppable, so the cap applies as written.
        raise(&mut stack, "new", ToastKind::Info, 5_000);
        assert!(stack.entries().iter().all(|e| e.id != "warn"));
    }

    #[test]
    fn all_safety_queue_still_caps() {
        let mut stack = stack();
        for index in 0..5 {
            raise(&mut stack, &format!("d{index}"), ToastKind::Pending, index * 1_000);
        }
        assert_eq!(stack.len(), DEFAULT_MAX_QUEUED);
        assert!(stack.entries().iter().all(|e| e.id != "d0"));
    }

    // -- expiry --------------------------------------------------------------

    #[test]
    fn expiry_uses_strict_deadline() {
        let mut stack = stack();
        raise(&mut stack, "a", ToastKind::Info, 1_000);
        // One millisecond before the deadline the toast survives.
        stack.expire(1_000 + 3_999);
        assert_eq!(stack.len(), 1);
        // Exactly at the deadline it has expired.
        stack.expire(1_000 + 4_000);
        assert!(stack.is_empty());
    }

    #[test]
    fn sticky_toast_never_expires() {
        let mut stack = stack();
        stack.push("sticky", ToastKind::Danger, "approval pending", 1_000, 0);
        stack.expire(1_000 + 365 * 24 * 3_600_000);
        assert_eq!(stack.len(), 1);
    }

    #[test]
    fn dismiss_removes_by_id_only() {
        let mut stack = stack();
        raise(&mut stack, "a", ToastKind::Info, 1_000);
        raise(&mut stack, "b", ToastKind::Info, 2_000);
        stack.dismiss("missing");
        assert_eq!(stack.len(), 2);
        stack.dismiss("a");
        assert_eq!(stack.len(), 1);
        assert_eq!(stack.newest().unwrap().id, "b");
        stack.dismiss_newest();
        assert!(stack.is_empty());
    }

    // -- geometry constants ----------------------------------------------------

    #[test]
    fn visibility_thresholds_are_exact() {
        assert!(toast_stack_visible(60, 18));
        assert!(!toast_stack_visible(59, 18));
        assert!(!toast_stack_visible(60, 17));
    }

    #[test]
    fn width_math_matches_ts() {
        // Too narrow for a message: the stack drops instead of a stub.
        assert_eq!(toast_stack_width(20), 0);
        assert_eq!(toast_stack_width(25), 0);
        // Boundary: MIN_WIDTH + 2 is the first drawable frame width.
        assert_eq!(toast_stack_width(26), 24);
        // Uncapped width is frame minus two cells of margin.
        assert_eq!(toast_stack_width(40), 38);
        // The cap keeps a toast a notice, not a panel.
        assert_eq!(toast_stack_width(116), TOAST_STACK_MAX_WIDTH);
        assert_eq!(toast_stack_width(300), TOAST_STACK_MAX_WIDTH);
    }

    // -- life bar fill ratios ---------------------------------------------------

    fn bar_of(kind: ToastKind, at: u64, ttl: i64, now: u64) -> usize {
        let entry = ToastEntry {
            id: "x".to_string(),
            kind,
            message: "m".to_string(),
            created_ms: at,
            ttl_ms: ttl.max(0) as u64,
        };
        life_filled_cells(&entry, now)
    }

    #[test]
    fn life_bar_fill_ratios_at_exact_deadlines() {
        // Fresh: full bar. Half spent: exactly half. Quarter left: one cell.
        assert_eq!(bar_of(ToastKind::Info, 1_000, 4_000, 1_000), 4);
        assert_eq!(bar_of(ToastKind::Info, 1_000, 4_000, 3_000), 2);
        assert_eq!(bar_of(ToastKind::Info, 1_000, 4_000, 4_000), 1);
        // Exactly at the deadline nothing is lit (the toast is about to be
        // expired, but a frame drawn before expiry still renders honestly).
        assert_eq!(bar_of(ToastKind::Info, 1_000, 4_000, 5_000), 0);
        // Overdue but not yet expired: clamped to zero, never negative.
        assert_eq!(bar_of(ToastKind::Info, 1_000, 4_000, 9_000), 0);
        // A frame drawn before the raise timestamp clamps to a full bar.
        assert_eq!(bar_of(ToastKind::Info, 1_000, 4_000, 500), 4);
        // Ceil means any measurable life lights at least one cell.
        assert_eq!(bar_of(ToastKind::Info, 1_000, 4_000, 4_999), 1);
        // Sticky: no deadline to measure, so the bar stays full forever.
        assert_eq!(bar_of(ToastKind::Danger, 1_000, 0, 999_999), 4);
    }

    // -- row rendering ----------------------------------------------------------

    fn rows_for(
        stack: &ToastStack,
        frame_width: usize,
        now: u64,
        symbols: &Symbols,
    ) -> Vec<ToastRow> {
        toast_stack_rows(
            stack,
            frame_width,
            now,
            None,
            ToastGlyphs::from_symbols(symbols),
            symbols,
        )
    }

    #[test]
    fn rows_are_exact_width_with_bar_message_close() {
        let mut stack = stack();
        raise(&mut stack, "a", ToastKind::Info, 1_000);
        let rows = rows_for(&stack, 116, 1_000, &UNICODE_SYMBOLS);
        assert_eq!(rows.len(), 1);
        let row = &rows[0];
        assert_eq!(visible_len(&row.text), toast_stack_width(116));
        // Fresh toast: full bar, then the bracketed tone and message, and
        // the close affordance is the last printable cell.
        assert!(row.text.starts_with("████ i [INFO] message a"));
        assert!(row.text.ends_with('×'));
        assert_eq!(row.tone, Tone::Info);
        assert_eq!(row.id, "a");
    }

    #[test]
    fn visible_rows_cap_at_toast_stack_max() {
        let mut stack = stack();
        for index in 0..4 {
            raise(&mut stack, &format!("t{index}"), ToastKind::Info, 1_000 + index);
        }
        assert_eq!(stack.len(), 4, "the queue itself holds four");
        let rows = rows_for(&stack, 116, 1_000, &UNICODE_SYMBOLS);
        assert_eq!(rows.len(), TOAST_STACK_MAX, "the stack renders at most three");
        // Newest first: t3 is the front row.
        assert_eq!(rows[0].id, "t3");
    }

    #[test]
    fn half_spent_toast_states_life_in_cells() {
        let mut stack = stack();
        raise(&mut stack, "a", ToastKind::Info, 1_000);
        let rows = rows_for(&stack, 116, 3_000, &UNICODE_SYMBOLS);
        assert!(rows[0].text.starts_with("██░░ i [INFO]"));
    }

    #[test]
    fn sticky_toast_keeps_full_bar() {
        let mut stack = stack();
        stack.push("s", ToastKind::Danger, "approval expired", 1_000, 0);
        let rows = rows_for(&stack, 116, 1_000 + 60_000, &UNICODE_SYMBOLS);
        assert!(rows[0].text.starts_with("████ × [DANGER] approval expired"));
        assert_eq!(rows[0].tone, Tone::Error);
    }

    #[test]
    fn message_clips_to_width_and_never_overflows() {
        let mut stack = stack();
        stack.push(
            "long",
            ToastKind::Warning,
            "x".repeat(200),
            1_000,
            4_000,
        );
        for frame_width in [26, 40, 116] {
            let rows = rows_for(&stack, frame_width, 1_000, &UNICODE_SYMBOLS);
            assert_eq!(rows.len(), 1);
            assert_eq!(visible_len(&rows[0].text), toast_stack_width(frame_width));
        }
    }

    #[test]
    fn control_characters_cannot_break_row_geometry() {
        let mut stack = stack();
        stack.push(
            "evil",
            ToastKind::Info,
            "line one\nline two\twith controls",
            1_000,
            4_000,
        );
        let rows = rows_for(&stack, 116, 1_000, &UNICODE_SYMBOLS);
        assert_eq!(visible_len(&rows[0].text), toast_stack_width(116));
        assert!(!rows[0].text.contains('\n'));
        assert!(!rows[0].text.contains('\t'));
    }

    // -- ascii degradation ------------------------------------------------------

    #[test]
    fn ascii_tier_degrades_every_glyph_honestly() {
        let mut stack = stack();
        raise(&mut stack, "i", ToastKind::Info, 1_000);
        raise(&mut stack, "s", ToastKind::Success, 1_000);
        raise(&mut stack, "d", ToastKind::Danger, 1_000);
        let rows = rows_for(&stack, 116, 1_000, &ASCII_SYMBOLS);
        assert_eq!(rows.len(), 3);
        for row in &rows {
            assert_eq!(visible_len(&row.text), toast_stack_width(116));
            assert!(row.text.is_ascii(), "ascii preset emits ascii only");
            assert!(row.text.starts_with("####"));
            assert!(row.text.ends_with('x'));
        }
        assert!(rows[0].text.contains("x [DANGER]"));
        assert!(rows[1].text.contains("* [SUCCESS]"));
        assert!(rows[2].text.contains("i [INFO]"));
    }

    #[test]
    fn unicode_icons_match_ts_table() {
        assert_eq!(ToastKind::Info.icon(false), 'i');
        assert_eq!(ToastKind::Success.icon(false), '●');
        assert_eq!(ToastKind::Warning.icon(false), '!');
        assert_eq!(ToastKind::Danger.icon(false), '×');
        assert_eq!(ToastKind::Pending.icon(false), '◉');
        for kind in [
            ToastKind::Info,
            ToastKind::Success,
            ToastKind::Warning,
            ToastKind::Danger,
            ToastKind::Pending,
        ] {
            assert_eq!(char_cells(kind.icon(false)), 1);
            assert_eq!(char_cells(kind.icon(true)), 1);
        }
    }

    #[test]
    fn corrupt_glyphs_fall_back_to_ascii_marks() {
        let mut stack = stack();
        raise(&mut stack, "a", ToastKind::Info, 1_000);
        // Wide (two-cell) glyphs are corrupt table entries: they must degrade
        // to one-cell ASCII marks rather than misalign the row.
        let bad = ToastGlyphs {
            filled: '\u{4e16}',
            empty: '\u{3000}',
            close: '×',
        };
        let rows = toast_stack_rows(&stack, 116, 1_000, None, bad, &UNICODE_SYMBOLS);
        assert_eq!(visible_len(&rows[0].text), toast_stack_width(116));
        assert!(rows[0].text.starts_with("####"));
    }

    // -- empty and narrow ---------------------------------------------------------

    #[test]
    fn empty_stack_is_invisible() {
        let stack = stack();
        assert!(rows_for(&stack, 116, 1_000, &UNICODE_SYMBOLS).is_empty());
    }

    #[test]
    fn narrow_frame_drops_the_stack() {
        let mut stack = stack();
        raise(&mut stack, "a", ToastKind::Info, 1_000);
        assert!(rows_for(&stack, 20, 1_000, &UNICODE_SYMBOLS).is_empty());
    }

    // -- tone mapping ------------------------------------------------------------

    #[test]
    fn tone_mapping_matches_ts_palette_keys() {
        assert_eq!(ToastKind::Info.tone(), Tone::Info);
        assert_eq!(ToastKind::Success.tone(), Tone::Success);
        assert_eq!(ToastKind::Warning.tone(), Tone::Warning);
        assert_eq!(ToastKind::Danger.tone(), Tone::Error);
        // Pending shares the warning colour; the text marker stays
            // authoritative in every mode.
        assert_eq!(ToastKind::Pending.tone(), Tone::Warning);
    }
}
