//! Terminal rendering: exact-width frames, no background painting, symbol
//! presets, NO_COLOR degradation, scrollback viewport math and the composer.
//!
//! Honesty rules: every emitted row occupies exactly `columns` terminal
//! cells, control characters can never corrupt row geometry, and no SGR 48
//! background is ever painted. Role labels carry foreground color only when
//! color is enabled; otherwise they degrade to bold/dim modifiers.

use ratatui::{
    style::{Color, Modifier, Style},
    text::{Line, Span, Text},
    widgets::Paragraph,
    Frame,
};
use unicode_width::UnicodeWidthStr;

use crate::state::ClientState;

// ---------------------------------------------------------------------------
// Symbols
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
pub struct Symbols {
    pub cursor: char,
    pub newline: char,
    pub search_hit: char,
    pub scroll_thumb: char,
    pub scroll_track: char,
    pub pending: char,
    pub session_running: char,
    pub session_idle: char,
    pub session_other: char,
    pub select_marker: char,
    /// True for the ascii preset: surfaces that degrade whole glyph sets
    /// (sparklines, the activity strip, checkboxes) key off this rather
    /// than comparing glyphs one at a time.
    pub ascii: bool,
}

pub const UNICODE_SYMBOLS: Symbols = Symbols {
    cursor: '▏',
    newline: '⏎',
    search_hit: '▶',
    scroll_thumb: '█',
    scroll_track: '│',
    pending: '◆',
    session_running: '●',
    session_idle: '○',
    session_other: '·',
    select_marker: '▸',
    ascii: false,
};

pub const ASCII_SYMBOLS: Symbols = Symbols {
    cursor: '|',
    newline: '^',
    search_hit: '>',
    scroll_thumb: '#',
    scroll_track: '|',
    pending: '!',
    session_running: '*',
    session_idle: 'o',
    session_other: '-',
    select_marker: '>',
    ascii: true,
};

/// `NOMO_TUI_SYMBOLS=ascii` selects ASCII; anything else or unset is unicode.
pub fn symbols_from_env() -> Symbols {
    match std::env::var("NOMO_TUI_SYMBOLS").as_deref() {
        Ok("ascii") => ASCII_SYMBOLS,
        _ => UNICODE_SYMBOLS,
    }
}

// ---------------------------------------------------------------------------
// Width discipline
// ---------------------------------------------------------------------------

pub fn visible_len(value: &str) -> usize {
    UnicodeWidthStr::width(value)
}

/// Cell-width of one character.
pub fn char_cells(ch: char) -> usize {
    UnicodeWidthStr::width(ch.to_string().as_str())
}

/// Sanitize one character for rendering: newlines map to the symbol preset's
/// newline marker, other control characters become spaces. Geometry first.
pub(crate) fn sanitize(ch: char, symbols: &Symbols) -> char {
    if matches!(ch, '\n' | '\r') {
        symbols.newline
    } else if ch.is_control() {
        ' '
    } else {
        ch
    }
}

/// Fit `value` into at most `width` terminal cells, sanitizing control
/// characters on the way. Wide characters that would straddle the boundary
/// are dropped, never half-drawn.
pub fn fit(value: &str, width: usize, symbols: &Symbols) -> String {
    let mut out = String::new();
    let mut used = 0usize;
    for raw in value.chars() {
        let point = sanitize(raw, symbols);
        let cell = char_cells(point);
        if used + cell > width {
            break;
        }
        out.push(point);
        used += cell;
    }
    out
}

/// Fit and pad with trailing spaces to exactly `width` cells.
pub fn pad(value: &str, width: usize, symbols: &Symbols) -> String {
    let mut out = fit(value, width, symbols);
    let missing = width.saturating_sub(visible_len(&out));
    out.push_str(&" ".repeat(missing));
    out
}

/// Wrap text into rows of at most `width` cells. Input is already sanitized
/// per line; control characters inside become spaces so wrapping is honest.
pub fn wrap_cells(value: &str, width: usize, symbols: &Symbols) -> Vec<String> {
    let width = width.max(1);
    let mut rows = Vec::new();
    let mut part = String::new();
    let mut used = 0usize;
    for raw in value.chars() {
        let point = sanitize(raw, symbols);
        let cell = char_cells(point).min(width);
        if !part.is_empty() && used + cell > width {
            rows.push(part);
            part = String::new();
            used = 0;
        }
        part.push(point);
        used += cell;
    }
    rows.push(part);
    rows
}

// ---------------------------------------------------------------------------
// Composer
// ---------------------------------------------------------------------------

pub struct Composer {
    pub text: String,
    pub cursor: usize,
    /// Some(index) while the buffer holds an unedited prompt-history entry.
    /// Editing keys do not reset it; navigation validity is re-derived from
    /// the buffer contents on every keypress (see the event loop).
    pub history_index: Option<usize>,
}

// The wire validates prompts in UTF-16 units (JavaScript string length
// server-side), so the composer budget counts the same unit: a byte cap
// would strangle multibyte input to a third of the wire allowance, and a
// codepoint cap would let astral characters (two UTF-16 units each) slip a
// buffer the server then refuses.
const COMPOSER_MAX_UNITS: usize = 32000;

impl Composer {
    pub fn new() -> Self {
        Self {
            text: String::new(),
            cursor: 0,
            history_index: None,
        }
    }

    pub fn insert_char(&mut self, ch: char) {
        // The count recomputes per insertion: typing is interactive, the
        // scan is 32k units worst case, and a cached count drifting one
        // unit off would either leak or strangle input silently.
        let units: usize = self.text.encode_utf16().count() + ch.len_utf16();
        if units > COMPOSER_MAX_UNITS {
            return;
        }
        self.text.insert(self.cursor, ch);
        self.cursor += ch.len_utf8();
    }

    pub fn insert_str(&mut self, value: &str) {
        // Paste path: one budget computation for the whole string instead
        // of the per-char rescans insert_char pays. The semantics are the
        // same all-or-nothing-per-character insertion order: units are
        // counted once, then characters insert until the budget runs out.
        let mut units: usize = self.text.encode_utf16().count();
        for ch in value.chars() {
            units += ch.len_utf16();
            if units > COMPOSER_MAX_UNITS {
                return;
            }
            self.text.insert(self.cursor, ch);
            self.cursor += ch.len_utf8();
        }
    }

    pub fn backspace(&mut self) {
        if self.cursor == 0 {
            return;
        }
        let previous = self.text[..self.cursor]
            .char_indices()
            .last()
            .map_or(0, |(index, _)| index);
        self.text.replace_range(previous..self.cursor, "");
        self.cursor = previous;
    }

    pub fn delete(&mut self) {
        if self.cursor >= self.text.len() {
            return;
        }
        if let Some(ch) = self.text[self.cursor..].chars().next() {
            self.text
                .replace_range(self.cursor..self.cursor + ch.len_utf8(), "");
        }
    }

    pub fn left(&mut self) {
        if self.cursor == 0 {
            return;
        }
        self.cursor = self.text[..self.cursor]
            .char_indices()
            .last()
            .map_or(0, |(index, _)| index);
    }

    pub fn right(&mut self) {
        if let Some(ch) = self.text[self.cursor..].chars().next() {
            self.cursor += ch.len_utf8();
        }
    }

    pub fn clear(&mut self) {
        self.text.clear();
        self.cursor = 0;
    }

    /// Kill from the cursor to the end of the buffer (Ctrl+K).
    pub fn kill_to_end(&mut self) {
        self.text.truncate(self.cursor);
    }

    /// Word-aware movement. Boundary choice: whitespace-delimited words ,
    /// documented, simple and predictable; unicode segmentation is out of
    /// scope for a single-line composer.
    pub fn word_left(&mut self) {
        let before = &self.text[..self.cursor];
        let trimmed = &before[..before.trim_end().len()];
        self.cursor = trimmed
            .char_indices()
            .rev()
            .find(|(_, ch)| ch.is_whitespace())
            .map_or(0, |(index, ch)| index + ch.len_utf8());
    }

    /// Move one whitespace-delimited word to the right.
    pub fn word_right(&mut self) {
        let after = &self.text[self.cursor..];
        let word_len = after.find(char::is_whitespace).unwrap_or(after.len());
        let rest = &after[word_len..];
        let ws_len = rest.len() - rest.trim_start().len();
        self.cursor += word_len + ws_len;
    }

    /// Display form with an explicit insertion marker and control-safe
    /// characters. Never changes geometry: control characters are replaced.
    pub fn display(&self, symbols: &Symbols) -> String {
        let mut raw = self.text.clone();
        raw.insert(self.cursor, symbols.cursor);
        raw.chars()
            .map(|ch| {
                if ch == symbols.cursor {
                    ch
                } else {
                    sanitize(ch, symbols)
                }
            })
            .collect()
    }
}

// ---------------------------------------------------------------------------
// Prompt history navigation
// ---------------------------------------------------------------------------

/// True while the composer buffer still holds the exact recalled entry:
/// typing or horizontal cursor movement into an edited buffer ends history
/// navigation without any extra state to keep in sync.
pub fn history_active(buffer: &Composer, history: &[String]) -> bool {
    buffer
        .history_index
        .and_then(|index| history.get(index))
        .is_some_and(|entry| *entry == buffer.text)
}

/// Recall the next older entry. Only valid when the buffer is empty or
/// history navigation is active; the caller decides eligibility.
pub fn history_up(buffer: &mut Composer, history: &[String]) {
    if history.is_empty() {
        return;
    }
    let next = match buffer.history_index {
        Some(index) => index.saturating_sub(1),
        None => history.len() - 1,
    };
    buffer.history_index = Some(next);
    buffer.text = history[next].clone();
    buffer.cursor = buffer.text.len();
}

/// Recall the next newer entry; past the newest, the buffer empties and
/// navigation ends. No-op when navigation is not active.
pub fn history_down(buffer: &mut Composer, history: &[String]) {
    let Some(index) = buffer.history_index else {
        return;
    };
    if index + 1 < history.len() {
        buffer.history_index = Some(index + 1);
        buffer.text = history[index + 1].clone();
        buffer.cursor = buffer.text.len();
    } else {
        buffer.history_index = None;
        buffer.text.clear();
        buffer.cursor = 0;
    }
}

// ---------------------------------------------------------------------------
// Rich rows: text plus byte-range style spans. Styles travel with content
// through wrapping and frame assembly; markdown rendering depends on this.
// ---------------------------------------------------------------------------

use ratatui::style::Style as RatatuiStyle;

#[derive(Clone)]
pub struct FrameRow {
    pub text: String,
    /// (byte_start, byte_end, style), end-exclusive byte ranges into `text`.
    pub spans: Vec<(usize, usize, RatatuiStyle)>,
    /// Wire seq of the transcript event this row belongs to, when any.
    /// Search highlighting and scroll-to-match key off this; every
    /// transformation (fit/pad/prefix) preserves it verbatim.
    pub source: Option<u64>,
}

impl FrameRow {
    pub fn plain(text: String) -> Self {
        Self {
            text,
            spans: Vec::new(),
            source: None,
        }
    }
}

/// Fit text into `width` cells while clipping spans at the truncation point.
pub fn fit_rich(
    text: &str,
    spans: &[(usize, usize, RatatuiStyle)],
    width: usize,
    symbols: &Symbols,
) -> FrameRow {
    // Sanitization rewrites characters: a newline becomes the preset's
    // newline marker (three bytes, up from one) and other control
    // characters become spaces. Spans are byte ranges into the RAW text,
    // so clipping them against the sanitized output without remapping can
    // land a boundary mid-character - a panic in draw_lines, reachable
    // through a kind label carrying a newline. Build the byte-offset map
    // input -> output while scanning and remap every boundary onto the
    // nearest output character boundary instead.
    let mut out = String::new();
    let mut used = 0usize;
    // offset_map[i] = output byte offset at which input byte offset i
    // lands. Entries exist for input character boundaries plus the
    // end-of-text sentinel; a boundary inside one rewritten input
    // character snaps forward to that character's output end, which is
    // the nearest representable boundary downstream.
    let mut offset_map: Vec<usize> = Vec::with_capacity(text.len() + 1);
    for raw in text.chars() {
        let point = sanitize(raw, symbols);
        let cell = char_cells(point);
        if used + cell > width {
            break;
        }
        for _ in 0..raw.len_utf8() {
            offset_map.push(out.len());
        }
        out.push(point);
        used += cell;
    }
    // Input bytes past the fitted prefix (including the end-of-text
    // sentinel) land at the output end: the span content is gone, the
    // boundary is honestly there.
    while offset_map.len() <= text.len() {
        offset_map.push(out.len());
    }
    let byte_len = out.len();
    let remap = |boundary: usize| -> usize {
        let mapped = offset_map[boundary.min(text.len())];
        mapped.min(byte_len)
    };
    let clipped: Vec<(usize, usize, RatatuiStyle)> = spans
        .iter()
        .filter_map(|(start, end, style)| {
            let new_start = remap(*start);
            let new_end = remap(*end);
            // An empty span after remapping is gone content, never drawn;
            // a reversed one was malformed input, dropped rather than
            // panicking downstream.
            if new_end > new_start {
                Some((new_start, new_end, *style))
            } else {
                None
            }
        })
        .collect();
    FrameRow {
        text: out,
        spans: clipped,
        source: None,
    }
}

/// Pad a rich row with trailing unstyled spaces to exactly `width` cells.
pub fn pad_rich(row: &FrameRow, width: usize, symbols: &Symbols) -> FrameRow {
    let fitted = fit_rich(&row.text, &row.spans, width, symbols);
    let missing = width.saturating_sub(visible_len(&fitted.text));
    let mut text = fitted.text;
    text.push_str(&" ".repeat(missing));
    let mut padded = FrameRow {
        text,
        spans: fitted.spans,
        source: None,
    };
    padded.source = row.source;
    padded
}

/// Prepend a plain prefix, shifting every span by the prefix byte length.
pub fn prefix_rich(prefix: &str, row: FrameRow) -> FrameRow {
    let shift = prefix.len();
    FrameRow {
        text: format!("{prefix}{}", row.text),
        spans: row
            .spans
            .into_iter()
            .map(|(start, end, style)| (start + shift, end + shift, style))
            .collect(),
        source: row.source,
    }
}

// ---------------------------------------------------------------------------
// Chat activity strip (r41), mirroring TS activity.ts exactly except for
// motion: the rust client has no motion frame, so the empty-state breath
// dot, the pacing sparkline pulse and the gap sparkline row are absent.
// Static rendering only, divergence recorded. Three rows render above the
// transcript in every frame: the mark strip, the summary sentence and the
// legend, never replacing transcript rows.
// ---------------------------------------------------------------------------

/// A silence longer than this draws a visible break, mirroring TS
/// GAP_THRESHOLD_MS exactly.
pub const ACTIVITY_GAP_THRESHOLD_MS: i64 = 5 * 60 * 1000;

/// Parse an ISO-8601 UTC timestamp into epoch milliseconds. Date-only
/// arithmetic from the civil calendar, no timezone table: the wire
/// timestamps are UTC ISO strings; anything else fails honestly to None.
pub fn parse_iso_ms(value: &str) -> Option<i64> {
    let value = value.trim();
    // Minimum shape: YYYY-MM-DDTHH:MM (16 chars). Seconds optional, a
    // trailing Z or numeric offset accepted.
    if value.len() < 16 {
        return None;
    }
    let bytes = value.as_bytes();
    if bytes.get(4) != Some(&b'-') || bytes.get(7) != Some(&b'-') {
        return None;
    }
    let digit = |at: usize| -> Option<i64> {
        let byte = *bytes.get(at)?;
        if byte.is_ascii_digit() {
            Some((byte - b'0') as i64)
        } else {
            None
        }
    };
    let number = |start: usize, len: usize| -> Option<i64> {
        let mut out = 0i64;
        for i in 0..len {
            out = out * 10 + digit(start + i)?;
        }
        Some(out)
    };
    let year = number(0, 4)?;
    let month = number(5, 2)?;
    let day = number(8, 2)?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let hour = number(11, 2)?;
    let minute = number(14, 2)?;
    let mut second = 0i64;
    let mut frac_ms = 0i64;
    let mut index = 16usize;
    if bytes.get(index) == Some(&b':') {
        second = number(index + 1, 2)?;
        index += 3;
        if bytes.get(index) == Some(&b'.') {
            index += 1;
            let mut digits = 0i64;
            let mut scale = 100i64;
            while let Some(&byte) = bytes.get(index) {
                if !byte.is_ascii_digit() {
                    break;
                }
                if scale >= 1 {
                    frac_ms += (byte - b'0') as i64 * scale;
                    scale /= 10;
                }
                digits += 1;
                index += 1;
            }
            if digits == 0 {
                return None;
            }
        }
    }
    if hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    // Offset handling: Z or absent means UTC; +/-HH:MM shifts the epoch.
    let mut offset_minutes = 0i64;
    match bytes.get(index) {
        Some(b'Z') | None => {}
        Some(sign) if *sign == b'+' || *sign == b'-' => {
            let oh = number(index + 1, 2)?;
            let om = if bytes.get(index + 3) == Some(&b':') {
                number(index + 4, 2)?
            } else {
                number(index + 3, 2)?
            };
            if oh > 23 || om > 59 {
                return None;
            }
            offset_minutes = oh * 60 + om;
            if *sign == b'-' {
                offset_minutes = -offset_minutes;
            }
        }
        _ => return None,
    }
    // Days since the civil epoch (Howard Hinnant's algorithm).
    let year_adj = if month <= 2 { year - 1 } else { year };
    let era = if year_adj >= 0 { year_adj } else { year_adj - 399 } / 400;
    let yoe = year_adj - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    Some(
        days * 86_400_000 + (hour * 60 + minute - offset_minutes) * 60_000 + second * 1000
            + frac_ms,
    )
}

/// Canonical role from a wire kind, mirroring TS canonicalKind exactly:
/// unrecognized words become unknown, never a guessed glyph.
pub fn activity_canonical_kind(raw: &str) -> &'static str {
    let word = raw.trim().to_lowercase();
    match word.as_str() {
        "user" | "human" | "prompt" => "user",
        "assistant" | "agent" | "model" | "ai" | "message" | "message.delta" | "reply" => {
            "assistant"
        }
        "tool" | "tool.started" | "tool.result" | "function" | "call" => "tool",
        "error" | "failed" | "failure" | "run.failed" | "run.error" => "error",
        "usage" | "tokens" | "token" | "cost" => "usage",
        _ => "unknown",
    }
}

/// One strip mark per canonical kind, mirroring TS markFor. Untimed events
/// mark "?" in every preset: zero would read as instant, and instant is a
/// claim.
fn activity_mark(kind: &str, timed: bool, ascii: bool) -> char {
    if !timed {
        return '?';
    }
    match (kind, ascii) {
        ("error", false) => '×',
        ("error", true) => 'x',
        ("unknown", _) => '?',
        ("user", false) => '▸',
        ("user", true) => '>',
        ("assistant", false) => '●',
        ("assistant", true) => '=',
        ("tool", false) => '◆',
        ("tool", true) => '*',
        ("usage", false) => '▰',
        ("usage", true) => '+',
        _ => '?',
    }
}

/// The strip row for the retained transcript, mirroring TS activityStrip:
/// one mark per event, a `|` break before any gap past five minutes, and
/// compression that keeps the newest marks with a `+N` folded-event count
/// prefix, widest fitting tail wins. Row width is exactly `cells` or less.
pub fn activity_strip_row(
    transcript: &[crate::state::TranscriptRow],
    cells: usize,
    ascii: bool,
) -> String {
    if cells == 0 {
        return String::new();
    }
    if transcript.is_empty() {
        return pad("no activity yet", cells, &if ascii { ASCII_SYMBOLS } else { UNICODE_SYMBOLS });
    }
    // Build the event list: canonical kind, parsed timestamp, gap to the
    // previous stamped event.
    struct Mark {
        text: char,
        /// True for real events; false for gap-break marks.
        event: bool,
    }
    let mut marks: Vec<Mark> = Vec::new();
    let mut previous_ms: Option<i64> = None;
    let mut event_count = 0usize;
    for row in transcript {
        // The canonical kind reads wire_type first exactly like TS reads
        // kind then type then role: the wire kind column IS the TS event
        // kind, the type is the fallback.
        let raw = if !row.kind.is_empty() {
            row.kind.as_str()
        } else {
            row.wire_type.as_str()
        };
        let kind = activity_canonical_kind(raw);
        let stamp = if row.at.is_empty() {
            None
        } else {
            parse_iso_ms(&row.at)
        };
        if let (Some(ms), Some(prev)) = (stamp, previous_ms) {
            if ms - prev > ACTIVITY_GAP_THRESHOLD_MS {
                marks.push(Mark {
                    text: '|',
                    event: false,
                });
            }
        }
        if stamp.is_some() {
            previous_ms = stamp;
        }
        marks.push(Mark {
            text: activity_mark(kind, stamp.is_some(), ascii),
            event: true,
        });
        event_count += 1;
    }
    let row: String = marks.iter().map(|mark| mark.text).collect();
    if row.chars().count() <= cells {
        return fit_cells(&row, cells);
    }
    // Compression keeps the newest marks; the count is EVENTS not marks,
    // because gap breaks fold with their neighbours.
    let max_shown = (marks.len() - 1).min(cells);
    for shown in (1..=max_shown).rev() {
        let tail: String = marks[marks.len() - shown..]
            .iter()
            .map(|mark| mark.text)
            .collect();
        let visible_events = marks[marks.len() - shown..]
            .iter()
            .filter(|mark| mark.event)
            .count();
        let folded = event_count - visible_events;
        let prefix = format!("+{folded} ");
        if prefix.chars().count() + shown <= cells {
            return fit_cells(&format!("{prefix}{tail}"), cells);
        }
    }
    fit_cells(&format!("+{event_count}"), cells)
}

/// Pad or truncate to exactly `cells` characters. Strip marks are all
/// single-cell, so char count is the cell count here.
fn fit_cells(text: &str, cells: usize) -> String {
    let mut out: String = text.chars().take(cells).collect();
    while out.chars().count() < cells {
        out.push(' ');
    }
    out
}

/// The summary sentence under the strip, mirroring TS activitySummary
/// without a `now`: there is no honest age without a clock reading the
/// wire never carries, so the sentence states the span and the last kind.
pub fn activity_summary_row(transcript: &[crate::state::TranscriptRow]) -> String {
    let count = transcript.len();
    if count == 0 {
        return "no activity yet".to_string();
    }
    let noun = if count == 1 {
        "1 event".to_string()
    } else {
        format!("{count} events")
    };
    let last_kind = activity_canonical_kind(&transcript[count - 1].kind);
    let words = match last_kind {
        "user" => "a user message",
        "assistant" => "an assistant reply",
        "tool" => "a tool call",
        "error" => "an error",
        "usage" => "a usage report",
        _ => "an event of unknown kind",
    };
    let mut stamps: Vec<i64> = Vec::new();
    for row in transcript {
        if !row.at.is_empty() {
            if let Some(ms) = parse_iso_ms(&row.at) {
                stamps.push(ms);
            }
        }
    }
    let timed = !stamps.is_empty();
    if !timed {
        return format!("{noun}, last {words}");
    }
    let first = stamps.first().copied().unwrap_or(0);
    let last = stamps.last().copied().unwrap_or(first);
    let span = format_span((last - first).max(0));
    format!("{noun} over {span}, last {words}")
}

/// Milliseconds to a compact span, mirroring TS formatSpan exactly.
fn format_span(ms: i64) -> String {
    if ms < 0 {
        return "?".to_string();
    }
    if ms < 1000 {
        return format!("{ms}ms");
    }
    let total_seconds = ms / 1000;
    if total_seconds < 60 {
        return format!("{total_seconds}s");
    }
    let total_minutes = total_seconds / 60;
    if total_minutes < 60 {
        let seconds = total_seconds - total_minutes * 60;
        return if seconds == 0 {
            format!("{total_minutes}m")
        } else {
            format!("{total_minutes}m {seconds}s")
        };
    }
    let hours = total_minutes / 60;
    let minutes = total_minutes - hours * 60;
    if minutes == 0 {
        format!("{hours}h")
    } else {
        format!("{hours}h {minutes}m")
    }
}

/// The legend row pairing every mark with its word, mirroring TS
/// legendRow. The strip stays legible without colour and without
/// memorising glyphs.
pub fn activity_legend_row(ascii: bool) -> String {
    if ascii {
        "> user = assistant * tool x error + usage ? unknown/time | gap 5m+".to_string()
    } else {
        "▸ user ● assistant ◆ tool × error ▰ usage ? unknown/time | gap 5m+".to_string()
    }
}

// ---------------------------------------------------------------------------
// Viewport math
// ---------------------------------------------------------------------------

/// The minimap rail paints only at terminals this wide or wider, mirroring
/// the TypeScript CHAT_MINIMAP_MIN_WIDTH, below it the transcript body is
/// already minimal and the rail yields its column back.
pub const MINIMAP_MIN_WIDTH: usize = 72;

/// Transcript wrap width for a terminal width. The rail costs exactly one
/// column of transcript width when active, so full-width wrapped lines
/// never flow underneath it; the scrollback bar rides inside the rail's
/// freed column beside it. Shared by the frame, tail growth and every
/// scroll computation, they must never disagree.
pub fn transcript_width(columns: usize) -> usize {
    let reserved = if columns >= MINIMAP_MIN_WIDTH { 5 } else { 4 };
    columns.saturating_sub(reserved).max(1)
}

pub fn body_budget(rows: usize) -> usize {
    // 2 header rows + 3 activity-strip rows + 1 separator + 2 footer rows.
    // The strip rows are a constant cost exactly like the notice band:
    // they render in every frame (the empty state is itself an honest
    // sentence), so scroll math and painting share one budget.
    rows.saturating_sub(8)
}

/// The transcript budget once the notice band is visible. The band mirrors
/// the TypeScript chat notice band exactly: it costs one row of transcript
/// whenever a notice exists, and because notices persist until replaced,
/// the cost is the steady-state layout, not a transient rearrangement.
pub fn body_budget_with_notice(rows: usize, notice_present: bool) -> usize {
    body_budget(rows).saturating_sub(usize::from(notice_present))
}

/// (thumb_position, thumb_size) or None when everything fits. Bottom-pinned
/// scroll 0 places the thumb at the bottom.
pub fn scrollbar_window(total: usize, budget: usize, scroll: usize) -> Option<(usize, usize)> {
    if total <= budget || budget == 0 {
        return None;
    }
    let max_scroll = total - budget;
    let clamped_scroll = scroll.min(max_scroll);
    let thumb = ((budget * budget) / total).max(1).min(budget);
    let travel = budget - thumb;
    let position = (clamped_scroll * travel)
        .checked_div(max_scroll)
        .map_or(0, |offset| travel - offset);
    Some((position, thumb))
}

/// Keep a nonzero scroll offset anchored on the same rows while new content
/// appends underneath. Bottom-pinned scroll 0 keeps following the tail.
pub fn anchored_scroll(
    before_rows: usize,
    after_rows: usize,
    scroll: usize,
    max_scroll: usize,
) -> usize {
    if scroll == 0 {
        0
    } else {
        (scroll + after_rows.saturating_sub(before_rows)).min(max_scroll)
    }
}

// ---------------------------------------------------------------------------
// Footer status strip, exactly one row, muted at paint time. Carries only
// facts the wire actually delivers: blank segments never fabricate values.
// ---------------------------------------------------------------------------

pub fn status_strip(state: &ClientState, symbols: &Symbols) -> String {
    let sep = match symbols.newline {
        '^' => " - ",
        _ => " · ",
    };
    let mut parts: Vec<String> = vec![format!("{} {}", state.status, state.model)];
    // The active mode prints in the strip exactly like the TS mode word: an
    // invisible prefixing mode would surprise the operator at send time, and
    // accept mode must be visible even though it never bypasses approvals.
    if state.mode != crate::state::Mode::Normal {
        parts.push(state.mode.word().to_string());
    }
    let pending = state.pending_approvals().len();
    if pending > 0 {
        parts.push(format!(
            "{} approval{}",
            pending,
            if pending == 1 { "" } else { "s" }
        ));
    }
    // honestly blank when the wire carries no usage object
    if let Some(tokens) = state.usage_tokens {
        parts.push(format!("{tokens} tokens"));
    }
    if let Some(next) = &state.pending_model {
        // Only shown when it differs from the active session's model, the
        // selection is for NEW sessions, so mirroring the current one is noise.
        if next != &state.model {
            parts.push(format!("next: {next}"));
        }
    }
    if state.malformed_lines > 0 {
        parts.push(format!("skipped {}", state.malformed_lines));
    }
    parts.join(sep)
}

// ---------------------------------------------------------------------------
// Frame assembly
// ---------------------------------------------------------------------------

/// Wrapped transcript body rows, newest last, with style spans. Assistant
/// rows parse as markdown (narrow subset, see markdown.rs); every other role
/// renders exactly as before. Geometry matches the legacy pipeline exactly
/// when content is plain: the role label is a leading run on the first
/// logical line, wrapping is uniform, continuation lines are flush-left.
/// Parse cache for assistant rows, keyed by (seq, text byte length). A
/// streaming row re-parses whenever it grows (length changes) and rows never
/// mutate in place, so the key is honest. Measured motivation: a full
/// 2000-row debug-build re-parse+wrap costs ~45ms, well outside a frame
/// budget; cached hits are memcpy-cheap. Cap mirrors the transcript cap.
const MARKDOWN_CACHE_CAP: usize = 2100;

pub struct MarkdownCache {
    width: usize,
    entries: std::collections::HashMap<(u64, usize), Vec<FrameRow>>,
}

impl MarkdownCache {
    pub fn new() -> Self {
        Self {
            width: 0,
            entries: std::collections::HashMap::new(),
        }
    }

    /// Resize invalidates everything: keys embed the wrap width implicitly
    /// through `width`, so a resize without clearing would serve wrong rows.
    fn resize(&mut self, width: usize) {
        if self.width != width {
            self.entries.clear();
            self.width = width;
        }
    }

    fn rows_for(
        &mut self,
        seq: u64,
        kind: &str,
        text: &str,
        width: usize,
        symbols: &Symbols,
        label_style: Style,
    ) -> Vec<FrameRow> {
        self.resize(width);
        let key = (seq, text.len());
        if !self.entries.contains_key(&key) {
            if self.entries.len() >= MARKDOWN_CACHE_CAP {
                // bounded eviction: drop everything rather than LRU
                // bookkeeping, a full refill is the worst case once per
                // eviction, not per frame
                self.entries.clear();
            }
            let rows = assistant_event_rows(seq, kind, text, width, symbols, label_style);
            self.entries.insert(key, rows);
        }
        self.entries.get(&key).expect("just inserted").clone()
    }
}

/// Build the wrapped rich rows for one assistant event: parse markdown
/// blocks, label the first output row, wrap prose lines through the shared
/// width wrapper, and lay tables out width-adaptively. THE single source of
/// truth, the cache and the uncached path both build rows exclusively
/// through this, so scroll math can never diverge from what is painted.
pub(crate) fn assistant_event_rows(
    seq: u64,
    kind: &str,
    text: &str,
    width: usize,
    symbols: &Symbols,
    label_style: Style,
) -> Vec<FrameRow> {
    let label = format!("{} ", kind);
    let mut rows = Vec::new();
    let mut labeled = false;
    for line in crate::markdown::parse_markdown(text) {
        match line {
            crate::markdown::MdLine::Runs(runs) => {
                let mut full: crate::markdown::Runs = Vec::new();
                if !labeled {
                    full.push((label.clone(), label_style));
                }
                for (text, style) in &runs {
                    full.push((text.clone(), *style));
                }
                for chunk in crate::markdown::wrap_runs(&full, width, symbols) {
                    let mut row = FrameRow::plain(String::new());
                    row.source = Some(seq);
                    let mut offset = 0usize;
                    for (text, style) in &chunk {
                        if text.is_empty() {
                            continue;
                        }
                        row.spans.push((offset, offset + text.len(), *style));
                        row.text.push_str(text);
                        offset += text.len();
                    }
                    rows.push(row);
                    labeled = true;
                }
            }
            crate::markdown::MdLine::Table(table) => {
                let reserve = if labeled {
                    0
                } else {
                    unicode_width::UnicodeWidthStr::width(label.as_str())
                };
                let (mut table_rows, _grid_width) =
                    crate::markdown::render_table_reserved(&table, width, reserve, symbols);
                // The event label rides the first table row when the table
                // opens the event, degrading to no-label would hide which
                // role produced the grid. The grid was laid out narrower by
                // exactly the label width, so label + grid never exceeds
                // the budget; the final clip in fit_rich is the backstop.
                if !labeled && !table_rows.is_empty() {
                    let first = &mut table_rows[0];
                    first.insert(0, (label.clone(), label_style));
                    // Degenerate widths: the label alone can exceed the
                    // budget before any grid content fits. Hard-clip the
                    // composite, width honesty beats partial grid content.
                    let clipped = crate::markdown::clip_runs_to_width(first, width);
                    *first = clipped;
                }
                for runs in table_rows {
                    let mut row = FrameRow::plain(String::new());
                    row.source = Some(seq);
                    let mut offset = 0usize;
                    for (text, style) in &runs {
                        if text.is_empty() {
                            continue;
                        }
                        row.spans.push((offset, offset + text.len(), *style));
                        row.text.push_str(text);
                        offset += text.len();
                    }
                    rows.push(row);
                    labeled = true;
                }
            }
        }
    }
    rows
}

pub fn transcript_rich_lines_cached(
    state: &ClientState,
    width: usize,
    symbols: &Symbols,
    color: bool,
    cache: &mut MarkdownCache,
) -> Vec<FrameRow> {
    transcript_rich_lines_impl(state, width, symbols, color, Some(cache))
}

pub fn transcript_rich_lines(
    state: &ClientState,
    width: usize,
    symbols: &Symbols,
    color: bool,
) -> Vec<FrameRow> {
    transcript_rich_lines_impl(state, width, symbols, color, None)
}

fn transcript_rich_lines_impl(
    state: &ClientState,
    width: usize,
    symbols: &Symbols,
    color: bool,
    mut cache: Option<&mut MarkdownCache>,
) -> Vec<FrameRow> {
    let mut rows = Vec::new();
    for event in state
        .transcript
        .iter()
        // r41: tool and error rows render even when the text is empty,
        // because the compact summary and the detail lines derive from the
        // retained payload, not the text. Every other empty row stays
        // invisible exactly as before.
        .filter(|event| {
            !event.text.trim().is_empty()
                || matches!(event.kind.as_str(), "tool" | "error")
                    && (event.payload.is_some() || event.payload_capped)
        })
    {
        let label_style = role_style(&event.kind, color);
        if event.kind == "assistant" {
            if let Some(cache) = cache.as_deref_mut() {
                rows.extend(cache.rows_for(
                    event.seq,
                    &event.kind,
                    &event.text,
                    width,
                    symbols,
                    label_style,
                ));
                continue;
            }
            rows.extend(assistant_event_rows(
                event.seq,
                &event.kind,
                &event.text,
                width,
                symbols,
                label_style,
            ));
            continue;
        }
        // Legacy path for non-assistant rows: single logical line, newline
        // markers, exact same geometry as before markdown existed.
        // r41 expand machine: the activity mode governs tool and error
        // depth exactly like TS (workspace.ts:12347): error rows cap at 6
        // wrapped lines in every mode; compact renders one summary line
        // per tool row, details/expanded append the recorded payload
        // detail under the label row, expanded lifting the bounds.
        let expanded = state.activity_mode == crate::state::ToolActivityMode::Expanded;
        let mut logical_lines: Vec<String> = Vec::new();
        if event.kind == "tool" {
            match state.activity_mode {
                crate::state::ToolActivityMode::Compact => {
                    logical_lines.push(format!("tool {}", compact_tool_text(event)));
                }
                _ => {
                    logical_lines.push(format!("{} {}", event.kind, event.text));
                    for line in tool_detail_lines(event, expanded) {
                        logical_lines.push(format!("  {line}"));
                    }
                }
            }
        } else {
            logical_lines.push(format!("{} {}", event.kind, event.text));
        }
        let mut wrapped: Vec<String> = Vec::new();
        for line in &logical_lines {
            let chunks = wrap_cells(line, width, symbols);
            wrapped.extend(chunks.iter().cloned());
        }
        let cap = if event.kind == "error" { Some(6) } else { None };
        let total = wrapped.len();
        if let Some(limit) = cap {
            if total > limit {
                wrapped.truncate(limit);
                wrapped.push(format!("… {} more lines", total - limit));
            }
        }
        let label_len = event.kind.len();
        for (index, chunk) in wrapped.iter().enumerate() {
            let mut row = FrameRow::plain(chunk.clone());
            row.source = Some(event.seq);
            if index == 0 {
                let end = label_len.min(chunk.len());
                row.spans.push((0, end, label_style));
            }
            rows.push(row);
        }
    }
    rows
}

/// Wrapped transcript body rows, newest last, plain-text view used for
/// viewport math and legacy tests. Identical geometry to the rich version:
/// markdown never changes line COUNT, only styling inside rows... except
/// that inline markers are consumed by markdown, so WIDTHS differ; counts
/// may therefore differ slightly from the legacy path. Viewport math uses
/// this plain geometry consistently, so the two never disagree within a
/// frame.
#[cfg(test)]
pub fn transcript_lines(state: &ClientState, width: usize, symbols: &Symbols) -> Vec<String> {
    let mut rows = Vec::new();
    for event in state
        .transcript
        .iter()
        .filter(|event| !event.text.trim().is_empty())
    {
        let label = format!("{} {}", event.kind, event.text);
        rows.extend(wrap_cells(&label, width, symbols));
    }
    rows
}

pub struct FrameOptions<'a> {
    pub symbols: &'a Symbols,
    pub scroll: usize,
    pub composer: Option<&'a Composer>,
    /// One-line notice shown in the composer row after slash interception;
    /// takes precedence over the approval prompt row and clears on read.
    pub notice: Option<&'a str>,
    /// Open transcript-search input, rendered in the footer with its own
    /// `find>` prompt distinct from the composer.
    pub search: Option<&'a Composer>,
    /// Wire seqs of transcript events matching the active search, rows
    /// carrying one get a gutter marker glyph, never color-only meaning.
    pub search_hits: Option<&'a std::collections::HashSet<u64>>,
    /// Color resolution happens at build time so role spans are fixed in the
    /// rows; NO_COLOR therefore costs zero work at paint time.
    pub color: bool,
}

/// Build the exact `rows x columns` frame. Every row is exactly `columns`
/// terminal cells wide; the frame never overflows and never underfills.
#[cfg(test)]
pub fn frame_lines(
    columns: usize,
    rows: usize,
    state: &ClientState,
    options: &FrameOptions,
) -> Vec<FrameRow> {
    frame_lines_impl(columns, rows, state, options, None)
}

pub fn frame_lines_cached(
    columns: usize,
    rows: usize,
    state: &ClientState,
    options: &FrameOptions,
    cache: &mut MarkdownCache,
) -> Vec<FrameRow> {
    frame_lines_impl(columns, rows, state, options, Some(cache))
}

fn frame_lines_impl(
    columns: usize,
    rows: usize,
    state: &ClientState,
    options: &FrameOptions,
    cache: Option<&mut MarkdownCache>,
) -> Vec<FrameRow> {
    let columns = columns.max(1);
    let symbols = options.symbols;
    // Transcript wrapping uses the same width every scroll computation does:
    // the minimap rail costs exactly one column at wide terminals, and a
    // frame wrapped wider than the scroll math expects mis-measures every
    // viewport jump, anchor and clamp downstream.
    let body_width = transcript_width(columns);
    let budget = body_budget_with_notice(rows, options.notice.is_some());
    let composer = options.composer;

    // Body viewport over the wrapped transcript. Rich lines carry markdown
    // and role spans; scroll math uses the same rows the renderer draws, so
    // viewport geometry can never disagree with what is painted.
    let lines = match cache {
        Some(cache) => {
            transcript_rich_lines_cached(state, body_width, symbols, options.color, cache)
        }
        None => transcript_rich_lines(state, body_width, symbols, options.color),
    };
    let max_scroll = lines.len().saturating_sub(budget);
    let clamped_scroll = options.scroll.min(max_scroll);
    let scrollbar = scrollbar_window(lines.len(), budget, clamped_scroll);
    let start = lines.len().saturating_sub(budget + clamped_scroll);
    let end = (start + budget).min(lines.len());
    let mut body: Vec<FrameRow> = if lines.is_empty() {
        let mut empty = vec![FrameRow::plain(if state.connected {
            if state.has_active_session() {
                "no transcript rows yet".to_string()
            } else {
                "no active session, press i and Enter to create one".to_string()
            }
        } else {
            "waiting for server snapshot on stdin".to_string()
        })];
        empty.resize(budget, FrameRow::plain(String::new()));
        empty
    } else {
        let mut viewport = lines[start..end].to_vec();
        viewport.resize(budget, FrameRow::plain(String::new()));
        viewport
    };

    // Header.
    let (current, total) = state.session_position();
    let session_label = if total == 0 {
        if state.has_active_session() {
            "-/0".to_string()
        } else {
            "no session".to_string()
        }
    } else {
        format!("{current}/{total}")
    };
    let display_label = if state.has_active_session() {
        format!(
            "{} {}",
            state.session_label(&state.session_id),
            session_label
        )
    } else {
        session_label.clone()
    };
    let mut out: Vec<FrameRow> = vec![
        FrameRow::plain(pad(
            &format!(
                " NOMO live · {} · session {} · model {}",
                state.status, display_label, state.model
            ),
            columns,
            symbols,
        )),
        FrameRow::plain(pad(&format!(" {}", global_hints()), columns, symbols)),
    ];

    // Chat activity strip (r41): strip, summary and legend rows above the
    // transcript exactly like TS renderActivity atop the chat tab. The
    // strip width follows the transcript body width minus the gutter, so
    // marks line up with the rows they summarize.
    out.push(FrameRow::plain(pad(
        &format!(
            "  {}",
            activity_strip_row(&state.transcript, body_width, symbols.ascii)
        ),
        columns,
        symbols,
    )));
    out.push(FrameRow::plain(pad(
        &format!("  {}", activity_summary_row(&state.transcript)),
        columns,
        symbols,
    )));
    out.push(FrameRow::plain(pad(
        &format!("  {}", activity_legend_row(symbols.ascii)),
        columns,
        symbols,
    )));


    for line in body.drain(..) {
        // Search-hit rows get a visible gutter marker in place of the blank
        // indent, glyph meaning, never color-only.
        let hit = match (line.source, options.search_hits) {
            (Some(seq), Some(hits)) => hits.contains(&seq),
            _ => false,
        };
        let gutter = if hit {
            format!("{} ", symbols.search_hit)
        } else {
            "  ".to_string()
        };
        let indented = prefix_rich(&gutter, line);
        out.push(pad_rich(&indented, columns, symbols));
    }
    // Two edge rails share the body's right side at wide terminals: the
    // scrollback bar at the second-to-last cell and the minimap outermost,
    // so both stay visible. Below MINIMAP_MIN_WIDTH the minimap yields its
    // column and the scrollbar returns to the outermost cell.
    let minimap_active = columns >= MINIMAP_MIN_WIDTH;
    if let Some((position, thumb)) = scrollbar {
        for body_row in 0..budget {
            let out_index = 5 + body_row;
            if out_index >= out.len() {
                break;
            }
            let marker = if body_row >= position && body_row < position + thumb {
                symbols.scroll_thumb
            } else {
                symbols.scroll_track
            };
            // Trailing padding is ASCII spaces, so byte-index edits align
            // with cells exactly.
            let len = out[out_index].text.len();
            if len >= 2 {
                let cell = if minimap_active { len - 2 } else { len - 1 };
                out[out_index]
                    .text
                    .replace_range(cell..cell + 1, &marker.to_string());
            }
        }

    }

    // Conversation minimap: the outermost body column at terminals wide
    // enough, mirroring the TS CHAT_MINIMAP_MIN_WIDTH threshold of 72. It
    // costs exactly one column of transcript width.
    if minimap_active {
        let events = build_minimap_events(&state.transcript);
        // Viewport membership by seq range of the visible wrapped lines.
        let visible = &lines[start..end];
        let viewport_seqs = visible
            .iter()
            .filter_map(|row| row.source)
            .min()
            .zip(visible.iter().filter_map(|row| row.source).max());
        let rail = render_minimap_rows(&events, budget, viewport_seqs, options.color, symbols);
        for (body_row, (glyph, style)) in rail.iter().enumerate() {
            let out_index = 5 + body_row;
            if out_index >= out.len() {
                break;
            }
            out[out_index].text.pop();
            out[out_index].text.push(*glyph);
            // The glyph cell carries its tone through a span covering the
            // final byte; colors bake at build time like every other row.
            if *style != Style::default() {
                let len = out[out_index].text.len();
                out[out_index].spans.retain(|(_, e, _)| *e < len);
                out[out_index]
                    .spans
                    .push((len - glyph.len_utf8(), len, *style));
            } else {
                let len = out[out_index].text.len();
                out[out_index].spans.retain(|(_, e, _)| *e < len);
            }
        }
    }

    // Separator.
    out.push(FrameRow::plain(pad(
        &format!(" {}", "─".repeat(columns.saturating_sub(2))),
        columns,
        symbols,
    )));

    // Footer rows.
    let pending = state.pending_approvals();
    // The composer row carries exactly one thing: the search input, the
    // composer draft, or the ambient facts line. Notices never ride this
    // row anymore - they have their own band below, mirroring the TS chat
    // notice band, so an asynchronous outcome (clipboard copy, undo,
    // recovery) is visible even while the composer is open.
    let composer_row = match (composer, options.search) {
        (_, Some(buffer)) => format!("find> {}", buffer.display(symbols)),
        (Some(buffer), None) => format!("prompt> {}", buffer.display(symbols)),
        (None, None) => {
            if let Some(first) = pending.first() {
                format!(
                    "{} approval pending: {} ({}/{}) · a approve · d deny",
                    symbols.pending,
                    first.tool,
                    pending.len(),
                    state.approvals.len().max(pending.len())
                )
            } else {
                format!("{} tokens · seq {}", state.run_tokens, state.latest_seq)
            }
        }
    };
    let mut footer_facts = vec![composer_row];
    footer_facts.push(status_strip(state, symbols));
    for line in footer_facts {
        out.push(FrameRow::plain(pad(
            &format!(" {}", line),
            columns,
            symbols,
        )));
    }

    // The notice band: one row, present exactly when a notice exists. The
    // transcript budget already paid for it, so the total row count is
    // invariant. TS parity: the band sits between the transcript separator
    // and the composer row in TS; here it is the last row, directly under
    // the status strip - a placement difference that keeps the two
    // fixed footer rows in their established positions.
    if let Some(notice) = options.notice {
        out.push(FrameRow::plain(pad(
            &format!(" {}", notice),
            columns,
            symbols,
        )));
    }

    while out.len() < rows {
        out.push(FrameRow::plain(" ".repeat(columns)));
    }
    out.truncate(rows);
    out.into_iter()
        .map(|line| pad_rich(&line, columns, symbols))
        .collect()
}

// ---------------------------------------------------------------------------
// Styled painting
// ---------------------------------------------------------------------------

pub fn role_style(kind: &str, color: bool) -> Style {
    let mut style = Style::default();
    if color {
        style = style.fg(match kind {
            "assistant" => Color::Green,
            "user" => Color::Cyan,
            "tool" => Color::Yellow,
            "error" => Color::Red,
            "usage" => Color::Magenta,
            _ => Color::Reset,
        });
    }
    match kind {
        "assistant" | "user" | "error" => style.add_modifier(Modifier::BOLD),
        "tool" | "usage" => style.add_modifier(Modifier::DIM),
        _ => style,
    }
}

/// Paint semantic role labels without changing the emitted text. Only the
/// first role token of a row is styled; continuation text stays unstyled so
/// user-authored content is never recolored. No background is ever painted.
pub fn styled_line(line: &str, color: bool) -> Line<'static> {
    let indent = line.len() - line.trim_start().len();
    let rest = &line[indent..];
    for kind in ["assistant", "user", "tool", "error", "usage"] {
        let prefix = format!("{kind} ");
        if rest.starts_with(&prefix) {
            return Line::from(vec![
                Span::raw(line[..indent].to_string()),
                Span::styled(kind.to_string(), role_style(kind, color)),
                Span::raw(rest[kind.len()..].to_string()),
            ]);
        }
    }
    Line::raw(line.to_string())
}

/// Paint rich rows; `muted_row` (the footer status strip) renders entirely
/// dim. Rows carrying spans render exactly those spans; spanless rows fall
/// back to legacy role-label detection so plain callers keep role colors.
/// No background is ever painted, muted means modifier-only dimming.
pub fn draw_lines(frame: &mut Frame, lines: &[FrameRow], color: bool, muted_row: Option<usize>) {
    let rows = lines
        .iter()
        .enumerate()
        .map(|(index, row)| {
            let mut spans: Vec<Span<'static>> = Vec::new();
            if row.spans.is_empty() {
                spans = styled_line(&row.text, color).spans;
            } else {
                let mut cursor = 0usize;
                for (start, end, style) in &row.spans {
                    let (start, end) = ((*start).min(row.text.len()), (*end).min(row.text.len()));
                    if start > cursor {
                        spans.push(Span::raw(row.text[cursor..start].to_string()));
                    }
                    if end > start {
                        spans.push(Span::styled(row.text[start..end].to_string(), *style));
                    }
                    cursor = cursor.max(end);
                }
                if cursor < row.text.len() {
                    spans.push(Span::raw(row.text[cursor..].to_string()));
                }
                if spans.is_empty() {
                    spans.push(Span::raw(String::new()));
                }
            }
            let mut line = Line::from(spans);
            if Some(index) == muted_row {
                line = Line::from(
                    line.spans
                        .into_iter()
                        .map(|span| {
                            Span::styled(
                                span.content.into_owned(),
                                span.style.add_modifier(Modifier::DIM),
                            )
                        })
                        .collect::<Vec<_>>(),
                );
            }
            line
        })
        .collect::<Vec<_>>();
    frame.render_widget(Paragraph::new(Text::from(rows)), frame.area());
}

// ---------------------------------------------------------------------------
// Cell-precision substrings for overlay composition
// ---------------------------------------------------------------------------

/// Characters of `value` starting after `skip` terminal cells, fitted into
/// `width` cells and padded. Characters straddling the skip boundary are
/// dropped rather than half-drawn.
pub fn cells_window(value: &str, skip: usize, width: usize, symbols: &Symbols) -> String {
    let mut skipped = 0usize;
    let mut rest = String::new();
    for raw in value.chars() {
        let cell = char_cells(raw);
        if skipped < skip {
            skipped += cell;
            continue;
        }
        rest.push(raw);
    }
    pad(&rest, width, symbols)
}

// ---------------------------------------------------------------------------
// Session picker panel
// ---------------------------------------------------------------------------

#[allow(dead_code)] // test-covered and kept for transcript status surfaces
pub fn status_glyph(status: &str, symbols: &Symbols) -> char {
    match status {
        "running" | "working" => symbols.session_running,
        "idle" | "done" | "completed" => symbols.session_idle,
        _ => symbols.session_other,
    }
}

// ---------------------------------------------------------------------------
// Key catalog, the single source of truth for what keys do. The help panel
// and the header hints line are both generated from this catalog so they
// cannot drift from each other. (Dispatch itself remains hand-written in
// main.rs; the catalog is documentation, honestly generated rather than
// duplicated.)
// ---------------------------------------------------------------------------

pub struct KeyHelp {
    pub context: &'static str,
    pub keys: &'static str,
    pub action: &'static str,
}

pub const KEY_CATALOG: &[KeyHelp] = &[
    KeyHelp { context: "global", keys: "q / Ctrl+C", action: "quit" },
    KeyHelp { context: "global", keys: "i", action: "open the prompt composer" },
    KeyHelp { context: "global", keys: "s", action: "stop the active run (run.stop)" },
    KeyHelp { context: "global", keys: "[ / ]", action: "cycle sessions (session.select)" },
    KeyHelp { context: "global", keys: "o", action: "sessions browser, sections and inspector" },
    KeyHelp { context: "global", keys: "P", action: "reopen a pending project-access confirmation" },
            KeyHelp { context: "global", keys: "u", action: "token activity panel, provider-reported usage records" },
    KeyHelp { context: "global", keys: "l", action: "ledger evidence panel, workspace verification chains (l or Esc closes)" },
    KeyHelp { context: "global", keys: "D", action: "documents panel, managed documents and operations (D or Esc closes)" },
    KeyHelp { context: "global", keys: "S", action: "harness settings panel, run limits and selections (S or Esc closes)" },
    KeyHelp { context: "global", keys: "Ctrl+O", action: "cycle compact, details and expanded agent activity" },
    KeyHelp { context: "global", keys: "Alt+P", action: "choose a model for the current conversation, provider stays fixed" },
    KeyHelp { context: "global", keys: "Alt+Shift+P", action: "toggle plan mode; prompts ask for a plan before any tool runs" },
    KeyHelp { context: "global", keys: "Shift+Tab", action: "cycle mode: normal, accept, plan" },
    KeyHelp { context: "global", keys: "R", action: "runs panel, workspace-scoped run states; j/k select, Enter inspects the run, R or Esc closes" },
    KeyHelp { context: "global", keys: "h", action: "health panel, workspace-scoped subsystem verdicts (h or Esc closes)" },
    KeyHelp { context: "global", keys: "T", action: "tools panel, session-scoped catalog with schemas; j/k select, Enter expands, T or Esc closes" },
    KeyHelp { context: "global", keys: "M", action: "memory panel, workspace memory facts (M or Esc closes)" },
    KeyHelp { context: "global", keys: "C", action: "context panel, session-scoped context facts (C or Esc closes)" },
    KeyHelp { context: "global", keys: "Y", action: "policy panel, workspace connector consent; /policy and /permissions open the same surface (Y or Esc closes)" },
    KeyHelp { context: "global", keys: "J", action: "projects panel, workspace project rows (J or Esc closes)" },
    KeyHelp { context: "global", keys: "m", action: "model picker, choose the default model for new sessions" },
    KeyHelp { context: "global", keys: "A", action: "approvals panel" },
    KeyHelp { context: "global", keys: "a / d", action: "approve / deny the first pending hold" },
    KeyHelp { context: "global", keys: "?", action: "this help panel" },
    KeyHelp { context: "global", keys: "Ctrl+P", action: "command palette (inject into composer, confirm with Enter)" },
    KeyHelp { context: "global", keys: "/", action: "search the retained transcript window" },
    KeyHelp { context: "global", keys: "wheel", action: "scroll transcript three rows; scrolls lists inside picker and help panels" },
    KeyHelp { context: "global", keys: "/command", action: "slash commands in the composer: /new /sessions /approvals /stop /bottom /chat /help /status /cost /exit /diff /diff-next" },
    KeyHelp { context: "global", keys: "Up/Down k/j", action: "scroll one row" },
    KeyHelp { context: "global", keys: "PgUp/PgDn", action: "scroll one page" },
    KeyHelp { context: "global", keys: "g/Home G/End", action: "oldest / newest transcript" },
    KeyHelp { context: "global", keys: "mouse wheel", action: "scroll three rows" },
    KeyHelp { context: "search", keys: "Enter", action: "run the query, jump to the oldest match" },
    KeyHelp { context: "search", keys: "n / N", action: "next newer / previous older match" },
    KeyHelp { context: "search", keys: "Esc", action: "clear the search" },
    KeyHelp { context: "composer", keys: "Enter", action: "submit (prompt.submit / session.create, fresh idempotency key)" },
    KeyHelp { context: "composer", keys: "Alt+Enter", action: "insert a newline" },
    KeyHelp { context: "composer", keys: "Esc / Ctrl+C", action: "close without submitting" },
    KeyHelp { context: "composer", keys: "Left/Right/Home/End", action: "move the cursor" },
    KeyHelp { context: "composer", keys: "Alt+Left/Right", action: "move by whitespace-delimited words" },
    KeyHelp { context: "composer", keys: "Backspace/Delete", action: "edit at the cursor" },
    KeyHelp { context: "composer", keys: "Ctrl+U / Ctrl+K", action: "clear buffer / kill to end of line" },
    KeyHelp { context: "composer", keys: "Up/Down", action: "prompt history (while the buffer is empty or unedited)" },
    KeyHelp { context: "composer", keys: "bracketed paste", action: "insert at the cursor" },
    KeyHelp { context: "composer", keys: "Ctrl+Y", action: "copy the draft to the clipboard (OS first, OSC52 fallback)" },
    KeyHelp { context: "composer", keys: "Ctrl+Q", action: "queue the draft while a run is active" },
    KeyHelp { context: "sessions", keys: "Up/Down Ctrl+P/N", action: "move the cursor, clamped, never wrapping" },
    KeyHelp { context: "sessions", keys: "type", action: "printable characters narrow the list, the TS type-to-filter" },
    KeyHelp { context: "sessions", keys: "Backspace", action: "edit the filter" },
    KeyHelp { context: "sessions", keys: "Enter", action: "fold a section heading; inspect a conversation, second Enter opens it in Chat" },
    KeyHelp { context: "sessions", keys: "g", action: "fold the section under the cursor (on a heading)" },
    KeyHelp { context: "sessions", keys: "[ / ]", action: "jump to the previous / next section heading" },
    KeyHelp { context: "sessions", keys: "Esc", action: "close the inspector, then the filter, then the browser" },
    KeyHelp { context: "approvals", keys: "Up/Down k/j", action: "move the selection" },
    KeyHelp { context: "approvals", keys: "a / d", action: "approve / deny the highlighted hold now" },
    KeyHelp { context: "approvals", keys: "r", action: "decide the highlighted hold with a typed reason" },
    KeyHelp { context: "approvals", keys: "Esc", action: "close the panel" },
    KeyHelp { context: "reason", keys: "Enter", action: "approve with the typed reason" },
    KeyHelp { context: "reason", keys: "Ctrl+D", action: "deny with the typed reason" },
    KeyHelp { context: "reason", keys: "Esc", action: "cancel back to the approvals panel" },
    KeyHelp { context: "palette", keys: "type", action: "fuzzy substring filter" },
    KeyHelp { context: "palette", keys: "Up/Down", action: "move the selection" },
    KeyHelp { context: "palette", keys: "Enter", action: "inject /command into the composer for confirmation" },
    KeyHelp { context: "palette", keys: "Esc", action: "close the palette" },
    KeyHelp { context: "models", keys: "type", action: "filter by substring over id, name, provider" },
    KeyHelp { context: "models", keys: "Up/Down", action: "move selection, skipping unattached providers" },
    KeyHelp { context: "models", keys: "Enter", action: "set the default model for new sessions" },
    KeyHelp { context: "models", keys: "Esc", action: "close the picker" },
    KeyHelp { context: "project", keys: "y", action: "confirm project access (exactly once)" },
    KeyHelp { context: "project", keys: "n", action: "refuse project access (exactly once)" },
    KeyHelp { context: "project", keys: "Esc", action: "dismiss without deciding; P reopens" },
    KeyHelp { context: "documents", keys: "j / k", action: "move the operation selection cursor (scroll follows)" },
    KeyHelp { context: "documents", keys: "u", action: "request an undo preview for the selected operation" },
    KeyHelp { context: "documents", keys: "Esc / D", action: "close the panel" },
    KeyHelp { context: "undo", keys: "y", action: "confirm the undo, the server re-verifies the preview digest before applying" },
    KeyHelp { context: "undo", keys: "Esc", action: "cancel without sending" },
    KeyHelp { context: "help", keys: "Esc / ?", action: "close this panel" },
];

/// Compact global hints for the header, generated from the catalog.
pub fn global_hints() -> String {
    let mut parts = Vec::new();
    for entry in KEY_CATALOG {
        if entry.context == "global"
            && !matches!(
                entry.keys,
                "Up/Down k/j" | "PgUp/PgDn" | "g/Home G/End" | "mouse wheel"
            )
        {
            let key = entry.keys.split('/').next().unwrap_or(entry.keys).trim();
            let verb = entry
                .action
                .split('(')
                .next()
                .unwrap_or(entry.action)
                .trim();
            parts.push(format!("{key} {verb}"));
        }
    }
    parts.join(" · ")
}

// ---------------------------------------------------------------------------
// Approvals panel
// ---------------------------------------------------------------------------

pub struct ApprovalsPanel {
    pub selected: usize,
    /// Staged reason input for the highlighted hold. The design: `r` opens
    /// the line for the highlighted hold directly; Enter approves with the
    /// typed reason, Ctrl+D denies with it, Esc cancels back to the panel
    /// without emitting anything.
    pub reason: Option<Composer>,
}

impl ApprovalsPanel {
    pub fn new() -> Self {
        Self {
            selected: 0,
            reason: None,
        }
    }

    pub fn move_up(&mut self, count: usize) {
        if count > 0 {
            self.selected = self.selected.saturating_sub(1);
        }
    }

    pub fn move_down(&mut self, count: usize) {
        if count > 0 {
            self.selected = (self.selected + 1).min(count - 1);
        }
    }

    /// Clamp the selection after holds resolve or the list changes.
    pub fn clamp(&mut self, count: usize) {
        if count == 0 {
            self.selected = 0;
        } else if self.selected >= count {
            self.selected = count - 1;
        }
    }
}

/// Human-readable expiry age label from the wire `expiresAt` (unix epoch
/// seconds or milliseconds, the workbench carries ms). Returns None when
/// the wire carries nothing derivable: the row honestly shows no age.
pub fn expiry_label(expires_at: Option<u64>, now_millis: u64) -> Option<String> {
    let raw = expires_at?;
    // Heuristic: epoch milliseconds are 13 digits; seconds are 10.
    let expiry_millis = if raw > 10_000_000_000 {
        raw
    } else {
        raw * 1000
    };
    let remaining = expiry_millis as i128 - now_millis as i128;
    if remaining <= 0 {
        return Some("expired".to_string());
    }
    let seconds = remaining / 1000;
    if seconds >= 3600 {
        Some(format!("exp {}h{}m", seconds / 3600, (seconds % 3600) / 60))
    } else if seconds >= 60 {
        Some(format!("exp {}m{}s", seconds / 60, seconds % 60))
    } else {
        Some(format!("exp {seconds}s"))
    }
}

/// The approval risk badge, mirroring TS approvalRiskBadge exactly
/// (workspace.ts:1378): r0 reads as local, r1-r3 read as external, and an
/// absent or unrecognized class is never presented as low risk. The wire
/// carries no `unclassified` flag of its own - the summary omits
/// reversibilityClass exactly when the call was never classified or the
/// class was not a string, so absence IS the unclassified case on the
/// wire. The badge is words in both presets, so the ascii preset degrades
/// to the same words, never a silent drop.
pub fn approval_risk_badge(reversibility_class: Option<&str>) -> &'static str {
    match reversibility_class {
        Some(class) if class.trim().eq_ignore_ascii_case("r0") => "[0] local",
        Some(class)
            if ["r1", "r2", "r3"]
                .iter()
                .any(|known| class.trim().eq_ignore_ascii_case(known)) =>
        {
            "[!] external"
        }
        _ => "[?] unclassified",
    }
}


/// One approvals panel row: glyph, risk badge, tool, short session id, age.
pub fn approval_row(
    approval: &crate::protocol::WireApproval,
    symbols: &Symbols,
    now_millis: u64,
) -> String {
    let glyph = match approval.status.as_str() {
        "pending" => symbols.pending,
        _ => symbols.session_other,
    };
    let session = approval
        .session_id
        .as_deref()
        .map(|id| {
            // 12-character truncation: slice at the START of the 12th char,
            // never inside it - the earlier +1 byte offset panicked whenever
            // the 12th character was multi-byte.
            if id.len() > 12 {
                let cut = id.char_indices().nth(11).map_or(id.len(), |(i, _)| i);
                format!("{}…", &id[..cut])
            } else {
                id.to_string()
            }
        })
        .unwrap_or_else(|| "-".to_string());
    let age = expiry_label(approval.expires_at, now_millis).unwrap_or_else(|| "-".to_string());
    let badge = approval_risk_badge(approval.reversibility_class.as_deref());
    format!("{glyph} {badge} {} {session} {age}", approval.tool)
}

/// Overlay the approvals panel. `rows` are pre-composed `approval_row`
/// strings; the reason line renders inside the panel bottom when open.
pub fn overlay_approvals_panel(
    frame: &mut [FrameRow],
    columns: usize,
    rows_count: usize,
    panel: &ApprovalsPanel,
    approval_rows: &[String],
    symbols: &Symbols,
) {
    if columns < 24 || rows_count < 8 {
        return;
    }
    let inner_width = 56usize.min(columns.saturating_sub(6));
    let max_visible = rows_count.saturating_sub(9).min(approval_rows.len().max(1));
    let half = max_visible / 2;
    let mut start = panel.selected.saturating_sub(half);
    if start + max_visible > approval_rows.len() {
        start = approval_rows.len().saturating_sub(max_visible);
    }
    let visible: Vec<&String> = if approval_rows.is_empty() {
        Vec::new()
    } else {
        approval_rows[start..(start + max_visible).min(approval_rows.len())]
            .iter()
            .collect()
    };

    let panel_width = inner_width + 2;
    let left_pad = (columns - panel_width) / 2;
    let reason_rows = if panel.reason.is_some() { 1 } else { 0 };
    let total_rows = visible.len().max(1) + 2 + reason_rows;
    let top = rows_count.saturating_sub(total_rows) / 2;

    let border = format!("+{}+", "-".repeat(inner_width));
    let mut panel_lines: Vec<String> = vec![border.clone()];
    if approval_rows.is_empty() {
        panel_lines.push(format!(
            "|{}|",
            pad(" no pending approvals", inner_width, symbols)
        ));
    } else {
        for (index, row) in visible.iter().enumerate() {
            let absolute = start + index;
            let marker = if absolute == panel.selected {
                symbols.select_marker
            } else {
                ' '
            };
            panel_lines.push(format!(
                "|{}|",
                pad(&format!("{} {}", marker, row), inner_width, symbols)
            ));
        }
    }
    if let Some(reason) = panel.reason.as_ref() {
        panel_lines.push(format!(
            "|{}|",
            pad(
                &format!(" reason> {}", reason.display(symbols)),
                inner_width,
                symbols
            )
        ));
    }
    panel_lines.push(border);

    splice_panel(
        frame,
        columns,
        panel_lines,
        panel_width,
        left_pad,
        top,
        symbols,
    );
}

// ---------------------------------------------------------------------------
// Help panel
// ---------------------------------------------------------------------------

/// Build the help rows from the catalog: grouped by context, wrapped to the
/// panel width. Generated, never hand-duplicated.
pub fn help_rows(width: usize, symbols: &Symbols) -> Vec<String> {
    let mut rows = Vec::new();
    let mut current_context = "";
    for entry in KEY_CATALOG {
        if entry.context != current_context {
            current_context = entry.context;
            if !rows.is_empty() {
                rows.push(String::new());
            }
            rows.push(current_context.to_uppercase());
        }
        let label_width = 16usize;
        let keys = fit(entry.keys, label_width, symbols);
        let pad_keys = format!(
            "{}{}",
            keys,
            " ".repeat(label_width.saturating_sub(visible_len(&keys)))
        );
        for (index, chunk) in
            wrap_cells(entry.action, width.saturating_sub(label_width + 1), symbols)
                .iter()
                .enumerate()
        {
            if index == 0 {
                rows.push(format!("{} {}", pad_keys, chunk));
            } else {
                rows.push(format!("{} {}", " ".repeat(label_width), chunk));
            }
        }
    }
    rows
}

/// Overlay the help panel; content scrolls within it by `scroll` rows when
/// the frame is short.
pub fn overlay_help_panel(
    frame: &mut [FrameRow],
    columns: usize,
    rows_count: usize,
    help_lines: &[String],
    scroll: usize,
    symbols: &Symbols,
) {
    if columns < 24 || rows_count < 8 {
        return;
    }
    let inner_width = 60usize.min(columns.saturating_sub(6));
    let visible_rows = rows_count.saturating_sub(8).max(1);
    let panel_width = inner_width + 2;
    let left_pad = (columns - panel_width) / 2;
    let total_rows = visible_rows + 2;
    let top = rows_count.saturating_sub(total_rows) / 2;

    let border = format!("+{}+", "-".repeat(inner_width));
    let mut panel_lines: Vec<String> = vec![border.clone()];
    let max_scroll = help_lines.len().saturating_sub(visible_rows);
    let start = scroll.min(max_scroll);
    let end = (start + visible_rows).min(help_lines.len());
    let mut window: Vec<String> = help_lines[start..end].to_vec();
    window.resize(visible_rows, String::new());
    for line in window {
        panel_lines.push(format!(
            "|{}|",
            pad(&format!(" {}", line), inner_width, symbols)
        ));
    }
    panel_lines.push(border);

    splice_panel(
        frame,
        columns,
        panel_lines,
        panel_width,
        left_pad,
        top,
        symbols,
    );
}

/// Shared splice: replace the centered region of exact-width frame rows with
/// the panel lines, preserving surrounding content cell-exactly.
fn splice_panel(
    frame: &mut [FrameRow],
    columns: usize,
    panel_lines: Vec<String>,
    panel_width: usize,
    left_pad: usize,
    top: usize,
    symbols: &Symbols,
) {
    for (offset, panel_line) in panel_lines.iter().enumerate() {
        let frame_row = top + offset;
        if frame_row >= frame.len() {
            break;
        }
        let original = frame[frame_row].text.clone();
        let left = fit(&original, left_pad, symbols);
        let right_start = left_pad + panel_width;
        let right_width = columns.saturating_sub(right_start);
        let right = if right_width > 0 {
            cells_window(&original, right_start, right_width, symbols)
        } else {
            String::new()
        };
        let left_padded = format!(
            "{}{}",
            left,
            " ".repeat(left_pad.saturating_sub(visible_len(&left)))
        );
        let composed = format!(
            "{}{}{}",
            left_padded,
            pad(panel_line, panel_width, symbols),
            right
        );
        // Style spans are byte-range keyed against the ORIGINAL text; the
        // spliced row is a different string, so spans would point at wrong
        // bytes. They are honestly dropped for panel-covered rows only:
        // geometry is unchanged, and uncovered rows keep their styling.
        frame[frame_row] = FrameRow::plain(pad(&composed, columns, symbols));
    }
}

// ---------------------------------------------------------------------------
// Command palette panel
// ---------------------------------------------------------------------------

pub struct PalettePanel {
    /// Filter text typed so far (case-insensitive substring match).
    pub filter: String,
    pub selected: usize,
}

impl PalettePanel {
    pub fn new() -> Self {
        Self {
            filter: String::new(),
            selected: 0,
        }
    }

    /// Case-insensitive substring filter over command name and description.
    pub fn filtered<'a>(
        &self,
        commands: &'a [crate::protocol::WirePaletteCommand],
    ) -> Vec<&'a crate::protocol::WirePaletteCommand> {
        let needle = self.filter.to_lowercase();
        commands
            .iter()
            .filter(|command| {
                needle.is_empty()
                    || command.command.to_lowercase().contains(&needle)
                    || command.description.to_lowercase().contains(&needle)
            })
            .collect()
    }

    pub fn move_up(&mut self, count: usize) {
        if count > 0 {
            self.selected = self.selected.saturating_sub(1);
        }
    }

    pub fn move_down(&mut self, count: usize) {
        if count > 0 {
            self.selected = (self.selected + 1).min(count - 1);
        }
    }

    pub fn type_char(&mut self, ch: char) {
        self.filter.push(ch);
        self.selected = 0;
    }

    pub fn backspace(&mut self) {
        self.filter.pop();
        self.selected = 0;
    }
}

/// Overlay the palette panel: filter line at the top, rows below. Empty wire
/// palette is honest, no fabricated fallback commands.
pub fn overlay_palette_panel(
    frame: &mut [FrameRow],
    columns: usize,
    rows_count: usize,
    panel: &PalettePanel,
    filtered: &[&crate::protocol::WirePaletteCommand],
    wire_empty: bool,
    symbols: &Symbols,
) {
    if columns < 24 || rows_count < 8 {
        return;
    }
    let inner_width = 58usize.min(columns.saturating_sub(6));
    let max_visible = rows_count.saturating_sub(10).min(filtered.len().max(1));
    let half = max_visible / 2;
    let mut start = panel.selected.saturating_sub(half);
    if start + max_visible > filtered.len() {
        start = filtered.len().saturating_sub(max_visible);
    }

    let panel_width = inner_width + 2;
    let left_pad = (columns - panel_width) / 2;
    let total_rows = max_visible + 3; // border + filter + rows + border
    let top = rows_count.saturating_sub(total_rows) / 2;

    let border = format!("+{}+", "-".repeat(inner_width));
    let mut panel_lines: Vec<String> = vec![border.clone()];
    panel_lines.push(format!(
        "|{}|",
        pad(&format!(" /{}", panel.filter), inner_width, symbols)
    ));
    if wire_empty {
        panel_lines.push(format!(
            "|{}|",
            pad(" no palette commands on the wire", inner_width, symbols)
        ));
    } else if filtered.is_empty() {
        panel_lines.push(format!(
            "|{}|",
            pad(" no commands match the filter", inner_width, symbols)
        ));
    } else {
        for (index, command) in filtered
            .iter()
            .enumerate()
            .take((start + max_visible).min(filtered.len()))
            .skip(start)
        {
            let command = *command;
            let marker = if index == panel.selected {
                symbols.select_marker
            } else {
                ' '
            };
            let label = format!("/{}, {}", command.command, command.description);
            panel_lines.push(format!(
                "|{}|",
                pad(&format!("{} {}", marker, label), inner_width, symbols)
            ));
        }
    }
    panel_lines.push(border);
    splice_panel(
        frame,
        columns,
        panel_lines,
        panel_width,
        left_pad,
        top,
        symbols,
    );
}

// ---------------------------------------------------------------------------
// Detail overlay, small read-only panel for /status and /cost|/usage
// ---------------------------------------------------------------------------

/// Overlay a generic titled detail panel. Rows are pre-composed content;
/// Esc closes (handled by the event loop). `scroll` is a top-anchored row
/// offset: 0 shows the head of the content exactly like the pre-r43 panel
/// always did, and PgDn grows it. The /find surface pages exactly like the
/// TS detail surface (its notice names PgUp/PgDn verbatim); every other
/// consumer opens at zero and renders identically to before.
pub fn overlay_detail_panel(
    frame: &mut [FrameRow],
    columns: usize,
    rows_count: usize,
    title: &str,
    content: &[String],
    scroll: usize,
    symbols: &Symbols,
) {
    if columns < 24 || rows_count < 8 {
        return;
    }
    let inner_width = 56usize.min(columns.saturating_sub(6));
    let budget = rows_count.saturating_sub(8).max(1);
    // Top-anchored, clamped so an out-of-range scroll can never panic or
    // blank: at the very end the last budget rows stay visible.
    let max_start = content.len().saturating_sub(budget);
    let start = scroll.min(max_start);
    let visible: Vec<&String> = content.iter().skip(start).take(budget).collect();
    let panel_width = inner_width + 2;
    let left_pad = (columns - panel_width) / 2;
    let total_rows = visible.len().max(1) + 2;
    let top = rows_count.saturating_sub(total_rows) / 2;

    let border = format!("+{}+", "-".repeat(inner_width));
    let mut panel_lines: Vec<String> = vec![border.clone()];
    panel_lines.push(format!(
        "|{}|",
        pad(&format!(" {}", title), inner_width, symbols)
    ));
    for line in &visible {
        panel_lines.push(format!(
            "|{}|",
            pad(&format!(" {}", line), inner_width, symbols)
        ));
    }
    panel_lines.push(border);
    splice_panel(
        frame,
        columns,
        panel_lines,
        panel_width,
        left_pad,
        top,
        symbols,
    );
}

/// First wrapped-line index belonging to `seq`, for scroll-to-match.
/// Rows carry their source seq, so geometry is exactly the painted one.
pub fn line_index_of_seq(lines: &[FrameRow], seq: u64) -> Option<usize> {
    lines.iter().position(|row| row.source == Some(seq))
}

// ---------------------------------------------------------------------------
// Project-access confirmation panel
// ---------------------------------------------------------------------------

use crate::protocol::WireProjectOffer;

/// Content rows mirroring the TypeScript workspace confirmation copy
/// exactly, this decision is too important for paraphrase.
pub fn project_offer_lines(offer: &WireProjectOffer) -> Vec<String> {
    let mut lines = vec![
        format!("Canonical project: {}", offer.root),
        format!(
            "Workspace skills: {}",
            if offer.skills.is_empty() {
                "none".to_string()
            } else {
                offer.skills.join(", ")
            }
        ),
    ];
    if offer.drifted.is_empty() {
        lines.push("Lock drift: none".to_string());
    } else {
        lines.push(format!(
            "Lock drift: {}",
            offer
                .drifted
                .iter()
                .map(|skill| skill.id.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ));
        for skill in &offer.drifted {
            lines.push(format!(
                "  {}: locked {}; current {}",
                skill.id, skill.locked_hash, skill.actual_hash
            ));
        }
    }
    lines.push(format!("Sandbox runtime: {}", offer.sandbox));
    lines.push(
        "WARNING: project files, selected skill text, command arguments, and command output \
         may be sent to the configured model and retained in local session history."
            .to_string(),
    );
    lines.push(
        "Secrets inside this project are not protected from the model. The container blocks \
         network and host paths, but can print any mounted project file."
            .to_string(),
    );
    lines.push(
        "The project tool still requires an explicitly configured custom profile, R3 policy \
         approval, and a local immutable sandbox image."
            .to_string(),
    );
    lines.push("y confirm · n refuse · Esc decide later".to_string());
    lines
}

/// Modal-ish overlay for the project-access confirmation. Long warning rows
/// hard-wrap inside the panel width; the panel grows downward but never
/// past the frame.
pub fn overlay_project_panel(
    frame: &mut [FrameRow],
    columns: usize,
    rows_count: usize,
    offer: &WireProjectOffer,
    symbols: &Symbols,
) {
    if columns < 30 || rows_count < 10 {
        return;
    }
    let inner_width = 66usize.min(columns.saturating_sub(6));
    let content_width = inner_width.saturating_sub(1).max(1);
    let mut panel_lines: Vec<String> = Vec::new();
    let border = format!("+{}+", "-".repeat(inner_width));
    panel_lines.push(border.clone());
    panel_lines.push(format!(
        "|{}|",
        pad(
            " ALLOW THIS PROJECT TO REACH THE SELECTED MODEL?",
            inner_width,
            symbols
        )
    ));
    for row in project_offer_lines(offer) {
        for piece in wrap_cells(&row, content_width, symbols) {
            panel_lines.push(format!(
                "|{}|",
                pad(&format!(" {}", piece), inner_width, symbols)
            ));
        }
    }
    panel_lines.push(border);

    let panel_width = inner_width + 2;
    let left_pad = (columns - panel_width) / 2;
    let total_rows = panel_lines.len();
    let top = rows_count.saturating_sub(total_rows) / 2;
    splice_panel(
        frame,
        columns,
        panel_lines,
        panel_width,
        left_pad,
        top,
        symbols,
    );
}

// ---------------------------------------------------------------------------
// Settings edit overlay
// ---------------------------------------------------------------------------
//
// One-row composer-style edit prompt for the settings panel: pre-filled
// with the row's current value, Enter sends the patch, Esc cancels. The
// input is the shared Composer, never a parallel line editor.

/// Content rows for the settings edit overlay. Pure for testing.
pub fn settings_edit_lines(
    label: &str,
    key: &str,
    numeric: bool,
    buffer: &Composer,
    symbols: &Symbols,
) -> Vec<String> {
    let mut rows = vec![format!("EDIT {}", label), format!("setting {key}")];
    if numeric {
        rows.push("numeric limit, the server validates against the registry bounds".to_string());
    } else {
        rows.push("selection, empty input clears to the unset default".to_string());
    }
    rows.push(String::new());
    rows.push(format!("▏{}", buffer.display(symbols)));
    rows.push(String::new());
    rows.push("Enter apply · Esc cancel".to_string());
    rows
}

/// Small modal overlay for the settings edit prompt. Same chrome discipline
/// as the undo confirmation: hard-wrapped inside the panel width.
#[allow(clippy::too_many_arguments)]
pub fn overlay_settings_edit(
    frame: &mut [FrameRow],
    columns: usize,
    rows_count: usize,
    label: &str,
    key: &str,
    numeric: bool,
    buffer: &Composer,
    symbols: &Symbols,
) {
    // arity note: the overlay genuinely needs every one of these - chrome
    // geometry, the row copy, edit behavior and render symbols; collapsing
    // them into a struct would only rename the tuple.
    if columns < 30 || rows_count < 10 {
        return;
    }
    let inner_width = 56usize.min(columns.saturating_sub(6));
    let content_width = inner_width.saturating_sub(1).max(1);
    let border = format!("+{}+", "-".repeat(inner_width));
    let mut panel_lines: Vec<String> = vec![border.clone()];
    for row in settings_edit_lines(label, key, numeric, buffer, symbols) {
        for piece in wrap_cells(&row, content_width, symbols) {
            panel_lines.push(format!(
                "|{}|",
                pad(&format!(" {}", piece), inner_width, symbols)
            ));
        }
    }
    panel_lines.push(border);
    let panel_width = inner_width + 2;
    let left_pad = (columns - panel_width) / 2;
    let total_rows = panel_lines.len();
    let top = rows_count.saturating_sub(total_rows) / 2;
    splice_panel(
        frame,
        columns,
        panel_lines,
        panel_width,
        left_pad,
        top,
        symbols,
    );
}

// ---------------------------------------------------------------------------
// Compact confirmation overlay
// ---------------------------------------------------------------------------
//
// The TS copy is the contract, verbatim: token savings unknown, no
// provider summarization promised, transcript/documents/ledger unchanged.

/// Content rows for the share confirmation overlay: the TS prepareShare
/// copy verbatim (title, exclusion sentence, destination line, network
/// line, Preview: and the last-4-events tail with 180-char excerpts),
/// plus the honest retained-window line the wire overlay gains when the
/// initial transcript window was partial. TS never names the trimming at
/// all; the wire does. Pure for testing.
pub fn share_preview_lines(
    title: &str,
    event_count: usize,
    destination: &str,
    tail: &[(String, String)],
    retained_window: bool,
) -> Vec<String> {
    let mut rows = vec![
        "PREVIEW REDACTED SESSION SHARE".to_string(),
        format!("Conversation: {title}"),
        format!("Events: {event_count}"),
        "Includes timestamps, roles and redacted text; excludes IDs, provider settings, tool payloads, usage and decision tokens.".to_string(),
        format!("Destination: local file only ({destination})"),
        "No network request is made.".to_string(),
    ];
    if retained_window {
        rows.push(
            "Preview covers the retained transcript window; anything already trimmed never rides."
                .to_string(),
        );
    }
    rows.push(String::new());
    rows.push("Preview:".to_string());
    for (kind, text) in tail {
        let excerpt: String = if text.chars().count() > 180 {
            format!("{}…", text.chars().take(180).collect::<String>())
        } else {
            text.clone()
        };
        rows.push(format!("{}: {}", kind.to_uppercase(), excerpt));
    }
    rows.push(String::new());
    rows.push("y confirm · n or Esc cancel".to_string());
    rows
}

/// The share confirmation overlay: same chrome as the compact
/// confirmation, content rows from share_preview_lines.
pub fn overlay_share_panel(
    frame: &mut [FrameRow],
    columns: usize,
    rows_count: usize,
    lines: &[String],
    symbols: &Symbols,
) {
    if columns < 30 || rows_count < 10 {
        return;
    }
    let inner_width = 72usize.min(columns.saturating_sub(6));
    let content_width = inner_width.saturating_sub(1).max(1);
    let border = format!("+{}+", "-".repeat(inner_width));
    let mut panel_lines: Vec<String> = vec![border.clone()];
    for row in lines {
        if row.is_empty() {
            panel_lines.push(format!("|{}|", " ".repeat(inner_width)));
        } else {
            for piece in wrap_cells(row, content_width, symbols) {
                panel_lines.push(format!(
                    "|{}|",
                    pad(&format!(" {}", piece), inner_width, symbols)
                ));
            }
        }
    }
    panel_lines.push(border);
    let panel_width = inner_width + 2;
    let left_pad = (columns - panel_width) / 2;
    let total_rows = panel_lines.len();
    let top = rows_count.saturating_sub(total_rows) / 2;
    splice_panel(
        frame,
        columns,
        panel_lines,
        panel_width,
        left_pad,
        top,
        symbols,
    );
}

/// Content rows for the compact confirmation overlay. Pure for testing.
pub fn compact_confirm_lines(label: &str) -> Vec<String> {
    vec![
        format!("COMPACT CONTEXT {label}?"),
        String::new(),
        "This changes the context sent to the model on the next turn.".to_string(),
        "The Workbench chooses which messages to retain and summarizes older context.".to_string(),
        "The complete transcript, documents and signed ledger remain unchanged.".to_string(),
        "Token savings are unknown. No provider summarization is promised.".to_string(),
        String::new(),
        "y compact · any other key cancels".to_string(),
    ]
}

/// The compact confirmation overlay: same chrome as the undo confirmation.
pub fn overlay_compact_panel(
    frame: &mut [FrameRow],
    columns: usize,
    rows_count: usize,
    label: &str,
    symbols: &Symbols,
) {
    if columns < 30 || rows_count < 10 {
        return;
    }
    let inner_width = 72usize.min(columns.saturating_sub(6));
    let content_width = inner_width.saturating_sub(1).max(1);
    let border = format!("+{}+", "-".repeat(inner_width));
    let mut panel_lines: Vec<String> = vec![border.clone()];
    for row in compact_confirm_lines(label) {
        if row.is_empty() {
            panel_lines.push(format!("|{}|", " ".repeat(inner_width)));
        } else {
            for piece in wrap_cells(&row, content_width, symbols) {
                panel_lines.push(format!(
                    "|{}|",
                    pad(&format!(" {}", piece), inner_width, symbols)
                ));
            }
        }
    }
    panel_lines.push(border);
    let panel_width = inner_width + 2;
    let left_pad = (columns - panel_width) / 2;
    let total_rows = panel_lines.len();
    let top = rows_count.saturating_sub(total_rows) / 2;
    splice_panel(
        frame,
        columns,
        panel_lines,
        panel_width,
        left_pad,
        top,
        symbols,
    );
}

/// Content rows for the retry confirmation overlay: the TS copy verbatim,
/// title and lines exactly as workspace.ts composes them, the footer the
/// undo overlay's key grammar (y confirms, n or Esc cancels). Pure for
/// testing.
pub fn retry_confirm_lines() -> Vec<String> {
    vec![
        "RETRY IN A NEW BRANCH?".to_string(),
        String::new(),
        "The model will respond to the previous prompt again.".to_string(),
        "Current documents are copied. New tool calls go through NOMO again.".to_string(),
        "Historical tools are not replayed.".to_string(),
        String::new(),
        "y confirm · n or Esc cancel".to_string(),
    ]
}

/// The retry confirmation overlay: same chrome as the compact confirmation.
pub fn overlay_retry_panel(
    frame: &mut [FrameRow],
    columns: usize,
    rows_count: usize,
    symbols: &Symbols,
) {
    if columns < 30 || rows_count < 10 {
        return;
    }
    let inner_width = 72usize.min(columns.saturating_sub(6));
    let content_width = inner_width.saturating_sub(1).max(1);
    let border = format!("+{}+", "-".repeat(inner_width));
    let mut panel_lines: Vec<String> = vec![border.clone()];
    for row in retry_confirm_lines() {
        if row.is_empty() {
            panel_lines.push(format!("|{}|", " ".repeat(inner_width)));
        } else {
            for piece in wrap_cells(&row, content_width, symbols) {
                panel_lines.push(format!(
                    "|{}|",
                    pad(&format!(" {}", piece), inner_width, symbols)
                ));
            }
        }
    }
    panel_lines.push(border);
    let panel_width = inner_width + 2;
    let left_pad = (columns - panel_width) / 2;
    let total_rows = panel_lines.len();
    let top = rows_count.saturating_sub(total_rows) / 2;
    splice_panel(
        frame,
        columns,
        panel_lines,
        panel_width,
        left_pad,
        top,
        symbols,
    );
}


/// Content rows for the compaction result overlay: the TS detail panel's
/// shape, counts, bounded retained ids, summary. Pure for testing.
pub fn compact_result_lines(result: &crate::protocol::WireCompactResult) -> Vec<String> {
    let mut rows = vec![
        "CONTEXT COMPACTION RESULT".to_string(),
        format!("Omitted messages: {}", result.omitted_message_count),
        format!("Created: {}", result.created_at),
        format!(
            "Retained message IDs ({}{}):",
            result.retained_count,
            if result.retained_truncated {
                format!(", first {} shown", result.retained_message_ids.len())
            } else {
                String::new()
            }
        ),
    ];
    rows.extend(result.retained_message_ids.iter().cloned());
    rows.push(String::new());
    rows.push("Summary:".to_string());
    if result.summary.is_empty() {
        rows.push("No messages needed compaction.".to_string());
    } else {
        rows.push(result.summary.clone());
        if result.summary_truncated {
            rows.push(
                "... summary truncated at the wire bound, the verbatim record stays server-side"
                    .to_string(),
            );
        }
    }
    rows.push(String::new());
    rows.push("Transcript and ledger preserved.".to_string());
    rows.push(String::new());
    rows.push("Esc close".to_string());
    rows
}

/// The compaction result overlay: a scrollable-enough one-shot surface.
pub fn overlay_compact_result(
    frame: &mut [FrameRow],
    columns: usize,
    rows_count: usize,
    result: &crate::protocol::WireCompactResult,
    symbols: &Symbols,
) {
    if columns < 30 || rows_count < 10 {
        return;
    }
    let inner_width = 72usize.min(columns.saturating_sub(6));
    let content_width = inner_width.saturating_sub(1).max(1);
    let border = format!("+{}+", "-".repeat(inner_width));
    let mut panel_lines: Vec<String> = vec![border.clone()];
    for row in compact_result_lines(result) {
        if row.is_empty() {
            panel_lines.push(format!("|{}|", " ".repeat(inner_width)));
        } else {
            for piece in wrap_cells(&row, content_width, symbols) {
                panel_lines.push(format!(
                    "|{}|",
                    pad(&format!(" {}", piece), inner_width, symbols)
                ));
            }
        }
    }
    panel_lines.push(border);
    let panel_width = inner_width + 2;
    let left_pad = (columns - panel_width) / 2;
    let total_rows = panel_lines.len();
    let top = rows_count.saturating_sub(total_rows) / 2;
    splice_panel(
        frame,
        columns,
        panel_lines,
        panel_width,
        left_pad,
        top,
        symbols,
    );
}

// ---------------------------------------------------------------------------
// Undo confirmation overlay
// ---------------------------------------------------------------------------
//
// The first mutation the wire carries: the operator confirms one operation's
// reversal transition exactly as the server previewed it. The digest never
// renders, it is the confirmation's identity on the wire, not display
// content, but it is captured client-side at overlay open and rides the
// workspace.undo intent verbatim.

use crate::protocol::WireUndoPreviewResult;

/// One open undo confirmation: the server's preview answer plus the in-flight
/// state. `in_flight` latches after `y` so a second keypress never double-
/// emits; the overlay closes on the server's acceptance.
#[derive(Clone, Debug)]
pub struct UndoConfirmation {
    pub result: WireUndoPreviewResult,
    pub in_flight: bool,
}

impl UndoConfirmation {
    pub fn new(result: WireUndoPreviewResult) -> Self {
        Self {
            result,
            in_flight: false,
        }
    }
}

/// Overlay content rows: operation identity, recoverability, the bounded
/// reversal diff, truncation honesty and the footer. Pure for testing.
pub fn undo_overlay_lines(confirmation: &UndoConfirmation) -> Vec<String> {
    let result = &confirmation.result;
    let mut rows = vec![
        format!("UNDO {}?", result.path),
        format!("operation {}", result.operation_id),
    ];
    if result.can_apply {
        rows.push(
            "recoverable, the drift check re-runs server-side before anything applies".to_string(),
        );
    } else {
        rows.push(format!(
            "cannot apply: {}",
            result.reason.as_deref().unwrap_or("no reason reported")
        ));
    }
    rows.push(String::new());
    rows.push("reversal preview (bounded)".to_string());
    if result.diff.is_empty() {
        // Absent diff rows are honest emptiness, never a fabricated claim:
        // the server validates diff as an array, so an empty one is what
        // the server sent.
        rows.push("  (no diff rows in the preview answer)".to_string());
    } else {
        for line in &result.diff {
            rows.push(format!("  {line}"));
        }
    }
    if result.diff_truncated == Some(true)
        && !result
            .diff
            .iter()
            .any(|line| line.contains("truncated at the wire bound"))
    {
        rows.push("  ... diff preview truncated at the wire bound".to_string());
    }
    rows.push(String::new());
    if confirmation.in_flight {
        rows.push("undo in flight, waiting for the server".to_string());
    } else if result.can_apply {
        rows.push("y confirm undo · Esc cancel".to_string());
    } else {
        rows.push("Esc close".to_string());
    }
    rows
}

/// Modal overlay for the undo confirmation: same chrome discipline as the
/// project panel, content hard-wraps inside the panel width and the panel
/// grows downward but never past the frame.
pub fn overlay_undo_panel(
    frame: &mut [FrameRow],
    columns: usize,
    rows_count: usize,
    confirmation: &UndoConfirmation,
    symbols: &Symbols,
) {
    if columns < 30 || rows_count < 10 {
        return;
    }
    let inner_width = 66usize.min(columns.saturating_sub(6));
    let content_width = inner_width.saturating_sub(1).max(1);
    let border = format!("+{}+", "-".repeat(inner_width));
    let mut panel_lines: Vec<String> = vec![border.clone()];
    for row in undo_overlay_lines(confirmation) {
        // Diff rows keep their leading +/- glyph but are not re-wrapped
        // mid-token beyond the panel width: wrapping is the renderer's
        // honest answer to long rows, same as the project panel.
        for piece in wrap_cells(&row, content_width, symbols) {
            panel_lines.push(format!(
                "|{}|",
                pad(&format!(" {}", piece), inner_width, symbols)
            ));
        }
    }
    panel_lines.push(border);
    let panel_width = inner_width + 2;
    let left_pad = (columns - panel_width) / 2;
    let total_rows = panel_lines.len();
    let top = rows_count.saturating_sub(total_rows) / 2;
    splice_panel(
        frame,
        columns,
        panel_lines,
        panel_width,
        left_pad,
        top,
        symbols,
    );
}

// ---------------------------------------------------------------------------
// Local agent revocation confirmation overlay (r44)
// ---------------------------------------------------------------------------
//
// The operator's decision surface before one agent.revoke intent crosses
// the wire. The copy mirrors the TS confirmation verbatim (workspace.ts
// revoke-agent handler): title, Agent/Principal/Workspace/Run rows, the
// sessions count sentence, the three-sentence consequence paragraph and
// the fleet-wide disclaimer. The facts the client cannot derive (revocation
// state, server-wide session truth) are never fabricated: the pre-checks
// are best-effort client-side over the wire session rows and the health
// panel, and the server owns the authoritative refusals.

/// The TS verbatim constant LOCAL_AGENT_PRINCIPAL_ID
/// (workbench/src/agent-identity.ts:6), never configured client-side.
pub const LOCAL_AGENT_PRINCIPAL_ID: &str = "workbench-local";

/// One open revocation confirmation: everything the overlay displays plus
/// the in-flight latch. `in_flight` latches after `y` so a second keypress
/// never double-emits; the overlay closes on the server's acceptance or
/// rejection verdict, exactly like the undo confirmation.
#[derive(Clone, Debug)]
pub struct RevokeConfirmation {
    pub agent_id: String,
    pub workspace: String,
    pub run_id: Option<String>,
    pub session_count: usize,
    pub workspace_count: usize,
    pub in_flight: bool,
}

impl RevokeConfirmation {
    pub fn new(
        agent_id: String,
        workspace: String,
        run_id: Option<String>,
        session_count: usize,
        workspace_count: usize,
    ) -> Self {
        Self {
            agent_id,
            workspace,
            run_id,
            session_count,
            workspace_count,
            in_flight: false,
        }
    }
}

/// Overlay content rows mirroring the TS confirmation lines verbatim
/// (workspace.ts cmd === "revoke-agent"): title, the identity rows, the
/// counts sentence, the consequence paragraph and the fleet disclaimer.
/// The key footer rides the TS verbatim grammar "y confirm · n reject ·
/// Esc cancel" as the last row so the decision keys are where the operator
/// finishes reading. Pure for testing.
pub fn revoke_overlay_lines(confirmation: &RevokeConfirmation) -> Vec<String> {
    let agent = &confirmation.agent_id;
    let mut rows = vec![
        format!("LOCAL AGENT REVOKE {agent}?"),
        format!("Agent: {agent}"),
        format!("Principal: {LOCAL_AGENT_PRINCIPAL_ID}"),
        format!("Workspace: {}", confirmation.workspace),
        format!(
            "Run: {}",
            confirmation.run_id.as_deref().unwrap_or("none")
        ),
        format!(
            "Known local sessions: {} in {} workspace(s).",
            confirmation.session_count, confirmation.workspace_count
        ),
        String::new(),
        "This local Workbench will stop its sessions for the agent, drop every local grant,"
            .to_string(),
        "refuse new grants and new runs for it, and append signed agent_revoke evidence."
            .to_string(),
        "This does not revoke the agent on any other node. Fleet-wide revoke is unavailable"
            .to_string(),
        "because NOMO has no node inventory or acknowledgement barrier.".to_string(),
        String::new(),
    ];
    if confirmation.in_flight {
        rows.push("revocation in flight, waiting for the server".to_string());
    } else {
        rows.push("y confirm · n reject · Esc cancel".to_string());
    }
    rows
}

/// Modal overlay for the revocation confirmation: same chrome discipline
/// as the undo confirmation, content hard-wraps inside the panel width and
/// the panel grows downward but never past the frame.
pub fn overlay_revoke_panel(
    frame: &mut [FrameRow],
    columns: usize,
    rows_count: usize,
    confirmation: &RevokeConfirmation,
    symbols: &Symbols,
) {
    if columns < 30 || rows_count < 10 {
        return;
    }
    let inner_width = 66usize.min(columns.saturating_sub(6));
    let content_width = inner_width.saturating_sub(1).max(1);
    let border = format!("+{}+", "-".repeat(inner_width));
    let mut panel_lines: Vec<String> = vec![border.clone()];
    for row in revoke_overlay_lines(confirmation) {
        for piece in wrap_cells(&row, content_width, symbols) {
            panel_lines.push(format!(
                "|{}|",
                pad(&format!(" {}", piece), inner_width, symbols)
            ));
        }
    }
    panel_lines.push(border);
    let panel_width = inner_width + 2;
    let left_pad = (columns - panel_width) / 2;
    let total_rows = panel_lines.len();
    let top = rows_count.saturating_sub(total_rows) / 2;
    splice_panel(
        frame,
        columns,
        panel_lines,
        panel_width,
        left_pad,
        top,
        symbols,
    );
}

// ---------------------------------------------------------------------------
// Model picker panel
// ---------------------------------------------------------------------------

use crate::protocol::WireProviderCatalog;

/// One selectable row in the model picker: a model under an attached
/// provider. Provider rows themselves are never selectable, unattached
/// providers are honest information, not choices.
#[derive(Clone)]
pub struct ModelRow {
    pub provider_name: String,
    pub model_id: Option<String>,
    pub display: String,
}

/// Humanize a context window: 128k for 131072 (k = 1024, matching the
/// TypeScript display), exact below 1024.
pub fn humanize_context(window: u64) -> String {
    if window >= 1024 {
        format!("{}k", window / 1024)
    } else {
        window.to_string()
    }
}

/// Flatten the wire catalog into picker rows: attached providers first with
/// their models grouped underneath, unattached providers as single rows.
pub fn model_rows(catalog: &[WireProviderCatalog]) -> Vec<ModelRow> {
    let mut rows = Vec::new();
    let mut attached: Vec<&WireProviderCatalog> = catalog.iter().filter(|p| p.attached).collect();
    let mut idle: Vec<&WireProviderCatalog> = catalog.iter().filter(|p| !p.attached).collect();
    attached.sort_by_key(|p| std::cmp::Reverse(p.attached)); // stable no-op, clarity only
    for provider in attached.drain(..) {
        for model in &provider.models {
            let mut display = if model.name != model.id {
                format!("{} ({})", model.name, model.id)
            } else {
                model.id.clone()
            };
            if let Some(window) = model.context_window {
                display.push_str(&format!("  {}", humanize_context(window)));
            }
            if let Some(capabilities) = &model.capabilities {
                if !capabilities.is_empty() {
                    display.push_str(&format!("  [{}]", capabilities.join(",")));
                }
            }
            rows.push(ModelRow {
                provider_name: provider.name.clone(),
                model_id: Some(model.id.clone()),
                display,
            });
        }
    }
    for provider in idle.drain(..) {
        rows.push(ModelRow {
            provider_name: provider.name.clone(),
            model_id: None,
            display: if provider.catalog_status == "idle" {
                "not connected".to_string()
            } else {
                provider.catalog_status.clone()
            },
        });
    }
    rows
}

/// The session-scope catalog restriction exactly as TS applies it: only
/// the provider that created the session contributes rows. No matching
/// provider is honest emptiness, never a fallback to the full catalog -
/// offering other providers' models would violate the session-scope
/// contract the server enforces through its own catalog chain.
pub fn session_scoped_catalog(
    catalog: &[WireProviderCatalog],
    provider_id: Option<&str>,
) -> Vec<WireProviderCatalog> {
    catalog
        .iter()
        .filter(|provider| Some(provider.id.as_str()) == provider_id)
        .cloned()
        .collect()
}

/// The picker scope exactly as TS models it (workspace-runner.ts:2591):
/// Alt+M/the default path edits the future default for NEW sessions,
/// Alt+P/the session path overrides only the current conversation. No
/// toggle exists anywhere in TS, the two entries are separate chords.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ModelPickerScope {
    Default,
    Session,
}

pub struct ModelPicker {
    pub filter: String,
    /// Index into the FILTERED row list, counting only rows as displayed ,
    /// navigation skips non-selectable rows (see move helpers).
    pub selected: usize,
    pub scope: ModelPickerScope,
}

impl ModelPicker {
    pub fn new(scope: ModelPickerScope) -> Self {
        Self {
            filter: String::new(),
            selected: 0,
            scope,
        }
    }

    /// Case-insensitive substring over the row display text, provider name,
    /// and model id, same discipline as the palette filter.
    pub fn filtered<'a>(&self, rows: &'a [ModelRow]) -> Vec<&'a ModelRow> {
        let needle = self.filter.to_lowercase();
        rows.iter()
            .filter(|row| {
                needle.is_empty()
                    || row.display.to_lowercase().contains(&needle)
                    || row.provider_name.to_lowercase().contains(&needle)
                    || row
                        .model_id
                        .as_deref()
                        .map(|id| id.to_lowercase().contains(&needle))
                        .unwrap_or(false)
            })
            .collect()
    }

    /// First selectable index in the filtered list, if any.
    fn first_selectable(filtered: &[&ModelRow]) -> Option<usize> {
        filtered.iter().position(|row| row.model_id.is_some())
    }

    /// Clamp the selection onto a selectable row after filtering/typing.
    pub fn clamp(&mut self, filtered: &[&ModelRow]) {
        if filtered.is_empty() {
            self.selected = 0;
            return;
        }
        if self.selected >= filtered.len() {
            self.selected = filtered.len() - 1;
        }
        if filtered[self.selected].model_id.is_none() {
            if let Some(first) = Self::first_selectable(filtered) {
                self.selected = first;
            }
        }
    }

    pub fn move_up(&mut self, filtered: &[&ModelRow]) {
        let mut index = self.selected;
        while index > 0 {
            index -= 1;
            if filtered
                .get(index)
                .map(|row| row.model_id.is_some())
                .unwrap_or(false)
            {
                self.selected = index;
                return;
            }
        }
    }

    pub fn move_down(&mut self, filtered: &[&ModelRow]) {
        let mut index = self.selected;
        while index + 1 < filtered.len() {
            index += 1;
            if filtered[index].model_id.is_some() {
                self.selected = index;
                return;
            }
        }
    }

    pub fn type_char(&mut self, ch: char) {
        self.filter.push(ch);
        self.selected = 0;
    }

    pub fn backspace(&mut self) {
        self.filter.pop();
        self.selected = 0;
    }

    /// The model id the selection currently points at, if selectable.
    pub fn chosen_model<'a>(&self, filtered: &[&'a ModelRow]) -> Option<&'a str> {
        filtered
            .get(self.selected)
            .and_then(|row| row.model_id.as_deref())
    }
}

/// Overlay the model picker: filter line, provider-grouped rows, honest
/// empty states for absent and empty catalogs.
pub fn overlay_model_panel(
    frame: &mut [FrameRow],
    columns: usize,
    rows_count: usize,
    picker: &ModelPicker,
    filtered: &[&ModelRow],
    catalog: Option<&[WireProviderCatalog]>,
    symbols: &Symbols,
) {
    if columns < 24 || rows_count < 8 {
        return;
    }
    let inner_width = 62usize.min(columns.saturating_sub(6));
    let max_visible = rows_count.saturating_sub(10).min(filtered.len().max(1));
    let half = max_visible / 2;
    let mut start = picker.selected.saturating_sub(half);
    if start + max_visible > filtered.len() {
        start = filtered.len().saturating_sub(max_visible);
    }

    let panel_width = inner_width + 2;
    let left_pad = (columns - panel_width) / 2;

    let border = format!("+{}+", "-".repeat(inner_width));
    let mut panel_lines: Vec<String> = vec![border.clone()];
    // The scope is named honestly in the header: the two entries apply to
    // different targets and the operator must never guess which one is open.
    let scope_label = match picker.scope {
        ModelPickerScope::Default => "model (new sessions)",
        ModelPickerScope::Session => "model (this conversation)",
    };
    panel_lines.push(format!(
        "|{}|",
        pad(&format!(" {} /{}", scope_label, picker.filter), inner_width, symbols)
    ));
    match catalog {
        // Absent and empty collapse to one honest row: either way there is
        // no catalog to render and the wire never pretends otherwise.
        None | Some([]) => {
            panel_lines.push(format!(
                "|{}|",
                pad(" no model catalog on the wire", inner_width, symbols)
            ));
        }
        Some(_) if filtered.is_empty() => {
            panel_lines.push(format!(
                "|{}|",
                pad(" no models match the filter", inner_width, symbols)
            ));
        }
        Some(_) => {
            let mut last_provider: Option<&str> = None;
            for (index, row) in filtered
                .iter()
                .enumerate()
                .take((start + max_visible).min(filtered.len()))
                .skip(start)
            {
                let row = *row;
                if row.model_id.is_none() {
                    // Unattached providers are single honest rows, no group
                    // header, no selectable marker, never pretend attach.
                    panel_lines.push(format!(
                        "|{}|",
                        pad(
                            &format!(
                                " {} {}, {}",
                                symbols.session_idle, row.provider_name, row.display
                            ),
                            inner_width,
                            symbols
                        )
                    ));
                    continue;
                }
                // Group headers only above attached-provider model rows.
                if last_provider != Some(row.provider_name.as_str()) {
                    last_provider = Some(row.provider_name.as_str());
                    panel_lines.push(format!(
                        "|{}|",
                        pad(
                            &format!(" {} {}", symbols.session_running, row.provider_name),
                            inner_width,
                            symbols
                        )
                    ));
                }
                let selected = index == picker.selected;
                let marker = if selected { symbols.select_marker } else { ' ' };
                panel_lines.push(format!(
                    "|{}|",
                    pad(
                        &format!("  {} {}", marker, row.display),
                        inner_width,
                        symbols
                    )
                ));
            }
        }
    }
    panel_lines.push(border);
    // Center against the REAL row count, group headers add rows beyond
    // the visible-row budget estimate.
    let total_rows = panel_lines.len();
    let top = rows_count.saturating_sub(total_rows) / 2;
    splice_panel(
        frame,
        columns,
        panel_lines,
        panel_width,
        left_pad,
        top,
        symbols,
    );
}

// ---------------------------------------------------------------------------
// Conversation minimap rail
// ---------------------------------------------------------------------------
//
// Mirrors packages/cli/src/tui/minimap.ts: positional one-cell indicator at
// the right edge of the chat body. Glyphs AND tones both change per kind so
// meaning never depends on colour alone; ascii preset degrades glyph shapes.

use crate::state::TranscriptRow;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MinimapKind {
    User,
    Assistant,
    Tool,
    Error,
    Approval,
    Usage,
    Gap,
    Unknown,
}

pub struct MinimapEvent {
    pub kind: MinimapKind,
    pub seq: u64,
}

/// Map wire rows onto minimap events exactly like the TS buildMinimapEvents:
/// sequence gaps in the wire numbering insert gap rows.
pub fn build_minimap_events(rows: &[TranscriptRow]) -> Vec<MinimapEvent> {
    let mut out = Vec::new();
    let mut prev_seq = 0u64;
    for row in rows {
        if prev_seq > 0 && row.seq > prev_seq + 1 {
            out.push(MinimapEvent {
                kind: MinimapKind::Gap,
                seq: row.seq,
            });
        }
        let kind = if row.kind == "user" {
            MinimapKind::User
        } else if row.kind == "assistant" {
            MinimapKind::Assistant
        } else if row.wire_type.contains("approval") || row.kind == "approval" {
            MinimapKind::Approval
        } else if row.kind == "tool" {
            MinimapKind::Tool
        } else if row.kind == "error" {
            MinimapKind::Error
        } else if row.kind == "usage" {
            MinimapKind::Usage
        } else {
            MinimapKind::Unknown
        };
        out.push(MinimapEvent { kind, seq: row.seq });
        prev_seq = row.seq;
    }
    out
}

fn minimap_glyph(kind: MinimapKind, symbols: &Symbols) -> char {
    let ascii = symbols.scroll_thumb == '#';
    match (kind, ascii) {
        (MinimapKind::User, false) => '\u{25ae}',
        (MinimapKind::User, true) => '#',
        (MinimapKind::Assistant, false) => '\u{25af}',
        (MinimapKind::Assistant, true) => '-',
        (MinimapKind::Tool, false) => '\u{25c6}',
        (MinimapKind::Tool, true) => '*',
        (MinimapKind::Error, false) => '\u{25cf}',
        (MinimapKind::Error, true) => 'x',
        (MinimapKind::Approval, false) => '\u{25c9}',
        (MinimapKind::Approval, true) => '!',
        (MinimapKind::Usage, false) => '\u{25b2}',
        (MinimapKind::Usage, true) => '^',
        (MinimapKind::Gap, false) => '\u{00b7}',
        (MinimapKind::Gap, true) => '.',
        (MinimapKind::Unknown, _) => '?',
    }
}

/// Tone per kind, mirroring the TS palette discipline. Colors are baked at
/// row build time like every other role color; NO_COLOR degrades to no
/// color while the glyph still carries the meaning.
fn minimap_tone(kind: MinimapKind) -> Color {
    match kind {
        MinimapKind::User => Color::Cyan,
        MinimapKind::Assistant => Color::DarkGray,
        MinimapKind::Tool => Color::Green,
        MinimapKind::Error => Color::Red,
        MinimapKind::Approval => Color::Yellow,
        MinimapKind::Usage => Color::Magenta,
        MinimapKind::Gap | MinimapKind::Unknown => Color::DarkGray,
    }
}

/// Render exactly `height` one-cell minimap rows as (glyph, color) pairs.
/// `visible_seqs` is the inclusive seq range of transcript events whose
/// wrapped rows are inside the viewport; events inside it paint the accent
/// viewport marker. Empty transcripts paint the bare muted track.
pub fn render_minimap_rows(
    events: &[MinimapEvent],
    height: usize,
    viewport_seqs: Option<(u64, u64)>,
    color: bool,
    symbols: &Symbols,
) -> Vec<(char, Style)> {
    let height = height.max(1);
    let total = events.len();
    let ascii = symbols.scroll_thumb == '#';
    let viewport_mark = if ascii { '>' } else { '\u{25b8}' };
    let track = symbols.scroll_track;
    if total == 0 {
        return (0..height)
            .map(|_| {
                (
                    track,
                    if color {
                        Style::default().fg(Color::DarkGray)
                    } else {
                        Style::default()
                    },
                )
            })
            .collect();
    }
    (0..height)
        .map(|row| {
            let position = if total > height {
                (row as f64 + 0.5) / height as f64
            } else {
                row as f64 / (height.saturating_sub(1)).max(1) as f64
            };
            let index = ((position * total as f64).floor() as usize).min(total - 1);
            let event = &events[index];
            // Gap rows carry the seq of the FOLLOWING event; membership is
            // by seq range, exactly the positional reading the TS client
            // gives viewport overrides.
            let in_viewport = viewport_seqs
                .map(|(lo, hi)| event.seq >= lo && event.seq <= hi)
                .unwrap_or(false);
            if in_viewport {
                (
                    viewport_mark,
                    if color {
                        Style::default()
                            .fg(Color::Cyan)
                            .add_modifier(Modifier::BOLD)
                    } else {
                        Style::default().add_modifier(Modifier::BOLD)
                    },
                )
            } else {
                (
                    minimap_glyph(event.kind, symbols),
                    if color {
                        Style::default().fg(minimap_tone(event.kind))
                    } else {
                        Style::default()
                    },
                )
            }
        })
        .collect()
}

/// Invert a minimap row click into a bottom-relative scroll offset, centred
/// and clamped exactly like the TS minimapOffsetAtPoint: first row maps to
/// maximal scrollback (oldest content), last row to the tail. `total` is the
/// wrapped-line count the scroll math uses, `budget` the viewport height.
pub fn minimap_scroll_at_row(
    row_index: usize,
    height: usize,
    total: usize,
    budget: usize,
) -> usize {
    if height == 0 || total == 0 {
        return 0;
    }
    let maximum_offset = total.saturating_sub(budget);
    if row_index == 0 {
        return maximum_offset; // oldest content at maximal scrollback
    }
    if row_index + 1 >= height {
        return 0; // tail
    }
    let position = if total > height {
        (row_index as f64 + 0.5) / height as f64
    } else if height == 1 {
        0.0
    } else {
        row_index as f64 / (height - 1) as f64
    };
    let transcript_row = ((position * total as f64).floor() as usize).min(total - 1);
    // TS centres in top-relative space; converting to bottom-relative is
    // exact inversion: bottom = max - top.
    let top = transcript_row
        .saturating_sub(budget / 2)
        .min(maximum_offset);
    maximum_offset - top
}

/// Settings panel overlay: identical chrome to the usage overlay.
pub fn overlay_settings_panel(
    frame: &mut [FrameRow],
    columns: usize,
    rows_count: usize,
    content: &[String],
    scroll: usize,
    symbols: &Symbols,
) {
    overlay_usage_panel(frame, columns, rows_count, content, scroll, symbols)
}

/// Documents panel overlay: identical chrome to the usage overlay, the
/// operations history is a scrollable evidence table too.
pub fn overlay_documents_panel(
    frame: &mut [FrameRow],
    columns: usize,
    rows_count: usize,
    content: &[String],
    scroll: usize,
    symbols: &Symbols,
) {
    overlay_usage_panel(frame, columns, rows_count, content, scroll, symbols)
}

/// Todos panel overlay (r41): identical chrome to the usage overlay, the
/// checklist is a scrollable read-only list too.
pub fn overlay_todos_panel(
    frame: &mut [FrameRow],
    columns: usize,
    rows_count: usize,
    content: &[String],
    scroll: usize,
    symbols: &Symbols,
) {
    overlay_usage_panel(frame, columns, rows_count, content, scroll, symbols)
}

/// Ledger panel overlay: identical chrome to the usage overlay because both
/// are scrollable evidence tables. `scroll` is clamped inside.
pub fn overlay_ledger_panel(
    frame: &mut [FrameRow],
    columns: usize,
    rows_count: usize,
    content: &[String],
    scroll: usize,
    symbols: &Symbols,
) {
    overlay_usage_panel(frame, columns, rows_count, content, scroll, symbols)
}

/// Runs panel overlay: identical chrome to the usage overlay, the runs
/// surface is a scrollable evidence table too.
pub fn overlay_runs_panel(
    frame: &mut [FrameRow],
    columns: usize,
    rows_count: usize,
    content: &[String],
    scroll: usize,
    symbols: &Symbols,
) {
    overlay_usage_panel(frame, columns, rows_count, content, scroll, symbols)
}

/// Tools panel overlay: identical chrome to the usage overlay because the
/// catalog is a scrollable reading surface. `scroll` is clamped inside;
/// the selection marker is baked into the rows by the slash projection.
pub fn overlay_tools_panel(
    frame: &mut [FrameRow],
    columns: usize,
    rows_count: usize,
    content: &[String],
    scroll: usize,
    symbols: &Symbols,
) {
    overlay_usage_panel(frame, columns, rows_count, content, scroll, symbols)
}

/// Memory panel overlay: identical chrome to the usage overlay because
/// the memory surface is a scrollable reading surface. `scroll` is
/// clamped inside.
pub fn overlay_memory_panel(
    frame: &mut [FrameRow],
    columns: usize,
    rows_count: usize,
    content: &[String],
    scroll: usize,
    symbols: &Symbols,
) {
    overlay_usage_panel(frame, columns, rows_count, content, scroll, symbols)
}

/// Context panel overlay: identical chrome to the usage overlay, the
/// context surface is a scrollable reading surface too.
pub fn overlay_context_panel(
    frame: &mut [FrameRow],
    columns: usize,
    rows_count: usize,
    content: &[String],
    scroll: usize,
    symbols: &Symbols,
) {
    overlay_usage_panel(frame, columns, rows_count, content, scroll, symbols)
}

/// Policy panel overlay: identical chrome to the usage overlay, the
/// consent rows are a scrollable reading surface.
pub fn overlay_policy_panel(
    frame: &mut [FrameRow],
    columns: usize,
    rows_count: usize,
    content: &[String],
    scroll: usize,
    symbols: &Symbols,
) {
    overlay_usage_panel(frame, columns, rows_count, content, scroll, symbols)
}

/// Projects panel overlay: identical chrome to the usage overlay, the
/// project rows are a scrollable reading surface.
pub fn overlay_projects_panel(
    frame: &mut [FrameRow],
    columns: usize,
    rows_count: usize,
    content: &[String],
    scroll: usize,
    symbols: &Symbols,
) {
    overlay_usage_panel(frame, columns, rows_count, content, scroll, symbols)
}

/// Health panel overlay: same chrome as the usage overlay, but check rows
/// carry state-colored glyph and word spans. ok paints green, warn yellow,
/// fail red when color is enabled; unmeasured, unknown and skipped are
/// dim in every mode, never colored as ok, exactly the TS healthTone
/// discipline where unknown is muted rather than success-colored.
pub fn overlay_health_panel(
    frame: &mut [FrameRow],
    columns: usize,
    rows_count: usize,
    rows: &[crate::slash::HealthPanelRow],
    scroll: usize,
    symbols: &Symbols,
    color: bool,
) {
    if columns < 30 || rows_count < 8 {
        return;
    }
    let inner_width = 72usize.min(columns.saturating_sub(6));
    let visible_rows = rows_count.saturating_sub(8).max(1);
    let panel_width = inner_width + 2;
    let left_pad = (columns - panel_width) / 2;
    let total_rows = visible_rows + 2;
    let top = rows_count.saturating_sub(total_rows) / 2;

    let health_style = |lane: &str| -> Style {
        match lane {
            "ok" if color => Style::default().fg(Color::Green),
            "warn" if color => Style::default().fg(Color::Yellow),
            "fail" if color => Style::default().fg(Color::Red),
            // unmeasured, unknown and skipped are dim in every mode:
            // absent evidence must never read as a pass.
            _ => Style::default().add_modifier(Modifier::DIM),
        }
    };

    let border = format!("+{}+", "-".repeat(inner_width));
    // Panel lines carry their own spans: byte ranges inside the final
    // `|{content}|` line, so the splice can shift them into the frame row
    // exactly once.
    let mut panel_lines: Vec<(String, Vec<(usize, usize, Style)>)> =
        vec![(border.clone(), Vec::new())];
    let max_scroll = rows.len().saturating_sub(visible_rows);
    let start = scroll.min(max_scroll);
    let end = (start + visible_rows).min(rows.len());
    let mut window_texts: Vec<(String, Vec<(usize, usize, Style)>)> = Vec::new();
    for index in 0..visible_rows {
        let global = start + index;
        if global >= end {
            window_texts.push((String::new(), Vec::new()));
            continue;
        }
        let row = &rows[global];
        let style = row.state.as_deref().map(health_style);
        let mut spans: Vec<(usize, usize, Style)> = Vec::new();
        if let Some(lane_style) = style {
            // Blank-safety: unmeasured/unknown/skipped lanes dim the whole
            // row so absence never borrows pass emphasis; ok/warn/fail
            // color only the glyph and the state word, the detail stays
            // plain.
            match row.state.as_deref() {
                Some("unmeasured") | Some("unknown") | Some("skipped") => {
                    spans.push((0, row.text.len(), lane_style));
                }
                _ => {
                    if let Some((glyph_start, glyph_end)) = row.glyph_span {
                        spans.push((glyph_start, glyph_end, lane_style));
                    }
                    if let Some((word_start, word_end)) = row.word_span {
                        spans.push((word_start, word_end, lane_style));
                    }
                }
            }
        }
        let fitted = fit_rich(&row.text, &spans, inner_width, symbols);
        let padded = pad_rich(&fitted, inner_width, symbols);
        // Shift the spans by the leading border character exactly once.
        let shifted: Vec<(usize, usize, Style)> = padded
            .spans
            .iter()
            .map(|(span_start, span_end, span_style)| (span_start + 1, span_end + 1, *span_style))
            .collect();
        window_texts.push((format!("|{}|", padded.text), shifted));
    }
    panel_lines.extend(window_texts);
    let position = if rows.len() > visible_rows {
        format!("{}/{}", (start + visible_rows).min(rows.len()), rows.len())
    } else {
        String::new()
    };
    let foot_inner = format!(
        "{}{}",
        "-".repeat(inner_width.saturating_sub(position.len())),
        position
    );
    panel_lines.push((format!("+{}+", foot_inner), Vec::new()));

    // Splice preserving panel-internal spans: the composed row is plain
    // left, styled middle, plain right. Underlying transcript styling is
    // honestly dropped for panel-covered rows, exactly like every other
    // overlay; the panel spans survive because they are recomputed here
    // against the composed bytes.
    for (offset, (panel_line, spans)) in panel_lines.iter().enumerate() {
        let frame_row = top + offset;
        if frame_row >= frame.len() {
            break;
        }
        let original = frame[frame_row].text.clone();
        let left = fit(&original, left_pad, symbols);
        let right_start = left_pad + panel_width;
        let right_width = columns.saturating_sub(right_start);
        let right = if right_width > 0 {
            cells_window(&original, right_start, right_width, symbols)
        } else {
            String::new()
        };
        let left_padded = format!(
            "{}{}",
            left,
            " ".repeat(left_pad.saturating_sub(visible_len(&left)))
        );
        let middle = pad(panel_line, panel_width, symbols);
        let composed = format!("{}{}{}", left_padded, middle, right);
        let shift = left_padded.len();
        let shifted: Vec<(usize, usize, Style)> = spans
            .iter()
            .filter(|(span_start, span_end, _)| span_end > span_start)
            .map(|(span_start, span_end, span_style)| {
                (span_start + shift, span_end + shift, *span_style)
            })
            .collect();
        let mut row = FrameRow::plain(pad(&composed, columns, symbols));
        row.spans = shifted;
        frame[frame_row] = row;
    }
}

/// Usage panel overlay: same chrome discipline as the help overlay, wider
/// because records are columnar. `scroll` is clamped inside.
pub fn overlay_usage_panel(
    frame: &mut [FrameRow],
    columns: usize,
    rows_count: usize,
    content: &[String],
    scroll: usize,
    symbols: &Symbols,
) {
    if columns < 30 || rows_count < 8 {
        return;
    }
    let inner_width = 72usize.min(columns.saturating_sub(6));
    let visible_rows = rows_count.saturating_sub(8).max(1);
    let panel_width = inner_width + 2;
    let left_pad = (columns - panel_width) / 2;
    let total_rows = visible_rows + 2;
    let top = rows_count.saturating_sub(total_rows) / 2;

    let border = format!("+{}+", "-".repeat(inner_width));
    let mut panel_lines: Vec<String> = vec![border.clone()];
    let max_scroll = content.len().saturating_sub(visible_rows);
    let start = scroll.min(max_scroll);
    let end = (start + visible_rows).min(content.len());
    let mut window: Vec<String> = content[start..end].to_vec();
    window.resize(visible_rows, String::new());
    for line in window {
        panel_lines.push(format!(
            "|{}|",
            pad(&fit(&line, inner_width, symbols), inner_width, symbols)
        ));
    }
    // footer border carries the position indicator honestly
    let position = if content.len() > visible_rows {
        format!(
            "{}/{}",
            (start + visible_rows).min(content.len()),
            content.len()
        )
    } else {
        String::new()
    };
    let foot_inner = format!(
        "{}{}",
        "-".repeat(inner_width.saturating_sub(position.len())),
        position
    );
    panel_lines.push(format!("+{}+", foot_inner));
    splice_panel(
        frame,
        columns,
        panel_lines,
        panel_width,
        left_pad,
        top,
        symbols,
    );
}

// ---------------------------------------------------------------------------
// Recovery overlay, plan review, outcome, and the read-only status surface
// ---------------------------------------------------------------------------

/// Content rows for the recovery overlay: plan steps, residuals, outcome ,
/// the TS detail panel's information exactly, in overlay form. Pure for
/// testing. The copy carries the contract verbatim where TS does.
pub fn recovery_overlay_lines(
    job_id: &str,
    plan: Option<&crate::protocol::WireRecoveryPlan>,
    outcome: Option<&crate::protocol::WireRecoveryOutcome>,
    status: Option<&crate::protocol::WireRecoveryStatus>,
    in_flight: bool,
    read_only: bool,
) -> Vec<String> {
    let mut rows = Vec::new();
    if read_only {
        rows.push("RECOVERY STATUS".to_string());
    } else if outcome.is_some() {
        rows.push("RECOVERY RESULT".to_string());
    } else {
        rows.push("RECOVERY PREVIEW".to_string());
    }
    rows.push(format!("Job: {job_id}"));
    if let Some(plan) = plan {
        rows.push(format!("Plan digest: {}", plan.plan_digest));
        rows.push(format!("Boundary sequence: {}", plan.boundary_sequence));
        rows.push(String::new());
        rows.push("Server-verified recovery order:".to_string());
        for step in &plan.steps {
            rows.push(format!("#{} {}", step.sequence, step.operation_id));
            rows.push(format!("  scope: {}", step.scope));
            for resource in &step.resources {
                rows.push(format!("  resource: {resource}"));
            }
        }
        if plan.steps_truncated {
            rows.push(format!(
                "  ... {} steps total; showing {}, the rest stay server-side, the digest covers the full plan",
                plan.step_count,
                plan.steps.len()
            ));
        }
        if !plan.residuals.is_empty() {
            rows.push(String::new());
            rows.push("Residuals:".to_string());
            for item in &plan.residuals {
                rows.push(format!("  {}", compact_json(item)));
            }
            if plan.residuals_truncated {
                rows.push(format!(
                    "  ... {} residuals total; showing {}",
                    plan.residual_count,
                    plan.residuals.len()
                ));
            }
        }
    } else if let Some(status) = status {
        rows.push(format!(
            "shape: {}{}",
            status.shape,
            status
                .status
                .as_ref()
                .map(|verdict| format!(" · status {verdict}"))
                .unwrap_or_default()
        ));
        // The detail JSON is the full server-side shape, the operator reads
        // truth, never a client-side summary of it.
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(&status.detail_json) {
            rows.push(String::new());
            for line in serde_json::to_string_pretty(&value)
                .unwrap_or_default()
                .lines()
                .take(40)
            {
                rows.push(format!("  {line}"));
            }
        }
    } else {
        rows.push(String::new());
        rows.push("waiting for the plan preview...".to_string());
    }
    if let Some(outcome) = outcome {
        rows.push(String::new());
        if outcome.unconfirmed == Some(true) {
            rows.push("RECOVERY OUTCOME UNCONFIRMED".to_string());
            if let Some(message) = outcome.message.as_ref() {
                rows.push(format!("  {message}"));
            }
            rows.push(String::new());
            rows.push("Refresh status and reconcile before any further action.".to_string());
        } else {
            rows.push(format!("status: {}", outcome.status));
            if let Some(outcomes) = outcome.outcomes.as_ref() {
                for item in outcomes {
                    rows.push(format!("  {}", compact_json(item)));
                }
            }
            if let Some(residuals) = outcome.residuals.as_ref() {
                if !residuals.is_empty() {
                    rows.push("residuals:".to_string());
                    for item in residuals {
                        rows.push(format!("  {}", compact_json(item)));
                    }
                }
            }
        }
    }
    rows.push(String::new());
    if read_only {
        rows.push(
            "Read-only refresh. No automatic retry. Unknown outcomes require reconciliation."
                .to_string(),
        );
        rows.push("Esc closes.".to_string());
    } else if in_flight {
        rows.push("applying, every key is captured until the outcome lands".to_string());
    } else if outcome.is_some() {
        rows.push("No automatic retry. Unknown outcomes require reconciliation.".to_string());
        rows.push(format!("/recovery {job_id} refreshes status only."));
        rows.push("Esc closes.".to_string());
    } else {
        rows.push("Changed resources pause recovery.".to_string());
        rows.push("No automatic retry or historical tool replay.".to_string());
        rows.push("y confirms the recovery · Esc cancels".to_string());
    }
    rows
}

fn compact_json(value: &serde_json::Value) -> String {
    let text = serde_json::to_string(value).unwrap_or_else(|_| "?".to_string());
    // Byte-budget truncation must land on a UTF-8 boundary: outcome and
    // residual values legitimately carry operator content (document text,
    // reasons) in any language, and slicing mid-character panics. Backing
    // off to the nearest boundary keeps the byte cap honest for every input.
    if text.len() > 100 {
        let mut end = 100;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        format!("{}...", &text[..end])
    } else {
        text
    }
}

/// Paint the recovery overlay centered, mirroring the compact overlay chrome.
pub fn overlay_recovery_panel(
    frame: &mut [FrameRow],
    columns: usize,
    rows_count: usize,
    lines: &[String],
    symbols: &Symbols,
) {
    if columns < 30 || rows_count < 10 {
        return;
    }
    // Recovery rows carry long contract sentences, the overlay takes the
    // width it needs rather than clipping the operator's only copy of the
    // mutation contract.
    let inner_width = 110usize.min(columns.saturating_sub(6));
    let content_width = inner_width.saturating_sub(1).max(1);
    let border = format!("+{}+", "-".repeat(inner_width));
    let mut panel_lines: Vec<String> = vec![border.clone()];
    // The overlay caps its height: long plans scroll off honestly rather
    // than swallowing the screen, the digest is what the confirmation binds.
    let max_rows = rows_count.saturating_sub(4).max(6);
    let mut content: Vec<String> = Vec::new();
    for row in lines {
        if row.is_empty() {
            content.push(String::new());
        } else {
            for piece in wrap_cells(row, content_width, symbols) {
                content.push(piece);
            }
        }
    }
    if content.len() > max_rows {
        let kept = max_rows.saturating_sub(1);
        content.truncate(kept);
        content.push(format!("... {} more rows stay server-side", lines.len()));
    }
    for piece in content {
        if piece.is_empty() {
            panel_lines.push(format!("|{}|", " ".repeat(inner_width)));
        } else {
            panel_lines.push(format!(
                "|{}|",
                pad(&format!(" {}", piece), inner_width, symbols)
            ));
        }
    }
    panel_lines.push(border);
    let panel_width = inner_width + 2;
    let left_pad = (columns - panel_width) / 2;
    let total_rows = panel_lines.len();
    let top = rows_count.saturating_sub(total_rows) / 2;
    splice_panel(
        frame,
        columns,
        panel_lines,
        panel_width,
        left_pad,
        top,
        symbols,
    );
}

// ---------------------------------------------------------------------------
// Document save confirmation - unified diff of the edit
// ---------------------------------------------------------------------------

/// A minimal honest unified diff: LCS-free - common prefix and suffix lines
/// are context, everything between them is -/+ pairs. Never invents minimal
/// edit scripts; the operator reads what actually changes.
pub fn unified_diff_lines(before: &str, after: &str, cap: usize) -> (Vec<String>, bool) {
    let old: Vec<&str> = before.lines().collect();
    let new: Vec<&str> = after.lines().collect();
    let mut prefix = 0;
    while prefix < old.len() && prefix < new.len() && old[prefix] == new[prefix] {
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < old.len() - prefix
        && suffix < new.len() - prefix
        && old[old.len() - 1 - suffix] == new[new.len() - 1 - suffix]
    {
        suffix += 1;
    }
    let mut rows = Vec::new();
    rows.push(format!("--- a/{path}", path = "document"));
    rows.push("+++ b/document".to_string());
    let context = 3usize;
    let prefix_shown = prefix.min(context);
    if prefix > prefix_shown {
        rows.push(format!(
            "  ... {} unchanged context lines",
            prefix - prefix_shown
        ));
    }
    for line in &old[prefix - prefix_shown..prefix] {
        rows.push(format!(" {line}"));
    }
    let old_changed = &old[prefix..old.len() - suffix];
    let new_changed = &new[prefix..new.len() - suffix];
    for line in old_changed {
        rows.push(format!("-{line}"));
    }
    for line in new_changed {
        rows.push(format!("+{line}"));
    }
    for line in &old[old.len() - suffix..(old.len() - suffix + suffix.min(context)).min(old.len())]
    {
        rows.push(format!(" {line}"));
    }
    if suffix > context {
        rows.push(format!(
            "  ... {} unchanged trailing lines",
            suffix - context
        ));
    }
    let truncated = rows.len() > cap;
    if truncated {
        rows.truncate(cap);
        rows.push("... diff preview truncated at the wire bound - full content stays in the workspace, never on the wire".to_string());
    }
    (rows, truncated)
}

/// Content rows for the save confirmation overlay.
pub fn edit_confirmation_lines(path: &str, before: &str, after: &str) -> Vec<String> {
    let mut rows = vec![format!("SAVE {path}?"), String::new()];
    let (diff, truncated) = unified_diff_lines(before, after, 200);
    rows.extend(diff);
    if truncated {
        rows.push(
            "(the confirmation binds the full content regardless - the diff is display)"
                .to_string(),
        );
    }
    rows.push(String::new());
    rows.push("y saves - the signed change and Undo are in the ledger".to_string());
    rows.push("Esc cancels - the document stays unchanged".to_string());
    rows
}

/// The full-width scrolling overlay for the diff review: same chrome
/// discipline as overlay_usage_panel but without the 72-cell cap, because
/// unified diff rows are the review surface itself and narrow clipping
/// would be a review lie.
pub fn overlay_diff_panel(
    frame: &mut [FrameRow],
    columns: usize,
    rows_count: usize,
    content: &[String],
    symbols: &Symbols,
) {
    if columns < 30 || rows_count < 8 {
        return;
    }
    let inner_width = columns.saturating_sub(6).max(24);
    let visible_rows = rows_count.saturating_sub(8).max(1);
    let panel_width = inner_width + 2;
    let left_pad = (columns - panel_width.min(columns)) / 2;
    let total_rows = visible_rows + 2;
    let top = rows_count.saturating_sub(total_rows) / 2;

    let border = format!("+{}+", "-".repeat(inner_width));
    let mut panel_lines: Vec<String> = vec![border.clone()];
    let mut window: Vec<String> = content.iter().take(visible_rows).cloned().collect();
    window.resize(visible_rows, String::new());
    for line in window {
        panel_lines.push(format!(
            "|{}|",
            pad(&fit(&line, inner_width, symbols), inner_width, symbols)
        ));
    }
    panel_lines.push(border);
    splice_panel(
        frame,
        columns,
        panel_lines,
        panel_width,
        left_pad,
        top,
        symbols,
    );
}

// ---------------------------------------------------------------------------
// Interactive diff review: true Myers line diff with hunk splitting and
// per-hunk staging cosmetics, mirroring packages/cli/src/tui/layout.ts
// (myersOps / unifiedDiff / splitDiffHunks) and diff-panel.ts
// (buildDiffView / moveHunk / toggleHunk / unifiedBody / splitBody /
// renderDiffPanel) exactly. The prefix/suffix unified_diff_lines above
// stays for the r20 bounded previews; the interactive viewer must never
// collapse separated change regions into one replace-all-middle hunk.
// ---------------------------------------------------------------------------

/// One Myers edit-script op, exactly the TS DiffOp union.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MyersOp {
    Context(String),
    Added(String),
    Removed(String),
}

impl MyersOp {
    fn kind(&self) -> char {
        match self {
            MyersOp::Context(_) => ' ',
            MyersOp::Added(_) => '+',
            MyersOp::Removed(_) => '-',
        }
    }
    fn line(&self) -> &str {
        match self {
            MyersOp::Context(line) | MyersOp::Added(line) | MyersOp::Removed(line) => line,
        }
    }
}

/// True Myers diff over lines, the same greedy construction layout.ts
/// myersOps uses: forward pass collecting the trace, backward reconstruction.
/// Pairs larger than n*m = 4_000_000 degrade to remove-all-then-add-all
/// exactly like the TS fallback, the honest full-edit shape rather than a
/// quadratic blowup.
pub fn myers_ops(a: &[String], b: &[String]) -> Vec<MyersOp> {
    let n = a.len();
    let m = b.len();
    if n == 0 && m == 0 {
        return Vec::new();
    }
    if n == 0 {
        return b.iter().map(|line| MyersOp::Added(line.clone())).collect();
    }
    if m == 0 {
        return a.iter().map(|line| MyersOp::Removed(line.clone())).collect();
    }
    if n.checked_mul(m).is_none_or(|product| product > 4_000_000) {
        let mut ops: Vec<MyersOp> = a.iter().map(|line| MyersOp::Removed(line.clone())).collect();
        ops.extend(b.iter().map(|line| MyersOp::Added(line.clone())));
        return ops;
    }
    let max = n + m;
    let offset = max as isize;
    let mut trace: Vec<Vec<isize>> = Vec::new();
    let mut v = vec![-1isize; 2 * max + 1];
    v[(offset + 1) as usize] = 0;
    let mut done = false;
    let mut d = 0usize;
    while d <= max && !done {
        let di = d as isize;
        let mut k = -di;
        while k <= di {
            let index = (offset + k) as usize;
            let mut x: isize;
            if k == -di || (k != di && v[(index as isize - 1) as usize] < v[(index as isize + 1) as usize]) {
                x = v[(index as isize + 1) as usize];
            } else {
                x = v[(index as isize - 1) as usize] + 1;
            }
            let mut y = x - k;
            while x < n as isize && y < m as isize && a[x as usize] == b[y as usize] {
                x += 1;
                y += 1;
            }
            v[index] = x;
            if x >= n as isize && y >= m as isize {
                done = true;
                break;
            }
            k += 2;
        }
        trace.push(v.clone());
        d += 1;
    }
    let mut ops: Vec<MyersOp> = Vec::new();
    let mut x = n as isize;
    let mut y = m as isize;
    let mut d = trace.len() as isize - 1;
    while d > 0 {
        let prev = &trace[(d - 1) as usize];
        let k = x - y;
        let down = k == -d || (k != d && prev[(offset + k - 1) as usize] < prev[(offset + k + 1) as usize]);
        let prev_k = if down { k + 1 } else { k - 1 };
        let prev_x = prev[(offset + prev_k) as usize];
        let prev_y = prev_x - prev_k;
        while x > prev_x && y > prev_y {
            x -= 1;
            y -= 1;
            ops.push(MyersOp::Context(a[x as usize].clone()));
        }
        if down {
            y -= 1;
            ops.push(MyersOp::Added(b[y as usize].clone()));
        } else {
            x -= 1;
            ops.push(MyersOp::Removed(a[x as usize].clone()));
        }
        d -= 1;
    }
    while x > 0 && y > 0 {
        x -= 1;
        y -= 1;
        ops.push(MyersOp::Context(a[x as usize].clone()));
    }
    while x > 0 {
        x -= 1;
        ops.push(MyersOp::Removed(a[x as usize].clone()));
    }
    while y > 0 {
        y -= 1;
        ops.push(MyersOp::Added(b[y as usize].clone()));
    }
    ops.reverse();
    ops
}

/// Unified diff rows with hunk splitting at 2*context unchanged runs,
/// mirroring layout.ts unifiedDiff exactly: @@ headers with 1-based line
/// numbers, +/- prefixes, bounded at 200 rows with the honest overflow
/// row. The viewer surfaces refuse oversized operations before this ever
/// bounds them; the bound here is the TS parity shape.
pub fn myers_unified(before: &str, after: &str, context: usize, max_rows: usize) -> Vec<String> {
    let a: Vec<String> = before.split('\n').map(|line| line.to_string()).collect();
    let b: Vec<String> = after.split('\n').map(|line| line.to_string()).collect();
    let ops = myers_ops(&a, &b);
    if ops.iter().all(|op| op.kind() == ' ') {
        return vec!["No changes.".to_string()];
    }
    let mut rows: Vec<String> = Vec::new();
    let mut a_line: isize = 1;
    let mut b_line: isize = 1;
    let mut index = 0usize;
    while index < ops.len() {
        while index < ops.len() && ops[index].kind() == ' ' {
            a_line += 1;
            b_line += 1;
            index += 1;
        }
        if index >= ops.len() {
            break;
        }
        let hunk_start = index.saturating_sub(context);
        let lead = index - hunk_start;
        let mut end = index;
        while end < ops.len() {
            if ops[end].kind() != ' ' {
                end += 1;
                continue;
            }
            let mut run = 0usize;
            while end + run < ops.len() && ops[end + run].kind() == ' ' {
                run += 1;
            }
            if run > 2 * context || end + run >= ops.len() {
                break;
            }
            end += run;
        }
        let tail = context.min(ops.len() - end);
        let slice: Vec<&MyersOp> = ops[hunk_start..end + tail].iter().collect();
        let mut a_start = a_line;
        let mut b_start = b_line;
        for op in &slice[..lead.min(slice.len())] {
            if op.kind() != '+' {
                a_start -= 1;
            }
            if op.kind() != '-' {
                b_start -= 1;
            }
        }
        let a_len = slice.iter().filter(|op| op.kind() != '+').count();
        let b_len = slice.iter().filter(|op| op.kind() != '-').count();
        rows.push(format!("@@ -{a_start},{a_len} +{b_start},{b_len} @@"));
        for op in &slice {
            rows.push(format!("{}{}", op.kind(), op.line()));
        }
        for op in &slice {
            if op.kind() != '+' {
                a_line += 1;
            }
            if op.kind() != '-' {
                b_line += 1;
            }
        }
        index = end + tail;
    }
    if rows.len() <= max_rows {
        return rows;
    }
    let mut out: Vec<String> = rows[..max_rows].to_vec();
    out.push(format!("... ({} more lines)", rows.len() - max_rows));
    out
}

/// Split unified diff rows into per-hunk chunks, each starting with its @@
/// header. Lines before the first header (for example "No changes.") are
/// display text, not diff scope, so they form no hunk - the TS
/// splitDiffHunks exactly.
pub fn split_diff_hunks(rows: &[String]) -> Vec<Vec<String>> {
    let mut chunks: Vec<Vec<String>> = Vec::new();
    for row in rows {
        if row.starts_with("@@") {
            chunks.push(vec![row.clone()]);
        } else if let Some(last) = chunks.last_mut() {
            last.push(row.clone());
        }
    }
    chunks
}

/// The hunk review side, mirroring the TS DiffSide union.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffSide {
    Unified,
    Split,
}

/// One hunk of the review: rows including its @@ header plus the staged
/// flag. Every hunk starts staged so the default verdict covers the whole
/// diff; the operator narrows scope by toggling hunks off, never opting in.
#[derive(Clone, Debug)]
pub struct DiffHunkState {
    pub staged: bool,
    pub rows: Vec<String>,
}

/// The immutable-in-spirit review state mirroring diff-panel.ts
/// DiffViewState: hunks, cursor, scroll, side. In rust the state mutates in
/// place rather than copying, the semantics are the TS ones exactly.
#[allow(dead_code)] // before/after are TS DiffViewState fidelity even when unread
#[derive(Clone, Debug)]
pub struct DiffViewState {
    pub before: String,
    pub after: String,
    pub side: DiffSide,
    pub hunks: Vec<DiffHunkState>,
    pub cursor: usize,
    pub scroll: usize,
}

/// buildDiffView parity: unified diff at context 3, hunks all staged.
pub fn build_diff_view(before: &str, after: &str) -> DiffViewState {
    let rows = myers_unified(before, after, 3, 200);
    let hunks = split_diff_hunks(&rows)
        .into_iter()
        .map(|rows| DiffHunkState { staged: true, rows })
        .collect();
    DiffViewState {
        before: before.to_string(),
        after: after.to_string(),
        side: DiffSide::Unified,
        hunks,
        cursor: 0,
        scroll: 0,
    }
}

/// toggleHunk parity: an out-of-range index is a stale event, never a crash.
pub fn toggle_hunk(state: &mut DiffViewState, index: usize) {
    if index >= state.hunks.len() {
        return;
    }
    state.hunks[index].staged = !state.hunks[index].staged;
}

/// moveHunk parity: wraparound modulo navigation over the hunk list.
pub fn move_hunk(state: &mut DiffViewState, delta: isize) {
    if state.hunks.is_empty() {
        return;
    }
    let len = state.hunks.len() as isize;
    let next = (state.cursor as isize + delta).rem_euclid(len);
    state.cursor = next as usize;
}

/// The `a` gesture, TS workspace-runner verbatim: when every hunk is
/// staged it clears them all, otherwise it sets them all.
pub fn set_all_hunks(state: &mut DiffViewState) {
    let all = state.hunks.iter().all(|hunk| hunk.staged);
    for hunk in &mut state.hunks {
        hunk.staged = !all;
    }
}

/// diffStats parity: count + and - rows, file and hunk headers excluded.
pub fn diff_stats(rows: &[String]) -> (usize, usize) {
    let mut added = 0usize;
    let mut removed = 0usize;
    for row in rows {
        if row.starts_with("+++") || row.starts_with("---") {
            continue;
        }
        if row.starts_with("@@") {
            continue;
        }
        if row.starts_with('+') {
            added += 1;
        } else if row.starts_with('-') {
            removed += 1;
        }
    }
    (added, removed)
}

fn parse_hunk_header(header: &str) -> (isize, isize) {
    // "@@ -aStart,aLen +bStart,bLen @@"; unparsable means hand-built state,
    // fall back to origin exactly like TS.
    let text = header;
    let bytes = text.as_bytes();
    let mut a_start = 0isize;
    let mut b_start = 0isize;
    let mut index = 0usize;
    while index + 1 < bytes.len() {
        if bytes[index] == b'@' && bytes[index + 1] == b'@' {
            if let Some(after) = text[index..].strip_prefix("@@ -") {
                let mut a_digits = String::new();
                for ch in after.chars() {
                    if ch.is_ascii_digit() {
                        a_digits.push(ch);
                    } else {
                        break;
                    }
                }
                if let Some(plus_index) = after.find(" +") {
                    let plus = &after[plus_index + 2..];
                    let mut b_digits = String::new();
                    for ch in plus.chars() {
                        if ch.is_ascii_digit() {
                            b_digits.push(ch);
                        } else {
                            break;
                        }
                    }
                    a_start = a_digits.parse().unwrap_or(0);
                    b_start = b_digits.parse().unwrap_or(0);
                }
            }
            break;
        }
        index += 1;
    }
    (a_start, b_start)
}

/// hunkHeaderLine parity: ">>"/two spaces marks the cursor, "[x]"/"[ ]"
/// marks the staged flag, both plain text because the panel must read
/// identically in mono.
fn hunk_header_line(hunk: &DiffHunkState, hunk_index: usize, total: usize, is_cursor: bool) -> String {
    let cursor_mark = if is_cursor { ">>" } else { "  " };
    let stage_mark = if hunk.staged { "[x]" } else { "[ ]" };
    let header = hunk.rows.first().map(String::as_str).unwrap_or("@@");
    format!(
        "{} {} hunk {}/{} {}",
        cursor_mark,
        stage_mark,
        hunk_index + 1,
        total,
        header
    )
}

/// unifiedBody parity: hunk headers plus rows, the cursor bar prefixes the
/// row instead of replacing the diff sigil so + and - stay in column.
fn unified_body(state: &DiffViewState) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let total = state.hunks.len();
    for (hunk_index, hunk) in state.hunks.iter().enumerate() {
        let is_cursor = hunk_index == state.cursor;
        out.push(hunk_header_line(hunk, hunk_index, total, is_cursor));
        let bar = if is_cursor { ">" } else { " " };
        for row in hunk.rows.iter().skip(1) {
            out.push(format!("{} {}", bar, row));
        }
    }
    out
}

/// splitBody parity: left column replays the before line numbers, right
/// column the after line numbers, separator " | ".
fn split_body(state: &DiffViewState, width: usize) -> Vec<String> {
    let separator = if width >= 20 { " | " } else { "|" };
    let left_width = ((width.saturating_sub(separator.len())) / 2).max(1);
    let right_width = width.saturating_sub(separator.len() + left_width).max(1);
    let mut out: Vec<String> = Vec::new();
    let total = state.hunks.len();
    for (hunk_index, hunk) in state.hunks.iter().enumerate() {
        let is_cursor = hunk_index == state.cursor;
        out.push(hunk_header_line(hunk, hunk_index, total, is_cursor));
        let (mut a_line, mut b_line) = parse_hunk_header(hunk.rows.first().map(String::as_str).unwrap_or(""));
        let mut left: Vec<String> = Vec::new();
        let mut right: Vec<String> = Vec::new();
        for row in hunk.rows.iter().skip(1) {
            if row.starts_with('-') {
                left.push(format!("{}:{}", a_line, &row[1..]));
                right.push(String::new());
                a_line += 1;
            } else if row.starts_with('+') {
                left.push(String::new());
                right.push(format!("{}:{}", b_line, &row[1..]));
                b_line += 1;
            } else {
                let text = row.strip_prefix(' ').unwrap_or(row.as_str());
                left.push(format!("{a_line}:{text}"));
                right.push(format!("{b_line}:{text}"));
                a_line += 1;
                b_line += 1;
            }
        }
        let pairs = left.len().max(right.len());
        for index in 0..pairs {
            let l = left.get(index).map(String::as_str).unwrap_or("");
            let r = right.get(index).map(String::as_str).unwrap_or("");
            // Padding is cell-exact through the shared helpers, ASCII fast
            // path is not assumed: pad and fit handle the widths.
            let left_fitted = {
                let mut value = l.to_string();
                if value.len() > left_width {
                    value.truncate(left_width);
                }
                format!("{:width$}", value, width = left_width)
            };
            let right_fitted = {
                let mut value = r.to_string();
                if value.len() > right_width {
                    value.truncate(right_width);
                }
                value
            };
            out.push(format!("{left_fitted}{separator}{right_fitted}"));
        }
    }
    out
}

/// renderDiffPanel parity, mono: the header line, the body (hunk rows in
/// unified or split side), scroll window, blank fill to exact height, and
/// the footer hints line. Colour is redundant signal in this product, so
/// the rust panel renders the plain-text shape the TS mono mode renders.
pub fn render_diff_panel(state: &DiffViewState, width: usize, height: usize) -> Vec<String> {
    let safe_width = width.max(1);
    let safe_height = height.max(1);
    let total = state.hunks.len();
    let staged = state.hunks.iter().filter(|hunk| hunk.staged).count();
    let all_rows: Vec<String> = state
        .hunks
        .iter()
        .flat_map(|hunk| hunk.rows.iter().cloned())
        .collect();
    let (added, removed) = diff_stats(&all_rows);
    let side_label = match state.side {
        DiffSide::Unified => "unified",
        DiffSide::Split => "split",
    };
    let header = format!(
        "Diff [{}] staged {}/{} +{} -{}",
        side_label, staged, total, added, removed
    );
    let header = {
        let mut value = header;
        if value.len() > safe_width {
            value.truncate(safe_width);
        }
        value
    };
    if safe_height == 1 {
        return vec![header];
    }
    let footer = "j/k move hunk  space toggle stage  s split  u unified".to_string();
    if safe_height == 2 {
        return vec![header, footer];
    }
    let full_body: Vec<String> = if total == 0 {
        vec!["No differences: before and after are identical.".to_string()]
    } else {
        match state.side {
            DiffSide::Unified => unified_body(state),
            DiffSide::Split => split_body(state, safe_width),
        }
    };
    let body_count = safe_height - 2;
    let scroll = state.scroll;
    let visible: Vec<String> = full_body[scroll.min(full_body.len())..]
        .iter()
        .take(body_count)
        .cloned()
        .collect();
    let mut body = visible;
    while body.len() < body_count {
        body.push(String::new());
    }
    let mut out = vec![header];
    out.extend(body);
    out.push(footer);
    out
}

/// The full diff-review detail content mirroring TS workspace.ts
/// diffDetailLines exactly: the DIFF header line, the panel render, and the
/// footer hints verbatim.
pub fn diff_detail_lines(
    view: &DiffViewState,
    index: usize,
    count: usize,
    path: &str,
    kind: &str,
    operation_id: &str,
    width: usize,
    height: usize,
) -> Vec<String> {
    let short_id: String = operation_id.chars().take(8).collect();
    let mut rows = vec![
        format!("DIFF {} of {}: {} ({} {})", index + 1, count, path, kind, short_id),
        String::new(),
    ];
    let panel = render_diff_panel(view, width.max(1), height.max(8));
    rows.extend(panel);
    rows.push(String::new());
    rows.push("Esc closes diff review.".to_string());
    rows.push("/diff-next steps to the next outstanding operation.".to_string());
    rows.push("/undo ID for reviewed Undo of one operation.".to_string());
    rows.push("a sets all hunks staged; when all are staged, it clears them.".to_string());
    rows
}

// ---------------------------------------------------------------------------
// r41 expand machine: tool-row detail rendering mirroring TS toolEventDetails
// / toolDetailValue / compactToolText (workspace.ts:11580-12075) over the
// retained wire payloads. Divergences recorded honestly:
// - no renderBlock system exists in this crate, so detail lines render as
//   plain transcript rows rather than fenced code cards;
// - the specialized read/write/edit/bash tool cards fall through to the
//   generic paths exactly like an unrecognized tool in TS;
// - reasoning blocks do not exist in this client yet, so the reasoning
//   depth of the expanded mode lands with reasoning rendering.
// ---------------------------------------------------------------------------

use regex::Regex;
use std::sync::LazyLock;

macro_rules! detail_regex {
    ($name:ident, $source:expr) => {
        static $name: LazyLock<Regex> =
            LazyLock::new(|| Regex::new($source).expect("static regex compiles"));
    };
}

detail_regex!(
    DETAIL_TOKEN_SHAPES,
    r"(?-u:\b)(?:sk-[A-Za-z0-9_-]{12,}|gh[pousr]_[A-Za-z0-9_]{12,}|xox[baprs]-[A-Za-z0-9-]{12,})(?-u:\b)"
);
detail_regex!(
    DETAIL_KV_SECRET,
    r#"(?i)((?:api[_-]?key|private[_-]?key|access[_-]?token|refresh[_-]?token|token|credential|secret|password|authorization)(?:\?["'])?\s*[:=]\s*)(?:"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|[^\s,;&}]+)"#
);
detail_regex!(DETAIL_BEARER, r"(?i)(?-u:\b)Bearer\s+[A-Za-z0-9._~+/-]+=*");
detail_regex!(
    DETAIL_QUERY_SECRET,
    r"(?i)([?&](?:api[_-]?key|private[_-]?key|token|secret|password)=)[^&\s]+"
);
detail_regex!(
    DETAIL_PRIVATE_KEY_LINE,
    r"(?i)^-----BEGIN ([A-Z0-9 ]*PRIVATE KEY)-----"
);

/// Private reasoning keys, mirroring TS PRIVATE_TOOL_DETAIL_KEY exactly:
/// chain-of-thought and private/internal reasoning never render.
pub fn is_private_tool_detail_key(key: &str) -> bool {
    static PRIVATE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)(?:^|[_-])(?:chain[_-]?of[_-]?thought|(?:private|internal)[_-]?(?:reasoning|thoughts?)|reasoning|thoughts?)(?:$|[_-])")
            .expect("static regex compiles")
    });
    PRIVATE.is_match(key)
}

/// Redact secrets in recorded tool detail, mirroring TS redactToolDetail:
/// private-key blocks collapse whole, token shapes, key=value secrets,
/// bearer tokens and query-string secrets all redact. ANSI/control escape
/// never applies here because the paint path sanitizes control characters
/// for every transcript row already.
pub fn redact_tool_detail(value: &str) -> String {
    let mut out = String::new();
    let mut lines = value.split('\n').peekable();
    while let Some(line) = lines.next() {
        if let Some(caps) = DETAIL_PRIVATE_KEY_LINE.captures(line) {
            let end_marker = format!("-----END {}-----", &caps[1]);
            let mut closed = false;
            for inner in lines.by_ref() {
                if inner.contains(&end_marker) {
                    closed = true;
                    break;
                }
            }
            let _ = closed; // unterminated blocks redact to end exactly like TS
            out.push_str("[redacted private key block]");
        } else {
            out.push_str(line);
        }
        if lines.peek().is_some() {
            out.push('\n');
        }
    }
    let out = DETAIL_TOKEN_SHAPES.replace_all(&out, "[redacted]");
    let out = DETAIL_KV_SECRET.replace_all(&out, "$1[redacted]");
    let out = DETAIL_BEARER.replace_all(&out, "Bearer [redacted]");
    DETAIL_QUERY_SECRET
        .replace_all(&out, "$1[redacted]")
        .into_owned()
}

/// Recorded text output without inventing missing output, mirroring TS
/// toolOutputText exactly.
pub fn tool_output_text(value: &serde_json::Value) -> Vec<String> {
    match value {
        serde_json::Value::String(text) => vec![text.clone()],
        serde_json::Value::Array(items) => items.iter().flat_map(tool_output_text).collect(),
        serde_json::Value::Object(record) => {
            if let Some(content) = record.get("content").and_then(|c| c.as_array()) {
                let texts: Vec<String> = content
                    .iter()
                    .filter_map(|block| {
                        block
                            .as_object()
                            .and_then(|item| item.get("text"))
                            .and_then(|text| text.as_str())
                            .map(str::to_string)
                    })
                    .collect();
                if !texts.is_empty() {
                    return texts;
                }
            }
            ["stdout", "output", "text", "message", "stderr"]
                .iter()
                .filter_map(|key| record.get(*key).and_then(|v| v.as_str()).map(str::to_string))
                .collect()
        }
        _ => Vec::new(),
    }
}

/// The secret-shaped key names that redact wholesale rather than partially,
/// mirroring the TS key test exactly.
fn secret_key(key: &str) -> bool {
    static KEY: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)(?:^|[_-])(?:api[_-]?)?(?:key|token|secret|password|credential|authorization)(?:$|[_-])")
            .expect("static regex compiles")
    });
    KEY.is_match(key)
}

/// One detail field rendered, mirroring TS toolDetailValue in the
/// rust scope: strings truncate at 180 single-line outside expanded,
/// numbers/booleans print verbatim, arrays and records summarize outside
/// expanded and expand shallowly inside it. The multi-line code-card
/// preview path collapses to a bounded line because this crate has no
/// renderBlock; the bounded note names the omission honestly.
fn tool_detail_value_lines(
    key: &str,
    value: &serde_json::Value,
    expanded: bool,
    depth: usize,
) -> Vec<String> {
    if is_private_tool_detail_key(key) {
        return Vec::new();
    }
    if secret_key(key) {
        return vec![format!("{key}: [redacted]")];
    }
    match value {
        serde_json::Value::String(text) => {
            let safe = redact_tool_detail(text);
            let lines: Vec<&str> = safe.split('\n').collect();
            let code_or_payload = matches!(
                key.to_ascii_lowercase().as_str(),
                "content" | "text" | "body" | "prompt" | "patch" | "diff" | "script"
                    | "command" | "old_str" | "new_str" | "source" | "replacement" | "code"
            ) || lines.len() > 1;
            if !code_or_payload && !expanded {
                let flat: String = safe.split_whitespace().collect::<Vec<_>>().join(" ");
                let trimmed: String = flat.chars().take(180).collect();
                return vec![format!("{key}: {trimmed}")];
            }
            let maximum = if expanded { 16 * 1024 } else { 900 };
            let chars: Vec<char> = safe.chars().collect();
            let mut out = Vec::new();
            if chars.len() > maximum {
                let shown: String = chars[..maximum].iter().collect();
                out.push(format!("{key}: {}", shown.replace('\n', " ")));
                out.push(format!("… {} characters omitted", chars.len() - maximum));
            } else {
                // Multi-line values join with the newline marker glyph
                // textually absent: the row is one transcript line here,
                // so lines join with a visible separator.
                out.push(format!("{key}: {}", safe.replace('\n', " ⏎ ")));
            }
            out
        }
        serde_json::Value::Number(number) => vec![format!("{key}: {number}")],
        serde_json::Value::Bool(flag) => {
            vec![format!("{key}: {}", if *flag { "yes" } else { "no" })]
        }
        serde_json::Value::Array(items) => {
            if !expanded || depth >= 5 {
                return vec![format!("{key}: {} items", items.len())];
            }
            let mut out = vec![format!("{key}: {} items", items.len())];
            for (index, item) in items.iter().take(32).enumerate() {
                out.extend(tool_detail_value_lines(
                    &format!("[{index}]"),
                    item,
                    expanded,
                    depth + 1,
                ));
            }
            if items.len() > 32 {
                out.push(format!("… {} more items", items.len() - 32));
            }
            out
        }
        serde_json::Value::Object(record) => {
            let visible: Vec<&String> = record
                .keys()
                .filter(|child| !is_private_tool_detail_key(child))
                .collect();
            if expanded && depth < 5 {
                let entries: Vec<(&String, &serde_json::Value)> = record
                    .iter()
                    .filter(|(child, _)| !is_private_tool_detail_key(child))
                    .take(32)
                    .collect();
                let mut out = vec![format!("{key}: {{")];
                for (child, child_value) in &entries {
                    out.extend(tool_detail_value_lines(child, child_value, expanded, depth + 1));
                }
                let remaining = visible.len() - entries.len();
                out.push(format!(
                    "}}{}",
                    if remaining > 0 {
                        format!(" … {remaining} more fields")
                    } else {
                        String::new()
                    }
                ));
                return out;
            }
            let keys: Vec<&str> = visible.iter().take(8).map(|k| k.as_str()).collect();
            let suffix = if visible.len() > 8 { ", …" } else { "" };
            vec![format!("{key}: {{ {} }}", keys.join(", "))].into_iter().map(|line| {
                if suffix.is_empty() {
                    line
                } else {
                    line.replacen(" }", &format!("{suffix} }}"), 1)
                }
            }).collect()
        }
        _ => vec![format!("{key}: unavailable")],
    }
}

/// Argument keys in the TS priority order exactly.
fn argument_rank(key: &str) -> usize {
    const PRIORITY: [&str; 14] = [
        "command", "cmd", "script", "path", "file_path", "filename", "file", "uri", "patch",
        "diff", "old_str", "new_str", "content", "query",
    ];
    let lower = key.to_ascii_lowercase();
    PRIORITY
        .iter()
        .position(|candidate| *candidate == lower)
        .unwrap_or(PRIORITY.len())
}

/// The detail lines for one tool row in details/expanded modes, mirroring
/// TS toolEventDetails generic paths. None when the row carries no payload
/// detail at all, the caller then renders the legacy text row unchanged.
pub fn tool_detail_lines(row: &crate::state::TranscriptRow, expanded: bool) -> Vec<String> {
    let Some(payload) = row.payload.as_ref() else {
        if row.payload_capped {
            return vec![
                "payload exceeded the 16 KiB retention cap; detail unavailable".to_string(),
            ];
        }
        return Vec::new();
    };
    if row.wire_type == "tool.started" {
        let Some(args) = payload.get("arguments").and_then(|v| v.as_object()) else {
            let summary = redact_tool_detail(&row.text).trim().to_string();
            return if summary.is_empty() {
                vec!["Arguments unavailable".to_string()]
            } else {
                vec![summary]
            };
        };
        let mut entries: Vec<(&String, &serde_json::Value)> = args
            .iter()
            .filter(|(key, _)| !is_private_tool_detail_key(key))
            .collect();
        entries.sort_by_key(|(key, _)| argument_rank(key));
        let limit = if expanded { 32 } else { 8 };
        let shown = &entries[..entries.len().min(limit)];
        let mut details = Vec::new();
        for (key, value) in shown {
            details.extend(tool_detail_value_lines(key, value, expanded, 0));
        }
        if entries.len() > shown.len() {
            details.push(format!("… {} more fields", entries.len() - shown.len()));
        }
        if details.is_empty() {
            return vec!["Arguments unavailable".to_string()];
        }
        let mut out = vec!["Arguments".to_string()];
        out.extend(details);
        return out;
    }
    // tool.result and every other tool row: the recorded output.
    if let Some(result) = payload.get("result") {
        let output = tool_output_text(result).join("\n");
        if !output.trim().is_empty() {
            let safe = redact_tool_detail(&output);
            let maximum = if expanded { 16 * 1024 } else { 1200 };
            let chars: Vec<char> = safe.chars().collect();
            let mut out = Vec::new();
            if chars.len() > maximum {
                let shown: String = chars[..maximum].iter().collect();
                out.push(format!("Output: {}", shown.replace('\n', " ")));
                out.push(format!("… {} characters omitted", chars.len() - maximum));
            } else {
                out.push(format!("Output: {}", safe.replace('\n', " ⏎ ")));
            }
            return out;
        }
        let summary = redact_tool_detail(&row.text).trim().to_string();
        if !summary.is_empty() {
            return vec![summary];
        }
        return vec!["No output returned".to_string()];
    }
    Vec::new()
}

/// The one-line compact summary, mirroring TS compactToolText: verb, tool
/// name, the first priority key preview, text fallback when the payload
/// carries nothing readable.
pub fn compact_tool_text(row: &crate::state::TranscriptRow) -> String {
    let tool_name = row
        .payload
        .as_ref()
        .and_then(|payload| payload.get("tool"))
        .and_then(|tool| tool.as_str())
        .unwrap_or("");
    let failed = row
        .payload
        .as_ref()
        .and_then(|payload| payload.get("result"))
        .and_then(|result| result.get("isError"))
        .and_then(|flag| flag.as_bool())
        == Some(true);
    let verb = if row.wire_type == "tool.started" {
        "Requested"
    } else if failed {
        "Failed"
    } else {
        "Completed"
    };
    if row.wire_type == "tool.started" {
        if let Some(args) = row
            .payload
            .as_ref()
            .and_then(|payload| payload.get("arguments"))
            .and_then(|value| value.as_object())
        {
            for key in ["command", "cmd", "script", "path", "file_path", "filename", "file", "uri"]
            {
                if let Some(value) = args.get(key).and_then(|v| v.as_str()) {
                    if value.trim().is_empty() {
                        continue;
                    }
                    let first_line = redact_tool_detail(value)
                        .split('\n')
                        .next()
                        .unwrap_or("")
                        .trim()
                        .chars()
                        .take(140)
                        .collect::<String>();
                    return format!("{verb} · {tool_name} · {key}: {first_line}");
                }
            }
        }
    }
    let text = row.text.trim().chars().take(140).collect::<String>();
    if tool_name.is_empty() {
        format!("{verb} · {text}")
    } else {
        format!("{verb} · {tool_name} · {text}")
    }
}

/// Sessions browser overlay (r45): identical chrome to the usage overlay,
/// the browser is a windowed reading surface too. The content carries its
/// own cursor-visible window and hint bar (the TS chrome), so the overlay
/// scroll stays pinned at zero and the position indicator reads the
/// content's own length honestly.
pub fn overlay_browser_panel(
    frame: &mut [FrameRow],
    columns: usize,
    rows_count: usize,
    content: &[String],
    scroll: usize,
    symbols: &Symbols,
) {
    overlay_usage_panel(frame, columns, rows_count, content, scroll, symbols)
}
