//! Terminal rendering: exact-width frames, no background painting, symbol
//! presets, NO_COLOR degradation, scrollback viewport math and the composer.
//!
//! Honesty rules: every emitted row occupies exactly `columns` terminal
//! cells, control characters can never corrupt row geometry, and no SGR 48
//! background is ever painted. Role labels carry foreground color only when
//! color is enabled; otherwise they degrade to bold/dim modifiers.

use ratatui::{
    style::{Modifier, Style},
    text::{Line, Span, Text},
    widgets::Paragraph,
    Frame,
};
use unicode_width::UnicodeWidthStr;

mod studio;
use crate::state::ClientState;
use crate::theme::{Tone, UiTheme};
pub(crate) use studio::{light_edges, page};

// ---------------------------------------------------------------------------
// Symbols
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
pub struct Symbols {
    pub cursor: char,
    pub newline: char,
    pub search_hit: char,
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

/// Word-aware wrap: split on spaces, hard-split only tokens wider than the
/// row. Overlay prose (warnings, contracts) reads as words, never as
/// mid-token slices; geometry is still exact cells.
pub fn wrap_words(value: &str, width: usize, symbols: &Symbols) -> Vec<String> {
    let width = width.max(1);
    let mut rows: Vec<String> = Vec::new();
    let mut line = String::new();
    let mut used = 0usize;
    for word in value.split(' ') {
        if word.is_empty() {
            continue;
        }
        let word_width = visible_len(word);
        if word_width > width {
            if !line.is_empty() {
                rows.push(std::mem::take(&mut line));
                used = 0;
            }
            rows.extend(wrap_cells(word, width, symbols));
            continue;
        }
        let extra = if line.is_empty() {
            word_width
        } else {
            word_width + 1
        };
        if used + extra > width && !line.is_empty() {
            rows.push(std::mem::take(&mut line));
            used = 0;
        }
        if !line.is_empty() {
            line.push(' ');
            used += 1;
        }
        line.push_str(word);
        used += word_width;
    }
    if !line.is_empty() || rows.is_empty() {
        rows.push(line);
    }
    rows
}

// ---------------------------------------------------------------------------
// Composer
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct ComposerSnapshot {
    text: String,
    cursor: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum KillDirection {
    Backward,
    Forward,
}

#[derive(Clone, Copy)]
struct LastYank {
    start: usize,
    length: usize,
    ring_index: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CharacterJumpDirection {
    Forward,
    Backward,
}

pub struct Composer {
    pub text: String,
    /// Byte index into `text`, always on a UTF-8 character boundary.
    pub cursor: usize,
    /// Some(index) while the buffer holds an unedited prompt-history entry.
    /// Editing keys do not reset it; navigation validity is re-derived from
    /// the buffer contents on every keypress (see the event loop).
    pub history_index: Option<usize>,
    kill_ring: Vec<String>,
    last_kill_kind: Option<KillDirection>,
    last_yank: Option<LastYank>,
    undo_state: Option<ComposerSnapshot>,
    redo_state: Option<ComposerSnapshot>,
    pending_character_jump: Option<CharacterJumpDirection>,
}

// The wire validates prompts in UTF-16 units (JavaScript string length
// server-side), so the composer budget counts the same unit: a byte cap
// would strangle multibyte input to a third of the wire allowance, and a
// codepoint cap would let astral characters (two UTF-16 units each) slip a
// buffer the server then refuses.
const COMPOSER_MAX_UNITS: usize = 32000;
const KILL_RING_CAP: usize = 16;

fn composer_word_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric()
}

fn composer_punctuation_char(ch: char) -> bool {
    ch.is_ascii_punctuation()
}

fn composer_whitespace_char(ch: char) -> bool {
    // JavaScript's `\s`/`trim` set exactly: Unicode White_Space plus FEFF,
    // but not NEL (U+0085), which Rust's char::is_whitespace would include.
    matches!(
        ch,
        '\t' | '\n' | '\u{b}' | '\u{c}' | '\r' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200a}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202f}'
                | '\u{205f}'
                | '\u{3000}'
                | '\u{feff}'
    )
}

fn composer_normalize_input(value: &str) -> String {
    // WorkspaceInput normalizes at the same boundary for paste, insertion
    // and programmatic drafts: terminal escape sequences vanish, carriage
    // returns become newlines, and every other C0/C1 control except LF is
    // removed. The passes are deliberately sequential, exactly like
    // normalizePastedPrompt: stripping an ESC sequence can expose a C1
    // sequence that a single combined scan would never re-examine.
    static ESCAPE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"\u{1b}(?:\[[0-?]*[ -/]*[@-~]|\][^\u{7}]*(?:\u{7}|\u{1b}\\)|[@-Z\\-_])")
            .expect("static ANSI regex")
    });
    static C1: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"\u{9b}[0-?]*[ -/]*[@-~]|\u{9d}[^\u{7}\u{9c}]*(?:\u{7}|\u{9c}|$)")
            .expect("static C1 regex")
    });
    let stripped = ESCAPE.replace_all(value, "");
    let stripped = C1.replace_all(&stripped, "");
    let lines = stripped.replace("\r\n", "\n").replace('\r', "\n");
    lines
        .chars()
        .filter(|ch| {
            !matches!(
                ch,
                '\u{0}'..='\u{8}' | '\u{b}'..='\u{1f}' | '\u{7f}'..='\u{9f}'
            )
        })
        .collect()
}

fn composer_char_index_at_byte(text: &str, byte: usize) -> usize {
    text[..byte].chars().count()
}

fn composer_byte_index_at_char(text: &str, char_index: usize) -> usize {
    text.char_indices()
        .nth(char_index)
        .map_or(text.len(), |(index, _)| index)
}

fn composer_byte_index_at_column(text: &str, line_start: usize, column: usize) -> usize {
    let line = &text[line_start..];
    line_start
        + line
            .char_indices()
            .nth(column)
            .map_or(line.len(), |(index, _)| index)
}

fn composer_line_spans(text: &str) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    let mut start = 0;
    for (newline, _) in text.match_indices('\n') {
        spans.push((start, newline));
        start = newline + 1;
    }
    spans.push((start, text.len()));
    spans
}

fn composer_blank_line(text: &str, span: (usize, usize)) -> bool {
    text[span.0..span.1].chars().all(composer_whitespace_char)
}

fn composer_utf16_boundary_at_units(text: &str, units: usize) -> usize {
    let mut used = 0usize;
    for (index, ch) in text.char_indices() {
        if used + ch.len_utf16() > units {
            return index;
        }
        used += ch.len_utf16();
    }
    text.len()
}

fn composer_paragraph_start(text: &str, spans: &[(usize, usize)], mut line: usize) -> usize {
    while line > 0 && composer_blank_line(text, spans[line - 1]) {
        line -= 1;
    }
    while line > 0 && !composer_blank_line(text, spans[line - 1]) {
        line -= 1;
    }
    line
}

fn composer_paragraph_end(text: &str, spans: &[(usize, usize)], mut line: usize) -> usize {
    while line + 1 < spans.len() && composer_blank_line(text, spans[line + 1]) {
        line += 1;
    }
    while line + 1 < spans.len() && !composer_blank_line(text, spans[line + 1]) {
        line += 1;
    }
    line
}

impl Composer {
    pub fn new() -> Self {
        Self {
            text: String::new(),
            cursor: 0,
            history_index: None,
            kill_ring: Vec::new(),
            last_kill_kind: None,
            last_yank: None,
            undo_state: None,
            redo_state: None,
            pending_character_jump: None,
        }
    }

    /// Replace the whole buffer programmatically. Like the TypeScript
    /// WorkspaceInput.set boundary, this preserves the kill ring but drops
    /// the transient yank range, kill direction, undo/redo snapshots and any
    /// pending character jump.
    pub fn set(&mut self, value: &str) {
        let normalized = composer_normalize_input(value);
        self.text.clear();
        self.text.push_str(&normalized);
        self.cursor = self.text.len();
        self.pending_character_jump = None;
        self.last_kill_kind = None;
        self.last_yank = None;
        self.undo_state = None;
        self.redo_state = None;
    }

    fn remember(&mut self) {
        self.undo_state = Some(ComposerSnapshot {
            text: self.text.clone(),
            cursor: self.cursor,
        });
        self.redo_state = None;
    }

    pub fn undo_edit(&mut self) -> bool {
        let Some(state) = self.undo_state.take() else {
            return false;
        };
        self.redo_state = Some(ComposerSnapshot {
            text: self.text.clone(),
            cursor: self.cursor,
        });
        self.text = state.text;
        self.cursor = state.cursor.min(self.text.len());
        self.last_kill_kind = None;
        self.last_yank = None;
        true
    }

    pub fn redo_edit(&mut self) -> bool {
        let Some(state) = self.redo_state.take() else {
            return false;
        };
        self.undo_state = Some(ComposerSnapshot {
            text: self.text.clone(),
            cursor: self.cursor,
        });
        self.text = state.text;
        self.cursor = state.cursor.min(self.text.len());
        self.last_kill_kind = None;
        self.last_yank = None;
        true
    }

    fn note_inserted_or_removed(&mut self) {
        self.last_yank = None;
        self.last_kill_kind = None;
    }

    fn note_motion(&mut self) {
        self.last_yank = None;
        self.last_kill_kind = None;
    }

    pub(crate) fn break_kill_chain(&mut self) {
        self.last_kill_kind = None;
    }

    pub(crate) fn invalidate_yank(&mut self) {
        self.last_yank = None;
    }

    pub fn insert_char(&mut self, ch: char) {
        let mut encoded = [0; 4];
        self.insert_str(ch.encode_utf8(&mut encoded));
    }

    pub fn insert_str(&mut self, value: &str) {
        // One undo snapshot per insertion call, exactly the TypeScript
        // replaceRange boundary. The inserted text displaces the tail when a
        // mid-buffer insertion crosses the wire budget: TypeScript splices
        // first and only then truncates the buffer, so preserving the tail by
        // shortening the insertion would be a different editor semantics.
        self.remember();
        let start = self.cursor;
        let normalized = composer_normalize_input(value);
        self.text.insert_str(start, &normalized);
        let cutoff = composer_utf16_boundary_at_units(&self.text, COMPOSER_MAX_UNITS);
        self.text.truncate(cutoff);
        self.cursor = (start + normalized.len()).min(self.text.len());
        self.note_inserted_or_removed();
    }

    pub fn backspace(&mut self) {
        if self.cursor == 0 {
            return;
        }
        self.remember();
        let previous = self.text[..self.cursor]
            .char_indices()
            .next_back()
            .map_or(0, |(index, _)| index);
        self.text.replace_range(previous..self.cursor, "");
        self.cursor = previous;
        self.note_inserted_or_removed();
    }

    pub fn delete(&mut self) {
        if self.cursor >= self.text.len() {
            return;
        }
        self.remember();
        if let Some(ch) = self.text[self.cursor..].chars().next() {
            self.text
                .replace_range(self.cursor..self.cursor + ch.len_utf8(), "");
        }
        self.note_inserted_or_removed();
    }

    pub fn left(&mut self) {
        self.note_motion();
        if self.cursor == 0 {
            return;
        }
        self.cursor = self.text[..self.cursor]
            .char_indices()
            .next_back()
            .map_or(0, |(index, _)| index);
    }

    pub fn right(&mut self) {
        self.note_motion();
        if let Some(ch) = self.text[self.cursor..].chars().next() {
            self.cursor += ch.len_utf8();
        }
    }

    pub fn home(&mut self) {
        self.note_motion();
        self.cursor = 0;
    }

    pub fn end(&mut self) {
        self.note_motion();
        self.cursor = self.text.len();
    }

    pub fn clear(&mut self) {
        if self.text.is_empty() && self.cursor == 0 {
            return;
        }
        self.remember();
        self.text.clear();
        self.cursor = 0;
        self.note_inserted_or_removed();
    }

    fn kill_text(&mut self, text: &str, direction: KillDirection) {
        if text.is_empty() {
            return;
        }
        let concatenate = self.last_kill_kind == Some(direction) && self.kill_ring.last().is_some();
        if concatenate {
            let previous = self.kill_ring.last_mut().expect("checked");
            if direction == KillDirection::Backward {
                previous.insert_str(0, text);
            } else {
                previous.push_str(text);
            }
        } else {
            self.kill_ring.push(text.to_string());
            let overflow = self.kill_ring.len().saturating_sub(KILL_RING_CAP);
            if overflow > 0 {
                self.kill_ring.drain(..overflow);
            }
        }
        self.last_kill_kind = Some(direction);
        self.last_yank = None;
    }

    /// Kill from the cursor to the end of the current line. At line end only
    /// the newline itself is killed, so the next line joins; the first press
    /// never crosses past that break.
    pub fn kill_to_end(&mut self) -> bool {
        let newline = self.text[self.cursor..]
            .find('\n')
            .map(|offset| self.cursor + offset);
        let line_end = newline.unwrap_or(self.text.len());
        let mut end = line_end;
        if end == self.cursor && newline.is_some() {
            end += 1;
        }
        if end == self.cursor {
            return false;
        }
        self.remember();
        let killed = self.text[self.cursor..end].to_string();
        self.kill_text(&killed, KillDirection::Forward);
        self.text.replace_range(self.cursor..end, "");
        true
    }

    /// Kill backward to the start of the prompt. This is the verified
    /// TypeScript WorkspaceInput Ctrl+U behavior: across a multiline buffer it
    /// is prompt-start, not merely line-start.
    pub fn kill_to_start(&mut self) -> bool {
        // Unlike the other kills, TypeScript Ctrl+U snapshots even at prompt
        // start: the no-op still invalidates a pending redo slot.
        self.remember();
        if self.cursor == 0 {
            return false;
        }
        let killed = self.text[..self.cursor].to_string();
        self.kill_text(&killed, KillDirection::Backward);
        self.text.replace_range(..self.cursor, "");
        self.cursor = 0;
        true
    }

    /// Ctrl+W readline rubout: skip whitespace backward, then delete the
    /// non-whitespace run. Unlike word motion, punctuation is ordinary text.
    pub fn kill_word_backward(&mut self) -> bool {
        let mut start = self.cursor;
        while start > 0 {
            let (index, ch) = self.text[..start]
                .char_indices()
                .next_back()
                .expect("nonempty prefix");
            if !composer_whitespace_char(ch) {
                break;
            }
            start = index;
        }
        while start > 0 {
            let (index, ch) = self.text[..start]
                .char_indices()
                .next_back()
                .expect("nonempty prefix");
            if composer_whitespace_char(ch) {
                break;
            }
            start = index;
        }
        if start == self.cursor {
            return false;
        }
        self.remember();
        let killed = self.text[start..self.cursor].to_string();
        self.kill_text(&killed, KillDirection::Backward);
        self.text.replace_range(start..self.cursor, "");
        self.cursor = start;
        true
    }

    /// Alt+D: skip every non-word byte-class forward, then kill the ASCII
    /// alphanumeric word run. The killed range starts at the original cursor,
    /// separators included.
    pub fn kill_word_forward(&mut self) -> bool {
        let mut end = self.cursor;
        while end < self.text.len() {
            let ch = self.text[end..].chars().next().expect("in bounds");
            if composer_word_char(ch) {
                break;
            }
            end += ch.len_utf8();
        }
        while end < self.text.len() {
            let ch = self.text[end..].chars().next().expect("in bounds");
            if !composer_word_char(ch) {
                break;
            }
            end += ch.len_utf8();
        }
        if end == self.cursor {
            return false;
        }
        self.remember();
        let killed = self.text[self.cursor..end].to_string();
        self.kill_text(&killed, KillDirection::Forward);
        self.text.replace_range(self.cursor..end, "");
        true
    }

    pub fn yank(&mut self) -> bool {
        let Some((ring_index, text)) = self
            .kill_ring
            .last()
            .map(|text| (self.kill_ring.len() - 1, text.clone()))
        else {
            return false;
        };
        let start = self.cursor;
        self.insert_str(&text);
        self.last_yank = Some(LastYank {
            start,
            length: self.cursor - start,
            ring_index,
        });
        true
    }

    pub fn yank_pop(&mut self) -> bool {
        let Some(yank) = self.last_yank else {
            return false;
        };
        if self.kill_ring.len() < 2 || self.cursor != yank.start + yank.length {
            return false;
        }
        self.last_kill_kind = None;
        self.remember();
        self.text
            .replace_range(yank.start..yank.start + yank.length, "");
        let ring_index = (yank.ring_index + self.kill_ring.len() - 1) % self.kill_ring.len();
        let replacement = self.kill_ring[ring_index].clone();
        let available = COMPOSER_MAX_UNITS.saturating_sub(self.text.encode_utf16().count());
        let mut inserted = String::new();
        let mut units = 0usize;
        for ch in replacement.chars() {
            if units + ch.len_utf16() > available {
                break;
            }
            units += ch.len_utf16();
            inserted.push(ch);
        }
        self.text.insert_str(yank.start, &inserted);
        self.cursor = yank.start + inserted.len();
        self.last_yank = Some(LastYank {
            start: yank.start,
            length: inserted.len(),
            ring_index,
        });
        true
    }

    /// Transpose the two characters around the cursor within the current
    /// line. At line start the first pair swaps; at line end the last pair.
    pub fn transpose(&mut self) -> bool {
        let line_start = self.text[..self.cursor]
            .rfind('\n')
            .map_or(0, |index| index + 1);
        let line_end = self.text[self.cursor..]
            .find('\n')
            .map_or(self.text.len(), |offset| self.cursor + offset);
        let start_units = composer_char_index_at_byte(&self.text, line_start);
        let end_units = composer_char_index_at_byte(&self.text, line_end);
        if end_units - start_units < 2 {
            return false;
        }
        let cursor_units = composer_char_index_at_byte(&self.text, self.cursor);
        let position = cursor_units
            .min(end_units.saturating_sub(1))
            .max(start_units + 1);
        let first_index = composer_byte_index_at_char(&self.text, position - 1);
        let second_index = composer_byte_index_at_char(&self.text, position);
        let first = self.text[first_index..].chars().next().expect("in bounds");
        let second = self.text[second_index..].chars().next().expect("in bounds");
        let second_end = second_index + second.len_utf8();
        self.remember();
        let mut pair = String::with_capacity(first.len_utf8() + second.len_utf8());
        pair.push(second);
        pair.push(first);
        self.text.replace_range(first_index..second_end, &pair);
        self.cursor = composer_byte_index_at_char(&self.text, position + 1);
        self.note_inserted_or_removed();
        true
    }

    /// TypeScript two-class word motion: skip whitespace, then consume either
    /// an ASCII punctuation run or an ASCII alphanumeric word run. A newline
    /// exactly beside the cursor is crossed one cell first.
    pub fn word_left(&mut self) {
        self.note_motion();
        let mut pos = self.cursor;
        if pos == 0 || self.text.as_bytes()[pos - 1] == b'\n' {
            self.cursor = pos.saturating_sub(1);
            return;
        }
        while pos > 0 {
            let (index, ch) = self.text[..pos]
                .char_indices()
                .next_back()
                .expect("nonempty prefix");
            if !composer_whitespace_char(ch) {
                break;
            }
            pos = index;
        }
        if pos == 0 {
            self.cursor = 0;
            return;
        }
        let (_, previous) = self.text[..pos]
            .char_indices()
            .next_back()
            .expect("nonempty prefix");
        if composer_punctuation_char(previous) {
            while pos > 0 {
                let (index, ch) = self.text[..pos]
                    .char_indices()
                    .next_back()
                    .expect("nonempty prefix");
                if !composer_punctuation_char(ch) {
                    break;
                }
                pos = index;
            }
        } else {
            while pos > 0 {
                let (index, ch) = self.text[..pos]
                    .char_indices()
                    .next_back()
                    .expect("nonempty prefix");
                if !composer_word_char(ch) {
                    break;
                }
                pos = index;
            }
        }
        self.cursor = pos;
    }

    /// Move one punctuation-aware word to the right, using the same ASCII
    /// word/punctuation classes as the TypeScript composer.
    pub fn word_right(&mut self) {
        self.note_motion();
        let mut pos = self.cursor;
        if pos >= self.text.len() || self.text.as_bytes()[pos] == b'\n' {
            self.cursor = (pos + 1).min(self.text.len());
            return;
        }
        while pos < self.text.len() {
            let ch = self.text[pos..].chars().next().expect("in bounds");
            if !composer_whitespace_char(ch) {
                break;
            }
            pos += ch.len_utf8();
        }
        if pos >= self.text.len() {
            self.cursor = pos;
            return;
        }
        let current = self.text[pos..].chars().next().expect("in bounds");
        if composer_punctuation_char(current) {
            while pos < self.text.len() {
                let ch = self.text[pos..].chars().next().expect("in bounds");
                if !composer_punctuation_char(ch) {
                    break;
                }
                pos += ch.len_utf8();
            }
        } else {
            while pos < self.text.len() {
                let ch = self.text[pos..].chars().next().expect("in bounds");
                if !composer_word_char(ch) {
                    break;
                }
                pos += ch.len_utf8();
            }
        }
        self.cursor = pos;
    }

    /// Line-aware Up movement, preserving the character column where the
    /// target line is long enough and clamping to its end otherwise.
    pub fn line_up(&mut self) {
        self.note_motion();
        let line_start = self.text[..self.cursor]
            .rfind('\n')
            .map_or(0, |index| index + 1);
        if line_start == 0 {
            return;
        }
        let column = composer_char_index_at_byte(&self.text, self.cursor)
            - composer_char_index_at_byte(&self.text, line_start);
        let previous_end = line_start - 1;
        let previous_start = self.text[..previous_end]
            .rfind('\n')
            .map_or(0, |index| index + 1);
        let previous_len = self.text[previous_start..previous_end].chars().count();
        self.cursor =
            composer_byte_index_at_column(&self.text, previous_start, column.min(previous_len));
    }

    /// Line-aware Down movement, preserving the character column where the
    /// target line is long enough and clamping to its end otherwise.
    pub fn line_down(&mut self) {
        self.note_motion();
        let line_start = self.text[..self.cursor]
            .rfind('\n')
            .map_or(0, |index| index + 1);
        let Some(line_end) = self.text[self.cursor..]
            .find('\n')
            .map(|offset| self.cursor + offset)
        else {
            return;
        };
        let column = composer_char_index_at_byte(&self.text, self.cursor)
            - composer_char_index_at_byte(&self.text, line_start);
        let next_start = line_end + 1;
        let next_end = self.text[next_start..]
            .find('\n')
            .map_or(self.text.len(), |offset| next_start + offset);
        let next_len = self.text[next_start..next_end].chars().count();
        self.cursor = composer_byte_index_at_column(&self.text, next_start, column.min(next_len));
    }

    pub fn paragraph_up(&mut self) {
        self.note_motion();
        let spans = composer_line_spans(&self.text);
        let mut line = spans
            .iter()
            .position(|(start, end)| self.cursor >= *start && self.cursor <= *end)
            .unwrap_or(0);
        let start = composer_paragraph_start(&self.text, &spans, line);
        line = if line == start && start > 0 {
            composer_paragraph_start(&self.text, &spans, start - 1)
        } else {
            start
        };
        self.cursor = spans[line].0;
    }

    pub fn paragraph_down(&mut self) {
        self.note_motion();
        let spans = composer_line_spans(&self.text);
        let mut line = spans
            .iter()
            .position(|(start, end)| self.cursor >= *start && self.cursor <= *end)
            .unwrap_or(0);
        let end = composer_paragraph_end(&self.text, &spans, line);
        line = if line == end && end + 1 < spans.len() {
            composer_paragraph_end(&self.text, &spans, end + 1)
        } else {
            end
        };
        self.cursor = spans[line].1;
    }

    pub fn begin_character_jump(&mut self, direction: CharacterJumpDirection) {
        self.pending_character_jump = Some(direction);
        self.note_motion();
    }

    pub fn pending_character_jump(&self) -> Option<CharacterJumpDirection> {
        self.pending_character_jump
    }

    pub fn cancel_character_jump(&mut self) {
        self.pending_character_jump = None;
    }

    /// Consume the pending jump with one printable character. The cursor
    /// lands on the character's next occurrence after the cursor (or previous
    /// occurrence before it); no match consumes the jump without motion.
    pub fn character_jump(&mut self, target: char) {
        let Some(direction) = self.pending_character_jump.take() else {
            return;
        };
        self.note_motion();
        let needle = target.to_string();
        let needle = needle.as_str();
        match direction {
            CharacterJumpDirection::Forward => {
                if self.cursor < self.text.len() {
                    let first = self.text[self.cursor..].chars().next().expect("in bounds");
                    let search_start = self.cursor + first.len_utf8();
                    if let Some(offset) = self.text[search_start..].find(needle) {
                        self.cursor = search_start + offset;
                    }
                }
            }
            CharacterJumpDirection::Backward => {
                if let Some(index) = self.text[..self.cursor].rfind(needle) {
                    self.cursor = index;
                }
            }
        }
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

    /// Keep the command-token display unchanged while completing its name.
    /// Only a caret in a non-empty argument needs the draft viewport.
    fn caret_in_slash_argument(&self) -> bool {
        let Some((command, rest)) = self.text.trim_start().split_once(char::is_whitespace) else {
            return false;
        };
        let argument = rest.trim_start();
        command.len() > 1 && !argument.is_empty() && self.cursor >= self.text.len() - argument.len()
    }

    /// Keep the insertion point visible in the single-row draft preview.
    /// display() emits one sanitized scalar per input scalar, with the
    /// marker at the logical cursor. Literal marker characters are input too.
    fn compact_view<'a>(&self, display: &'a str, width: usize, symbols: &Symbols) -> &'a str {
        let point = self.text[..self.cursor].chars().count();
        let Some((caret, marker)) = display.char_indices().nth(point) else {
            return display;
        };
        if marker != symbols.cursor {
            return display;
        }
        let mut room = width.saturating_sub(char_cells(marker));
        let mut start = caret;
        for (index, ch) in display[..caret].char_indices().rev() {
            let cells = char_cells(ch);
            if cells > room {
                return &display[start..];
            }
            room -= cells;
            // Keep combining marks only with a base that fits to their left.
            if cells > 0 {
                start = index;
            }
        }
        display
    }
}

// ---------------------------------------------------------------------------
// Prompt history navigation
// ---------------------------------------------------------------------------

/// True while the composer buffer still holds the exact recalled entry:
/// typing or horizontal cursor movement into an edited buffer ends history
/// navigation without any extra state to keep in sync.
pub fn history_active(buffer: &Composer, history: &[&str]) -> bool {
    buffer
        .history_index
        .and_then(|index| history.get(index))
        .is_some_and(|entry| *entry == buffer.text)
}

/// Recall the next older entry. Only valid when the buffer is empty or
/// history navigation is active; the caller decides eligibility.
pub fn history_up(buffer: &mut Composer, history: &[&str]) {
    if history.is_empty() {
        return;
    }
    let next = match buffer.history_index {
        Some(index) => index.saturating_sub(1),
        None => history.len() - 1,
    };
    buffer.set(history[next]);
    buffer.history_index = Some(next);
}

/// Recall the next newer entry; past the newest, the buffer empties and
/// navigation ends. No-op when navigation is not active.
pub fn history_down(buffer: &mut Composer, history: &[&str]) {
    let Some(index) = buffer.history_index else {
        return;
    };
    if index + 1 < history.len() {
        buffer.set(history[index + 1]);
        buffer.history_index = Some(index + 1);
    } else {
        buffer.set("");
        buffer.history_index = None;
    }
}

// ---------------------------------------------------------------------------
// Rich rows: text plus byte-range style spans. Styles travel with content
// through wrapping and frame assembly; markdown rendering depends on this.
// ---------------------------------------------------------------------------

use ratatui::style::Style as RatatuiStyle;

// A replacement row clears its old owner. Text (even an exact copy of
// a toast or slash suggestion) is never treated as an input target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OverlayRole {
    Plain,
    Body,
    Toast(usize),
    Launch(usize, usize, usize, usize),
    Session(usize, usize, usize),
    PanelEdge(usize, usize),
    Slash,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FrameRow {
    pub text: String,
    overlay_role: OverlayRole,
    /// (byte_start, byte_end, style), end-exclusive byte ranges into `text`.
    pub spans: Vec<(usize, usize, RatatuiStyle)>,
    /// Wire seq of the transcript event this row belongs to, when any.
    /// Search highlighting and scroll-to-match key off this; every
    /// transformation (fit/pad/prefix) preserves it verbatim.
    pub source: Option<u64>,
    /// Only the unfocused prompt's painted content is a focus target. Never
    /// derive this from text: transcript rows can contain the same words.
    pub prompt_target: bool,
}

impl FrameRow {
    pub fn plain(text: String) -> Self {
        Self {
            text,
            spans: Vec::new(),
            source: None,
            prompt_target: false,
            overlay_role: OverlayRole::Plain,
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
        prompt_target: false,
        overlay_role: OverlayRole::Plain,
    }
}

/// Pad a rich row with trailing unstyled spaces to exactly `width` cells.
/// Put the pet at the right edge of a header row exactly the TypeScript
/// attachPetRow: the row keeps its left edge and is padded to the remaining
/// columns, so the pet can never truncate the brand, the tab or the key
/// hints beside it. The pet glyphs carry the accent tone; the caption row
/// underneath stays muted, matching the TypeScript paint.
pub fn attach_pet_row(
    row: &mut FrameRow,
    pet: &str,
    columns: usize,
    symbols: &Symbols,
    accent: RatatuiStyle,
) {
    let pet_width = UnicodeWidthStr::width(pet);
    if pet_width == 0 || columns < pet_width + 2 {
        return;
    }
    let left_width = columns.saturating_sub(pet_width + 1);
    let current_width = UnicodeWidthStr::width(row.text.as_str());
    if current_width > left_width {
        let fitted = fit_rich(&row.text.clone(), &row.spans, left_width, symbols);
        row.text = fitted.text;
        row.spans = fitted.spans;
    }
    let padded_width = UnicodeWidthStr::width(row.text.as_str());
    if padded_width < left_width {
        row.text.push_str(&" ".repeat(left_width - padded_width));
    }
    let base = row.text.len();
    row.text.push(' ');
    row.text.push_str(pet);
    let glyph_start = base + 1;
    row.spans.push((glyph_start, row.text.len(), accent));
}

pub fn pad_rich(row: &FrameRow, width: usize, symbols: &Symbols) -> FrameRow {
    let fitted = fit_rich(&row.text, &row.spans, width, symbols);
    let missing = width.saturating_sub(visible_len(&fitted.text));
    let mut text = fitted.text;
    text.push_str(&" ".repeat(missing));
    FrameRow {
        text,
        spans: fitted.spans,
        overlay_role: row.overlay_role,
        source: row.source,
        prompt_target: row.prompt_target,
    }
}

/// Prepend a plain prefix, shifting every span by the prefix byte length.
pub fn prefix_rich(prefix: &str, row: FrameRow) -> FrameRow {
    let shift = prefix.len();
    FrameRow {
        text: format!("{prefix}{}", row.text),
        overlay_role: row.overlay_role,
        spans: row
            .spans
            .into_iter()
            .map(|(start, end, style)| (start + shift, end + shift, style))
            .collect(),
        source: row.source,
        prompt_target: row.prompt_target,
    }
}

// ---------------------------------------------------------------------------
// Chat activity strip (r41), mirroring TS activity.ts exactly except for
// motion: the rust client has no motion frame, so the empty-state breath
// dot, the pacing sparkline pulse and the gap sparkline row are absent.
// Static rendering only. The first-prompt guide borrows the same three
// rows as the mark strip, summary and legend, never transcript rows.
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
    let era = if year_adj >= 0 {
        year_adj
    } else {
        year_adj - 399
    } / 400;
    let yoe = year_adj - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    Some(
        days * 86_400_000
            + (hour * 60 + minute - offset_minutes) * 60_000
            + second * 1000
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
        // The marks row stays blank when there is nothing to mark: the
        // summary sentence underneath already names the empty state, and a
        // second `no activity yet` here read as a rendering bug, not copy.
        return pad(
            "",
            cells,
            &if ascii {
                ASCII_SYMBOLS
            } else {
                UNICODE_SYMBOLS
            },
        );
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
pub(crate) fn fit_cells(text: &str, cells: usize) -> String {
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

/// Keep the two-cell search gutter and matching right padding inside
/// the panel. Wrapping, paint and scroll math share this width, with no
/// breakpoint or reserved column for a vertical navigation control.
pub fn transcript_width(columns: usize) -> usize {
    columns
        .saturating_sub(2 * chat_panel_margin_x(columns))
        .saturating_sub(4)
        .max(1)
}

/// The tall brand tile grid rides the top of the frame exactly like the TS
/// `brandHeader`: six rows at terminals with room (height >= 22 and width
/// >= 64), nothing otherwise. The count is a pure function of the terminal
/// size, so paint, scroll math and hit-tests all read one geometry.
pub fn brand_extra_rows(columns: usize, rows: usize) -> usize {
    if columns >= 64 && rows >= 22 {
        6
    } else {
        0
    }
}

/// Horizontal inset of the chat panel, exactly the TypeScript workspace
/// tiers: 2 cells per side at width 56 and up, 1 cell at width 40 and up,
/// edge-to-edge below. Every geometry function reads the margin from the
/// terminal size itself, so paint, scroll math and hit-tests share one truth
/// no matter which dimensions the caller passes.
pub fn chat_panel_margin_x(columns: usize) -> usize {
    if columns >= 56 {
        2
    } else if columns >= 40 {
        1
    } else {
        0
    }
}

/// Top inset of the chat panel, exactly the TypeScript workspace tiers: 2
/// rows at height 24 and up, 1 row at height 16 and up, none below. The
/// margin is top-only: the content extends to the bottom edge.
pub fn chat_panel_margin_y(rows: usize) -> usize {
    if rows >= 24 {
        2
    } else if rows >= 16 {
        1
    } else {
        0
    }
}

fn draft_combining_mark(ch: char) -> bool {
    matches!(ch, '\u{0300}'..='\u{036f}') && char_cells(ch) == 0
}

fn draft_attachable_base(ch: char, cells: usize) -> bool {
    cells > 0 && !ch.is_whitespace() && !ch.is_control()
}

/// Project an interior byte cursor to the end of an attached diacritic run
/// for boxed painting only. Inserting a paint marker inside the run would
/// turn the marker into the base for the remaining marks.
fn boxed_draft_paint_cursor(text: &str, cursor: usize) -> usize {
    let mut remaining = text[cursor..].chars().peekable();
    if !remaining.peek().copied().is_some_and(draft_combining_mark) {
        return cursor;
    }
    let base = text[..cursor]
        .chars()
        .rev()
        .find(|&ch| !draft_combining_mark(ch));
    if !base.is_some_and(|ch| draft_attachable_base(ch, char_cells(ch))) {
        return cursor;
    }
    cursor
        + remaining
            .take_while(|&ch| draft_combining_mark(ch))
            .map(char::len_utf8)
            .sum::<usize>()
}

/// Shift one assembled row right by `margin` spaces and pad it back to full
/// terminal width. Space cells are one byte each, so span byte ranges move
/// exactly `margin` positions and the right fill is exactly `margin` spaces
/// by construction.
/// Word-preferred hard wrap of the draft text, a direct port of the
/// TypeScript `wrap` (workspace.ts:12445): rows break at the latest
/// contiguous whitespace run when one exists, hard-wrap at the cell width
/// otherwise, the dropped whitespace run never renders, and blank logical
/// lines stay blank. Non-whitespace characters keep their order.
fn wrap_draft_lines(text: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut out: Vec<String> = Vec::new();
    for line in text.split('\n') {
        let mut part = String::new();
        let mut part_width = 0usize;
        let mut space_start: Option<usize> = None;
        let mut space_end = 0usize;
        let mut attachable_base = false;
        for ch in line.chars() {
            let cells = char_cells(ch);
            let whitespace = ch == ' ' || ch == '\t';
            // Keep ordinary combining diacritics with their base, even at
            // the hard edge. Do not treat emoji joiners or variation
            // selectors as width-neutral: they can change the cluster width.
            if attachable_base && draft_combining_mark(ch) {
                part.push(ch);
                continue;
            }
            let ch_width = cells.max(1);
            if !part.is_empty() && part_width + ch_width > width {
                if let Some(ss) = space_start {
                    if ss > 0 {
                        let rest = part.split_off(space_end);
                        part.truncate(ss);
                        out.push(std::mem::replace(&mut part, rest));
                        part_width = visible_len(&part);
                        space_start = None;
                    }
                }
                if !part.is_empty() && part_width + ch_width > width {
                    out.push(std::mem::take(&mut part));
                    part_width = 0;
                    space_start = None;
                }
                if whitespace && part.is_empty() {
                    attachable_base = false;
                    continue;
                }
            }
            let point_start = part.len();
            part.push(ch);
            part_width += ch_width;
            attachable_base = draft_attachable_base(ch, cells);
            if whitespace {
                if space_end != point_start || space_start.is_none() {
                    space_start = Some(point_start);
                }
                space_end = part.len();
            }
        }
        out.push(part);
    }
    out
}

fn inset_row(row: &mut FrameRow, margin: usize) {
    if margin == 0 {
        return;
    }
    let fill = " ".repeat(margin);
    row.text = format!("{fill}{}{fill}", row.text);
    for span in row.spans.iter_mut() {
        span.0 += margin;
        span.1 += margin;
    }
}

/// Short frames must fit a message plus its trailing spacer, not just
/// the spacer. Keep the summary or first-prompt title at every height.
fn activity_rows(rows: usize) -> usize {
    rows.saturating_sub(7).clamp(1, 3)
}

/// First screen row of the transcript body: the top margin rows plus the
/// brand grid, two header rows and the activity rows.
pub fn body_top(columns: usize, rows: usize) -> usize {
    chat_panel_margin_y(rows) + brand_extra_rows(columns, rows) + 2 + activity_rows(rows)
}

/// The screen band the transcript body occupies. `rows` is the body budget
/// for this frame (notice-aware); zero means no body is rendered.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BodyBand {
    pub top: usize,
    pub rows: usize,
}

pub fn body_band(columns: usize, rows: usize, band_rows: usize, draft_rows: usize) -> BodyBand {
    BodyBand {
        top: body_top(columns, rows),
        rows: body_budget_with_bands_and_draft(columns, rows, band_rows, draft_rows),
    }
}

/// Input uses the last visible frame, not an estimate of which optional
/// bands survived or the next iteration's possibly reordered toast queue.
#[derive(Default)]
pub struct PaintedOverlays {
    pub slash_visible: bool,
    sessions: Vec<(usize, std::ops::Range<usize>, usize)>,
    shortcuts: Vec<(usize, std::ops::Range<usize>, char)>,
    toasts: Vec<(usize, std::ops::Range<usize>, String)>,
}

impl PaintedOverlays {
    pub fn from_frame(
        columns: usize,
        rows: &[FrameRow],
        toasts: &[crate::toast::ToastRow],
    ) -> Self {
        let mut result = Self::default();
        let margin = chat_panel_margin_x(columns);
        let right = columns.saturating_sub(margin);
        for (y, row) in rows.iter().enumerate() {
            match row.overlay_role {
                OverlayRole::Session(index, left, right) => {
                    result.sessions.push((y, left..right, index))
                }
                OverlayRole::Launch(r, count, slot, offset) => {
                    for i in 0..count {
                        let x = margin + 2 + offset + i * slot;
                        result
                            .shortcuts
                            .push((y, x..x + slot - 2, studio::link(r * count + i)));
                    }
                }
                OverlayRole::Slash => result.slash_visible = true,
                OverlayRole::Toast(index) => {
                    if let Some(toast) = toasts.get(index) {
                        let left = right.saturating_sub(visible_len(&toast.text)).max(margin);
                        result.toasts.push((y, left..right, toast.id.clone()));
                    }
                }
                _ => {}
            }
        }
        result
    }

    pub fn session_at(&self, y: usize, x: usize) -> Option<usize> {
        self.sessions
            .iter()
            .find_map(|(row, range, index)| (*row == y && range.contains(&x)).then_some(*index))
    }

    pub fn shortcut(&self, y: usize, x: usize) -> Option<char> {
        self.shortcuts
            .iter()
            .find_map(|(row, range, key)| (*row == y && range.contains(&x)).then_some(*key))
    }

    pub fn toast_hit(&self, row: usize, column: usize) -> Option<&str> {
        self.toasts.iter().find_map(|(y, cells, id)| {
            (*y == row && cells.contains(&column)).then_some(id.as_str())
        })
    }
}

/// Height tier of the composer chrome: at sixteen rows and up the draft
/// rides the three-row rounded box (top rail, content, bottom rail) exactly
/// like the TS draft frame; below that the box would cost the transcript its
/// last rows, so the composer collapses to its single content line. Small
/// terminals keep an honest transcript first, exactly the TS tiering spirit.
/// Number of content rows the composer draft honestly needs at this
/// terminal size, capped so the transcript keeps at least one body row.
/// The single-line fallback tier never grows. Mirrors the TypeScript
/// `targetChatComposerRows` clamp.
/// The composer pixel height contract, ported 1:1 from the TypeScript
/// `NOMO_TUI_CHAT_COMPOSER_HEIGHT_PX` handling: the override must parse as a
/// safe integer inside [72, 320], anything else falls back to the default.
/// The default is the issue-145 target of 184.5px (the previous 123px
/// default raised by the requested 50%); it is a maximum the composer grows
/// into with long drafts, never a resting height.
pub fn composer_height_px_from(raw: Option<&str>) -> f64 {
    const DEFAULT: f64 = 184.5;
    // The TypeScript validation is `Number(raw)` followed by
    // `Number.isSafeInteger`: surrounding whitespace is ignored and an
    // integer-valued decimal like "200.0" is accepted, while anything
    // fractional-valued falls back. Hex and other exotic JS number syntaxes
    // intentionally do not port; nobody configures pixel heights in hex and
    // pretending the parse is exact would be the lie this crate bans.
    let parsed = raw.and_then(|value| value.trim().parse::<f64>().ok());
    match parsed {
        Some(px) if px.is_finite() && px.fract() == 0.0 && (72.0..=320.0).contains(&px) => px,
        _ => DEFAULT,
    }
}

/// Pixel height converted to content rows exactly like the TypeScript
/// `draftHeightLimit`: `Math.round(px / cellHeight)` with at least one row.
/// The cell height is the 24px fallback because the Rust client does not
/// probe terminal cell geometry yet; at that cell the 184.5px default
/// rounds to 8 rows and the odd-row correction in `composer_draft_rows`
/// then yields the seven-row composer, which is the documented cell
/// quantization of the requested target.
pub fn composer_pixel_limit_rows() -> usize {
    let px = composer_height_px_from(
        std::env::var("NOMO_TUI_CHAT_COMPOSER_HEIGHT_PX")
            .ok()
            .as_deref(),
    );
    ((px / 24.0).round() as usize).max(1)
}

pub fn composer_draft_rows(draft: &str, terminal_columns: usize, rows: usize) -> usize {
    if composer_chrome_rows(rows) != 3 {
        return 1;
    }
    let inner = terminal_columns.saturating_sub(2 * chat_panel_margin_x(terminal_columns));
    let text_width = inner.saturating_sub(4).max(1);
    let n = wrap_draft_lines(draft, text_width).len().max(1);
    // Exactly the TypeScript targetChatComposerRows: at least three rows,
    // odd counts only, capped by the configured pixel height (the 184.5px
    // default over a 24px cell rounds to an eight-row limit) and by what
    // the frame can spare while one transcript row survives.
    let needed = (n + usize::from(n % 2 == 0)).max(3);
    let pixel_limit = composer_pixel_limit_rows();
    let margin_y = chat_panel_margin_y(rows);
    let brand = brand_extra_rows(terminal_columns, rows);
    // header 2 + strip 3 + separator 1 + box rails 2 + status 1 + min body 1
    let fixed = margin_y + brand + 10;
    let available = rows.saturating_sub(fixed).max(1);
    let target = needed.min(pixel_limit).min(available);
    (target - usize::from(target % 2 == 0)).max(1)
}

/// The band-count form: every overlay-band row (the notice band plus each
/// visible toast row) costs exactly one transcript row, exactly the
/// TypeScript chatOverlays accounting where `shownToastRows` and the notice
/// band both come out of `availableBodyRows`.
pub fn body_budget_with_bands_and_draft(
    columns: usize,
    rows: usize,
    band_rows: usize,
    draft_rows: usize,
) -> usize {
    body_budget_with_bands(columns, rows, band_rows).saturating_sub(draft_rows.saturating_sub(1))
}

/// At eight to ten rows a notice replaces the decorative separator,
/// not the last message or an action in the footer.
fn band_replaces_separator(rows: usize, band_rows: usize) -> bool {
    rows <= 10 && band_rows > 0
}

pub fn body_budget_with_bands(columns: usize, rows: usize, band_rows: usize) -> usize {
    let extra = band_rows - usize::from(band_replaces_separator(rows, band_rows));
    body_budget(columns, rows).saturating_sub(extra)
}

pub fn composer_chrome_rows(rows: usize) -> usize {
    // Sixteen rows is the smallest height where the box leaves a monotone
    // body budget: below it the single line keeps one more transcript row
    // than the box would, so resizing never shrinks the body by growing.
    if rows >= 16 {
        3
    } else {
        1
    }
}

pub fn body_budget(columns: usize, rows: usize) -> usize {
    // Header and activity, separator, prompt, status.
    rows.saturating_sub(body_top(columns, rows) + 2 + composer_chrome_rows(rows))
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

/// Trailing motion dots: one to three, advancing every three frames,
/// exactly the TypeScript `1 + floor(frame/3) % 3` cadence.
pub fn motion_dots(frame: u64) -> &'static str {
    match (frame / 3) % 3 {
        0 => ".",
        1 => "..",
        _ => "...",
    }
}

/// True while the session reports an active run.
pub fn run_active(state: &ClientState) -> bool {
    matches!(
        state.status.as_str(),
        "running" | "queued" | "awaiting-approval"
    )
}

/// A run waiting on a human decision, exactly the TypeScript derivation:
/// the wire reports pending holds for the session, so the marker can say
/// the next thing that happens will be a decision, not output.
pub fn waiting_on_approval(state: &ClientState) -> bool {
    run_active(state) && !state.pending_approvals().is_empty()
}

/// The run signals the pet is allowed to read, exactly the TypeScript
/// PetSignal: every field already exists in the chat state, nothing is
/// fabricated, and an absent signal means the pet cannot claim the activity.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PetSignal {
    /// A pending approval hold belongs to this session.
    pub approval: bool,
    /// `type` of the last visible session event (the wire `type` field).
    pub last_event_type: Option<&'static str>,
    /// `kind` of the last visible session event.
    pub last_event_kind_user: bool,
    /// True when a completed message asked for tool calls.
    pub tool_calls_present: bool,
    /// True when the last event reported a run error.
    pub error: bool,
}

/// Derive the pet signal from the client state exactly the way the
/// TypeScript workspace reads its chat model: the newest visible transcript
/// event carries the type/kind, the holds carry the approval, and the status
/// string stays out of the struct because the pet module reads it directly.
pub fn pet_signal(state: &ClientState) -> PetSignal {
    let last = state.transcript.iter().rev().find(|event| {
        !matches!(event.wire_type.as_str(), "run.status" | "usage")
            && !event.wire_type.starts_with("harness.")
    });
    let last_event_type: Option<&'static str> =
        last.and_then(|event| match event.wire_type.as_str() {
            "tool.started" => Some("tool.started"),
            "tool.result" => Some("tool.result"),
            "message.delta" => Some("message.delta"),
            "message.completed" => Some("message.completed"),
            "run.error" => Some("run.error"),
            _ => None,
        });
    let tool_calls_present = last.is_some_and(|event| {
        event.wire_type == "message.completed"
            && event
                .payload
                .as_ref()
                .and_then(|payload| {
                    payload
                        .get("toolCalls")
                        .or_else(|| payload.get("tool_calls"))
                })
                .and_then(|calls| calls.as_array().map(|items| !items.is_empty()))
                .unwrap_or(false)
    });
    let error = last.is_some_and(|event| {
        event.wire_type == "run.error"
            || event
                .payload
                .as_ref()
                .and_then(|payload| payload.get("error"))
                .is_some_and(|value| !value.is_null())
    }) || state.status == "failed";
    PetSignal {
        approval: run_active(state) && !state.pending_approvals().is_empty(),
        last_event_type,
        last_event_kind_user: last.is_some_and(|event| event.kind == "user"),
        tool_calls_present,
        error,
    }
}

/// The live run phase label, derived from the newest transcript event exactly
/// like the TypeScript phase ladder: a tool in flight names itself, a message
/// delta is writing, a completed message with pending calls is dispatching,
/// and anything else is the provider wait. None when no run is active.
pub fn run_phase(state: &ClientState) -> Option<String> {
    if !run_active(state) {
        return None;
    }
    if state.status == "queued" {
        return Some("Queued".to_string());
    }
    let last = state.transcript.iter().rev().find(|event| {
        !matches!(event.wire_type.as_str(), "run.status" | "usage")
            && !event.wire_type.starts_with("harness.")
    });
    let Some(event) = last else {
        return Some("Waiting for provider".to_string());
    };
    match event.wire_type.as_str() {
        "tool.started" => {
            let name = event
                .payload
                .as_ref()
                .and_then(|payload| payload.get("tool").and_then(|v| v.as_str()))
                .unwrap_or("tool");
            Some(format!("\u{25c6} {name}"))
        }
        "message.delta" => Some("Writing response".to_string()),
        "tool.result" => {
            let failed = tool_status_word(event) == "failed";
            Some(format!(
                "Tool · {}",
                if failed { "failed" } else { "result received" }
            ))
        }
        "message.completed" => {
            let dispatching = event
                .payload
                .as_ref()
                .and_then(|payload| payload.get("toolCallsPresent").and_then(|v| v.as_bool()))
                .unwrap_or(false);
            if dispatching {
                Some("Dispatching requested tools".to_string())
            } else {
                Some("Waiting for provider".to_string())
            }
        }
        _ => Some("Waiting for provider".to_string()),
    }
}

/// Git branch plus dirty star for a directory, or None outside a work
/// tree. One shot, no caching here: the caller decides when re-resolving
/// is worth a subprocess, exactly the TypeScript cachedGitStatus split of
/// concerns.
pub fn git_status(cwd: &std::path::Path) -> Option<(String, bool)> {
    let branch = std::process::Command::new("git")
        .args(["-C"])
        .arg(cwd)
        .args(["branch", "--show-current"])
        .output()
        .ok()
        .filter(|out| out.status.success())
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .map(|text| text.trim().to_string())
        .filter(|text| !text.is_empty())?;
    let dirty = std::process::Command::new("git")
        .args(["-C"])
        .arg(cwd)
        .args(["status", "--porcelain"])
        .output()
        .ok()
        .filter(|out| out.status.success())
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .is_some_and(|text| !text.trim().is_empty());
    Some((branch, dirty))
}

/// The TypeScript shortenHomePath exactly: the home directory folds to `~`,
/// every other path stays verbatim.
pub fn shorten_home(path: &std::path::Path) -> String {
    let text = path.to_string_lossy().to_string();
    if let Some(home) = std::env::var_os("HOME") {
        let home = home.to_string_lossy().to_string();
        if text == home {
            return "~".to_string();
        }
        if let Some(rest) = text.strip_prefix(&format!("{home}/")) {
            return format!("~/{rest}");
        }
    }
    text
}

/// Compose the operator-facing location exactly the TypeScript
/// locationLabel: `~/dir branch*`, the star marking a dirty tree, the
/// branch dropped when git cannot answer.
pub fn resolve_location() -> Option<String> {
    let cwd = std::env::current_dir().ok()?;
    let directory = shorten_home(&cwd);
    let label = match git_status(&cwd) {
        Some((branch, dirty)) => format!("{directory} {branch}{}", if dirty { "*" } else { "" }),
        None => directory,
    };
    Some(label)
}

/// The attachment chip exactly the TypeScript composerAttachmentChip: an
/// `@path` mention counts only when it names a managed document verbatim,
/// so the chip never claims an attachment the send path would reject.
pub fn attachment_chip(draft: &str, paths: &[String]) -> Option<String> {
    if !draft.contains('@') || paths.is_empty() {
        return None;
    }
    // The TypeScript matchAll(/@([^\s@][^\s]*)/g) exactly: a mention counts
    // mid-word too, the first character just cannot be whitespace or @.
    static MATCHER: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let matcher =
        MATCHER.get_or_init(|| regex::Regex::new(r"@([^\s@][^\s]*)").expect("static regex"));
    let mut referenced: Vec<&str> = Vec::new();
    for capture in matcher.captures_iter(draft) {
        let mention = capture.get(1).expect("group").as_str();
        if paths.iter().any(|path| path == mention) && !referenced.contains(&mention) {
            referenced.push(mention);
        }
    }
    if referenced.is_empty() {
        return None;
    }
    // COMPOSER_ATTACHMENT_CHIP_MAX = 32 exactly; overflow truncates rather
    // than wrapping so the rail never grows a second cell.
    let joined = referenced
        .iter()
        .map(|path| format!("@{path}"))
        .collect::<Vec<_>>()
        .join(" ");
    let mut chars = joined.chars();
    let capped: String = chars.by_ref().take(32).collect();
    Some(if chars.next().is_some() {
        let mut out = capped;
        out.push('\u{2026}');
        out
    } else {
        capped
    })
}

/// What a clickable status strip chip does, exactly the TypeScript
/// `ChipAction` surface (workspace.ts): every action has a keyboard
/// equivalent the frame already documents, the pointer is an alternative
/// path, never the only one. Model opens the picker like `/model`, Usage
/// the usage panel like `u`, Documents the documents panel like `D`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StripChip {
    Model,
    Usage,
    Documents,
}

/// The status strip plus its clickable chip spans, exactly the TypeScript
/// hit-target publication: positions are visible-cell offsets inside the
/// returned string, [start, end) per chip, in paint order. A chip clipped
/// by the terminal width never appears in the hit test because the target
/// scan reads the unfitted string and the click path drops out-of-width
/// targets, exactly the TS dropped-target contract.

/// The failed-run rail row exactly the TypeScript runErrorEvent derivation:
/// a run that is still running cannot be failed, and the error is the newest
/// visible transcript row - the wire already drops bookkeeping events, so
/// the last row is the visible one. A dismissal latches per seq: the
/// transcript keeps the event, only the rail's call to action leaves, and a
/// newer error re-raises the rail because its seq never matches.
pub fn failed_run_rail_row<'a>(
    state: &'a ClientState,
    dismissed_seq: Option<u64>,
) -> Option<&'a crate::state::TranscriptRow> {
    if state.status == "running" {
        return None;
    }
    // Exactly the TypeScript `last?.type === "run.error"`: the wire type
    // decides, never the display kind, because the kind groups several
    // spellings for icons and a group match would raise the rail on rows
    // the TypeScript rail never answers.
    state
        .transcript
        .last()
        .filter(|row| row.wire_type == "run.error" && dismissed_seq != Some(row.seq))
}

/// A one-row composer has no top rail. Reserve the complete action on
/// the right, and shorten only the preview, never a keyboard shortcut.
fn compact_alert_row(fact: &str, action: &str, columns: usize, symbols: &Symbols) -> String {
    let room = columns.saturating_sub(visible_len(action) + 1);
    let preview = if visible_len(fact) > room {
        let marker = if symbols.ascii { "..." } else { "…" };
        let head = fit(fact, room.saturating_sub(visible_len(marker)), symbols);
        format!("{}{marker}", head.trim_end())
    } else {
        fact.to_string()
    };
    format!("{} {action}", pad(&preview, room, symbols))
}

pub fn status_strip_targeted(
    state: &ClientState,
    symbols: &Symbols,
    motion_frame: u64,
    run_elapsed_secs: Option<u64>,
) -> (String, Vec<(usize, usize, StripChip)>) {
    status_strip_layout(state, symbols, motion_frame, run_elapsed_secs, None)
}

fn status_strip_layout(
    state: &ClientState,
    symbols: &Symbols,
    motion_frame: u64,
    run_elapsed_secs: Option<u64>,
    running_width: Option<usize>,
) -> (String, Vec<(usize, usize, StripChip)>) {
    let sep = match symbols.newline {
        '^' => " - ",
        _ => " · ",
    };
    // Active runs lead with the braille spinner and the live phase, exactly
    // the TypeScript status row: `⠋ ● phase... 12s / Esc stop`. The phase
    // text needs no animation to be useful; the spinner and dots move.
    let lead = if state.status == "queued" {
        // Escape still closes a draft; only the explicit stop command or
        // the global s shortcut should remove work that has not started.
        format!("Queued{sep}/stop")
    } else if run_active(state) {
        let waiting = waiting_on_approval(state);
        // The spinners come from the motion module exactly like the
        // TypeScript status row: the glyphs are byte-identical to the local
        // helpers they replace (same braille table, same half-cadence heavy
        // spinner). Motion::enabled stays true here because the loop gates
        // the frame counter itself upstream when NOMO_TUI_MOTION=0, which
        // freezes every effect at its base frame by the same math.
        let strip_motion = crate::motion::Motion::new(motion_frame, true, false);
        let spinner = if waiting {
            crate::motion::caution_spinner(strip_motion, symbols)
        } else {
            crate::motion::running_indicator(strip_motion, symbols)
        };
        let phase = if waiting {
            "Waiting for approval".to_string()
        } else {
            run_phase(state).unwrap_or_else(|| state.status.clone())
        };
        let elapsed = run_elapsed_secs
            .map(|secs| format!(" {secs}s"))
            .unwrap_or_default();
        // Global Escape stops a running session, not an awaiting-approval hold.
        let stop = if state.status == "running" {
            " / Esc stop"
        } else {
            ""
        };
        let lead = format!(
            "{spinner} \u{25cf} {phase}{dots}{elapsed}{stop}",
            dots = motion_dots(motion_frame),
        );
        // The clock starts on the second paint. Drop decoration before it
        // pushes the last word of the stop shortcut outside the terminal.
        // If the lead alone overflows, every chip is already off screen.
        if let Some(width) = running_width {
            if !stop.is_empty() && visible_len(&lead) > width {
                let mut compact = phase;
                if visible_len(&compact) + elapsed.len() + stop.len() <= width {
                    compact.push_str(&elapsed);
                }
                if visible_len(&compact) + visible_len(&spinner) + 1 + stop.len() <= width {
                    compact = format!("{spinner} {compact}");
                }
                let text = compact_alert_row(&compact, stop.trim_start(), width, symbols);
                return (text, Vec::new());
            }
        }
        lead
    } else {
        state.status.clone()
    };
    let mut parts: Vec<String> = vec![format!("{lead} {}", state.model)];
    // The active mode prints in the strip exactly like the TS mode word: an
    // invisible prefixing mode would surprise the operator at send time, and
    // accept mode must be visible even though it never bypasses approvals.
    if state.mode != crate::state::Mode::Normal {
        parts.push(state.mode.word().to_string());
    }
    // Clickable chip spans are tracked as part indexes and resolved into
    // visible-cell offsets at the join below, so a span can never drift
    // from the text it names. The model rides the END of part zero (the
    // lead precedes it), the attachment and context chips span whole parts.
    let mut attachment_index: Option<usize> = None;
    let mut context_index: Option<usize> = None;
    if let Some(chip) = &state.attachment_chip {
        attachment_index = Some(parts.len());
        parts.push(chip.clone());
    }
    if state.queued_prompt_waiting {
        // The `⚑ 1 queued` chip exactly the TypeScript composer rail affordance:
        // one queued prompt maximum, so the count word is honest by construction.
        parts.push(if symbols.ascii {
            "! 1 queued".to_string()
        } else {
            "\u{2691} 1 queued".to_string()
        });
    }
    let pending = state.pending_approvals().len();
    if pending > 0 {
        // The pulse prefix rides the count chip exactly the way the
        // TypeScript strip badge carries approvalPulse for the oldest
        // hold: an approval is the one state whose next event is a human
        // decision, so it breathes. Divergence documented honestly: TS
        // prints the oldest hold's tool and hold id and no count, the
        // rust strip keeps its established count chip and the pulse only
        // marks it - the composer band already names the first tool.
        parts.push(format!(
            "{} {} approval{}",
            crate::motion::approval_pulse(
                crate::motion::Motion::new(motion_frame, true, false),
                symbols,
            ),
            pending,
            if pending == 1 { "" } else { "s" }
        ));
    }
    // honestly blank when the wire carries no usage object
    if let Some(tokens) = state.usage_tokens {
        parts.push(format!("{tokens} tokens"));
    }
    if let (Some(prompt), Some(catalog)) = (state.prompt_tokens, state.model_catalog.as_deref()) {
        let window = catalog
            .iter()
            .flat_map(|provider| provider.models.iter())
            .find(|model| model.id == state.model || model.name == state.model)
            .and_then(|model| model.context_window);
        if let Some(window) = window {
            if window > 0 {
                let pct = ((prompt as f64 / window as f64) * 100.0).round() as u64;
                // The five-cell meter exactly the TypeScript composerContextChip:
                // one block per twenty percent, empty cells stay visible so the
                // meter reads as a gauge rather than a growing bar.
                let filled = ((pct.min(100) as usize) + 19) / 20;
                let meter: String = (0..5)
                    .map(|cell| {
                        if cell < filled {
                            '\u{25b0}'
                        } else {
                            '\u{25b1}'
                        }
                    })
                    .collect();
                context_index = Some(parts.len());
                parts.push(format!(
                    "ctx {meter} {}% of {}",
                    pct.min(100),
                    humanize_context(window)
                ));
            }
        }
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
    // The run progress bar exactly the TypeScript strip segment: a run with
    // no reported progress gets the indeterminate bar rather than a frozen
    // 0%, because there is no honest fraction to print and a frozen zero
    // would read as stalled rather than running.
    if run_active(state) && !waiting_on_approval(state) {
        let active = state.runs_panel.as_ref().and_then(|panel| {
            panel
                .rows
                .iter()
                .find(|row| row.session_id == state.session_id)
        });
        if let Some(run) = active {
            let bar_motion = crate::motion::Motion::new(motion_frame, true, false);
            parts.push(match run.progress {
                None => crate::motion::indeterminate_bar(12, bar_motion, symbols),
                Some(progress) => {
                    crate::motion::animated_bar_text(progress, 1.0, 12, bar_motion, symbols)
                }
            });
        }
    }
    if let Some(location) = &state.location {
        // Last on purpose: the row truncates from the right, so the
        // location is the first segment a narrow terminal drops, exactly
        // the TypeScript tiered footer degradation.
        parts.push(location.clone());
    }
    let mut joined = String::new();
    let mut targets: Vec<(usize, usize, StripChip)> = Vec::new();
    let mut position = 0usize;
    for (index, part) in parts.iter().enumerate() {
        if index > 0 {
            joined.push_str(sep);
            position += visible_len(sep);
        }
        let width = visible_len(part);
        if index == 0 && !state.model.is_empty() {
            // The model ends the lead part, so its span is the tail slice:
            // exactly the TypeScript model chip click target.
            let model_width = visible_len(&state.model);
            targets.push((
                position + width - model_width,
                position + width,
                StripChip::Model,
            ));
        }
        if attachment_index == Some(index) {
            targets.push((position, position + width, StripChip::Documents));
        }
        if context_index == Some(index) {
            targets.push((position, position + width, StripChip::Usage));
        }
        joined.push_str(part);
        position += width;
    }
    (joined, targets)
}

pub fn status_strip(
    state: &ClientState,
    symbols: &Symbols,
    motion_frame: u64,
    run_elapsed_secs: Option<u64>,
) -> String {
    status_strip_targeted(state, symbols, motion_frame, run_elapsed_secs).0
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
            let rows = assistant_event_rows(Some(seq), kind, text, width, symbols, label_style);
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
/// `source` is the settled wire seq the rows anchor to; the streaming tail
/// passes None because it is not a wire event and must not join search hits.
pub(crate) fn assistant_event_rows(
    source: Option<u64>,
    kind: &str,
    text: &str,
    width: usize,
    symbols: &Symbols,
    label_style: Style,
) -> Vec<FrameRow> {
    // Rust-client divergence from the bare TS layout, r52: the assistant
    // voice carries the role glyph on its first row and every continuation
    // aligns under the text, the same gutter language the user rows speak.
    // One visual scan column for the whole transcript: user ▸, assistant ●,
    // tool cards their own family icon, so a long conversation reads as
    // alternating voices rather than an unmarked wall of prose. The content
    // renders narrower by the gutter and the prefix rides on after, so the
    // total row width never exceeds the transcript budget.
    let _ = kind;
    let mark = activity_mark("assistant", true, symbols.ascii);
    let glyph = format!("{mark} ");
    let gutter = crate::render::visible_len(&glyph).max(1);
    let inner_width = width.saturating_sub(gutter).max(1);
    let mut rows = Vec::new();
    for line in crate::markdown::parse_markdown(text) {
        match line {
            crate::markdown::MdLine::Runs(runs) => {
                for chunk in crate::markdown::wrap_runs(&runs, inner_width, symbols) {
                    let mut row = FrameRow::plain(String::new());
                    row.source = source;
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
                }
            }
            crate::markdown::MdLine::Code { line, lang, close } => {
                // Fenced code renders as a guttered block, never as literal
                // backticks: the opening fence becomes a cap row naming the
                // language, content rows carry a left gutter bar, and the
                // closing fence caps the block. Wrapped continuations keep
                // the gutter, so a long line reads as one continuous block
                // rather than prose spilling out of it.
                let (corner_l, corner_bl, dash, bar) = if symbols.ascii {
                    ("+", "+", '-', "| ")
                } else {
                    ("\u{256d}", "\u{2570}", '\u{2500}', "\u{2502} ")
                };
                let gutter_style = crate::markdown::dim_style();
                if let Some(lang) = lang {
                    let tag = if lang.is_empty() {
                        String::new()
                    } else {
                        format!(" {lang} ")
                    };
                    let mut cap = format!("{corner_l}{dash}{tag}");
                    let fill = inner_width.saturating_sub(visible_len(&cap));
                    cap.push_str(&dash.to_string().repeat(fill));
                    let mut row = FrameRow::plain(fit(&cap, inner_width, symbols));
                    row.source = source;
                    paint_whole(&mut row, gutter_style);
                    rows.push(row);
                    continue;
                }
                if close {
                    let cap = format!(
                        "{corner_bl}{}",
                        dash.to_string().repeat(inner_width.saturating_sub(1))
                    );
                    let mut row = FrameRow::plain(fit(&cap, inner_width, symbols));
                    row.source = source;
                    paint_whole(&mut row, gutter_style);
                    rows.push(row);
                    continue;
                }
                let content_width = inner_width.saturating_sub(2).max(1);
                let chunks = wrap_cells(&line, content_width, symbols);
                for chunk in chunks {
                    let mut row = FrameRow::plain(format!("{bar}{chunk}"));
                    row.source = source;
                    // The gutter bar paints muted; the code content keeps
                    // the default body tone exactly like the prose around
                    // it, so emphasis never depends on colour alone.
                    paint_range(&mut row, 0, bar.len(), gutter_style);
                    rows.push(row);
                }
            }
            crate::markdown::MdLine::Table(table) => {
                let (table_rows, _grid_width) =
                    crate::markdown::render_table_reserved(&table, inner_width, 0, symbols);
                for runs in table_rows {
                    let mut row = FrameRow::plain(String::new());
                    row.source = source;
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
                }
            }
        }
    }
    // The gutter lands after the content exists: the first row carries the
    // glyph in the role tone, every later row blank padding, so wrapped
    // prose, tables and blank separators all share the one scan column.
    let inset = " ".repeat(gutter);
    let glyph_bytes = glyph.len();
    for (index, row) in rows.iter_mut().enumerate() {
        if index == 0 {
            let prefixed = prefix_rich(&glyph, row.clone());
            *row = prefixed;
            row.spans.insert(0, (0, glyph_bytes, label_style));
        } else {
            *row = prefix_rich(&inset, row.clone());
        }
    }
    rows
}
pub fn transcript_rich_lines_cached(
    state: &ClientState,
    width: usize,
    symbols: &Symbols,
    theme: UiTheme,
    cache: &mut MarkdownCache,
) -> Vec<FrameRow> {
    transcript_rich_lines_impl(state, width, symbols, theme, Some(cache))
}

pub fn transcript_rich_lines(
    state: &ClientState,
    width: usize,
    symbols: &Symbols,
    theme: UiTheme,
) -> Vec<FrameRow> {
    transcript_rich_lines_impl(state, width, symbols, theme, None)
}

/// Diff body rows for write/edit cards, exactly the TypeScript
/// toolDiffPreviewRows: removals first, then additions, counts over the
/// full recorded texts, additions numbered only for a write.
pub fn diff_preview_rows(
    path_label: &str,
    removed: &str,
    added: &str,
    added_start_line: Option<u64>,
    max_rows: usize,
    max_chars: usize,
) -> Vec<String> {
    // Exactly the TypeScript toolDiffPreviewRows: removals first, then
    // additions; a whole new file records its own line positions so write
    // rows number from added_start_line, a replacement edit stays
    // unnumbered rather than guessing one.
    let removed_lines: Vec<&str> = if removed.is_empty() {
        Vec::new()
    } else {
        removed.lines().collect()
    };
    let added_lines: Vec<&str> = if added.is_empty() {
        Vec::new()
    } else {
        added.lines().collect()
    };
    let mut rows = vec![
        format!(
            "{path_label} · +{} -{} lines",
            added_lines.len(),
            removed_lines.len()
        ),
        "  \u{250c} code".to_string(),
    ];
    let entries = removed_lines.len() + added_lines.len();
    let mut spent = 0usize;
    let mut shown = 0usize;
    let total_chars: usize = removed_lines
        .iter()
        .chain(added_lines.iter())
        .map(|line| line.len() + 1)
        .sum();
    let mut index = 0usize;
    for (position, line) in removed_lines.iter().chain(added_lines.iter()).enumerate() {
        if index >= max_rows || spent + line.len() + 1 > max_chars {
            break;
        }
        let removal = position < removed_lines.len();
        let addition_index = position.saturating_sub(removed_lines.len()) as u64;
        // The sign stays explicit in every mode: the tone is an extra cue,
        // never the only one, so a monochrome terminal reads the diff
        // correctly. The number rides the gutter exactly like the
        // TypeScript `+NN │ ` when the write recorded its positions.
        // Tool-supplied line metadata is untrusted: an overflow drops the
        // number honestly instead of panicking in debug or wrapping in
        // release, exactly the "omit invalid numbering" contract.
        let gutter = if removal || added_start_line.is_none() {
            if removal {
                "- ".to_string()
            } else {
                "+ ".to_string()
            }
        } else {
            match added_start_line.and_then(|start| start.checked_add(addition_index)) {
                Some(number) => format!("+{number:02} \u{2502} "),
                None => "+ ".to_string(),
            }
        };
        // Secrets redact before the length cap exactly like the TypeScript
        // row: a key fragment is never the visible part of a diff line.
        let safe = crate::rail::redact_tool_detail(line);
        let chars: Vec<char> = safe.chars().collect();
        let text: String = if chars.len() > 180 {
            format!("{}\u{2026}", chars[..179].iter().collect::<String>())
        } else {
            safe
        };
        spent += line.len() + 1;
        shown += 1;
        index += 1;
        rows.push(format!("  {gutter}{text}"));
    }
    rows.push("  \u{2514} code".to_string());
    let hidden = entries - shown;
    if hidden > 0 {
        rows.push(format!("  \u{2026} {hidden} more lines"));
    }
    if total_chars > spent {
        rows.push(format!(
            "  \u{2026} {} characters omitted",
            total_chars - spent
        ));
    }
    rows
}

/// The body rows of a tool block in details/expanded mode: the specialized
/// read/write/edit/bash cards first, the generic output card as the honest
/// fallback, exactly the TypeScript toolCardDetails ladder.
pub fn tool_block_body(
    row: &crate::state::TranscriptRow,
    pairing: &ToolPairing,
    expanded: bool,
) -> Vec<String> {
    let max_chars = if expanded { 16 * 1024 } else { 1200 };
    let max_lines = if expanded { 24 } else { 6 };
    let tool = tool_name_of(row);
    if row.wire_type == "tool.started" {
        // The arguments card mirrors the detail lines already ported, as
        // individual rows under the heading.
        return tool_detail_lines(row, expanded);
    }
    if row.wire_type != "tool.result" {
        return Vec::new();
    }
    let Some(payload) = row.payload.as_ref() else {
        return Vec::new();
    };
    let Some(result) = payload.get("result") else {
        return Vec::new();
    };
    if result
        .get("isError")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
    {
        // A failed result renders the output text the tool returned, never
        // the specialized happy-path cards.
        let output = crate::rail::tool_output_text(result).join("\n");
        if output.is_empty() {
            return vec!["No output returned".to_string()];
        }
        return code_preview_rows(
            "Output", &output, max_chars, max_lines, None, None, expanded,
        );
    }
    let arguments = paired_arguments(row, pairing);
    let kind = tool_card_kind(&tool);
    match kind {
        ToolCardKind::Read => {
            let output = crate::rail::tool_output_text(result).join("\n");
            if output.is_empty() {
                return generic_output_rows(result, &row.text, max_chars, expanded);
            }
            let path = arguments
                .and_then(|args| string_field(args, &PATH_KEYS))
                .unwrap_or_else(|| "read".to_string());
            let start_line = numeric_field(result, &START_LINE_KEYS).unwrap_or(1);
            let total = numeric_field(result, &TOTAL_LINE_KEYS).filter(|total| {
                let lines = output.lines().count() as u64;
                lines > 0
                    && start_line
                        .checked_add(lines - 1)
                        .is_some_and(|end| *total >= end)
            });
            code_preview_rows(
                &path,
                &output,
                max_chars,
                max_lines,
                Some(start_line),
                total,
                expanded,
            )
        }
        ToolCardKind::Write => {
            let content = arguments.and_then(|args| string_field(args, &WRITE_CONTENT_KEYS));
            match content {
                Some(content) if !content.is_empty() => {
                    let path = arguments
                        .and_then(|args| string_field(args, &PATH_KEYS))
                        .unwrap_or_else(|| "write".to_string());
                    let (cap_rows, cap_chars) = if expanded {
                        (usize::MAX, 16 * 1024)
                    } else {
                        (8, 900)
                    };
                    diff_preview_rows(&path, "", &content, Some(1), cap_rows, cap_chars)
                }
                _ => generic_output_rows(result, &row.text, max_chars, expanded),
            }
        }
        ToolCardKind::Edit => {
            let removed = arguments.and_then(|args| string_field(args, &REMOVED_KEYS));
            let added = arguments.and_then(|args| string_field(args, &ADDED_KEYS));
            match (removed, added) {
                (removed, added)
                    if !removed.as_deref().unwrap_or("").is_empty()
                        || !added.as_deref().unwrap_or("").is_empty() =>
                {
                    let path = arguments
                        .and_then(|args| string_field(args, &PATH_KEYS))
                        .unwrap_or_else(|| "edit".to_string());
                    let (cap_rows, cap_chars) = if expanded {
                        (usize::MAX, 16 * 1024)
                    } else {
                        (8, 900)
                    };
                    diff_preview_rows(
                        &path,
                        removed.as_deref().unwrap_or(""),
                        added.as_deref().unwrap_or(""),
                        None,
                        cap_rows,
                        cap_chars,
                    )
                }
                _ => generic_output_rows(result, &row.text, max_chars, expanded),
            }
        }
        ToolCardKind::Bash => {
            let output = crate::rail::tool_output_text(result).join("\n");
            if output.is_empty() {
                return generic_output_rows(result, &row.text, max_chars, expanded);
            }
            let mut rows = Vec::new();
            if let Some(command) = arguments.and_then(|args| string_field(args, &COMMAND_KEYS)) {
                let mut lines = command.lines();
                if let Some(first) = lines.next() {
                    let rest = lines.count();
                    if rest > 0 {
                        rows.push(format!("command: {first} · {rest} more lines"));
                    } else {
                        rows.push(format!("command: {first}"));
                    }
                }
            }
            rows.extend(code_preview_rows(
                "Output",
                &output,
                max_chars,
                max_lines,
                Some(1),
                None,
                expanded,
            ));
            if let Some(exit) = result
                .get("exit_code")
                .or_else(|| result.get("exitCode"))
                .and_then(|v| v.as_i64())
            {
                rows.push(format!("exit code: {exit}"));
            }
            rows
        }
        ToolCardKind::Generic => generic_output_rows(result, &row.text, max_chars, expanded),
    }
}

/// The generic output card: unnumbered fence, the event text when no output,
/// `No output returned` when nothing at all - exactly the TS fallback.
fn generic_output_rows(
    result: &serde_json::Value,
    event_text: &str,
    max_chars: usize,
    expanded: bool,
) -> Vec<String> {
    let output = crate::rail::tool_output_text(result).join("\n");
    if !output.is_empty() {
        return code_preview_rows("Output", &output, max_chars, 6, None, None, expanded);
    }
    if !event_text.trim().is_empty() {
        return vec![event_text.trim().to_string()];
    }
    vec!["No output returned".to_string()]
}

// ---------------------------------------------------------------------------
// Tool lifecycle blocks: pairing, cards, fences and durations, ported from
// the TypeScript workspace.ts chatRows + blocks.ts exactly.

/// Epoch milliseconds for the server's `new Date().toISOString()` shape:
/// exactly `YYYY-MM-DDTHH:MM:SS[.sss]Z`. Anything else is absent, never a
/// guess - the duration footer simply does not render.
pub fn iso_millis(at: &str) -> Option<i64> {
    let bytes = at.as_bytes();
    if bytes.len() < 20 {
        return None;
    }
    let digits = |start: usize, len: usize| -> Option<i64> {
        let slice = bytes.get(start..start + len)?;
        if slice.iter().all(|b| b.is_ascii_digit()) {
            slice
                .iter()
                .fold(Some(0i64), |acc, b| acc.map(|v| v * 10 + (b - b'0') as i64))
        } else {
            None
        }
    };
    let year = digits(0, 4)?;
    let month = digits(5, 2)?;
    let day = digits(8, 2)?;
    let hour = digits(11, 2)?;
    let minute = digits(14, 2)?;
    let second = digits(17, 2)?;
    let milli = if bytes.get(19) == Some(&b'.') {
        digits(20, 3)?
    } else {
        0
    };
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    // Days-from-civil (Howard Hinnant), exact for every valid date.
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    Some(days * 86_400_000 + hour * 3_600_000 + minute * 60_000 + second * 1000 + milli)
}

/// `1.2s elapsed` at one decimal at or above a second, `450ms elapsed` below,
/// exactly the TypeScript footerPlain.
pub fn duration_label(ms: i64) -> String {
    if ms < 1000 {
        format!("{}ms elapsed", ms)
    } else {
        format!("{:.1}s elapsed", ms as f64 / 1000.0)
    }
}

/// Per-render pairing scan, exactly the TypeScript chatRows pass: the newest
/// start wins for a duplicate callId, a result pairs only forward in time.
pub struct ToolPairing {
    pub started_at_ms: std::collections::HashMap<String, i64>,
    pub started_arguments: std::collections::HashMap<String, serde_json::Value>,
}

pub fn scan_tool_pairing(rows: &[crate::state::TranscriptRow]) -> ToolPairing {
    let mut pairing = ToolPairing {
        started_at_ms: std::collections::HashMap::new(),
        started_arguments: std::collections::HashMap::new(),
    };
    for row in rows {
        if row.kind != "tool" || row.wire_type != "tool.started" {
            continue;
        }
        let Some(payload) = row.payload.as_ref() else {
            continue;
        };
        let Some(call_id) = payload.get("callId").and_then(|v| v.as_str()) else {
            continue;
        };
        if let Some(at) = iso_millis(&row.at) {
            pairing.started_at_ms.insert(call_id.to_string(), at);
        }
        if let Some(arguments) = payload.get("arguments") {
            if arguments.is_object() {
                pairing
                    .started_arguments
                    .insert(call_id.to_string(), arguments.clone());
            }
        }
    }
    pairing
}

/// The paired duration of a tool result in whole milliseconds, or None when
/// either timestamp is missing or time ran backwards - exactly the TS rule.
pub fn paired_duration_ms(row: &crate::state::TranscriptRow, pairing: &ToolPairing) -> Option<i64> {
    if row.wire_type != "tool.result" {
        return None;
    }
    let call_id = row
        .payload
        .as_ref()
        .and_then(|payload| payload.get("callId"))
        .and_then(|v| v.as_str())?;
    let started = pairing.started_at_ms.get(call_id)?;
    let completed = iso_millis(&row.at)?;
    if completed >= *started {
        Some(completed - started)
    } else {
        None
    }
}

/// The arguments the start event carried for this row's callId, exactly how
/// the TypeScript result card inherits them.
pub fn paired_arguments<'a>(
    row: &crate::state::TranscriptRow,
    pairing: &'a ToolPairing,
) -> Option<&'a serde_json::Value> {
    let call_id = row
        .payload
        .as_ref()
        .and_then(|payload| payload.get("callId"))
        .and_then(|v| v.as_str())?;
    pairing.started_arguments.get(call_id)
}

/// One verdict for the card, compact summary and active run strip.
/// Only recorded fields count, never words in the tool's output.
pub fn tool_status_word(row: &crate::state::TranscriptRow) -> &'static str {
    if row.wire_type == "tool.started" {
        return "requested";
    }
    let payload = row.payload.as_ref();
    if crate::rail::tool_result_failed(payload) {
        return "failed";
    }
    let result = payload
        .and_then(|p| p.get("result"))
        .filter(|r| !r.is_null());
    let mut reported = result.is_some();
    for record in [payload, result].into_iter().flatten() {
        for field in ["exit_code", "exitCode"] {
            if let Some(code) = record.get(field).and_then(|v| v.as_i64()) {
                if code != 0 {
                    return "failed";
                }
                reported = true;
            }
        }
    }
    // A missing or capped result confirms receipt, not success.
    if row.wire_type == "tool.result" && !reported {
        "result"
    } else {
        "completed"
    }
}

/// The tool name from the payload, falling back to a bare `tool`, exactly
/// the TypeScript sanitize fallback.
pub fn tool_name_of(row: &crate::state::TranscriptRow) -> String {
    row.payload
        .as_ref()
        .and_then(|payload| payload.get("tool"))
        .and_then(|v| v.as_str())
        .map(|name| sanitize_text_owned(name))
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "tool".to_string())
}

fn sanitize_text_owned(value: &str) -> String {
    value
        .chars()
        .filter(|ch| !ch.is_control() || *ch == '\n' || *ch == '\t')
        .collect()
}

/// Card families exactly the TypeScript toolCardKind lookup.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ToolCardKind {
    Read,
    Write,
    Edit,
    Bash,
    Generic,
}

pub fn tool_card_kind(tool: &str) -> ToolCardKind {
    let name = tool.to_lowercase();
    if matches!(
        name.as_str(),
        "read" | "read_file" | "readfile" | "view_file" | "open_file"
    ) {
        ToolCardKind::Read
    } else if matches!(name.as_str(), "write" | "write_file" | "create_file") {
        ToolCardKind::Write
    } else if matches!(
        name.as_str(),
        "edit" | "edit_file" | "replace_in_file" | "str_replace" | "apply_patch"
    ) {
        ToolCardKind::Edit
    } else if matches!(
        name.as_str(),
        "bash" | "shell" | "run_bash" | "run_command" | "terminal"
    ) {
        ToolCardKind::Bash
    } else {
        ToolCardKind::Generic
    }
}

/// The numbered/numbered-less code fence block, exactly the TypeScript
/// toolCodePreview row formats. `numbered_from` = Some(start) paints the
/// `NN │ line` gutter; None paints the bare `│ line` gutter.
pub fn code_preview_rows(
    label: &str,
    value: &str,
    max_chars: usize,
    max_lines: usize,
    numbered_from: Option<u64>,
    total_lines: Option<u64>,
    expanded: bool,
) -> Vec<String> {
    let mut rows = Vec::new();
    let capped: String = value.chars().take(max_chars).collect();
    let char_capped = value.chars().count() > max_chars;
    let all_lines: Vec<&str> = capped.lines().collect();
    let budget = if expanded {
        all_lines.len()
    } else {
        max_lines.min(all_lines.len())
    };
    let preview: Vec<&&str> = all_lines.iter().take(budget).collect();
    // Tool-supplied line metadata is untrusted. Every sum is checked, and an
    // invalid range falls back to the unnumbered header instead of panicking
    // or printing a wrapped number.
    let numbered_end = numbered_from.and_then(|start| {
        u64::try_from(preview.len())
            .ok()
            .filter(|len| *len > 0)
            .and_then(|len| start.checked_add(len - 1))
    });
    let header = match (numbered_from, total_lines, numbered_end) {
        (Some(start), Some(total), Some(end)) => {
            format!("{label} · lines {start}-{end} of {total}")
        }
        _ => format!(
            "{label} · {} lines · {} chars",
            all_lines.len(),
            value.len()
        ),
    };
    rows.push(header);
    rows.push("  \u{250c} code".to_string());
    for (index, line) in preview.iter().enumerate() {
        let truncated: String = if expanded {
            line.chars().collect()
        } else {
            let chars: Vec<char> = line.chars().collect();
            if chars.len() > 180 {
                format!("{}\u{2026}", chars[..179].iter().collect::<String>())
            } else {
                line.to_string()
            }
        };
        match numbered_from.and_then(|start| start.checked_add(index as u64)) {
            Some(number) => rows.push(format!("  {number:2} \u{2502} {truncated}")),
            None => rows.push(format!("  \u{2502} {truncated}")),
        }
    }
    rows.push("  \u{2514} code".to_string());
    let hidden = match (numbered_from, total_lines, numbered_end) {
        (Some(_), Some(total), Some(end)) => total.saturating_sub(end),
        _ if expanded => 0,
        _ => all_lines.len().saturating_sub(preview.len()) as u64,
    };
    if hidden > 0 {
        rows.push(format!("\u{2026} {hidden} more lines"));
    }
    if char_capped {
        rows.push(format!(
            "\u{2026} {} characters omitted",
            value.len() - capped.len()
        ));
    }
    rows
}

/// Read a possibly-numeric JSON field across the server's casing families,
/// exactly the TypeScript key families.
pub fn numeric_field(record: &serde_json::Value, keys: &[&str]) -> Option<u64> {
    for key in keys {
        if let Some(value) = record.get(*key) {
            if let Some(number) = value.as_u64() {
                return Some(number);
            }
            if let Some(number) = value.as_f64() {
                if number >= 0.0 {
                    return Some(number as u64);
                }
            }
        }
    }
    None
}

/// First string across the argument key families, exactly the TypeScript
/// lookup lists.
pub fn string_field(record: &serde_json::Value, keys: &[&str]) -> Option<String> {
    for key in keys {
        if let Some(value) = record.get(*key).and_then(|v| v.as_str()) {
            if !value.is_empty() {
                return Some(value.to_string());
            }
        }
    }
    None
}

pub const PATH_KEYS: [&str; 6] = [
    "path",
    "file_path",
    "filename",
    "file",
    "uri",
    "target_file",
];
pub const COMMAND_KEYS: [&str; 3] = ["command", "cmd", "script"];
pub const REMOVED_KEYS: [&str; 8] = [
    "old_str",
    "old_string",
    "oldText",
    "old_text",
    "old",
    "search",
    "find",
    "before",
];
pub const ADDED_KEYS: [&str; 8] = [
    "new_str",
    "new_string",
    "newText",
    "new_text",
    "new",
    "replace",
    "replacement",
    "after",
];
pub const WRITE_CONTENT_KEYS: [&str; 6] = ["content", "text", "body", "source", "code", "data"];
pub const START_LINE_KEYS: [&str; 4] = ["start_line", "startLine", "line_start", "lineStart"];
pub const TOTAL_LINE_KEYS: [&str; 8] = [
    "total_lines",
    "totalLines",
    "line_count",
    "lineCount",
    "num_lines",
    "numLines",
    "lineCountTotal",
    "total",
];

fn transcript_rich_lines_impl(
    state: &ClientState,
    width: usize,
    symbols: &Symbols,
    theme: UiTheme,
    mut cache: Option<&mut MarkdownCache>,
) -> Vec<FrameRow> {
    let mut rows = Vec::new();
    // Pairing scans the transcript once per render, exactly the TypeScript
    // chatRows pass: durations and start-event arguments flow into the
    // result cards without any persistent bookkeeping.
    let pairing = scan_tool_pairing(&state.transcript);
    for event in state
        .transcript
        .iter()
        // r47: a legacy row carrying a skipped wire type never paints. The
        // state layer already drops them, this is the belt to that braces.
        .filter(|event| {
            !(event.wire_type == "message.delta"
                || event.wire_type == "run.status"
                || event.kind == "usage"
                || event.wire_type.starts_with("harness."))
        })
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
        let label_style = role_style(&event.kind, theme);
        if event.kind == "reasoning" {
            // One bounded, labeled thinking block ahead of the answer it
            // produced. No spacer: TS adds none after a reasoning block.
            rows.extend(reasoning_block_rows(
                event.seq,
                &event.text,
                width,
                symbols,
                theme,
                state.activity_mode == crate::state::ToolActivityMode::Expanded,
            ));
            continue;
        }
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
            } else {
                rows.extend(assistant_event_rows(
                    Some(event.seq),
                    &event.kind,
                    &event.text,
                    width,
                    symbols,
                    label_style,
                ));
            }
            // TS comfortable density separates every message row from the
            // next event with one blank row.
            rows.push(FrameRow::plain(String::new()));
            continue;
        }
        // Legacy path for non-assistant rows: single logical line, newline
        // markers, exact same geometry as before markdown existed.
        // r41 expand machine: the activity mode governs tool and error
        // depth exactly like TS (workspace.ts:12347): error rows cap at 6
        // wrapped lines in every mode; compact renders one summary line
        // per tool row, details/expanded append the recorded payload
        // detail under the label row, expanded lifting the bounds.
        // TS parity (chatRows, workspace.ts:12095): user, tool and error
        // rows are glyph-headed - the role word never prints. The glyphs are
        // the activity strip's own catalog, so the transcript and the strip
        // speak one visual language. User rows indent continuation chunks
        // under the text, never under the marker.
        // Tool rows in details/expanded render as lifecycle blocks, ported
        // from the TypeScript chatRows: a `glyph name · status` heading, the
        // specialized card body, and the paired duration footer. Compact
        // mode keeps the single-line treatment below.
        if event.kind == "tool" && state.activity_mode != crate::state::ToolActivityMode::Compact {
            let expanded = state.activity_mode == crate::state::ToolActivityMode::Expanded;
            // The lifecycle card heading carries the tool family's own
            // thematic icon (bash ⌘, edit ✏, search ⌕, ...) exactly the
            // density reference TUIs paint; the activity strip keeps the
            // generic mark because its rows are one cell wide.
            let tool_glyph = crate::icons::tool_icon(&tool_name_of(event), symbols);
            let heading = format!(
                "{tool_glyph} {} · {}",
                tool_name_of(event),
                tool_status_word(event)
            );
            let mut block: Vec<(String, Tone)> = vec![(heading, Tone::Warning)];
            for line in tool_block_body(event, &pairing, expanded) {
                block.push((line, Tone::Fg));
            }
            if let Some(ms) = paired_duration_ms(event, &pairing) {
                block.push((duration_label(ms), Tone::Muted));
            }
            // Block rows fit-to-width rather than wrap: the fence gutters,
            // diff signs and numbered lines are positional structure that
            // rewrapping would destroy, exactly why TypeScript fits them.
            let total_width = width.max(1);
            for (text, tone) in block {
                for piece in [fit(&text, total_width, symbols)] {
                    let mut row = FrameRow::plain(piece.clone());
                    row.source = Some(event.seq);
                    let style = if tone == Tone::Fg {
                        // Positional styling exactly the TypeScript paint
                        // ladder: diff signs, fence rows and omission notes
                        // read by content, everything else body-colored.
                        let trimmed = piece.trim_start();
                        if trimmed.starts_with("+ ")
                            || trimmed.starts_with("+")
                                && trimmed[1..]
                                    .trim_start()
                                    .chars()
                                    .next()
                                    .is_some_and(|c| c.is_ascii_digit())
                        {
                            theme.style(Tone::Success)
                        } else if trimmed.starts_with("- ") {
                            theme.style(Tone::Error)
                        } else if trimmed.starts_with('\u{250c}')
                            || trimmed.starts_with('\u{2514}')
                            || trimmed.starts_with('\u{2026}')
                        {
                            theme.style(Tone::Muted)
                        } else {
                            theme.style(Tone::Fg)
                        }
                    } else {
                        theme.style(tone)
                    };
                    if style != Style::default() {
                        row.spans.push((0, row.text.len(), style));
                    }
                    rows.push(row);
                }
            }
            rows.push(FrameRow::plain(String::new()));
            continue;
        }
        // Tool rows lead with the tool family's own thematic icon even in
        // compact mode: the generic diamond survives in the strip legend as
        // the category mark, but in the transcript itself a bash call and a
        // file edit should never wear the same shape. User and error rows
        // keep the shared catalog marks exactly like the strip.
        let head = if event.kind == "tool" {
            format!(
                "{} ",
                crate::icons::tool_icon(&tool_name_of(event), symbols)
            )
        } else {
            match event.kind.as_str() {
                kind @ ("user" | "error") => {
                    format!("{} ", activity_mark(kind, true, symbols.ascii))
                }
                _ => format!("{} ", event.kind),
            }
        };
        let expanded = state.activity_mode == crate::state::ToolActivityMode::Expanded;
        let mut logical_lines: Vec<String> = Vec::new();
        if event.kind == "tool" {
            match state.activity_mode {
                crate::state::ToolActivityMode::Compact => {
                    logical_lines.push(compact_tool_text(event));
                }
                _ => {
                    logical_lines.push(event.text.clone());
                    for line in tool_detail_lines(event, expanded) {
                        logical_lines.push(format!("  {line}"));
                    }
                }
            }
        } else {
            logical_lines.push(event.text.clone());
        }
        // The first wrapped chunk carries the glyph head; continuations
        // indent by the head's cell width so wrapped text aligns under the
        // content, exactly like the TS user-row inset.
        let head_cells = visible_len(&head);
        let inset = " ".repeat(head_cells);
        let content_width = width.saturating_sub(head_cells).max(1);
        let mut wrapped: Vec<String> = Vec::new();
        // Transcript prose wraps at word boundaries exactly like the
        // TypeScript wrap(); wrap_words still hard-breaks an over-wide
        // single word, so long URLs and hashes never overflow.
        for (line_index, line) in logical_lines.iter().enumerate() {
            let chunks = wrap_words(line, content_width, symbols);
            for (chunk_index, chunk) in chunks.iter().enumerate() {
                if line_index == 0 && chunk_index == 0 {
                    wrapped.push(format!("{head}{chunk}"));
                } else {
                    wrapped.push(format!("{inset}{chunk}"));
                }
            }
        }
        let cap = if event.kind == "error" { Some(6) } else { None };
        let total = wrapped.len();
        if let Some(limit) = cap {
            if total > limit {
                wrapped.truncate(limit);
                wrapped.push(format!("… {} more lines", total - limit));
            }
        }
        let head_len = head.len();
        for (index, chunk) in wrapped.iter().enumerate() {
            let mut row = FrameRow::plain(chunk.clone());
            row.source = Some(event.seq);
            if index == 0 {
                let end = head_len.min(chunk.len());
                row.spans.push((0, end, label_style));
            }
            rows.push(row);
        }
        // TS comfortable density: one blank row after every visible event.
        rows.push(FrameRow::plain(String::new()));
    }
    // The answer still streaming is one transient tail row, never a
    // persistent event: the accumulated `message.delta` fragments paint
    // after every settled row and the completion clears them.
    if !state.partial_answer.trim().is_empty() {
        rows.extend(assistant_event_rows(
            None,
            "assistant",
            &state.partial_answer,
            width,
            symbols,
            role_style("assistant", theme),
        ));
        rows.push(FrameRow::plain(String::new()));
    }
    rows
}

/// Lines a thinking block shows before naming the remainder. TS derives a
/// budget from width and terminal height; the rust renderer has no height
/// here, so the bound is a fixed count unless the activity mode is expanded.
const REASONING_LINE_BUDGET: usize = 10;

/// One labeled, bounded thinking block. Mirrors TS addReasoning: content
/// lines are indented two cells, blank lines are dropped, the remainder is
/// named rather than silently cut, and expanded lifts the bound.
fn reasoning_block_rows(
    seq: u64,
    text: &str,
    width: usize,
    symbols: &Symbols,
    theme: UiTheme,
    expanded: bool,
) -> Vec<FrameRow> {
    let content_width = width.saturating_sub(2).max(1);
    let mut content: Vec<String> = Vec::new();
    for line in text.lines() {
        let line = line.trim_end();
        if line.trim().is_empty() {
            continue;
        }
        for chunk in wrap_words(line, content_width, symbols) {
            content.push(format!("  {chunk}"));
        }
    }
    if content.is_empty() {
        return Vec::new();
    }
    let budget = if expanded {
        content.len()
    } else {
        REASONING_LINE_BUDGET.min(content.len())
    };
    let style = role_style("reasoning", theme);
    let mut rows = Vec::with_capacity(budget + 2);
    let mut label = FrameRow::plain(if expanded {
        "~ thinking · expanded".to_string()
    } else {
        "~ thinking".to_string()
    });
    label.source = Some(seq);
    label.spans.push((0, label.text.len(), style));
    rows.push(label);
    for line in &content[..budget] {
        let mut row = FrameRow::plain(line.clone());
        row.source = Some(seq);
        row.spans.push((0, row.text.len(), style));
        rows.push(row);
    }
    if content.len() > budget {
        rows.push(FrameRow::plain(format!(
            "  ... {} more thinking lines",
            content.len() - budget
        )));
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
    /// The visible toast rows, pre-composed by the loop at the terminal
    /// width (toast.rs `toast_stack_rows`). They cost transcript budget
    /// exactly like the TypeScript chatOverlays accounting and paint
    /// right-aligned directly above the composer separator. Empty below
    /// the 60x18 stack gate and whenever the queue is empty.
    pub toast_rows: &'a [crate::toast::ToastRow],
    /// The NIB signal card is open: an ASCII box naming the drawn state
    /// and the signals that decided it replaces the top body rows exactly
    /// like the TypeScript `ui.petCard` overlay, so the composer, the dock
    /// and the frame height never move while it is up.
    pub pet_card_open: bool,
    /// True while no frame-replacing overlay owns the terminal, exactly the
    /// TypeScript `chatBaseVisible` derivation: the pet only ever docks or
    /// perches over the chat base, so an overlay-covered frame never reserves
    /// columns for it.
    pub chat_base_visible: bool,
    /// Open transcript-search input, rendered in the footer with its own
    /// `find>` prompt distinct from the composer.
    pub search: Option<&'a Composer>,
    /// Wire seqs of transcript events matching the active search, rows
    /// carrying one get a gutter marker glyph, never color-only meaning.
    pub search_hits: Option<&'a std::collections::HashSet<u64>>,
    /// The composer is editing a document, where Enter inserts a newline
    /// rather than submitting; the hint row must not claim "send".
    pub editing: bool,
    /// Wire seq of the failed-run error the operator already dismissed with
    /// Escape on this session, exactly the TypeScript dismissedRunError
    /// latch: the transcript keeps the event, only the rail's call to
    /// action goes, and a later error re-raises the rail because its seq
    /// never matches the dismissed one.
    pub dismissed_run_error_seq: Option<u64>,
    /// Color resolution happens at build time so role spans are fixed in the
    /// rows; NO_COLOR therefore costs zero work at paint time.
    pub theme: UiTheme,
    /// Motion tick counter, advanced by the event loop only while a run is
    /// active. Zero in tests and idle sessions, so frames stay deterministic.
    pub motion_frame: u64,
    /// Seconds since the active run started, when the loop tracks one.
    pub run_elapsed_secs: Option<u64>,
}

/// Push a whole-row tone span when the theme actually paints it. A default
/// style means color is off: the row stays spanless so monochrome output is
/// byte-identical to the legacy frame.
fn paint_whole(row: &mut FrameRow, style: Style) {
    if style != Style::default() && !row.text.is_empty() {
        row.spans.push((0, row.text.len(), style));
    }
}

/// Push a tone span over a byte range, clamped to the padded row so a
/// truncated row can never carry a span past its text.
fn paint_range(row: &mut FrameRow, start: usize, end: usize, style: Style) {
    if style == Style::default() {
        return;
    }
    let end = end.min(row.text.len());
    let start = start.min(end);
    if end > start {
        row.spans.push((start, end, style));
    }
}

/// The composer chrome: a three-row rounded box (top rail, one content row,
/// bottom rail) mirroring the TypeScript draft frame. The rail reads
/// `+- label hint ---+` exactly like `composerTopRail` in the TS workspace:
/// label first, hint second, both joined by a single space, then fill up to
/// the closing corner. Hints collapse to their first clause and then drop
/// whole when width runs out, never mid-word. The content row is
/// `| content |` with the interior exactly `columns - 4` cells wide.
fn composer_box_rows(
    columns: usize,
    label: &str,
    hint: &str,
    dock: &str,
    rail_style: Style,
    content_rows: &[Vec<(String, Style)>],
    symbols: &Symbols,
    motion_frame: u64,
    streaming: bool,
    accent_style: Style,
) -> Vec<FrameRow> {
    let glyphs = border_glyphs(symbols);
    let v = glyphs.vertical;
    let h = glyphs.horizontal;
    if columns < 8 {
        // Degenerate width: chrome would eat the whole row, so emit the bare
        // content exactly like the pre-box layout did.
        let line: String = content_rows
            .iter()
            .flat_map(|row| row.iter())
            .map(|(text, _)| text.as_str())
            .collect();
        return vec![FrameRow::plain(pad(&line, columns, symbols))];
    }
    let interior = columns - 4;

    // Top rail. The hint degrades whole-clause-first exactly like the TS
    // `COMPOSER_HINT_FULL_WIDTH` tiering: full text, then first clause, then
    // nothing; the label never clips mid-word because labels here are one
    // or two short words.
    let head = format!("{}{} ", glyphs.top_left, h);
    let head_cells = visible_len(&head);
    let hint_variants: Vec<&str> = if hint.is_empty() {
        Vec::new()
    } else {
        let first_clause = hint.split(" \u{b7} ").next().unwrap_or(hint);
        vec![hint, first_clause, ""]
    };
    let mut rail_label = String::new();
    for candidate in hint_variants {
        let assembled = if candidate.is_empty() {
            label.to_string()
        } else {
            format!("{label} {candidate}")
        };
        // head + assembled + one space + at least one fill glyph + corner
        if head_cells + visible_len(&assembled) + 3 <= columns {
            rail_label = assembled;
            break;
        }
    }
    if rail_label.is_empty() {
        rail_label = fit(label, columns.saturating_sub(head_cells + 3), symbols);
    }
    // The pet dock caption joins the rail exactly the TypeScript slot-ladder
    // way: appended whole after the hint when it fits, dropped whole when it
    // does not - a clipped caption would read as a broken reaction, so the
    // slot never fits partially.
    if !dock.is_empty() {
        let candidate = format!("{rail_label} {dock}");
        if head_cells + visible_len(&candidate) + 3 <= columns {
            rail_label = candidate;
        }
    }
    let fill_cells = columns.saturating_sub(head_cells + visible_len(&rail_label) + 1 + 1);
    let fill = if fill_cells == 0 {
        String::new()
    } else {
        format!(" {}", h.to_string().repeat(fill_cells))
    };
    let mut rail = FrameRow::plain(format!("{head}{rail_label}{fill}{}", glyphs.top_right));
    let label_end = head.len() + label.len().min(rail_label.len());
    let emphasis = if rail_style == Style::default() {
        rail_style
    } else {
        rail_style.add_modifier(Modifier::BOLD)
    };
    paint_range(&mut rail, 0, label_end, emphasis);
    let end = rail.text.len();
    paint_range(&mut rail, label_end, end, rail_style);

    // Content row: `| content...padding |`. Border glyphs ride the rail tone;
    // interior segments keep their own styles, clipped at the fitted length.
    let prefix = format!("{v} ");
    let mut rows_out: Vec<FrameRow> = Vec::new();
    for content in content_rows {
        let mut body = String::new();
        let mut body_spans: Vec<(usize, usize, Style)> = Vec::new();
        for (text, style) in content {
            let start = body.len();
            body.push_str(text);
            if *style != Style::default() && body.len() > start {
                body_spans.push((start, body.len(), *style));
            }
        }
        let fitted = fit(&body, interior, symbols);
        let fitted_len = fitted.len();
        let missing = interior.saturating_sub(visible_len(&fitted));
        let mut row_text = prefix.clone();
        let base = row_text.len();
        row_text.push_str(&fitted);
        row_text.push_str(&" ".repeat(missing));
        let suffix = format!(" {v}");
        let suffix_start = row_text.len();
        row_text.push_str(&suffix);
        let mut row = FrameRow::plain(row_text);
        if rail_style != Style::default() {
            row.spans.push((0, v.len_utf8(), rail_style));
        }
        for (start, end, style) in body_spans {
            if start >= fitted_len {
                break;
            }
            row.spans
                .push((base + start, base + end.min(fitted_len), style));
        }
        if rail_style != Style::default() {
            row.spans.push((
                suffix_start + 1,
                suffix_start + 1 + v.len_utf8(),
                rail_style,
            ));
        }
        rows_out.push(row);
    }

    // Bottom rail: `+-----------+`.
    let mut bottom = FrameRow::plain(format!(
        "{}{}{}",
        glyphs.bottom_left,
        h.to_string().repeat(columns.saturating_sub(2)),
        glyphs.bottom_right
    ));
    paint_whole(&mut bottom, rail_style);
    if streaming {
        // One lit cell travels the bottom rail while the answer streams,
        // exactly the TypeScript composerBottomRail: the cell steps once per
        // COMPOSER_STREAM_FRAMES (8) motion ticks, and the lit position swaps
        // the glyph itself (`=` in ascii, heavy horizontal otherwise) so the
        // rail reads as live even without color. Reduced motion holds the
        // cell at the first position, matching the TS reduced-motion rule,
        // because the harness freezes the frame counter at zero anyway.
        let span = columns.saturating_sub(2);
        if span > 0 {
            let horizontal = h.to_string();
            let lit = if symbols.ascii {
                "=".to_string()
            } else {
                "\u{2501}".to_string()
            };
            let step = motion_frame as usize / 8;
            let lit_index = step % span;
            let mut cells: Vec<String> = vec![horizontal.clone(); span];
            cells[lit_index] = lit.clone();
            bottom.text = format!(
                "{}{}{}",
                glyphs.bottom_left,
                cells.concat(),
                glyphs.bottom_right
            );
            // The horizontal glyphs are all the same byte width within one
            // preset, so the lit cell's byte range is a direct multiple.
            let glyph_bytes = horizontal.len();
            let start_byte = glyphs.bottom_left.len_utf8() + lit_index * glyph_bytes;
            bottom.spans.clear();
            // The painter emits each styled slice. Overlapping the whole
            // rail with the accent would print a second glyph after the corner.
            let end_byte = start_byte + lit.len();
            let end = bottom.text.len();
            paint_range(&mut bottom, 0, start_byte, rail_style);
            paint_range(&mut bottom, start_byte, end_byte, accent_style);
            paint_range(&mut bottom, end_byte, end, rail_style);
        }
    }

    let mut out_rows = vec![rail];
    out_rows.append(&mut rows_out);
    out_rows.push(bottom);
    out_rows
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
    frame_lines_impl(columns, rows, state, options, None, |_, _, offset| offset)
}

#[cfg(test)]
pub fn frame_lines_cached(
    columns: usize,
    rows: usize,
    state: &ClientState,
    options: &FrameOptions,
    cache: &mut MarkdownCache,
) -> Vec<FrameRow> {
    frame_lines_impl(
        columns,
        rows,
        state,
        options,
        Some(cache),
        |_, _, offset| offset,
    )
}

/// The resting field shares the real editor's footprint. Show only that
/// a draft exists until the operator focuses it, never its private contents.
fn resting_prompt(
    width: usize,
    resume: bool,
    symbols: &Symbols,
    theme: UiTheme,
) -> Vec<(String, Style)> {
    let accent = theme.style(Tone::Accent);
    let marker = if symbols.ascii { "> " } else { "› " };
    let label = if resume {
        "Resume draft"
    } else {
        "Message NOMO"
    };
    let action = "Enter";
    let room = width.saturating_sub(visible_len(action));
    if room < visible_len(marker) + 1 {
        return vec![("Enter".to_string(), accent)];
    }
    let body = pad(label, room - visible_len(marker) - 1, symbols);
    vec![
        (marker.to_string(), accent),
        (format!("{body} "), theme.style(Tone::Fg)),
        (action.to_string(), accent),
    ]
}

pub(crate) fn frame_lines_impl(
    columns: usize,
    rows: usize,
    state: &ClientState,
    options: &FrameOptions,
    cache: Option<&mut MarkdownCache>,
    project: impl FnOnce(&[FrameRow], usize, usize) -> usize,
) -> Vec<FrameRow> {
    let terminal_columns = columns.max(1);
    let margin_x = chat_panel_margin_x(terminal_columns);
    let margin_y = chat_panel_margin_y(rows);
    // Row construction happens at the inner panel width; every geometry
    // function keeps the terminal dimensions and applies the margin itself,
    // so paint, scroll math and hit-tests cannot drift apart.
    let columns = terminal_columns.saturating_sub(2 * margin_x).max(1);
    let symbols = options.symbols;
    // The right-edge rail is gone: the transcript owns the whole text zone.
    let body_width = transcript_width(terminal_columns).max(1);
    let composer = options.composer;
    let brand_rows = brand_extra_rows(terminal_columns, rows);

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
            "session {} {}",
            state.session_label(&state.session_id),
            session_label
        )
    } else {
        "no active session".to_string()
    };

    let mut out: Vec<FrameRow> = Vec::with_capacity(rows);
    // The wordmark shares the original six-row budget with mouse and scroll geometry.
    if brand_rows != 0 {
        for mut tile_row in studio::banner(columns, symbols, options.theme, options.motion_frame) {
            tile_row = pad_rich(&tile_row, columns, symbols);
            out.push(tile_row);
        }
    }
    // Header: the brand carries the accent tone, the mode a semantic pill,
    // the facts stay muted. Width-tiered by priority: brand, mode and model
    // are always present; status, theme and the session position join only
    // when they fit, so the essential facts never vanish first. In
    // monochrome mode every style is default and the row is spanless, so
    // NO_COLOR output is byte-identical to the legacy frame.
    // The wordmark yields to the tall tile grid: repeating `NOMO` under the
    // lattice would be the same fact twice, so the facts row starts at the
    // mode pill whenever the brand rows are on the frame.
    let brand = if brand_rows != 0 { "" } else { " NOMO live" };
    let mode_word = state.mode.word().to_uppercase();
    let mode_tone = match state.mode {
        crate::state::Mode::Normal => Tone::Muted,
        crate::state::Mode::Accept => Tone::Success,
        crate::state::Mode::Plan => Tone::Warning,
    };
    let mode_style = if matches!(state.mode, crate::state::Mode::Normal) {
        options.theme.style(Tone::Muted)
    } else {
        options.theme.styled(mode_tone, Modifier::BOLD)
    };
    let mut segments: Vec<(String, Style)> = if brand.is_empty() {
        vec![(format!(" {mode_word}"), mode_style)]
    } else {
        vec![
            (brand.to_string(), options.theme.style(Tone::Accent)),
            (" \u{b7} ".to_string(), options.theme.style(Tone::Muted)),
            (mode_word.clone(), mode_style),
        ]
    };
    let mut used = if brand.is_empty() {
        visible_len(&mode_word) + 1
    } else {
        visible_len(brand) + 3 + visible_len(&mode_word)
    };
    let separator = " · ";
    // At very narrow widths the "model" word costs the id its last cells:
    // drop the label, keep the full id, so the active model never vanishes.
    let model_glyph = crate::icons::panel_icon("models", symbols);
    // The glyph carries the meaning now, so the word 'model' never prints:
    // the tail is the icon plus the bare id at every width, the same
    // density the narrow tier always had.
    let tail = format!(
        "{separator}{model_glyph} {}",
        if state.model.is_empty() {
            "no model"
        } else {
            state.model.as_str()
        }
    );
    let tail_width = visible_len(&tail);
    // Facts join by priority, but never repeat each other: with no active
    // session the status word is the `no-session` fallback, which the
    // display label already says in operator language, so the status fact
    // skips itself rather than doubling the same fact in one row.
    let sessionless = !state.has_active_session();
    let status_glyph = crate::icons::status_icon(&state.status, symbols);
    // With no active session the status word is the `no-session` fallback,
    // which the display label already says in operator language, so the
    // status fact skips itself rather than doubling the same fact in one
    // row. The comparison keys on the raw status, never the formatted
    // fact: the icon prefix would defeat the equality either way.
    let status_fact = if state.status.is_empty() || (sessionless && state.status == "no-session") {
        None
    } else {
        Some(format!("{status_glyph} {}", state.status))
    };
    let mut fact_list: Vec<(String, Tone)> = Vec::new();
    if let Some(fact) = status_fact {
        fact_list.push((fact, Tone::Muted));
    }
    fact_list.push((display_label.clone(), Tone::Muted));
    fact_list.push((format!("theme {}", options.theme.name.id()), Tone::Muted));
    for (fact, tone) in fact_list {
        let addition = format!("{separator}{fact}");
        let addition_width = visible_len(&addition);
        if used + addition_width + tail_width > columns {
            continue;
        }
        segments.push((addition, options.theme.style(tone)));
        used += addition_width;
    }
    segments.push((tail, options.theme.style(Tone::Muted)));
    let header = pad_rich(
        &styled_segments(
            &segments
                .iter()
                .map(|(text, style)| (text.as_str(), *style))
                .collect::<Vec<_>>(),
        ),
        columns,
        symbols,
    );
    out.push(header);
    // The full header participates in pet placement. Only rewrite the
    // hints later if actual body space rules out slash completion.
    let slash_draft = composer.is_some_and(|buffer| buffer.text.trim_start().starts_with('/'));
    let running_escape = state.has_active_session()
        && state.status == "running"
        && options.chat_base_visible
        && options.search.is_none()
        && !options.editing;
    let mut hint_context = HintContext {
        running: matches!(state.status.as_str(), "running" | "queued"),
        escape_stops: running_escape && !slash_draft,
        slash_too_tight: false,
        pending_approvals: state.pending_approvals().len(),
        composer: composer.is_some(),
        editing: options.editing,
        search: options.search.is_some(),
        activity_hidden: state.hide_tool_activity,
    };
    let hint_row = |context| {
        let (hints, spans) = global_hints_styled(columns, context, options.theme);
        let mut row = FrameRow::plain(pad(&format!(" {hints}"), columns, symbols));
        for (start, end, style) in spans {
            paint_range(&mut row, start + 1, end + 1, style);
        }
        row
    };
    let hint_index = out.len();
    out.push(hint_row(hint_context));

    // Reuse the activity rows before the first prompt. The viewport,
    // scroll positions and hit targets must not jump when a session opens.
    let first_prompt = sessionless
        && state.connected
        && state.status == "no-session"
        && state.transcript.is_empty()
        && state.partial_answer.is_empty()
        && hint_context.pending_approvals == 0
        && options.chat_base_visible
        && !options.editing
        && options.search.is_none();
    if first_prompt {
        let theme = options.theme;
        let heading = if theme.color {
            theme.styled(Tone::Fg, Modifier::BOLD)
        } else {
            Style::default()
        };
        let key = theme.style(Tone::Accent);
        let text = theme.style(Tone::Fg);
        let (title, first, action, next, second) = match composer {
            Some(buffer) if buffer.text.trim_start().starts_with('/') => {
                ("Commands", "Tab", "Complete", "Enter", "Run")
            }
            Some(buffer) if buffer.text.is_empty() => {
                ("Start a conversation", "Enter", "Send", "Esc", "Navigate")
            }
            Some(_) => ("Your first prompt", "Ctrl+J", "New line", "Esc", "Close"),
            None => (
                "Start a conversation",
                "Enter",
                "Chat",
                "Ctrl+P",
                "Commands",
            ),
        };
        let actions = [
            ("  ", text),
            (first, key),
            ("  ", text),
            (action, text),
            ("    ", text),
            (next, key),
            ("  ", text),
            (second, text),
        ];
        // Below the 40-column tier, drop the secondary action as a unit.
        let steps = if actions.iter().map(|(s, _)| visible_len(s)).sum::<usize>() <= columns {
            styled_segments(&actions)
        } else {
            styled_segments(&actions[..4])
        };
        let label = styled_segments(&[("  ", text), (title, heading)]);
        if activity_rows(rows) == 3 {
            out.push(FrameRow::plain(" ".repeat(columns)));
        }
        out.push(pad_rich(&label, columns, symbols));
        if activity_rows(rows) >= 2 {
            out.push(pad_rich(&steps, columns, symbols));
        }
    } else {
        // Chat activity strip (r41): strip, summary and legend rows above the
        // transcript exactly like TS renderActivity atop the chat tab. The
        // strip width follows the transcript body width minus the gutter, so
        // marks line up with the rows they summarize. The strip carries the
        // rule tone, its sentences stay muted.
        if activity_rows(rows) >= 2 {
            let mut strip = FrameRow::plain(pad(
                &format!(
                    "  {}",
                    activity_strip_row(&state.transcript, body_width, symbols.ascii)
                ),
                columns,
                symbols,
            ));
            paint_whole(&mut strip, options.theme.style(Tone::Rule));
            out.push(strip);
        }
        let mut summary = FrameRow::plain(pad(
            &format!("  {}", activity_summary_row(&state.transcript)),
            columns,
            symbols,
        ));
        paint_whole(&mut summary, options.theme.style(Tone::Muted));
        out.push(summary);
        if activity_rows(rows) == 3 {
            let mut legend = FrameRow::plain(pad(
                &format!("  {}", activity_legend_row(symbols.ascii)),
                columns,
                symbols,
            ));
            paint_whole(&mut legend, options.theme.style(Tone::Muted));
            out.push(legend);
        }
    }

    // The pet placement is decided once per frame, before the budget: the
    // bubble's row count feeds the same composer chrome accounting the
    // TypeScript frame uses, so the decision has to precede the viewport
    // cut. The header rows sit in `out` padded already, so the occupancy
    // measure reads content, never padding - exactly the TypeScript measure
    // of the unpadded header strings.
    let header_occupancy = out
        .iter()
        .take(6)
        .map(|row| UnicodeWidthStr::width(row.text.trim_end()))
        .max()
        .unwrap_or(0);
    let signal = pet_signal(state);
    let pet_state = crate::pet::pet_state_from(&signal, state.status.as_str());
    // Exactly the TypeScript workspace frame derivation: the pet docks at
    // the composer rail when the placement allows it and the terminal has
    // the room, and only the undocked remainder can perch or shrink into the
    // header. A normalized state makes `Off` and disabled the same fact, so
    // `pet_docked` never fires for a hidden pet.
    let pet_docked_now = crate::pet::pet_docked(
        state.pet_placement,
        columns,
        rows,
        options.chat_base_visible,
    ) && state.pet_enabled;
    let pet_dock_caption_visible = pet_docked_now;
    let pet_place = crate::pet::pet_layout(
        columns,
        rows,
        header_occupancy,
        pet_state,
        options.chat_base_visible && state.pet_enabled && !pet_docked_now,
    );
    // The newest visible tool event names the reaction verb, exactly the
    // TypeScript petToolName read; the provider stays empty because the wire
    // carries no preset name, documented honestly at the dock caption.
    let pet_tool_name = state.transcript.iter().rev().find_map(|event| {
        if event.wire_type.starts_with("tool.") {
            event
                .payload
                .as_ref()
                .and_then(|payload| payload.get("tool"))
                .and_then(|value| value.as_str())
        } else {
            None
        }
    });
    let mut pet_bubble_rows = crate::pet::composer_pet_bubble(crate::pet::ComposerPetBubbleInput {
        state: pet_state,
        context: crate::pet::PetContext {
            tool: pet_tool_name,
            provider: None,
        },
        width: columns,
        height: rows,
        enabled: state.pet_enabled
            && (pet_dock_caption_visible || pet_place.kind == crate::pet::PetLayoutKind::Mini),
        approval: !state.pending_approvals().is_empty(),
        // The Rust overlays replace the frame rather than row-sharing
        // with it, so a review never needs the bubble rows held back
        // here the way the TypeScript confirmation gate does.
        confirmation: false,
    });

    // The composer draft content rows beyond the first steal transcript
    // rows, so the budget accounts for them before the viewport is cut.
    let draft_rows = composer.map_or(1, |buffer| {
        composer_draft_rows(&buffer.text, terminal_columns, rows)
    });
    // Every overlay band row - the notice band plus each visible toast row -
    // costs exactly one transcript row, exactly the TypeScript chatOverlays
    // accounting where shownToastRows and the notice band both come out of
    // availableBodyRows.
    let band_rows = usize::from(options.notice.is_some()) + options.toast_rows.len();
    let base_budget =
        body_budget_with_bands_and_draft(terminal_columns, rows, band_rows, draft_rows);

    // Body viewport over the wrapped transcript. Rich lines carry markdown
    // and role spans; scroll math uses the same rows the renderer draws, so
    // viewport geometry can never disagree with what is painted.
    let lines = match cache {
        Some(cache) => {
            transcript_rich_lines_cached(state, body_width, symbols, options.theme, cache)
        }
        None => transcript_rich_lines(state, body_width, symbols, options.theme),
    };
    // Keep an expanded leading tool card on its established page size.
    // The dock caption keeps the reaction when the bubble would cost space.
    let with_bubble = base_budget.saturating_sub(pet_bubble_rows.len()).max(1);
    let budget = if with_bubble < base_budget
        && lines.len() > with_bubble
        && state.activity_mode != crate::state::ToolActivityMode::Compact
        && lines
            .first()
            .and_then(|line| line.source)
            .and_then(|seq| state.transcript.iter().find(|event| event.seq == seq))
            .is_some_and(|event| event.kind == "tool")
    {
        pet_bubble_rows.clear();
        base_budget
    } else {
        with_bubble
    };
    let max_scroll = lines.len().saturating_sub(budget);
    let clamped_scroll = project(&lines, budget, options.scroll).min(max_scroll);
    let start = lines.len().saturating_sub(budget + clamped_scroll);
    let end = (start + budget).min(lines.len());
    let mut body: Vec<FrameRow> = if lines.is_empty() {
        let mut empty = vec![FrameRow::plain(if state.connected {
            if state.has_active_session() {
                "no transcript rows yet".to_string()
            } else {
                String::new()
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

    if first_prompt
        && composer.is_none_or(|b| b.text.is_empty())
        && lines.is_empty()
        && !options.pet_card_open
    {
        studio::launch(
            &mut body,
            body_width,
            options.theme,
            symbols,
            options.motion_frame,
        );
    }
    let mut previous = None;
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
        let mut indented =
            if !hit && line.source.is_some() && !symbols.ascii && !line.text.trim().is_empty() {
                let marker = if previous == line.source {
                    "│ "
                } else {
                    "╭ "
                };
                let mut item = prefix_rich(marker, line);
                let tint = options.theme.style(if previous == item.source {
                    Tone::Border
                } else {
                    Tone::Info
                });
                if tint != Style::default() {
                    item.spans.insert(0, (0, marker.len(), tint));
                }
                item
            } else {
                prefix_rich(&gutter, line)
            };
        previous = indented.source;
        if !matches!(indented.overlay_role, OverlayRole::Launch(..)) {
            indented.overlay_role = OverlayRole::Body;
        }
        out.push(pad_rich(&indented, columns, symbols));
    }

    // The NIB signal card overlays the top body rows exactly like the
    // TypeScript ui.petCard surface: an ASCII box titled with the key that
    // closes it, replacing rows rather than inserting them, so the composer,
    // the dock and the frame height never move while it is open. The box
    // width is the narrowed transcript text width exactly like the TS
    // bodyTextWidth, and the content is the two-line honest signal report -
    // what the wire said, never a clock or a made-up figure.
    if options.pet_card_open {
        let card_content = crate::pet::pet_card_lines(pet_state, &signal, state.status.as_str());
        let card = crate::pet::ascii_box("NIB  Alt+Shift+N close", &card_content, body_width);
        let body_start = body_top(terminal_columns, rows) - chat_panel_margin_y(rows);
        for (index, card_row) in card.iter().enumerate() {
            let out_index = body_start + index;
            if out_index >= out.len() {
                break;
            }
            out[out_index] = FrameRow::plain(pad(card_row, columns, symbols));
        }
    }

    if slash_draft && (terminal_columns < 24 || rows < 12 || slash_body(&out).len() < 2) {
        hint_context.slash_too_tight = true;
        hint_context.escape_stops = running_escape;
        out[hint_index] = hint_row(hint_context);
    }

    // The transient toast stack: right-aligned rows directly above the
    // composer separator, exactly the TypeScript placement ("a right
    // aligned stack just above the composer, where the operator is already
    // looking"). The rows arrive pre-composed from the loop at exactly
    // toast_stack_width cells; right-aligning them inside the panel is the
    // renderer's job (the toast.rs divergence note). Each row paints in
    // its own tone, foreground only - the bracketed [INFO] word already
    // carries the meaning, color is decoration. The budget already paid
    // for every one of these rows, so the frame total stays invariant.
    for (index, toast) in options.toast_rows.iter().enumerate() {
        let lead = columns.saturating_sub(visible_len(&toast.text));
        let mut row = FrameRow::plain(pad(
            &format!("{}{}", " ".repeat(lead), toast.text),
            columns,
            symbols,
        ));
        row.overlay_role = OverlayRole::Toast(index);
        paint_whole(&mut row, options.theme.style(toast.tone));
        out.push(row);
    }
    // The NIB bubble rows sit inside the composer chrome directly above it,
    // exactly the TypeScript ordering where the bubble is the last chrome
    // before the draft frame: below the toast overlay rows, above the
    // separator. They arrive pre-wrapped and right-aligned from the pet
    // module at the panel width, the budget already paid for every row,
    // and an idle pet never prints one, so the rows are never furniture.
    // A notice can take the last nominal body row while the viewport still
    // paints its one-row floor. Yield the divider and, if docked, the
    // redundant done bubble. With the pet disabled only the divider costs
    // a row. Preserve the draft, body projection and overlay hit targets.
    let pending = state.pending_approvals();
    let yield_notice_chrome = base_budget == 0
        && budget == 1
        && options
            .notice
            .is_some_and(|notice| !notice.trim().is_empty())
        && options.toast_rows.is_empty()
        && options.chat_base_visible
        && !options.pet_card_open
        && options.search.is_none()
        && options.search_hits.is_none_or(|hits| hits.is_empty())
        && !options.editing
        && composer.is_some()
        && !slash_draft
        && state.status == "idle"
        && pet_state == crate::pet::PetState::Done
        && ((pet_dock_caption_visible && pet_bubble_rows.len() == 1)
            || (!state.pet_enabled
                && pet_bubble_rows.is_empty()
                && pending.is_empty()
                && composer_chrome_rows(rows) == 3
                && columns >= 8))
        && body_budget_with_bands_and_draft(terminal_columns, rows, 0, draft_rows) == 1;
    if !yield_notice_chrome {
        for bubble in &pet_bubble_rows {
            let mut row = FrameRow::plain(pad(bubble, columns, symbols));
            paint_whole(&mut row, options.theme.style(Tone::Muted));
            out.push(row);
        }
    }

    // A one-row transcript floor may spend the separator on NIB. Count only
    // the bubble left after tool protection.
    let bubble_replaces_separator =
        !pet_bubble_rows.is_empty() && budget + pet_bubble_rows.len() == base_budget + 1;
    if !yield_notice_chrome
        && !band_replaces_separator(rows, band_rows)
        && !bubble_replaces_separator
    {
        let rule = border_glyphs(symbols).horizontal;
        let mut separator = FrameRow::plain(pad(
            &format!(" {}", rule.to_string().repeat(columns.saturating_sub(2))),
            columns,
            symbols,
        ));
        paint_whole(&mut separator, options.theme.style(Tone::Rule));
        if composer.is_some() && !run_active(state) && pending.is_empty() {
            separator = FrameRow::plain(" ".repeat(columns));
        }
        out.push(separator);
    }

    // Footer rows.
    // The composer rides a three-row rounded box exactly like the TS draft
    // frame: the rail names the mode and the key hints, the content row
    // carries exactly one thing - the search input, the composer draft, the
    // approval band or the ambient facts line. Notices never ride this row
    // anymore - they have their own band below, mirroring the TS chat notice
    // band, so an asynchronous outcome (clipboard copy, undo, recovery) is
    // visible even while the composer is open.
    // Contextual draft hints, exactly the TypeScript `composerHint` state
    // ladder (workspace.ts): a pending approval outranks the failure, the
    // failure outranks the live run, the run outranks the slash affordance.
    // Width-tiered at the TS COMPOSER_HINT_FULL_WIDTH of 56 columns: the
    // narrow rail keeps only the first clause. The width here is the inner
    // band width rather than the TypeScript terminal width, a documented
    // approximation - the band is the surface the hint must fit.
    let draft_hint: String = {
        let wide = columns > 56;
        if !pending.is_empty() {
            if wide {
                "/approvals to review".to_string()
            } else {
                "/approvals".to_string()
            }
        } else if state.status == "queued" {
            "/stop queued run".to_string()
        } else if state.status == "failed" {
            "Esc dismiss".to_string()
        } else if run_active(state) {
            if wide {
                "Esc stop \u{b7} Ctrl+O detail".to_string()
            } else {
                "Esc stop".to_string()
            }
        } else if slash_draft {
            if hint_context.slash_too_tight {
                if composer.is_some_and(|buffer| buffer.text.trim() == "/") {
                    "Type a command".to_string()
                } else {
                    "Enter run".to_string()
                }
            } else if wide {
                "Tab complete \u{b7} Enter run".to_string()
            } else {
                "Tab complete".to_string()
            }
        } else if wide {
            "Enter send \u{b7} Ctrl+J new line".to_string()
        } else {
            "Enter send".to_string()
        }
    };
    let failed_row = failed_run_rail_row(state, options.dismissed_run_error_seq);
    let compact_alerts = composer_chrome_rows(rows) == 1 && options.chat_base_visible;
    let resting = options.chat_base_visible
        && composer.is_none()
        && options.search.is_none()
        && !options.editing
        && pending.is_empty()
        && failed_row.is_none();
    let (label, hint, rail_tone, content_text, content_tone): (
        &str,
        &str,
        Tone,
        String,
        Option<Tone>,
    ) = match (composer, options.search) {
        (_, Some(buffer)) => (
            "Find",
            "Enter search \u{b7} Esc close",
            Tone::Accent,
            buffer.display(symbols),
            None,
        ),
        (Some(buffer), None) => (
            "Draft",
            draft_hint.as_str(),
            // The rail chrome follows the TypeScript composerRailTone
            // ordering even while the draft owns the content rows: an
            // unanswered approval outranks a failed run, a failed run
            // outranks the focus accent. Words carry the same facts in
            // the strip chips and the band, so the tone is never the
            // only signal.
            if !pending.is_empty() {
                Tone::Warning
            } else if failed_row.is_some() {
                Tone::Error
            } else {
                Tone::Accent
            },
            buffer.display(symbols),
            None,
        ),
        (None, None) => {
            if let Some(first) = pending.first() {
                let count = pending.len();
                let total = state.approvals.len().max(count);
                let pulse = crate::motion::approval_pulse(
                    crate::motion::Motion::new(options.motion_frame, true, false),
                    symbols,
                );
                let band = format!(
                    "{pulse} approval pending: {} ({count}/{total}) · a approve · d deny",
                    first.tool,
                );
                // Lowercase a decides immediately. Spell out Shift for
                // the review-only route when the decision keys cannot fit.
                let text = if compact_alerts && visible_len(&band) > columns {
                    compact_alert_row(
                        &format!("Approval {count}/{total} {}", first.tool),
                        "Shift+A review",
                        columns,
                        symbols,
                    )
                } else {
                    band
                };
                (
                    "Approval",
                    "a approve \u{b7} d deny",
                    Tone::Warning,
                    text,
                    Some(Tone::Warning),
                )
            } else if let Some(failed) = failed_row {
                let message = crate::rail::sanitize_text(&failed.text)
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ");
                let hint = "Esc dismiss";
                let text = if compact_alerts {
                    compact_alert_row(&format!("Error: {message}"), hint, columns, symbols)
                } else {
                    format!("! {message}")
                };
                ("Error", hint, Tone::Error, text, Some(Tone::Error))
            } else {
                (
                    "Draft",
                    "",
                    Tone::Muted,
                    // The idle box carries run facts in its rail, not
                    // inside the input. Omit empty telemetry at startup.
                    if state.run_tokens == 0 && state.latest_seq == 0 {
                        String::new()
                    } else {
                        format!(
                            "{} tokens \u{b7} seq {}",
                            state.run_tokens, state.latest_seq
                        )
                    },
                    Some(Tone::Muted),
                )
            }
        }
    };
    // While a run is active the rail names the live phase, exactly the
    // TypeScript `Draft phase...` label; motion dots advance on the tick.
    let label_owned: String = if composer.is_some() && run_active(state) {
        let phase = run_phase(state).unwrap_or_else(|| state.status.clone());
        format!("{label} {phase}{}", motion_dots(options.motion_frame))
    } else {
        label.to_string()
    };
    let label = label_owned.as_str();
    let content_style = content_tone.map_or(Style::default(), |tone| options.theme.style(tone));
    // Multi-row drafts wrap at the interior width. Approval bands and the
    // facts row stay single-row.
    let boxed = composer_chrome_rows(rows) == 3 && columns >= 8;
    let mut content_rows: Vec<Vec<(String, Style)>> = Vec::new();
    if let Some(buffer) = composer {
        if composer_chrome_rows(rows) == 3 {
            let text_width = columns.saturating_sub(4).max(1);
            // The painted caret travels through the wrap with the draft.
            // Its visual position can differ from the editor byte offset.
            // The glyph itself is the TS typeCursor blink (workspace.ts
            // :15174, `typeCursor(editing, motion)`): both frames are one
            // cell wide, so - exactly like TypeScript - the animation can
            // never alter the wrap. Editing is true here because this
            // branch only runs with an open composer, and the rust frame
            // counter is already gated upstream by NOMO_TUI_MOTION=0, so
            // Motion::enabled stays true exactly like the status strip.
            let caret_motion = crate::motion::Motion::new(options.motion_frame, true, false);
            let caret_glyph = crate::motion::type_cursor(true, caret_motion, symbols)
                .chars()
                .next()
                .unwrap_or(symbols.cursor);
            let mut marked = buffer.text.clone();
            let cursor = boxed_draft_paint_cursor(&marked, buffer.cursor.min(marked.len()));
            // A Markdown table, identifier or pasted bar can contain the
            // blinking glyph. Wrapping drops whitespace but never reorders
            // these glyphs, so follow the inserted occurrence, not the first.
            let preceding = marked[..cursor].matches(caret_glyph).count();
            marked.insert(cursor, caret_glyph);
            let lines = wrap_draft_lines(&marked, text_width);
            let cursor_line = lines
                .iter()
                .enumerate()
                .flat_map(|(index, line)| line.matches(caret_glyph).map(move |_| index))
                .nth(preceding)
                .unwrap_or(0);
            // Center a fitting draft as a block. For overflow, follow the
            // caret but stop at either edge before padding displaces text.
            let height = draft_rows.max(1);
            let start = cursor_line.saturating_sub(height / 2);
            let (start, top_padding) = if boxed {
                (
                    start.min(lines.len().saturating_sub(height)),
                    height.saturating_sub(lines.len()) / 2,
                )
            } else {
                // Very narrow terminals flatten the old caret window into one row.
                (start, (height / 2).saturating_sub(cursor_line))
            };
            for row_index in 0..height {
                let line_text = row_index
                    .checked_sub(top_padding)
                    .and_then(|offset| lines.get(start + offset))
                    .map_or("", String::as_str);
                let line_text: String = line_text
                    .chars()
                    .map(|ch| {
                        if ch == caret_glyph {
                            ch
                        } else {
                            sanitize(ch, symbols)
                        }
                    })
                    .collect();
                if line_text == caret_glyph.to_string()
                    && buffer.text.is_empty()
                    && text_width >= 34
                    && !options.editing
                {
                    content_rows.push(vec![
                        (line_text, options.theme.style(Tone::Accent)),
                        (
                            "  Write a message or type /".into(),
                            options.theme.style(Tone::Muted),
                        ),
                    ]);
                } else if row_index
                    .checked_sub(top_padding)
                    .map(|offset| start + offset)
                    == Some(cursor_line)
                {
                    // Locate the inserted cursor, including literal block glyphs in the draft.
                    let earlier = lines[..cursor_line]
                        .iter()
                        .map(|line| line.matches(caret_glyph).count())
                        .sum::<usize>();
                    if let Some((at, _)) = line_text
                        .match_indices(caret_glyph)
                        .nth(preceding.saturating_sub(earlier))
                    {
                        let after = at + caret_glyph.len_utf8();
                        let lead = if slash_draft && cursor_line == 0 {
                            options.theme.style(Tone::Info)
                        } else {
                            content_style
                        };
                        content_rows.push(vec![
                            (line_text[..at].to_string(), lead),
                            (
                                line_text[at..after].to_string(),
                                options.theme.style(Tone::Accent),
                            ),
                            (line_text[after..].to_string(), content_style),
                        ]);
                    } else {
                        content_rows.push(vec![(line_text, content_style)]);
                    }
                } else {
                    content_rows.push(vec![(line_text, content_style)]);
                }
            }
        }
    }
    let prompt_row = out.len() + usize::from(boxed);
    if resting {
        let width = if boxed { columns - 4 } else { columns };
        content_rows.push(resting_prompt(
            width,
            state.has_prompt_draft,
            symbols,
            options.theme,
        ));
    } else if content_rows.is_empty() {
        content_rows.push(vec![(content_text.clone(), content_style)]);
    }
    if composer_chrome_rows(rows) == 3 {
        // The pet docks in the composer rail exactly the TypeScript default
        // (`placement` auto): an eligible terminal hosts the dock caption
        // here and the header perch stays empty, a small terminal keeps the
        // perch or the mini instead. The tool name comes from the newest
        // real tool event, never invented; the provider chip stays empty
        // because the wire carries no preset name, documented honestly.
        // The dock caption reads the one pet derivation every surface
        // shares, computed once before the budget: same state, same tool
        // fact, same docked decision as the bubble and the perch.
        let dock_caption = if pet_dock_caption_visible {
            crate::pet::composer_pet_dock_caption(
                pet_state,
                crate::pet::PetContext {
                    tool: pet_tool_name,
                    provider: None,
                },
                (columns / 3).max(12),
                symbols.ascii,
            )
        } else {
            String::new()
        };
        out.extend(composer_box_rows(
            columns,
            label,
            if resting { &content_text } else { hint },
            &dock_caption,
            options.theme.style(rail_tone),
            &content_rows,
            symbols,
            options.motion_frame,
            run_active(state),
            options.theme.style(Tone::Accent),
        ));
        if let Some(buffer) = composer.filter(|_| {
            boxed
                && options.search.is_none()
                && !run_active(state)
                && pending.is_empty()
                && failed_row.is_none()
        }) {
            if let Some(bottom) = out.last_mut() {
                *bottom = studio::draft_bar(
                    columns,
                    buffer,
                    symbols,
                    options.theme,
                    options.motion_frame,
                );
            }
        }
    } else if resting {
        let segments: Vec<_> = content_rows[0]
            .iter()
            .map(|(text, style)| (text.as_str(), *style))
            .collect();
        out.push(styled_segments(&segments));
    } else {
        // Small-terminal tier: the box would eat the transcript, so the
        // composer collapses to its single content line. Without the rail
        // the row needs its own mode marker; the approval band is a warning
        // sentence that already names itself.
        let prefix = if content_tone == Some(Tone::Warning) {
            ""
        } else if composer.is_some() || options.search.is_some() {
            "\u{203a} "
        } else {
            ""
        };
        let (prefix, content_text) = match composer {
            Some(buffer)
                if options.chat_base_visible
                    && options.search.is_none()
                    && !options.editing
                    && pending.is_empty()
                    && failed_row.is_none()
                    && (!slash_draft || buffer.caret_in_slash_argument()) =>
            {
                let prefix = if columns > visible_len(prefix) {
                    prefix
                } else {
                    ""
                };
                let room = columns.saturating_sub(visible_len(prefix));
                (prefix, buffer.compact_view(&content_text, room, symbols))
            }
            _ => (prefix, content_text.as_str()),
        };
        let mut row = FrameRow::plain(format!("{prefix}{content_text}"));
        if content_style != Style::default() {
            row.spans
                .push((prefix.len(), row.text.len(), content_style));
        }
        out.push(pad_rich(&row, columns, symbols));
    }

    if resting {
        out[prompt_row].prompt_target = true;
    }

    // The status strip keeps its dim modifier in draw_lines; the theme adds
    // the muted foreground on top when color is on.
    // Scrolled-up position joins the strip exactly the TypeScript
    // `History a-b/c` way: present only off-bottom, gone when following.
    let mut strip_text = if hint_context.escape_stops {
        status_strip_layout(
            state,
            symbols,
            options.motion_frame,
            options.run_elapsed_secs,
            Some(columns.saturating_sub(1)),
        )
        .0
    } else {
        status_strip(
            state,
            symbols,
            options.motion_frame,
            options.run_elapsed_secs,
        )
    };
    if clamped_scroll > 0 && !lines.is_empty() {
        strip_text.push_str(&format!(" · History {}-{}/{}", start + 1, end, lines.len()));
    }
    let mut status_cell = FrameRow::plain(pad(&format!(" {strip_text}"), columns, symbols));
    paint_whole(&mut status_cell, options.theme.style(Tone::Muted));
    out.push(status_cell);

    // The notice band: one row, present exactly when a notice exists. The
    // transcript budget already paid for it, so the total row count is
    // invariant. TS parity: the band sits between the transcript separator
    // and the composer row in TS; here it is the last row, directly under
    // the status strip - a placement difference that keeps the two
    // fixed footer rows in their established positions.
    // Divergence from the TypeScript toast stack, documented honestly: the
    // TS hosts up to three right-aligned toasts with per-tone icons, a life
    // bar and a close glyph, sticky for danger/pending. Here the band is a
    // single expiring notice - the expiry, the 4s TTL and the idle-time
    // repaint all match exactly, the stacking and the chrome do not yet.

    if let Some(notice) = options.notice {
        let mut band = FrameRow::plain(pad(&format!(" {}", notice), columns, symbols));
        paint_whole(&mut band, options.theme.style(Tone::Info));
        out.push(band);
    }

    let content_rows = rows.saturating_sub(margin_y);
    while out.len() < content_rows {
        out.push(FrameRow::plain(" ".repeat(columns)));
    }
    out.truncate(content_rows);

    // The pet perches at the right edge of the header rows exactly the
    // TypeScript petLayout: the full silhouette where the terminal has the
    // room, the one-line mini where only that fits, hidden everywhere else.
    // The placement was decided once before the budget, so the perch, the
    // dock caption and the bubble can never disagree about where NIB is.
    let accent = options.theme.style(Tone::Accent);
    match pet_place.kind {
        crate::pet::PetLayoutKind::Perch => {
            let pet_rows = crate::pet::render_pet_rows(
                pet_state,
                pet_place.width,
                options.motion_frame,
                symbols.ascii,
            );
            for (index, pet_line) in pet_rows.iter().enumerate() {
                if let Some(row) = out.get_mut(index) {
                    attach_pet_row(row, pet_line, columns, symbols, accent);
                }
            }
        }
        crate::pet::PetLayoutKind::Mini => {
            let mini = crate::pet::render_pet_mini(pet_state, options.motion_frame, symbols.ascii);
            if let Some(row) = out.get_mut(0) {
                attach_pet_row(row, &mini, columns, symbols, accent);
            }
        }
        crate::pet::PetLayoutKind::Hidden => {}
    }

    let mut frame: Vec<FrameRow> = (0..margin_y)
        .map(|_| FrameRow::plain(" ".repeat(terminal_columns)))
        .collect();
    frame.extend(out.into_iter().map(|line| {
        let mut line = pad_rich(&line, columns, symbols);
        inset_row(&mut line, margin_x);
        line
    }));
    frame
}

// ---------------------------------------------------------------------------
// Styled painting
// ---------------------------------------------------------------------------

pub fn role_style(kind: &str, theme: UiTheme) -> Style {
    let tone = match kind {
        "assistant" => Tone::Success,
        "user" => Tone::User,
        "tool" => Tone::Warning,
        "error" => Tone::Error,
        "usage" => Tone::Info,
        "reasoning" => Tone::Fg,
        _ => Tone::Fg,
    };
    let mut style = theme.style(tone);
    match kind {
        "assistant" | "user" | "error" => style = style.add_modifier(Modifier::BOLD),
        "tool" | "usage" | "reasoning" => style = style.add_modifier(Modifier::DIM),
        _ => {}
    }
    style
}

/// Paint semantic role labels without changing the emitted text. Only the
/// first role token of a row is styled; continuation text stays unstyled so
/// user-authored content is never recolored. No background is ever painted.
pub fn styled_line(line: &str, theme: UiTheme) -> Line<'static> {
    let indent = line.len() - line.trim_start().len();
    let rest = &line[indent..];
    for kind in ["assistant", "user", "tool", "error", "usage"] {
        let prefix = format!("{kind} ");
        if rest.starts_with(&prefix) {
            return Line::from(vec![
                Span::raw(line[..indent].to_string()),
                Span::styled(kind.to_string(), role_style(kind, theme)),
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
pub fn draw_lines(frame: &mut Frame, lines: &[FrameRow], theme: UiTheme, muted_row: Option<usize>) {
    let rows = lines
        .iter()
        .enumerate()
        .map(|(index, row)| {
            let mut spans: Vec<Span<'static>> = Vec::new();
            if row.spans.is_empty() {
                spans = styled_line(&row.text, theme).spans;
            } else {
                let mut cursor = 0usize;
                // Iterate spans in byte order regardless of producer order:
                // rows assembled from nested pieces (two-pane chrome, spliced
                // overlays) can carry spans pushed after the content they
                // precede, and a forward-only cursor would otherwise duplicate
                // their glyphs at the write head.
                let mut ordered: Vec<&(usize, usize, Style)> = row.spans.iter().collect();
                ordered.sort_by_key(|(start, _, _)| *start);

                for (start, end, style) in ordered {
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
    KeyHelp { context: "global", keys: "q", action: "quit" },
    KeyHelp { context: "global", keys: "Ctrl+C / Ctrl+D x2", action: "cancel the active run; with no run, press twice within 800 ms to exit" },
    KeyHelp { context: "global", keys: "Esc", action: "cancel the active run when no overlay owns it" },
    KeyHelp { context: "global", keys: "Ctrl+T", action: "todos checklist panel over the transcript" },
    KeyHelp { context: "global", keys: "Ctrl+L", action: "repaint; press twice within 2 s to arm a fresh start (/clear)" },
    KeyHelp { context: "global", keys: "F5 / Alt+R", action: "retry the newest prompt with confirmation" },
    KeyHelp { context: "global", keys: "Enter", action: "return from navigation to typing" },
    KeyHelp { context: "global", keys: "s", action: "stop the active run (run.stop)" },
    KeyHelp { context: "global", keys: "[ / ]", action: "cycle sessions (session.select)" },
    KeyHelp { context: "global", keys: "o", action: "sessions browser, sections and inspector" },
    KeyHelp { context: "global", keys: "P", action: "reopen a pending project-access confirmation" },
            KeyHelp { context: "global", keys: "u", action: "token activity panel, provider-reported usage records" },
    KeyHelp { context: "global", keys: "l", action: "ledger evidence panel, workspace verification chains (l or Esc closes)" },
    KeyHelp { context: "global", keys: "D", action: "documents panel, managed documents and operations (D or Esc closes)" },
    KeyHelp { context: "global", keys: "S", action: "harness settings panel, run limits and selections (Esc closes; typing filters)" },
    KeyHelp { context: "global", keys: "Ctrl+O", action: "cycle compact, details and expanded agent activity" },
    KeyHelp { context: "global", keys: "Ctrl+Shift+O", action: "hide or show tool rows in the transcript" },
    KeyHelp { context: "global", keys: "Alt+P", action: "choose a model for the current conversation, provider stays fixed" },
    KeyHelp { context: "global", keys: "Alt+Shift+P", action: "toggle plan mode; prompts ask for a plan before any tool runs" },
    KeyHelp { context: "global", keys: "Alt+N / Alt+K", action: "toggle NIB the pet; the same display choice as /pet" },
    KeyHelp { context: "global", keys: "Alt+Shift+N", action: "open the NIB signal card; what the wire said, never a clock" },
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
    KeyHelp { context: "global", keys: "/command", action: "slash commands in the composer; the full grouped list is /discover (for example /new /sessions /approvals /stop /theme /model /plan /help /status /cost /exit)" },
    KeyHelp { context: "global", keys: "Up/Down k/j", action: "scroll one row" },
    KeyHelp { context: "global", keys: "PgUp/PgDn", action: "scroll one page" },
    KeyHelp { context: "global", keys: "g/G (Home/End)", action: "oldest / newest transcript" },
    KeyHelp { context: "global", keys: "mouse wheel", action: "scroll three rows" },
    KeyHelp { context: "search", keys: "Enter", action: "run the query, jump to the oldest match" },
    KeyHelp { context: "search", keys: "n / N", action: "next newer / previous older match" },
    KeyHelp { context: "search", keys: "Esc", action: "clear the search" },
    KeyHelp { context: "settings", keys: "printable", action: "edit the fuzzy filter query (Ctrl+U/A clears, Esc clears then closes)" },
    KeyHelp { context: "settings", keys: "Up/Down / Ctrl+P/N / Home/End / PgUp/PgDn", action: "move the row cursor, scroll follows" },
    KeyHelp { context: "settings", keys: "Enter / Space", action: "edit the selected row value" },
    KeyHelp { context: "settings", keys: "Left/Right", action: "adjust a numeric row within its wire bounds" },
    KeyHelp { context: "settings", keys: "Ctrl+Left/Right", action: "filter cursor, or jump row groups when the filter is empty" },
    KeyHelp { context: "composer", keys: "Enter", action: "submit (prompt.submit / session.create, fresh idempotency key)" },
    KeyHelp { context: "composer", keys: "Tab", action: "complete the selected slash command suggestion" },
    KeyHelp { context: "composer", keys: "Ctrl+S", action: "save the document being edited; otherwise stash the draft (again restores)" },
    KeyHelp { context: "composer", keys: "Ctrl+R", action: "prefill /find on an empty draft (prompt-history rotation is not ported)" },
    KeyHelp { context: "composer", keys: "Ctrl+L", action: "repaint; press twice within 2 s to arm a fresh start" },
    KeyHelp { context: "composer", keys: "Ctrl+J / Alt+Enter", action: "insert a newline (Shift/Ctrl+Enter too)" },
    KeyHelp { context: "composer", keys: "Esc / Ctrl+C", action: "close without submitting" },
    KeyHelp { context: "composer", keys: "Left/Right/Home/End", action: "move the cursor" },
    KeyHelp { context: "composer", keys: "Alt+Left/Right Ctrl+Left/Right", action: "move by punctuation-aware words" },
    KeyHelp { context: "composer", keys: "Backspace/Delete Ctrl+W Alt+D", action: "edit at the cursor; rub out or kill words" },
    KeyHelp { context: "composer", keys: "Ctrl+U / Ctrl+K", action: "kill to prompt start / line end; Ctrl+Y yanks, Alt+Y rotates" },
    KeyHelp { context: "composer", keys: "Ctrl+_ / Ctrl+Shift+Z / Ctrl+T", action: "undo / redo / transpose characters" },
    KeyHelp { context: "composer", keys: "Up/Down Ctrl+Up/Down", action: "move vertically or by paragraph; history while empty or recalled" },
    KeyHelp { context: "composer", keys: "bracketed paste", action: "insert at the cursor" },
    KeyHelp { context: "composer", keys: "Alt+Shift+C", action: "copy the draft to the clipboard (OS first, OSC52 fallback)" },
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
    KeyHelp { context: "models", keys: "Up/Down", action: "move the model selection, skipping unattached providers" },
    KeyHelp { context: "models", keys: "Home/End", action: "first / last selectable model" },
    KeyHelp { context: "models", keys: "PgUp/PgDn", action: "move one page through the model list" },
    KeyHelp { context: "models", keys: "Tab / Shift+Tab", action: "switch between the provider and model panes" },
    KeyHelp { context: "models", keys: "Left/Right", action: "switch panes symmetrically" },
    KeyHelp { context: "models", keys: "Enter", action: "select the highlighted model for the picker's scope" },
    KeyHelp { context: "models", keys: "Esc", action: "clear the filter, then close the picker" },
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

/// What the header hint row should describe right now. Derived per frame
/// from the client state and the open surfaces, never stored.
#[derive(Clone, Copy, Debug, Default)]
pub struct HintContext {
    /// A run is active (`running` or `queued`), so `s stop` is real.
    pub running: bool,
    /// Esc requests a stop rather than leaving the editor.
    pub escape_stops: bool,
    /// The slash draft has no spare transcript row for completion.
    pub slash_too_tight: bool,
    /// Pending holds, so `a/d` approve/deny is real.
    pub pending_approvals: usize,
    /// The prompt composer owns input.
    pub composer: bool,
    /// The composer is editing a document, where Enter inserts a newline.
    pub editing: bool,
    /// The transcript search input owns input.
    pub search: bool,
    /// Ctrl+Shift+O hides tool rows; the chip row names the way back,
    /// exactly the TypeScript `Activity hidden` affordance.
    pub activity_hidden: bool,
}

/// Short, truthful hint chips in priority order. The essentials (`?`,
/// `Ctrl+P`, `i`, `q`) lead so a narrow terminal still shows them; wider
/// terminals earn the rest by fit. Every key here is a catalog key, pinned
/// by `hint_chips_match_the_key_catalog`.
pub fn hint_chips(context: HintContext) -> Vec<(&'static str, &'static str)> {
    if context.search {
        return vec![("Enter", "find"), ("n/N", "next"), ("Esc", "close")];
    }
    if context.composer && context.editing {
        return vec![("Enter", "newline"), ("Esc", "cancel"), ("Ctrl+S", "save")];
    }
    if context.composer {
        if context.slash_too_tight {
            return vec![
                (
                    "Esc",
                    if context.escape_stops {
                        "stop"
                    } else {
                        "close"
                    },
                ),
                ("Up/Down", "history"),
                ("/", "cmds"),
            ];
        }
        return vec![
            ("Enter", "send"),
            (
                "Esc",
                if context.escape_stops {
                    "stop"
                } else {
                    "close"
                },
            ),
            ("Tab", "complete"),
            ("Ctrl+P", "cmds"),
            ("Up/Down", "history"),
            ("/", "cmds"),
        ];
    }
    let mut chips = vec![
        ("?", "help"),
        ("Ctrl+P", "cmds"),
        ("Enter", "go"),
        ("q", "quit"),
    ];
    // Context-only keys: showing "stop" while idle would be a false claim.
    if context.running {
        chips.push(("s", "stop"));
    }
    chips.push(("m", "models"));
    chips.push(("A", "approvals"));
    if context.pending_approvals > 0 {
        chips.push(("a/d", "approve/deny"));
    }
    chips.push(("/", "search"));
    chips.push(("o", "sessions"));
    chips.push(("Ctrl+O", "activity"));
    if context.activity_hidden {
        chips.push(("Ctrl+Shift+O", "show tools"));
    }
    chips.push(("Up/Down", "scroll"));
    chips.push(("g/G", "ends"));
    chips
}

/// Build the hint row for `width` columns and this context, returning the
/// text and the accent spans for the key tokens. Chips are added in priority
/// order until the next one would not fit; the row never truncates a chip.
pub fn global_hints_styled(
    width: usize,
    context: HintContext,
    theme: UiTheme,
) -> (String, Vec<(usize, usize, RatatuiStyle)>) {
    let usable = width.saturating_sub(1);
    let mut text = String::new();
    let mut spans: Vec<(usize, usize, RatatuiStyle)> = Vec::new();
    let key_style = theme.style(Tone::Accent);
    let verb_style = theme.style(Tone::Muted);
    for (key, verb) in hint_chips(context) {
        let chip = format!("{key} {verb}");
        let chip_len = chip.len();
        let next = if text.is_empty() {
            chip
        } else {
            format!("{text}  {chip}")
        };
        if visible_len(&next) > usable {
            break;
        }
        let chip_start = next.len() - chip_len;
        if key_style != RatatuiStyle::default() {
            spans.push((chip_start, chip_start + key.len(), key_style));
        }
        if verb_style != RatatuiStyle::default() {
            spans.push((
                chip_start + key.len() + 1,
                chip_start + chip_len,
                verb_style,
            ));
        }
        text = next;
    }
    (text, spans)
}

/// Compact global hints for the header, width-tiered and context-sensitive.
/// The frame paints the styled variant; this text-only form serves tests.
#[cfg(test)]
pub fn global_hints(width: usize, context: HintContext) -> String {
    global_hints_styled(width, context, UiTheme::default()).0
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

/// Human-readable remaining time from the wire `expiresAt` (unix epoch
/// seconds or milliseconds, the workbench carries ms). The label says
/// "expires", never a misleading "age"; None means the wire carried nothing
/// derivable and the row shows a dash instead of an invented time.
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
        Some(format!(
            "expires {}h{}m",
            seconds / 3600,
            (seconds % 3600) / 60
        ))
    } else if seconds >= 60 {
        Some(format!("expires {}m{}s", seconds / 60, seconds % 60))
    } else {
        Some(format!("expires {seconds}s"))
    }
}

/// Pick an icon that degrades with the symbol preset.
pub fn icon(symbols: &Symbols, unicode: &'static str, ascii: &'static str) -> &'static str {
    if symbols.ascii {
        ascii
    } else {
        unicode
    }
}

/// The approval risk badge, mirroring the TS approvalRiskBadge grammar
/// (workspace.ts:1378): r0 reads as local, r1-r3 read as external, and an
/// absent or unrecognized class is never presented as low risk. The wire
/// carries no `unclassified` flag of its own: absence IS the unclassified
/// case. The badge names the class so the tone and the word agree.
pub fn approval_risk_badge(reversibility_class: Option<&str>) -> &'static str {
    match reversibility_class.map(str::trim) {
        Some(class) if class.eq_ignore_ascii_case("r0") => "[R0] local",
        Some(class) if class.eq_ignore_ascii_case("r1") => "[R1] external",
        Some(class) if class.eq_ignore_ascii_case("r2") => "[R2] external",
        Some(class) if class.eq_ignore_ascii_case("r3") => "[R3] external",
        _ => "[?] unclassified",
    }
}

/// The palette tone that carries a risk class: r0 success, r1 info, r2
/// warning, r3 error, unclassified muted. Colour never carries the meaning
/// alone, the badge word stays visible in every preset.
pub fn approval_risk_tone(reversibility_class: Option<&str>) -> Tone {
    match reversibility_class.map(str::trim) {
        Some(class) if class.eq_ignore_ascii_case("r0") => Tone::R0,
        Some(class) if class.eq_ignore_ascii_case("r1") => Tone::R1,
        Some(class) if class.eq_ignore_ascii_case("r2") => Tone::R2,
        Some(class) if class.eq_ignore_ascii_case("r3") => Tone::R3,
        _ => Tone::Muted,
    }
}

/// One approvals panel row: glyph, risk badge, tool, short session id,
/// honest expiry. Composed by the overlay with tones; this text form is
/// kept for the row-shape tests.
#[cfg(test)]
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
    let expires = expiry_label(approval.expires_at, now_millis).unwrap_or_else(|| "-".to_string());
    let badge = approval_risk_badge(approval.reversibility_class.as_deref());
    format!("{glyph} {badge} {} {session} {expires}", approval.tool)
}

/// Overlay the approvals panel. Rows are composed here so the risk badge
/// can carry its palette tone; the typed reason wraps over as many rows as
/// it needs instead of being silently clipped to one line.
pub fn overlay_approvals_panel(
    frame: &mut [FrameRow],
    columns: usize,
    rows_count: usize,
    panel: &ApprovalsPanel,
    approvals: &[&crate::protocol::WireApproval],
    now_millis: u64,
    symbols: &Symbols,
    theme: UiTheme,
) {
    if columns < 24 || rows_count < 8 {
        return;
    }
    let inner_width = 56usize.min(columns.saturating_sub(6));
    let max_visible = rows_count.saturating_sub(9).min(approvals.len().max(1));
    let half = max_visible / 2;
    let mut start = panel.selected.saturating_sub(half);
    if start + max_visible > approvals.len() {
        start = approvals.len().saturating_sub(max_visible);
    }
    let chrome = PanelChrome::new(inner_width, symbols, theme);
    let mut content: Vec<FrameRow> = Vec::new();
    if approvals.is_empty() {
        content.push(chrome.plain(" no pending approvals", Tone::Muted));
    } else {
        for (index, approval) in approvals.iter().enumerate().skip(start).take(max_visible) {
            let selected = index == panel.selected;
            let marker = if selected { symbols.select_marker } else { ' ' };
            let glyph = match approval.status.as_str() {
                "pending" => symbols.pending,
                _ => symbols.session_other,
            };
            let badge = approval_risk_badge(approval.reversibility_class.as_deref());
            let tone = approval_risk_tone(approval.reversibility_class.as_deref());
            let session = approval
                .session_id
                .as_deref()
                .map(short_session_id)
                .unwrap_or_else(|| "-".to_string());
            let expires =
                expiry_label(approval.expires_at, now_millis).unwrap_or_else(|| "-".to_string());
            let marker_style = if selected {
                theme.styled(Tone::Accent, Modifier::BOLD)
            } else {
                Style::default()
            };
            content.push(chrome.row_styled(&[
                (" ", Style::default()),
                (&format!("{marker} {glyph} "), marker_style),
                (badge, theme.styled(tone, Modifier::BOLD)),
                (
                    format!(" {}", approval.tool).as_str(),
                    theme.style(Tone::Fg),
                ),
                (format!(" {session} ").as_str(), theme.style(Tone::Muted)),
                (&expires, theme.style(Tone::Muted)),
            ]));
        }
    }
    if let Some(reason) = panel.reason.as_ref() {
        let text = reason.display(symbols);
        let width = inner_width.saturating_sub(2).max(1);
        let pieces = wrap_cells(&format!("reason> {text}"), width, symbols);
        for (index, piece) in pieces.iter().enumerate() {
            let prefix = if index == 0 { " " } else { "         " };
            content.push(chrome.plain(
                &format!("{prefix}{piece}"),
                if index == 0 { Tone::Info } else { Tone::Muted },
            ));
        }
    }
    render_panel(
        frame,
        columns,
        rows_count,
        &chrome,
        icon(symbols, "\u{25c9}", "!"),
        "approvals",
        content,
    );
}

/// Short session id: slice at the start of the 12th character, never inside
/// a multi-byte character.
fn short_session_id(id: &str) -> String {
    if id.chars().count() > 12 {
        let cut = id
            .char_indices()
            .nth(11)
            .map_or(id.len(), |(index, _)| index);
        format!("{}\u{2026}", &id[..cut])
    } else {
        id.to_string()
    }
}

// ---------------------------------------------------------------------------
// Help panel
// ---------------------------------------------------------------------------

/// Build the help rows from the catalog: grouped by context, wrapped to the
/// panel width. Generated, never hand-duplicated.
pub fn help_rows(width: usize, symbols: &Symbols) -> Vec<String> {
    let mut rows = Vec::new();
    let mut current_context = "";
    // Leave room for prose on narrow terminals. Bindings that do not fit
    // this column get their own line instead of losing key names or suffixes.
    let label_width = width.saturating_sub(13).min(16);
    let action_width = width.saturating_sub(label_width + 1);
    let hanging_indent = " ".repeat(label_width);
    let stacked_indent = if width >= 3 { "  " } else { "" };
    for entry in KEY_CATALOG {
        if entry.context != current_context {
            current_context = entry.context;
            if !rows.is_empty() {
                rows.push(String::new());
            }
            rows.push(current_context.to_uppercase());
        }
        if visible_len(entry.keys) > label_width {
            rows.extend(wrap_words(entry.keys, width, symbols));
            let prose_width = width.saturating_sub(stacked_indent.len());
            rows.extend(
                wrap_words(entry.action, prose_width, symbols)
                    .into_iter()
                    .map(|line| format!("{stacked_indent}{line}")),
            );
            continue;
        }
        let keys = pad(entry.keys, label_width, symbols);
        for (index, chunk) in wrap_words(entry.action, action_width, symbols)
            .iter()
            .enumerate()
        {
            let prefix = if index == 0 { &keys } else { &hanging_indent };
            rows.push(format!("{prefix} {chunk}"));
        }
    }
    rows
}

fn help_visible_rows(rows_count: usize) -> usize {
    rows_count.saturating_sub(8).max(1)
}

/// Keep the usual eight-row step, but never skip unseen shortcuts.
pub(crate) fn help_page_rows(rows_count: usize) -> usize {
    help_visible_rows(rows_count).min(8)
}

/// Below either the 24-column or the 8-row minimum the full panel cannot
/// fit; Help stays open with a compact indicator instead of disappearing.
pub(crate) fn help_compact(columns: usize, rows_count: usize) -> bool {
    columns < 24 || rows_count < 8
}

/// Scroll the Help catalog when it is visible. Compact Help freezes the
/// hidden offset so keyboard and wheel input cannot drift it; growing back
/// restores the same shortcut.
pub(crate) fn help_scrolled(
    columns: usize,
    rows_count: usize,
    scroll: usize,
    reverse: bool,
    step: usize,
) -> usize {
    if help_compact(columns, rows_count) {
        return scroll;
    }
    if reverse {
        scroll.saturating_sub(step)
    } else {
        scroll.saturating_add(step)
    }
}

/// Return the position actually displayed, so the first reverse input
/// moves immediately even after overscrolling or resizing the terminal.
pub fn overlay_help_panel(
    frame: &mut [FrameRow],
    columns: usize,
    rows_count: usize,
    help_lines: &[String],
    scroll: usize,
    symbols: &Symbols,
    theme: UiTheme,
) -> usize {
    if help_compact(columns, rows_count) {
        if let Some(row) = frame.get_mut(0) {
            let label = if columns >= 17 {
                "? help  Esc close"
            } else if columns >= 8 {
                "help Esc"
            } else if columns >= 4 {
                "help"
            } else {
                "?"
            };
            *row = FrameRow::plain(pad(label, columns, symbols));
        }
        return scroll;
    }
    let inner_width = 60usize.min(columns.saturating_sub(6));
    let visible_rows = help_visible_rows(rows_count);
    let chrome = PanelChrome::new(inner_width, symbols, theme);
    let max_scroll = help_lines.len().saturating_sub(visible_rows);
    let start = scroll.min(max_scroll);
    let end = (start + visible_rows).min(help_lines.len());
    // Help owns input. The Chat shortcuts would still peek out around
    // the panel, including "i prompt" and "q quit", neither active here.
    let hint_row = chat_panel_margin_y(rows_count) + brand_extra_rows(columns, rows_count) + 1;
    if let Some(row) = frame.get_mut(hint_row) {
        *row = FrameRow::plain(" ".repeat(columns));
    }
    // Use the spare margin, not a row of the scrollable catalog. At the
    // 24-column minimum the full paging pair still fits beside Esc.
    let controls = [
        " Esc close  PgUp/PgDn  Up/Down or j/k scroll",
        " Esc close  PgUp/PgDn  j/k scroll",
        " Esc close  PgUp/PgDn",
    ]
    .into_iter()
    .find(|line| visible_len(line) <= inner_width)
    .unwrap_or("Esc back PgUp/PgDn");
    let mut content = Vec::with_capacity(visible_rows + 1);
    content.push(chrome.plain(controls, Tone::Info));
    for line in help_lines[start..end].iter() {
        // Context headings are upper case by construction: paint them as
        // accent labels, every other row stays readable body text.
        let tone = if !line.is_empty()
            && line.chars().all(|ch| !ch.is_ascii_lowercase())
            && line.chars().any(|ch| ch.is_ascii_uppercase())
        {
            Tone::Accent
        } else if line.is_empty() {
            Tone::Muted
        } else {
            Tone::Fg
        };
        content.push(if matches!(tone, Tone::Accent) {
            studio::section(&chrome, line)
        } else if let Some((key, value)) = line.split_once("  ").filter(|(k, _)| !k.is_empty()) {
            chrome.row_styled(&[
                (" ", Style::default()),
                (key, theme.styled(Tone::Info, Modifier::BOLD)),
                ("  ", Style::default()),
                (value, theme.style(Tone::Fg)),
            ])
        } else {
            chrome.plain(&format!(" {line}"), tone)
        });
    }
    content.resize(visible_rows + 1, chrome.blank());
    render_panel(frame, columns, rows_count, &chrome, "?", "help", content);
    start
}

// ---------------------------------------------------------------------------
// Styled panel chrome
// ---------------------------------------------------------------------------
//
// Every overlay is framed by the same rounded box: `╭─ title ─╮` at the top,
// `├────┬────┤` dividers between panes and `╰────────╯` at the bottom. The
// ascii symbol preset degrades the whole glyph set to `+`, `-` and `|`, never
// a half-rounded box. Borders carry the Border tone, titles the Accent tone,
// body spans keep their own semantic tones. No background is ever painted.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BorderGlyphs {
    pub top_left: char,
    pub top_right: char,
    pub bottom_left: char,
    pub bottom_right: char,
    pub horizontal: char,
    pub vertical: char,
    pub left_tee: char,
    pub right_tee: char,
    pub top_tee: char,
    pub bottom_tee: char,
    pub cross: char,
}

pub fn border_glyphs(symbols: &Symbols) -> BorderGlyphs {
    if symbols.ascii {
        BorderGlyphs {
            top_left: '+',
            top_right: '+',
            bottom_left: '+',
            bottom_right: '+',
            horizontal: '-',
            vertical: '|',
            left_tee: '+',
            right_tee: '+',
            top_tee: '+',
            bottom_tee: '+',
            cross: '+',
        }
    } else {
        BorderGlyphs {
            top_left: '\u{256d}',
            top_right: '\u{256e}',
            bottom_left: '\u{2570}',
            bottom_right: '\u{256f}',
            horizontal: '\u{2500}',
            vertical: '\u{2502}',
            left_tee: '\u{251c}',
            right_tee: '\u{2524}',
            top_tee: '\u{252c}',
            bottom_tee: '\u{2534}',
            cross: '\u{253c}',
        }
    }
}

/// Build one frame row from styled segments. Spans are byte ranges into the
/// assembled text, in ascending order, so `draw_lines` can slice safely.
pub fn styled_segments(segments: &[(&str, Style)]) -> FrameRow {
    let mut row = FrameRow::plain(String::new());
    for (text, style) in segments {
        let start = row.text.len();
        row.text.push_str(text);
        let end = row.text.len();
        if *style != Style::default() && end > start {
            row.spans.push((start, end, *style));
        }
    }
    row
}

/// Panel chrome for one inner width. Rows produced here are exactly
/// `inner_width + 2` cells wide, vertical rules included.
pub struct PanelChrome<'a> {
    pub inner_width: usize,
    pub symbols: &'a Symbols,
    pub theme: UiTheme,
}

impl<'a> PanelChrome<'a> {
    pub fn new(inner_width: usize, symbols: &'a Symbols, theme: UiTheme) -> Self {
        Self {
            inner_width,
            symbols,
            theme,
        }
    }

    pub fn glyphs(&self) -> BorderGlyphs {
        border_glyphs(self.symbols)
    }

    fn border_style(&self) -> Style {
        if self.theme.color && self.theme.name == crate::theme::ColorTheme::Default {
            Style::default().fg(ratatui::style::Color::Rgb(67, 99, 127))
        } else {
            self.theme.style(Tone::Border)
        }
    }

    /// Top border with an icon and title: `╭─ icon title ─────╮`.
    pub fn top(&self, icon: &str, title: &str) -> FrameRow {
        let g = self.glyphs();
        let rule = g.horizontal.to_string();
        let label = if title.is_empty() {
            String::new()
        } else if icon.is_empty() {
            format!(" {title} ")
        } else {
            format!(" {icon} {title} ")
        };
        let mut row = FrameRow::plain(String::new());
        row.text.push(g.top_left);
        row.text.push(g.horizontal);
        let label_start = row.text.len();
        let room = self.inner_width.saturating_sub(1);
        let fitted = fit(&label, room, self.symbols);
        row.text.push_str(&fitted);
        let label_end = row.text.len();
        let fill = room.saturating_sub(visible_len(&fitted));
        row.text.push_str(&rule.repeat(fill));
        row.text.push(g.top_right);
        let border = self.border_style();
        if border != Style::default() {
            row.spans.push((0, label_start, border));
            if !fitted.trim().is_empty() {
                row.spans.push((
                    label_start,
                    label_end,
                    self.theme.styled(Tone::Accent, Modifier::BOLD),
                ));
            }
            row.spans.push((label_end, row.text.len(), border));
        }
        studio::signature(&mut row, fill, self.theme, self.symbols, title);
        row
    }

    /// Bottom border: `╰────╯`.
    pub fn bottom(&self) -> FrameRow {
        let g = self.glyphs();
        let mut row = FrameRow::plain(format!(
            "{}{}{}",
            g.bottom_left,
            g.horizontal.to_string().repeat(self.inner_width),
            g.bottom_right
        ));
        let style = self.border_style();
        if style != Style::default() {
            row.spans.push((0, row.text.len(), style));
        }
        row
    }

    /// Full-width divider: `├────┤`.
    pub fn divider(&self) -> FrameRow {
        let g = self.glyphs();
        let mut row = FrameRow::plain(format!(
            "{}{}{}",
            g.left_tee,
            g.horizontal.to_string().repeat(self.inner_width),
            g.right_tee
        ));
        let style = self.border_style();
        if style != Style::default() {
            row.spans.push((0, row.text.len(), style));
        }
        row
    }

    /// Divider with a vertical junction at `left_width`: `├──┬──┤` or
    /// `├──┴──┤` for the pane foot.
    pub fn split_divider(&self, left_width: usize, top: bool) -> FrameRow {
        let g = self.glyphs();
        let left_width = left_width.min(self.inner_width.saturating_sub(1));
        let right_width = self.inner_width.saturating_sub(left_width + 1);
        let mut row = FrameRow::plain(format!(
            "{}{}{}{}{}",
            g.left_tee,
            g.horizontal.to_string().repeat(left_width),
            if top { g.top_tee } else { g.bottom_tee },
            g.horizontal.to_string().repeat(right_width),
            g.right_tee
        ));
        let style = self.border_style();
        if style != Style::default() {
            row.spans.push((0, row.text.len(), style));
        }
        row
    }

    /// Wrap already-styled inner content in vertical rules and fit it to the
    /// inner width. Content shorter than the width pads with spaces.
    pub fn wrap_inner(&self, inner: FrameRow) -> FrameRow {
        let g = self.glyphs();
        let fitted = pad_rich(&inner, self.inner_width, self.symbols);
        let mut row = FrameRow::plain(String::new());
        row.text.push(g.vertical);
        let base = row.text.len();
        row.text.push_str(&fitted.text);
        for (start, end, style) in fitted.spans {
            row.spans.push((start + base, end + base, style));
        }
        let tail_start = row.text.len();
        row.text.push(g.vertical);
        let border = self.border_style();
        if border != Style::default() {
            row.spans.insert(0, (0, g.vertical.len_utf8(), border));
            row.spans
                .push((tail_start, tail_start + g.vertical.len_utf8(), border));
        }
        row
    }

    /// One body row from pre-resolved styles.
    pub fn row_styled(&self, segments: &[(&str, Style)]) -> FrameRow {
        self.wrap_inner(styled_segments(segments))
    }

    /// One body row of plain text in one tone.
    pub fn plain(&self, text: &str, tone: Tone) -> FrameRow {
        self.row_styled(&[(text, self.theme.style(tone))])
    }

    /// An empty body row.
    pub fn blank(&self) -> FrameRow {
        self.row_styled(&[("", Style::default())])
    }

    /// Two panes joined by a vertical rule. Each pane is fitted to its own
    /// width so both sides stay cell-aligned across rows.
    pub fn two_pane_row(
        &self,
        left: &[(&str, Style)],
        left_width: usize,
        right: &[(&str, Style)],
    ) -> FrameRow {
        self.two_pane_frames(&styled_segments(left), left_width, &styled_segments(right))
    }

    /// Two already-styled panes joined by a vertical rule. The left pane is
    /// fitted to `left_width`, the right to the remaining inner width.
    pub fn two_pane_frames(
        &self,
        left: &FrameRow,
        left_width: usize,
        right: &FrameRow,
    ) -> FrameRow {
        let g = self.glyphs();
        let left_width = left_width.min(self.inner_width.saturating_sub(1));
        let right_width = self.inner_width.saturating_sub(left_width + 1);
        let left = pad_rich(left, left_width, self.symbols);
        let right = pad_rich(right, right_width, self.symbols);
        let mut row = FrameRow::plain(String::new());
        row.text.push(g.vertical);
        let left_base = row.text.len();
        row.text.push_str(&left.text);
        for (start, end, style) in left.spans {
            row.spans.push((start + left_base, end + left_base, style));
        }
        let middle = row.text.len();
        row.text.push(g.vertical);
        let right_base = row.text.len();
        row.text.push_str(&right.text);
        for (start, end, style) in right.spans {
            row.spans
                .push((start + right_base, end + right_base, style));
        }
        let tail = row.text.len();
        row.text.push(g.vertical);
        let border = self.border_style();
        if border != Style::default() {
            // Spans must stay sorted by byte offset: `draw_lines` walks them
            // in vector order with a forward-only cursor, so an out-of-order
            // span re-emits its glyph at the wrong cell. The middle and tail
            // borders are only known after the panes are appended, so the row
            // is sorted once here instead of interleaving pushes by hand.
            row.spans.push((0, g.vertical.len_utf8(), border));
            row.spans
                .push((middle, middle + g.vertical.len_utf8(), border));
            row.spans.push((tail, tail + g.vertical.len_utf8(), border));
            row.spans.sort_by_key(|(start, _, _)| *start);
        }
        row
    }
}

/// Center a framed panel on the frame. `content` rows come from
/// `PanelChrome` and are already `inner_width + 2` cells wide.
pub fn render_panel(
    frame: &mut [FrameRow],
    columns: usize,
    rows_count: usize,
    chrome: &PanelChrome,
    icon: &str,
    title: &str,
    content: Vec<FrameRow>,
) {
    render_panel_with_coverage(frame, columns, rows_count, chrome, icon, title, content);
}

fn render_panel_with_coverage(
    frame: &mut [FrameRow],
    columns: usize,
    rows_count: usize,
    chrome: &PanelChrome,
    icon: &str,
    title: &str,
    content: Vec<FrameRow>,
) -> bool {
    let panel_width = chrome.inner_width + 2;
    if panel_width > columns {
        return false;
    }
    let left_pad = (columns - panel_width) / 2;
    // Never let content push the bottom border off the frame: keep the
    // chrome and truncate honestly with a visible continuation row.
    let max_content = rows_count.saturating_sub(2).max(1);
    let mut content = content;
    let complete = content.len() <= max_content && rows_count <= frame.len();
    if content.len() > max_content {
        content.truncate(max_content.saturating_sub(1));
        content.push(chrome.plain(" ... more rows", Tone::Muted));
    }
    let mut lines: Vec<FrameRow> = Vec::with_capacity(content.len() + 2);
    lines.push(chrome.top(icon, title));
    lines.extend(content);
    let mut bottom = chrome.bottom();
    bottom.overlay_role = OverlayRole::PanelEdge(0, chrome.inner_width);
    lines.push(bottom);
    let total = lines.len();
    let top = rows_count.saturating_sub(total) / 2;
    splice_panel_styled(
        frame,
        columns,
        lines,
        panel_width,
        left_pad,
        top,
        chrome.symbols,
    );
    complete
}

/// A framed panel over pre-composed text rows. Headings (upper case) paint
/// Accent, warning sentences Warning, footers Muted, body text Fg. Long rows
/// wrap inside the panel instead of being clipped. This is the shared chrome
/// for the confirmation and result surfaces, so their borders and tones
/// cannot drift apart.
pub fn render_wrapped_panel(
    frame: &mut [FrameRow],
    columns: usize,
    rows_count: usize,
    inner_width: usize,
    icon: &str,
    title: &str,
    lines: &[String],
    symbols: &Symbols,
    theme: UiTheme,
) -> bool {
    let chrome = PanelChrome::new(inner_width, symbols, theme);
    let content_width = inner_width.saturating_sub(1).max(1);
    let mut content: Vec<FrameRow> = Vec::new();
    for row in lines {
        if row.is_empty() {
            content.push(chrome.blank());
            continue;
        }
        let heading = row.chars().any(|ch| ch.is_ascii_uppercase())
            && row.chars().all(|ch| !ch.is_ascii_lowercase());
        let footer = row.starts_with("y ")
            || row.contains("Esc cancel")
            || row.contains("Esc close")
            || row.contains("any other key cancels");
        let tone = if heading {
            Tone::Accent
        } else if footer {
            Tone::Muted
        } else if row.starts_with("WARNING")
            || row.contains("cannot apply")
            || row.contains("cannot be")
            || row.contains("unavailable")
        {
            Tone::Warning
        } else {
            Tone::Fg
        };
        for piece in wrap_words(row, content_width, symbols) {
            content.push(chrome.plain(&format!(" {piece}"), tone));
        }
    }
    render_panel_with_coverage(frame, columns, rows_count, &chrome, icon, title, content)
}

/// Styled splice: replace the centered region of exact-width frame rows with
/// the panel rows, preserving surrounding content cell-exactly and shifting
/// panel spans by the left pad byte offset. Spans from the covered region
/// are dropped honestly, exactly like the plain splice.
pub fn splice_panel_styled(
    frame: &mut [FrameRow],
    columns: usize,
    panel_lines: Vec<FrameRow>,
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
        let left_padded = pad(&left, left_pad, symbols);
        let base = left_padded.len();
        let panel = pad_rich(panel_line, panel_width, symbols);
        let mut row = FrameRow::plain(String::new());
        if let OverlayRole::PanelEdge(_, n) = panel.overlay_role {
            row.overlay_role = OverlayRole::PanelEdge(base, n);
        }
        if let OverlayRole::Session(index, ..) = panel.overlay_role {
            row.overlay_role = OverlayRole::Session(index, left_pad + 1, right_start - 1);
        }
        row.text.push_str(&left_padded);
        row.text.push_str(&panel.text);
        for (start, end, style) in panel.spans {
            row.spans.push((start + base, end + base, style));
        }
        row.text.push_str(&right);
        frame[frame_row] = pad_rich(&row, columns, symbols);
    }
}

// ---------------------------------------------------------------------------
// Slash command suggestion menu
// ---------------------------------------------------------------------------

/// The card can replace the first rows while NIB shortens the tail.
/// Only the last uninterrupted stretch of transcript may host a menu.
fn slash_body(frame: &[FrameRow]) -> std::ops::Range<usize> {
    let end = frame
        .iter()
        .rposition(|r| r.overlay_role == OverlayRole::Body)
        .map_or(0, |i| i + 1);
    let count = frame[..end]
        .iter()
        .rev()
        .take_while(|r| r.overlay_role == OverlayRole::Body)
        .count();
    end - count..end
}

/// Most menu rows shown at once, mirroring the TS suggestion budget cap.
pub const SLASH_MENU_ROWS: usize = 5;

/// Rows the slash menu may paint for this frame. Zero means the menu is not
/// visible, and the input state machine must not consume menu keys then.
/// The menu overlays the transcript, so it always leaves at least one body
/// row visible: on a 12-row terminal the body is 4 rows and the menu gets 3.
/// A notice band already shrank the body, so it is accounted for here, and
/// the empty body (the honest placeholder row) is preserved the same way.
pub fn slash_menu_budget(
    columns: usize,
    rows: usize,
    band_rows: usize,
    draft_rows: usize,
) -> usize {
    if columns < 24 || rows < 12 {
        return 0;
    }
    let body = body_band(columns, rows, band_rows, draft_rows);
    SLASH_MENU_ROWS.min(body.rows.saturating_sub(1))
}

/// Whether to try painting completions. A reaction or a higher overlay
/// can still take those rows, so key handling reads the finished frame.
/// Document editing and the transcript search input own their keys and are
/// excluded explicitly; dismissal and an empty candidate list hide it too.
pub fn slash_menu_visible(
    columns: usize,
    rows: usize,
    band_rows: usize,
    draft_rows: usize,
    editing: bool,
    search: bool,
    dismissed: bool,
    candidates_empty: bool,
) -> bool {
    !editing
        && !search
        && !dismissed
        && !candidates_empty
        && slash_menu_budget(columns, rows, band_rows, draft_rows) > 0
}

/// The visible slice of candidates: keeps the selection inside the window
/// with up to three rows of lookback above it, exactly like the TS
/// `menuStart` arithmetic.
pub fn slash_menu_window(total: usize, selection: usize, budget: usize) -> (usize, usize) {
    if total == 0 || budget == 0 {
        return (0, 0);
    }
    let selection = selection.min(total - 1);
    let start = selection
        .saturating_sub(3)
        .min(total.saturating_sub(budget))
        .max((selection + 1).saturating_sub(budget));
    (start, (start + budget).min(total))
}

/// Paint the slash completion menu over the bottom transcript rows, directly
/// above the separator. Overlaying rather than reserving rows keeps the
/// viewport math and frame geometry untouched: the transcript under the menu
/// is temporarily obscured, exactly like an overlay, never resized. The
/// separator is located from frame geometry (header 2 + activity 3 + body),
/// never by scanning row text: a transcript row that happens to be all rule
/// characters cannot be mistaken for it, and the ascii symbol preset does
/// not change its position.
pub fn overlay_slash_menu(
    frame: &mut [FrameRow],
    columns: usize,
    rows_count: usize,
    band_rows: usize,
    draft_rows: usize,
    candidates: &[(&str, &str)],
    selection: usize,
    symbols: &Symbols,
    theme: UiTheme,
) {
    // The optional NIB reaction can shorten the body after the nominal
    // budget (or disappear for a leading tool). Only cover actual body
    // rows, leaving at least one of them visible above the suggestions.
    let body = slash_body(frame);
    let budget = slash_menu_budget(columns, rows_count, band_rows, draft_rows)
        .min(body.len().saturating_sub(1));
    if candidates.is_empty() || budget == 0 {
        return;
    }
    let body_end = body.end;
    let selection = selection.min(candidates.len() - 1);
    let (start, end) = slash_menu_window(candidates.len(), selection, budget);
    let first = body_end - (end - start);
    let command_width = candidates[start..end]
        .iter()
        .map(|(command, _)| command.len())
        .max()
        .unwrap_or(0);
    let marker_style = theme.styled(Tone::Accent, Modifier::BOLD);
    let description_style = theme.style(Tone::Muted);
    // Wide terminals split the menu into the command list and a preview
    // pane, exactly the TypeScript `paletteWithPreview`: the pane is at
    // most 40 cells, never narrower than 24, takes about a third of the
    // inner width and only appears when the list keeps 24 cells of its
    // own. The preview narrates the selected command with facts the
    // catalog actually carries - no placeholder text.
    let margin_x = chat_panel_margin_x(columns);
    let inner = columns.saturating_sub(2 * margin_x);
    let preview_width = if columns >= 100 {
        let width = (inner * 34 / 100).max(24).min(40);
        if inner >= width + 2 + 24 {
            width
        } else {
            0
        }
    } else {
        0
    };
    let list_width = if preview_width > 0 {
        inner - preview_width - 2
    } else {
        inner
    };
    let preview_lines = if preview_width > 0 {
        palette_preview_lines(
            candidates[start..end].get(selection - start),
            preview_width,
            symbols,
        )
    } else {
        Vec::new()
    };
    for (offset, (command, description)) in candidates[start..end].iter().enumerate() {
        let selected = start + offset == selection;
        let marker = if selected { symbols.select_marker } else { ' ' };
        let category = crate::slash::command_group(command);
        // Unique thematic glyph per command exactly like reference agent
        // TUIs paint; the category keeps its color tone, so grouping still
        // reads without borrowing one repeated shape.
        let icon = crate::icons::command_icon(command, symbols);
        let command_style = theme.style(slash_command_tone(category));
        let plain = format!("{marker} {icon} {command:command_width$}  {description}");
        let fitted = fit(&plain, list_width, symbols);
        let fitted_len = fitted.len();
        let mut text = pad(&fitted, list_width, symbols);
        if preview_width > 0 {
            let pane = preview_lines.get(offset).cloned().unwrap_or_default();
            text = format!("{text}  {}", pad(&pane, preview_width, symbols));
        }
        let mut row = FrameRow::plain(pad(&text, inner, symbols));
        let mark_end = marker.len_utf8();
        paint_range(&mut row, 0, mark_end.min(fitted_len), marker_style);
        let icon_start = marker.len_utf8() + 1;
        paint_range(
            &mut row,
            icon_start,
            (icon_start + icon.len()).min(fitted_len),
            theme.style(Tone::Info),
        );
        let command_start = icon_start + icon.len() + 1;
        paint_range(
            &mut row,
            command_start,
            (command_start + command.len()).min(fitted_len),
            command_style,
        );
        let description_start = command_start + command_width + 2;
        paint_range(
            &mut row,
            description_start,
            (description_start + description.len()).min(fitted_len),
            description_style,
        );
        row.overlay_role = OverlayRole::Slash;
        inset_row(&mut row, margin_x);
        frame[first + offset] = row;
    }
}

/// The preview pane lines for the selected palette command: group header,
/// the id itself, the wrapped hint and the close/run keys, exactly the
/// TypeScript `palettePreviewLines` minus the metadata the Rust catalog
/// does not carry (aliases, usage shapes).
fn palette_preview_lines(
    item: Option<&(&str, &str)>,
    width: usize,
    symbols: &Symbols,
) -> Vec<String> {
    let cells = width.max(1);
    let row = |value: &str| pad(&fit(value, cells, symbols), cells, symbols);
    let mut lines: Vec<String> = Vec::new();
    let Some((command, hint)) = item else {
        lines.push(row("PREVIEW"));
        lines.push(row(""));
        lines.push(row("No command selected."));
        return lines;
    };
    let group = crate::slash::command_group(command);
    lines.push(row(&format!("PREVIEW · {}", group.to_uppercase())));
    lines.push(row(""));
    lines.push(row(command));
    for wrapped in wrap_draft_lines(hint, cells) {
        lines.push(row(&wrapped));
    }
    lines.push(row(""));
    lines.push(row("Enter runs it"));
    lines.push(row("Esc closes"));
    lines
}

/// Semantic tone per command category: the icon and the word both carry
/// the meaning, color only reinforces it.
fn slash_command_tone(group: &str) -> Tone {
    match group {
        "starting" => Tone::Success,
        "reading" => Tone::Info,
        "writing" => Tone::Warning,
        "running" => Tone::Accent,
        "watching" => Tone::Info,
        "sharing" => Tone::User,
        _ => Tone::Muted,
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

// Fit whole graphemes using the same cell widths as Ratatui's Paragraph.
// Keep this row out of the scalar-based panel fitting passes: e.g. 👩‍💻
// occupies two cells there, not the four cells of its separate pictographs.
fn palette_query_row(
    background: &str,
    columns: usize,
    filter: &str,
    chrome: &PanelChrome<'_>,
) -> FrameRow {
    use ratatui::buffer::CellWidth;

    let (symbols, theme) = (chrome.symbols, chrome.theme);
    let prefix = icon(symbols, "\u{2315} ", "/ ");
    let cursor = symbols.cursor.to_string();
    let budget = chrome.inner_width - 2 - visible_len(prefix) - visible_len(&cursor);
    let dots = icon(symbols, "…", "..");
    let clean: String = filter.chars().map(|ch| sanitize(ch, symbols)).collect();
    let span = Span::raw(clean.as_str());
    let mut tail = std::collections::VecDeque::new();
    let mut used = 0;
    let mut clipped = false;
    for glyph in span.styled_graphemes(Style::default()) {
        let cells = usize::from(glyph.symbol.cell_width());
        if cells == 0 {
            continue;
        }
        tail.push_back((glyph.symbol, cells));
        used += cells;
        if !clipped && used > budget {
            clipped = true;
            used += visible_len(dots);
        }
        while used > budget {
            let Some((_, removed)) = tail.pop_front() else {
                break;
            };
            used -= removed;
        }
    }
    let mut query = String::new();
    if clipped {
        query.push_str(dots);
    }
    for (glyph, _) in tail {
        query.push_str(glyph);
    }

    // Match the normal centered splice and keep both background margins.
    let left = (columns - chrome.inner_width - 2) / 2;
    let end = left + chrome.inner_width + 2;
    let bar = chrome.glyphs().vertical.to_string();
    styled_segments(&[
        (&pad(background, left, symbols), Style::default()),
        (&bar, theme.style(Tone::Border)),
        (" ", Style::default()),
        (prefix, theme.style(Tone::Accent)),
        ("/", theme.style(Tone::Muted)),
        (&query, theme.style(Tone::Fg)),
        (&cursor, theme.style(Tone::Accent)),
        (&" ".repeat(budget - used), Style::default()),
        (&bar, theme.style(Tone::Border)),
        (
            &cells_window(background, end, columns - end, symbols),
            Style::default(),
        ),
    ])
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
    theme: UiTheme,
) {
    if columns < 24 || rows_count < 8 {
        return;
    }
    let inner_width = 58usize.min(columns.saturating_sub(6));
    let max_visible = rows_count.saturating_sub(10).min(filtered.len()).max(1);
    let half = max_visible / 2;
    let mut start = panel.selected.saturating_sub(half);
    if start + max_visible > filtered.len() {
        start = filtered.len().saturating_sub(max_visible);
    }
    let chrome = PanelChrome::new(inner_width, symbols, theme);
    // Reserve the first slot; the grapheme-aware row is painted last.
    let mut content = vec![chrome.blank()];
    if wire_empty {
        let message = if inner_width < 32 {
            " No commands"
        } else {
            " no palette commands on the wire"
        };
        content.push(chrome.plain(message, Tone::Muted));
    } else if filtered.is_empty() {
        let message = if inner_width < 29 {
            " No matches"
        } else {
            " no commands match the filter"
        };
        content.push(chrome.plain(message, Tone::Muted));
    } else {
        for (index, command) in filtered
            .iter()
            .enumerate()
            .take((start + max_visible).min(filtered.len()))
            .skip(start)
        {
            let command = *command;
            let selected = index == panel.selected;
            let marker = if selected { symbols.select_marker } else { ' ' };
            let marker_style = if selected {
                theme.styled(Tone::Accent, Modifier::BOLD)
            } else {
                Style::default()
            };
            let glyph = crate::icons::command_icon(&command.command, symbols);
            let cmd = format!("/{}", command.command);
            let cmd = if inner_width >= 52 && visible_len(&cmd) <= 16 {
                pad(&cmd, 16, symbols)
            } else {
                cmd
            };
            content.push(chrome.row_styled(&[
                (" ", Style::default()),
                (&format!("{marker} "), marker_style),
                (glyph, theme.style(Tone::Info)),
                (" ", Style::default()),
                (
                    &cmd,
                    if selected {
                        marker_style
                    } else {
                        theme.style(Tone::Info)
                    },
                ),
                ("  ", theme.style(Tone::Muted)),
                (
                    &command.description,
                    if selected {
                        theme.styled(Tone::Fg, Modifier::BOLD)
                    } else {
                        theme.style(Tone::Fg)
                    },
                ),
            ]));
        }
    }
    // Enter only inserts a live selection into the composer for review.
    let controls = if filtered.get(panel.selected).is_some() {
        [
            " Up/Down  Enter fills draft  Esc close",
            " Up/Down  Enter fills draft  Esc",
            " Enter fills draft  Esc",
        ]
        .into_iter()
        .find(|hint| visible_len(hint) <= inner_width)
        .unwrap_or(" Enter insert  Esc")
    } else {
        " Esc close"
    };
    content.push(chrome.plain(controls, Tone::Info));
    let hint = chat_panel_margin_y(rows_count) + brand_extra_rows(columns, rows_count) + 1;
    if let Some(row) = frame.get_mut(hint) {
        *row = FrameRow::plain(" ".repeat(columns));
    }
    // Same center as render_panel. The result cap leaves both controls
    // and both borders in the frame even at the 24 x 8 minimum.
    let query_at = rows_count.saturating_sub(content.len() + 2) / 2 + 1;
    let query = frame
        .get(query_at)
        .map(|row| palette_query_row(&row.text, columns, &panel.filter, &chrome));
    render_panel(
        frame,
        columns,
        rows_count,
        &chrome,
        icon(symbols, "\u{2318}", ">"),
        "commands",
        content,
    );
    if let (Some(row), Some(query)) = (frame.get_mut(query_at), query) {
        *row = query;
    }
}

// ---------------------------------------------------------------------------
// Detail overlay, small read-only panel for /status and /cost|/usage
// ---------------------------------------------------------------------------

/// Use the same cell accounting as the painter, even for sanitized wire text.
fn status_cells(text: &str, symbols: &Symbols) -> usize {
    text.chars()
        .map(|ch| char_cells(sanitize(ch, symbols)))
        .sum()
}

/// Prefer path and word boundaries. Mark every unfinished line, including
/// a hard break in an unbroken ID, so no part can masquerade as the full ID.
fn wrap_status_value(value: &str, width: usize, symbols: &Symbols) -> Vec<String> {
    if status_cells(value, symbols) <= width {
        return vec![value.to_string()];
    }
    let marker = icon(symbols, " ↴", " >");
    let payload = width.saturating_sub(visible_len(marker)).max(1);
    let mut rows = Vec::new();
    let mut line = String::new();
    let mut cells = 0;
    for piece in value.split_inclusive([' ', '/']) {
        // Keep a hyphenated name together if it fits. Only an overwide
        // segment uses its own hyphens as additional break points.
        let parts = if status_cells(piece, symbols) <= payload {
            vec![piece]
        } else {
            piece.split_inclusive('-').collect()
        };
        for part in parts
            .into_iter()
            .flat_map(|part| wrap_cells(part, payload, symbols))
        {
            let count = status_cells(&part, symbols);
            if cells + count > payload && !line.is_empty() {
                line.push_str(marker);
                rows.push(std::mem::take(&mut line));
                cells = 0;
            }
            line.push_str(&part);
            cells += count;
        }
    }
    rows.push(line);
    rows
}

/// A single view model for /status painting and navigation. The old detail
/// panels still take their own logical rows and retain their page behavior.
pub(crate) struct StatusDetail {
    inner_width: usize,
    pub(crate) page_rows: usize,
    lines: Vec<String>,
}

impl StatusDetail {
    pub(crate) fn new(columns: usize, rows: usize, content: &[String], symbols: &Symbols) -> Self {
        let inner_width = columns.saturating_sub(6).clamp(22, 56);
        let width = inner_width - 1;
        let page_rows = rows.saturating_sub(4).max(1);
        let mut lines = Vec::new();
        for row in content {
            if status_cells(row, symbols) <= width {
                lines.push(row.clone());
            } else if let Some((label, value)) = row.split_once("  ") {
                // The data producer uses a twelve-cell label column. Keep
                // it at medium widths; stack the label when it would leave
                // too little room for a useful value on a narrow terminal.
                let stacked = width < 40;
                let indent = if stacked { 2 } else { 12 };
                let values =
                    wrap_status_value(value.trim_start_matches(' '), width - indent, symbols);
                if stacked {
                    lines.push(label.to_string());
                }
                for (i, value) in values.iter().enumerate() {
                    let lead = if i == 0 && !stacked { label } else { "" };
                    lines.push(format!("{lead:<indent$}{value}"));
                }
            } else {
                lines.extend(wrap_status_value(row, width, symbols));
            }
        }
        Self {
            inner_width,
            page_rows,
            lines,
        }
    }

    pub(crate) fn last_start(&self) -> usize {
        self.lines.len().saturating_sub(self.page_rows)
    }

    fn paint(
        self,
        frame: &mut [FrameRow],
        columns: usize,
        rows_count: usize,
        scroll: usize,
        symbols: &Symbols,
        theme: UiTheme,
    ) {
        let start = scroll.min(self.last_start());
        let end = (start + self.page_rows).min(self.lines.len());
        let chrome = PanelChrome::new(self.inner_width, symbols, theme);
        let mut rows: Vec<_> = self.lines[start..end]
            .iter()
            .map(|line| chrome.plain(&format!(" {line}"), Tone::Fg))
            .collect();
        if rows.is_empty() {
            rows.push(chrome.plain(" No status available", Tone::Muted));
        }
        rows.push(chrome.divider());
        let footer = if self.lines.len() > self.page_rows {
            let range = format!("{}-{end}/{}", start + 1, self.lines.len());
            let full = format!("{range}  PgUp/PgDn  Esc close");
            let compact = format!("{range}  PgUp/Dn Esc");
            if visible_len(&full) < self.inner_width {
                full
            } else if visible_len(&compact) < self.inner_width {
                compact
            } else {
                format!("{range}  Esc")
            }
        } else {
            "Esc close".to_string()
        };
        rows.push(chrome.plain(&format!(" {footer}"), Tone::Muted));
        clear_picker_page(frame, columns, rows_count);
        render_panel(
            frame,
            columns,
            rows_count,
            &chrome,
            icon(symbols, "▸", ">"),
            "status",
            rows,
        );
    }
}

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
    theme: UiTheme,
) {
    if columns < 24 || rows_count < 8 {
        return;
    }
    if title == "status" {
        StatusDetail::new(columns, rows_count, content, symbols)
            .paint(frame, columns, rows_count, scroll, symbols, theme);
        return;
    }
    let inner_width = 56usize.min(columns.saturating_sub(6));
    let budget = rows_count.saturating_sub(8).max(1);
    // Top-anchored, clamped so an out-of-range scroll can never panic or
    // blank: at the very end the last budget rows stay visible.
    let max_start = content.len().saturating_sub(budget);
    let start = scroll.min(max_start);
    let chrome = PanelChrome::new(inner_width, symbols, theme);
    let mut rows: Vec<FrameRow> = content
        .iter()
        .skip(start)
        .take(budget)
        .map(|line| chrome.plain(&format!(" {line}"), Tone::Fg))
        .collect();
    // /config lists the preference. The ANSI writer can still suppress color.
    // Reuse the visible spacer without shifting a data row or scroll offset.
    if title == "config" && start <= 1 && content.get(1).is_some_and(String::is_empty) {
        let pref = content.iter().find_map(|line| {
            line.strip_prefix("tui-color: ")?
                .split_whitespace()
                .next()
                .filter(|v| matches!(*v, "on" | "off"))
        });
        if let (Some(slot), Some(pref)) = (rows.get_mut(1 - start), pref) {
            let color = theme.color && !crossterm::style::Colored::ansi_color_disabled_memoized();
            let ansi = if color { "on" } else { "off" };
            let label = format!("Color pref: {pref}  ANSI color: {ansi}");
            let label = if label.len() < inner_width {
                label
            } else {
                format!("Pref:{pref} ANSI:{ansi}")
            };
            *slot = chrome.plain(&format!(" {label}"), Tone::Fg);
        }
    }
    if rows.is_empty() {
        rows.push(chrome.plain(" no content on the wire", Tone::Muted));
    }
    let position = if content.len() > budget {
        format!(" {}/{}", (start + budget).min(content.len()), content.len())
    } else {
        String::new()
    };
    if !position.is_empty() {
        rows.push(chrome.plain(&position, Tone::Muted));
    }
    render_panel(
        frame,
        columns,
        rows_count,
        &chrome,
        icon(symbols, "\u{25b8}", ">"),
        title,
        rows,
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
    theme: UiTheme,
) -> Option<bool> {
    if columns < 30 || rows_count < 10 {
        return None;
    }
    let inner_width = 66usize.min(columns.saturating_sub(6));
    let content_width = inner_width.saturating_sub(1).max(1);
    let chrome = PanelChrome::new(inner_width, symbols, theme);
    let mut content: Vec<FrameRow> = Vec::new();
    content.push(chrome.plain(
        " ALLOW THIS PROJECT TO REACH THE SELECTED MODEL?",
        Tone::Warning,
    ));
    for row in project_offer_lines(offer) {
        let tone = if row.starts_with("WARNING:") {
            Tone::Warning
        } else if row.starts_with("y confirm") {
            Tone::Muted
        } else {
            Tone::Fg
        };
        for piece in wrap_words(&row, content_width, symbols) {
            content.push(chrome.plain(&format!(" {piece}"), tone));
        }
    }
    Some(render_panel_with_coverage(
        frame,
        columns,
        rows_count,
        &chrome,
        icon(symbols, "\u{25c8}", "P"),
        "project access",
        content,
    ))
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
        rows.push("numeric limit, checked on apply".to_string());
    } else {
        rows.push("empty input clears selection".to_string());
    }
    rows.push(String::new());
    rows.push(buffer.display(symbols));
    rows.push(String::new());
    rows.push(
        icon(
            symbols,
            "Enter apply · Esc cancel",
            "Enter apply | Esc cancel",
        )
        .to_string(),
    );
    rows
}

/// Keep the setting's identity, active value and real controls together.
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
    theme: UiTheme,
) {
    if !settings_fit(columns, rows_count) {
        return;
    }
    let panel_rows = rows_count - 1; // keep the live status/notice below the editor
    let body_rows = panel_rows - 2; // top and bottom borders
    let inner_width = 64usize.min(columns.saturating_sub(6));
    let width = inner_width.saturating_sub(2);
    let chrome = PanelChrome::new(inner_width, symbols, theme);
    let fields = settings_edit_lines(label, key, numeric, buffer, symbols);

    // Wrap the human label by cells: the trailing words can name a different
    // limit or its units. Pin the key, at least one input row and the footer.
    let max_heading_rows = (body_rows - 3).min(3);
    let mut heading = wrap_words(&fields[0], width, symbols);
    if heading.len() > max_heading_rows {
        let last = max_heading_rows - 1;
        let remaining = heading[last..].join(" ");
        heading[last] = crate::slash::settings_excerpt(&remaining, width, symbols);
        heading.truncate(max_heading_rows);
    }
    let mut content: Vec<_> = heading
        .iter()
        .map(|line| chrome.plain(&format!(" {line}"), Tone::Accent))
        .collect();
    let setting = crate::slash::settings_excerpt(&fields[1], width, symbols);
    content.push(chrome.plain(&format!(" {setting}"), Tone::Muted));
    if content.len() + 2 < body_rows {
        let hint = if visible_len(&fields[2]) <= width {
            fields[2].as_str()
        } else if numeric {
            "Numeric value"
        } else {
            "Empty clears selection"
        };
        content.push(chrome.plain(&format!(" {hint}"), Tone::Fg));
    }

    // Preserve every input character (including spaces) and prefer model-id
    // boundaries. Don't locate the cursor by glyph: '|' can be real input.
    let mut remaining = fields[4].as_str();
    let mut before_caret = buffer.text[..buffer.cursor].chars().count();
    let mut caret = 0;
    let mut parts = Vec::new();
    while !remaining.is_empty() {
        let head = fit(remaining, width - 2, symbols);
        let mut end = head.len();
        if end < remaining.len() {
            if let Some((prefix, _)) = head.rsplit_once('/') {
                let next = remaining[prefix.len() + 1..]
                    .split('/')
                    .next()
                    .unwrap_or("");
                if !prefix.is_empty() && visible_len(next) <= width - 2 {
                    end = prefix.len() + 1;
                }
            }
        }
        let (part, rest) = remaining.split_at(end);
        let count = part.chars().count();
        if before_caret >= count {
            caret = parts.len() + 1;
            before_caret -= count;
        } else {
            before_caret = 0;
        }
        parts.push(part);
        remaining = rest;
    }
    // Drop decorative space before input, never the action row or caret.
    let capacity = body_rows - content.len() - 1;
    let start = (caret + 1).saturating_sub(capacity);
    if parts.len() < capacity {
        content.push(chrome.blank());
    }
    for (index, part) in parts.iter().skip(start).take(capacity).enumerate() {
        let clipped =
            (index == 0 && start > 0) || (index + 1 == capacity && start + capacity < parts.len());
        let prefix = if clipped {
            if symbols.ascii {
                '+'
            } else {
                '…'
            }
        } else if index == 0 {
            symbols.select_marker
        } else {
            ' '
        };
        content.push(chrome.plain(&format!(" {prefix} {part}"), Tone::Info));
    }
    let footer = if visible_len(&fields[6]) <= width {
        fields[6].as_str()
    } else {
        "Enter apply Esc cancel"
    };
    content.push(chrome.plain(&format!(" {footer}"), Tone::Fg));
    clear_picker_page(frame, columns, panel_rows);
    render_panel(
        frame,
        columns,
        panel_rows,
        &chrome,
        icon(symbols, "\u{2699}", "*"),
        "edit setting",
        content,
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
    theme: UiTheme,
) {
    if columns < 30 || rows_count < 10 {
        return;
    }
    let inner_width = 72usize.min(columns.saturating_sub(6));
    render_wrapped_panel(
        frame,
        columns,
        rows_count,
        inner_width,
        icon(symbols, "\u{21ea}", "S"),
        "export preview",
        lines,
        symbols,
        theme,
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

/// Keep the action and all decision copy in the same frame. If they do not
/// fit after removing decorative gaps, own the page with a cancel-only pause.
pub fn overlay_compact_panel(
    frame: &mut [FrameRow],
    columns: usize,
    rows_count: usize,
    label: &str,
    in_flight: bool,
    symbols: &Symbols,
    theme: UiTheme,
) -> bool {
    let rows_count = rows_count.min(frame.len());
    clear_picker_page(frame, columns, rows_count);
    let glyph = icon(symbols, "\u{25a4}", "C");
    let title = "compact context";
    if !in_flight && columns >= 30 && rows_count >= 10 {
        let chrome = PanelChrome::new(72.min(columns - 6), symbols, theme);
        let fields = compact_confirm_lines(label);
        let mut content = Vec::new();
        for (index, line) in fields[..fields.len() - 1].iter().enumerate() {
            if line.is_empty() {
                content.push(None);
                continue;
            }
            let tone = if index == 0 { Tone::Accent } else { Tone::Fg };
            for piece in wrap_words(line, chrome.inner_width - 1, symbols) {
                content.push(Some(chrome.plain(&format!(" {piece}"), tone)));
            }
        }
        let action = icon(
            symbols,
            " y compact · Esc cancel",
            " y compact | Esc cancel",
        );
        content.push(Some(chrome.plain(action, Tone::Info)));
        if content.len() + 2 > rows_count {
            content.retain(Option::is_some);
        }
        if content.len() + 2 <= rows_count {
            let content = content
                .into_iter()
                .map(|row| row.unwrap_or_else(|| chrome.blank()))
                .collect();
            render_panel(frame, columns, rows_count, &chrome, glyph, title, content);
            return true;
        }
    }

    if columns >= 24 && rows_count >= 5 {
        let chrome = PanelChrome::new((columns - 4).min(42), symbols, theme);
        let content = if in_flight {
            vec![
                chrome.plain(" Compaction sent", Tone::Info),
                chrome.plain(" Waiting for result", Tone::Muted),
            ]
        } else {
            vec![
                chrome.plain(" Compaction paused", Tone::Info),
                chrome.plain(" Enlarge to review", Tone::Muted),
                chrome.plain(" Esc cancel", Tone::Fg),
            ]
        };
        render_panel(frame, columns, rows_count, &chrome, glyph, title, content);
    } else {
        // Preserve the exit at even one row. Pending never advertises an exit
        // or approval that the in-flight key route will not honor.
        let details: &[&[&str]] = if in_flight {
            &[
                &["Compaction sent", "Pending"],
                &["Waiting for result", "Waiting"],
            ]
        } else {
            &[
                &["Esc cancel", "Esc"],
                &["Compaction paused", "Paused"],
                &["Enlarge to review", "Enlarge"],
            ]
        };
        for (row, alternatives) in frame.iter_mut().take(rows_count).zip(details) {
            if let Some(text) = alternatives.iter().find(|text| text.len() <= columns) {
                *row = FrameRow::plain(pad(text, columns, symbols));
            }
        }
    }
    false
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
    theme: UiTheme,
) -> Option<bool> {
    if columns < 30 || rows_count < 10 {
        return None;
    }
    let inner_width = 72usize.min(columns.saturating_sub(6));
    Some(render_wrapped_panel(
        frame,
        columns,
        rows_count,
        inner_width,
        icon(symbols, "\u{21bb}", "R"),
        "retry",
        &retry_confirm_lines(),
        symbols,
        theme,
    ))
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
    theme: UiTheme,
) {
    if columns < 30 || rows_count < 10 {
        return;
    }
    let inner_width = 72usize.min(columns.saturating_sub(6));
    render_wrapped_panel(
        frame,
        columns,
        rows_count,
        inner_width,
        icon(symbols, "\u{2713}", "*"),
        "compaction result",
        &compact_result_lines(result),
        symbols,
        theme,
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
    theme: UiTheme,
) -> Option<bool> {
    if columns < 30 || rows_count < 10 {
        return None;
    }
    let inner_width = 66usize.min(columns.saturating_sub(6));
    Some(render_wrapped_panel(
        frame,
        columns,
        rows_count,
        inner_width,
        icon(symbols, "\u{21b6}", "U"),
        "undo",
        &undo_overlay_lines(confirmation),
        symbols,
        theme,
    ))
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
        format!("Run: {}", confirmation.run_id.as_deref().unwrap_or("none")),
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
    theme: UiTheme,
) -> Option<bool> {
    if columns < 30 || rows_count < 10 {
        return None;
    }
    let inner_width = 66usize.min(columns.saturating_sub(6));
    Some(render_wrapped_panel(
        frame,
        columns,
        rows_count,
        inner_width,
        icon(symbols, "\u{26a0}", "!"),
        "agent revoke",
        &revoke_overlay_lines(confirmation),
        symbols,
        theme,
    ))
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
    if window >= 1024 * 1024 && window % (1024 * 1024) == 0 {
        format!("{}M", window / (1024 * 1024))
    } else if window >= 1024 {
        format!("{}k", window / 1024)
    } else {
        window.to_string()
    }
}

/// Flatten the wire catalog into picker rows: attached providers first with
/// their models grouped underneath, unattached providers as single rows.
/// Production pickers are provider-scoped (`model_rows_for_provider`); this
/// flattened view survives for the catalog-level unit tests only.
#[cfg(test)]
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
    /// Index into the FILTERED row list of the selected provider.
    pub selected: usize,
    pub scope: ModelPickerScope,
    /// Which pane owns navigation keys. Tab and Shift+Tab toggle it.
    pub focused: PickerPane,
    /// Index into the provider list derived from the wire catalog.
    pub provider: usize,
    /// `provider/id` of the active session model, marked with the success
    /// check in the model pane. None when the catalog was opened without a
    /// current model, never a fabricated mark.
    pub current_model: Option<String>,
}

/// Which half of the model picker owns the keys.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum PickerPane {
    Providers,
    #[default]
    Models,
}

/// One provider row: the honest catalog facts the picker can show without
/// loading anything asynchronously.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderEntry {
    pub name: String,
    pub attached: bool,
    pub model_count: usize,
}

impl ModelPicker {
    pub fn new(scope: ModelPickerScope) -> Self {
        Self {
            filter: String::new(),
            selected: 0,
            scope,
            focused: PickerPane::Models,
            provider: 0,
            current_model: None,
        }
    }

    /// Open the picker at the provider that owns `current_model`, focusing
    /// the models pane only when that provider has models. Mirrors TS
    /// `openModelPicker` focus derivation.
    pub fn for_catalog(
        scope: ModelPickerScope,
        catalog: &[WireProviderCatalog],
        current_model: &str,
    ) -> Self {
        let mut picker = Self::new(scope);
        if !current_model.is_empty() {
            picker.current_model = Some(current_model.to_string());
        }
        if let Some(index) = catalog.iter().position(|provider| {
            provider
                .models
                .iter()
                .any(|model| model.id == current_model)
        }) {
            picker.provider = index;
        } else if let Some(index) = catalog
            .iter()
            .position(|provider| !provider.models.is_empty())
        {
            picker.provider = index;
        }
        picker.focused = if catalog
            .get(picker.provider)
            .map(|provider| !provider.models.is_empty())
            .unwrap_or(false)
        {
            PickerPane::Models
        } else {
            PickerPane::Providers
        };
        // Preselect the current (or pending) model inside its provider so
        // the first Enter is the operator's actual choice, not row zero.
        let rows = model_rows_for_provider(catalog, picker.provider);
        if let Some(index) = rows
            .iter()
            .position(|row| row.model_id.as_deref() == Some(current_model))
        {
            picker.selected = index;
        }
        picker
    }

    pub fn toggle_pane(&mut self) {
        self.focused = match self.focused {
            PickerPane::Providers => PickerPane::Models,
            PickerPane::Models => PickerPane::Providers,
        };
    }

    pub fn clear_filter(&mut self) {
        self.filter.clear();
        self.selected = 0;
    }

    /// Select a provider row and reset the models-side query, exactly like
    /// TS `selectModelPickerProvider`.
    pub fn select_provider(&mut self, index: usize, providers: &[ProviderEntry]) {
        self.provider = if providers.is_empty() {
            0
        } else {
            index % providers.len()
        };
        self.clear_filter();
    }

    /// Move the provider selection with wrap-around.
    pub fn move_provider(&mut self, delta: isize, providers: &[ProviderEntry]) {
        if providers.is_empty() {
            return;
        }
        let count = providers.len() as isize;
        let next = ((self.provider as isize + delta) % count + count) % count;
        self.select_provider(next as usize, providers);
    }

    pub fn provider_name<'a>(&self, providers: &'a [ProviderEntry]) -> Option<&'a str> {
        providers
            .get(self.provider)
            .map(|entry| entry.name.as_str())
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

    /// Move to the previous selectable row, wrapping from the first back to
    /// the last exactly like a cycle: Up at the top never dead-ends.
    pub fn move_up(&mut self, filtered: &[&ModelRow]) {
        let selectable: Vec<usize> = filtered
            .iter()
            .enumerate()
            .filter(|(_, row)| row.model_id.is_some())
            .map(|(index, _)| index)
            .collect();
        let Some(&last) = selectable.last() else {
            return;
        };
        let next = selectable
            .iter()
            .rev()
            .find(|&&index| index < self.selected)
            .copied()
            .unwrap_or(last);
        self.selected = next;
    }

    /// Move to the next selectable row, wrapping from the last back to the
    /// first.
    pub fn move_down(&mut self, filtered: &[&ModelRow]) {
        let selectable: Vec<usize> = filtered
            .iter()
            .enumerate()
            .filter(|(_, row)| row.model_id.is_some())
            .map(|(index, _)| index)
            .collect();
        let Some(&first) = selectable.first() else {
            return;
        };
        let next = selectable
            .iter()
            .find(|&&index| index > self.selected)
            .copied()
            .unwrap_or(first);
        self.selected = next;
    }

    pub fn type_char(&mut self, ch: char) {
        self.filter.push(ch);
        self.selected = 0;
    }

    pub fn backspace(&mut self) {
        self.filter.pop();
        self.selected = 0;
    }

    /// Selectable row indices in the filtered list.
    fn selectable_indices(filtered: &[&ModelRow]) -> Vec<usize> {
        filtered
            .iter()
            .enumerate()
            .filter(|(_, row)| row.model_id.is_some())
            .map(|(index, _)| index)
            .collect()
    }

    /// Move `page` selectable rows without wrapping, clamped at both ends.
    /// PageUp/PageDown keep the cursor on a real model even when the list is
    /// shorter than one page.
    pub fn move_page(&mut self, delta: isize, filtered: &[&ModelRow], page: usize) {
        let selectable = Self::selectable_indices(filtered);
        if selectable.is_empty() {
            return;
        }
        let position = selectable
            .iter()
            .position(|&index| index >= self.selected)
            .unwrap_or(selectable.len() - 1);
        let page = page.max(1) as isize;
        let next = (position as isize + delta.signum() * page)
            .clamp(0, selectable.len() as isize - 1) as usize;
        self.selected = selectable[next];
    }

    /// Home: first selectable row.
    pub fn move_home(&mut self, filtered: &[&ModelRow]) {
        if let Some(&first) = Self::selectable_indices(filtered).first() {
            self.selected = first;
        }
    }

    /// End: last selectable row.
    pub fn move_end(&mut self, filtered: &[&ModelRow]) {
        if let Some(&last) = Self::selectable_indices(filtered).last() {
            self.selected = last;
        }
    }

    /// The model id the selection currently points at, if selectable.
    pub fn chosen_model<'a>(&self, filtered: &[&'a ModelRow]) -> Option<&'a str> {
        filtered
            .get(self.selected)
            .and_then(|row| row.model_id.as_deref())
    }
}

/// One entry per provider in wire order. Attached providers may carry
/// models; idle providers are listed honestly and never become a source.
pub fn provider_entries(catalog: &[WireProviderCatalog]) -> Vec<ProviderEntry> {
    catalog
        .iter()
        .map(|provider| ProviderEntry {
            name: provider.name.clone(),
            attached: provider.attached,
            model_count: provider.models.len(),
        })
        .collect()
}

fn model_display(model: &crate::protocol::WireModelEntry) -> String {
    let mut display = if model.name != model.id {
        format!("{} ({})", model.name, model.id)
    } else {
        model.id.clone()
    };
    if let Some(window) = model.context_window {
        display.push_str(&format!("  {}", humanize_context(window)));
    }
    if let Some(max) = model.max_output_tokens {
        display.push_str(&format!("  {} out", humanize_context(max)));
    }
    if let Some(input) = model.input_price.as_deref() {
        display.push_str(&format!("  {input}"));
    }
    if let Some(capabilities) = &model.capabilities {
        if !capabilities.is_empty() {
            display.push_str(&format!("  [{}]", capabilities.join(",")));
        }
    }
    display
}

/// Rows of exactly one provider: the models pane's source.
pub fn model_rows_for_provider(catalog: &[WireProviderCatalog], index: usize) -> Vec<ModelRow> {
    let Some(provider) = catalog.get(index) else {
        return Vec::new();
    };
    provider
        .models
        .iter()
        .map(|model| ModelRow {
            provider_name: provider.name.clone(),
            model_id: Some(model.id.clone()),
            display: model_display(model),
        })
        .collect()
}

/// Known capability words mapped to crisp badges. The mapping is additive:
/// an unrecognized capability renders verbatim in the muted tone instead of
/// being dropped or turned into a claim the wire never made. ASCII degrades
/// to `[R]`, `[V]`, `[T]`.
pub fn model_capability_badges(
    model: &crate::protocol::WireModelEntry,
    symbols: &Symbols,
) -> Vec<(String, Tone)> {
    let mut out: Vec<(String, Tone)> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for capability in model.capabilities.iter().flatten() {
        let key = capability.to_lowercase();
        let badge = if key.contains("reason") || key.contains("think") {
            Some(icon(symbols, "\u{26a1}", "[R]"))
        } else if key.contains("vision") || key.contains("image") {
            Some(icon(symbols, "\u{25c9}", "[V]"))
        } else if key.contains("tool") {
            Some(icon(symbols, "\u{2692}", "[T]"))
        } else {
            None
        };
        match badge {
            Some(badge) => {
                let dedupe = badge.to_string();
                if seen.contains(&dedupe) {
                    continue;
                }
                seen.push(dedupe);
                out.push((badge.to_string(), Tone::Info));
            }
            None => {
                if seen.contains(&key) {
                    continue;
                }
                seen.push(key);
                out.push((capability.clone(), Tone::Muted));
            }
        }
    }
    out
}

/// Resolve the wire entry behind a picker row. Provider name disambiguates
/// identical ids across providers; the fallback scans ids only.
fn model_entry_for_row<'a>(
    catalog: &'a [WireProviderCatalog],
    row: &ModelRow,
) -> Option<&'a crate::protocol::WireModelEntry> {
    let id = row.model_id.as_deref()?;
    let provider = catalog
        .iter()
        .find(|provider| provider.name == row.provider_name)
        .or_else(|| {
            catalog
                .iter()
                .find(|provider| provider.models.iter().any(|model| model.id == id))
        })?;
    provider.models.iter().find(|model| model.id == id)
}

/// Fit a typed query into `width` cells keeping its TAIL visible: the
/// newest typed characters are what the operator is checking, so a narrow
/// search bar elides the head with a single ellipsis instead of hiding the
/// needle.
pub(crate) fn tail_fit(value: &str, width: usize, symbols: &Symbols) -> String {
    let total = visible_len(value);
    if total <= width {
        return value.to_string();
    }
    if width <= 1 {
        return cells_window(value, total.saturating_sub(width), width, symbols);
    }
    let marker = if symbols.ascii { ".." } else { "\u{2026}" };
    let marker_width = visible_len(marker);
    let rest = cells_window(
        value,
        total.saturating_sub(width.saturating_sub(marker_width)),
        width.saturating_sub(marker_width),
        symbols,
    );
    format!("{marker}{rest}")
}

/// Keep the distinguishing end of a label. For scoped IDs the namespace
/// and trailing complete components are more useful than a clipped prefix.
pub(crate) fn picker_label(value: &str, width: usize, symbols: &Symbols, is_id: bool) -> String {
    if visible_len(value) <= width {
        return fit(value, width, symbols);
    }
    if !is_id {
        if let Some((head, last)) = value.rsplit_once(' ') {
            let room = width.saturating_sub(visible_len(last) + 1);
            if room >= 8 && !last.is_empty() {
                return format!(
                    "{} {last}",
                    crate::slash::settings_excerpt(head, room, symbols)
                );
            }
        }
        return crate::slash::settings_excerpt(value, width, symbols);
    }
    let delimiter = if value.contains('/') { '/' } else { '-' };
    if let Some((first, _)) = value.split_once(delimiter) {
        let dots = icon(symbols, "…", "...");
        let prefix = format!("{first}{delimiter}{dots}{delimiter}");
        let room = width.saturating_sub(visible_len(&prefix));
        let mut start = value.len();
        for (index, _) in value.rmatch_indices(delimiter) {
            if visible_len(&value[index + 1..]) > room {
                break;
            }
            start = index + 1;
        }
        if start < value.len() {
            return format!("{prefix}{}", &value[start..]);
        }
    }
    tail_fit(value, width, symbols)
}

/// Resolve elisions against the whole filtered provider, not the current
/// viewport. One raw ID always gets one label, even if it occurs twice.
fn model_list_labels<'a>(
    filtered: &[&'a ModelRow],
    width: usize,
    symbols: &Symbols,
) -> std::collections::HashMap<&'a str, String> {
    use ratatui::buffer::CellWidth;
    use std::collections::{BTreeMap, HashMap, HashSet};

    // Paragraph drops standalone zero-cell graphemes. Reserve what is
    // actually painted, including any sanitized controls, without padding.
    let key = |value: &str| {
        if value.bytes().all(|b| b.is_ascii_graphic() || b == b' ') {
            return value.trim_end().to_owned();
        }
        let clean: String = value.chars().map(|ch| sanitize(ch, symbols)).collect();
        let span = Span::raw(clean.as_str());
        let painted: String = span
            .styled_graphemes(Style::default())
            .filter(|glyph| glyph.symbol.cell_width() > 0)
            .map(|glyph| glyph.symbol)
            .collect();
        painted.trim_end().to_owned()
    };
    let mut labels = HashMap::new();
    let mut groups = BTreeMap::<String, Vec<&str>>::new();
    for id in filtered.iter().filter_map(|row| row.model_id.as_deref()) {
        if labels.contains_key(id) {
            continue;
        }
        let label = picker_label(id, width, symbols, true);
        groups.entry(key(&label)).or_default().push(id);
        labels.insert(id, label);
    }
    if groups.len() == labels.len() {
        return labels;
    }

    // Reserve even the labels of unrelated groups before choosing any
    // replacements. A literal ID can itself contain an ellipsis.
    let mut used: HashSet<_> = groups.keys().cloned().collect();
    let dots = icon(symbols, "…", "...");
    let short = icon(symbols, "…", "..");
    // Every rejected numbered alias consumes a different reserved label.
    // Share one finite pool across the entire redraw, not one per model.
    let mut serials = 1..=2 * labels.len() + 1;
    for ids in groups.values_mut().filter(|group| group.len() > 1) {
        // In reversed order the two neighbours suffice to find an ID's
        // longest shared tail. Avoid comparing every pair on each redraw.
        ids.sort_unstable_by(|a, b| a.bytes().rev().cmp(b.bytes().rev()));
        for (index, &id) in ids.iter().enumerate() {
            if visible_len(id) <= width {
                continue;
            }
            let shared = |other: &str| {
                id.chars()
                    .rev()
                    .zip(other.chars().rev())
                    .take_while(|(a, b)| a == b)
                    .map(|(ch, _)| ch.len_utf8())
                    .sum::<usize>()
            };
            let left = if index > 0 { shared(ids[index - 1]) } else { 0 };
            let right = ids.get(index + 1).map_or(0, |next| shared(next));
            let pivot = id.len() - left.max(right);
            let sep = if id.contains('/') { '/' } else { '-' };
            let inner = id[pivot..].find(sep).map(|i| pivot + i);
            let mut accept = |text: String| {
                let cells = visible_len(&text);
                // The panel refits by scalar. A newly exposed joined glyph
                // must not push the border off the row on that second pass.
                (cells <= width
                    && text.chars().map(char_cells).sum::<usize>() == cells
                    && key(&text) == text.trim_end()
                    && used.insert(text.trim_end().to_owned()))
                .then_some(text)
            };

            // Prefer a complete suffix. If its distinguishing part is too
            // far left, omit the shared tail and mark both cuts explicitly.
            let mut replacement = None;
            for end in std::iter::once(id.len()).chain(inner).filter(|_| pivot > 0) {
                let trail = if end < id.len() {
                    format!("{sep}{dots}")
                } else {
                    String::new()
                };
                let head = &id[..end];
                let room = width.saturating_sub(visible_len(&trail));
                if visible_len(head) <= room {
                    replacement = accept(format!("{head}{trail}"));
                } else {
                    let budget = room.saturating_sub(visible_len(dots) + 1);
                    let mut start = end;
                    for (i, _) in head.rmatch_indices(sep) {
                        if visible_len(&head[i + 1..]) > budget {
                            break;
                        }
                        start = i + 1;
                    }
                    if start < pivot {
                        replacement = accept(format!("{dots}{sep}{}{trail}", &head[start..]));
                    }
                }
                if replacement.is_some() {
                    break;
                }
            }

            let replacement = replacement.or_else(|| {
                // Compact fallback: clip only printable ASCII. For another
                // script or a joined cluster show the differing code point
                // rather than splitting a glyph or re-fitting it repeatedly.
                let stem = if pivot == 0 { id } else { &id[..pivot] };
                let plain = stem.bytes().all(|b| b.is_ascii_graphic() || b == b' ');
                let escaped;
                let fragment = if plain {
                    stem
                } else {
                    let point = stem.chars().next_back().unwrap_or_default() as u32;
                    escaped = format!("{short}U+{point:04X}");
                    &escaped
                };
                let trail = if plain && stem == id { "" } else { short };
                std::iter::once(String::new())
                    .chain(serials.by_ref().map(|n| format!("#{n} ")))
                    .find_map(|prefix| {
                        let room = width.saturating_sub(prefix.len() + visible_len(trail));
                        let text = tail_fit(fragment, room, symbols);
                        accept(format!("{prefix}{text}{trail}"))
                    })
            });
            if let Some(label) = replacement {
                labels.insert(id, label);
            }
        }
    }
    labels
}

/// Separate the searchable name from the exact selected ID. On short
/// screens the list carries the ID and this strip only adds the name.
fn model_detail_rows(
    row: &ModelRow,
    catalog: &[WireProviderCatalog],
    chrome: &PanelChrome<'_>,
    compact: bool,
) -> Vec<FrameRow> {
    let entry = model_entry_for_row(catalog, row);
    let id = row.model_id.as_deref().unwrap_or(&row.display);
    let width = chrome.inner_width - 2;
    let symbols = chrome.symbols;
    let theme = chrome.theme;
    let mut lines = Vec::new();
    if let Some(model) = entry.filter(|model| model.name != id && !model.name.is_empty()) {
        let name = picker_label(&model.name, width, symbols, false);
        lines.push(chrome.plain(&format!(" {name}"), Tone::Info));
    }
    if compact {
        return lines;
    }
    // A continuation starts at a complete path segment and hangs under
    // the ID. If even two lines cannot hold it, use the same explicit
    // elision as the list, never a partial unmarked identifier.
    let id_width = visible_len(id);
    let split = if id_width > width && id_width <= 2 * width - 2 {
        id.rmatch_indices('/').find(|(i, _)| {
            let first = visible_len(&id[..i + 1]);
            first <= width && id_width - first + 2 <= width
        })
    } else {
        None
    };
    if let Some((index, _)) = split {
        let (head, tail) = id.split_at(index + 1);
        lines.push(chrome.plain(&format!(" {head}"), Tone::Fg));
        lines.push(chrome.plain(&format!("   {tail}"), Tone::Fg));
    } else {
        let id = picker_label(id, width, symbols, true);
        lines.push(chrome.plain(&format!(" {id}"), Tone::Fg));
    }
    let mut facts: Vec<(String, Style)> = Vec::new();
    if let Some(entry) = entry {
        if let Some(window) = entry.context_window {
            facts.push((
                format!("{} ctx", humanize_context(window)),
                theme.style(Tone::Muted),
            ));
        }
        if let Some(max) = entry.max_output_tokens {
            facts.push((
                format!("{} out", humanize_context(max)),
                theme.style(Tone::Muted),
            ));
        }
        match (entry.input_price.as_deref(), entry.output_price.as_deref()) {
            (Some(input), Some(output)) => facts.push((
                format!("{input} in / {output} out"),
                theme.style(Tone::Info),
            )),
            (Some(input), None) => facts.push((format!("{input} in"), theme.style(Tone::Info))),
            (None, Some(output)) => facts.push((format!("{output} out"), theme.style(Tone::Info))),
            (None, None) => {}
        }
        if let Some(capabilities) = entry.capabilities.as_ref() {
            if !capabilities.is_empty() {
                facts.extend(
                    capabilities
                        .iter()
                        .cloned()
                        .map(|label| (label, theme.style(Tone::Fg))),
                );
            }
        }
    }
    // The price pair, bounds and capability labels are complete facts;
    // never print just a currency sign or half a price.
    if facts.is_empty() {
        lines.push(chrome.plain(" no wire metadata", Tone::Muted));
    } else {
        let mut used = 0;
        let mut parts = vec![(" ", Style::default())];
        let sep = icon(symbols, " · ", " | ");
        for (fact, style) in &facts {
            let length = visible_len(fact) + if used == 0 { 0 } else { visible_len(sep) };
            if used + length <= width {
                if used > 0 {
                    parts.push((sep, theme.style(Tone::Muted)));
                }
                parts.push((fact.as_str(), *style));
                used += length;
            }
        }
        if used > 0 {
            lines.push(chrome.row_styled(&parts));
        }
    }
    lines
}

/// Overlay the model picker: a styled header, a dedicated search bar, the
/// provider and model panes joined at wide terminals (the focused pane alone
/// when narrow), a selected-model detail strip and a width-tiered key
/// legend. Honest empty states for absent and empty catalogs; no background
/// is ever painted.
pub fn overlay_model_panel(
    frame: &mut [FrameRow],
    columns: usize,
    rows_count: usize,
    picker: &ModelPicker,
    filtered: &[&ModelRow],
    catalog: Option<&[WireProviderCatalog]>,
    symbols: &Symbols,
    theme: UiTheme,
) {
    if columns < 24 || rows_count < 8 {
        return;
    }
    let wide = columns >= 88;
    let inner_width = 96usize.min(columns - 6);
    let provider_width = if wide { 24 } else { inner_width };
    let model_width = if wide {
        inner_width - provider_width - 1
    } else {
        inner_width
    };
    let focus_providers = picker.focused == PickerPane::Providers;
    let providers = provider_entries(catalog.unwrap_or(&[]));
    let catalog_rows = catalog.unwrap_or(&[]);
    let scope_label = match picker.scope {
        ModelPickerScope::Default if inner_width < 25 => "new sessions",
        ModelPickerScope::Session if inner_width < 30 => "this chat",
        ModelPickerScope::Default => "model (new sessions)",
        ModelPickerScope::Session => "model (this conversation)",
    };
    let provider_label = picker.provider_name(&providers).unwrap_or("no provider");
    let chrome = PanelChrome::new(inner_width, symbols, theme);
    let compact = rows_count < 16;
    let selected = filtered.get(picker.selected).copied();
    let details = if rows_count >= 12 && !focus_providers {
        selected
            .map(|row| model_detail_rows(row, catalog_rows, &chrome, compact))
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    // Two borders, status, search, heading, lower rule and footer.
    // At eight rows drop the search rule, never the active choice.
    let search_rule = rows_count > 8;
    let fixed = 7 + usize::from(search_rule) + details.len();
    let body_rows = rows_count
        .saturating_sub(fixed)
        .clamp(1, if compact { 4 } else { 12 });

    // Pane contents, windowed around each selection. Provider rows are the
    // honest catalog entries; model rows are the filtered slice the caller
    // already derived.
    let mut provider_body: Vec<FrameRow> = Vec::new();
    if providers.is_empty() {
        provider_body.push(styled_segments(&[(
            if provider_width < 26 {
                " No providers"
            } else {
                " no providers on the wire"
            },
            theme.style(Tone::Muted),
        )]));
    } else {
        let mut start = picker.provider.saturating_sub(body_rows / 2);
        if start + body_rows > providers.len() {
            start = providers.len().saturating_sub(body_rows);
        }
        for (index, provider) in providers.iter().enumerate().skip(start).take(body_rows) {
            let selected = index == picker.provider;
            let marker = if selected && focus_providers {
                symbols.select_marker
            } else {
                ' '
            };
            let glyph = if provider.attached {
                symbols.session_running
            } else {
                symbols.session_idle
            };
            let marker_style = if selected {
                theme.styled(Tone::Accent, Modifier::BOLD)
            } else {
                Style::default()
            };
            let count = format!(" ({})", provider.model_count);
            let name = picker_label(
                &provider.name,
                provider_width.saturating_sub(6 + visible_len(&count)),
                symbols,
                false,
            );
            provider_body.push(styled_segments(&[
                (" ", Style::default()),
                (format!("{marker} ").as_str(), marker_style),
                (
                    glyph.to_string().as_str(),
                    theme.style(if provider.attached {
                        Tone::Success
                    } else {
                        Tone::Muted
                    }),
                ),
                (
                    format!(" {name}").as_str(),
                    if selected {
                        theme.styled(Tone::Accent, Modifier::BOLD)
                    } else {
                        theme.style(Tone::Fg)
                    },
                ),
                (&count, theme.style(Tone::Muted)),
            ]));
        }
    }

    let mut model_body: Vec<FrameRow> = Vec::new();
    match catalog {
        None | Some([]) => model_body.push(styled_segments(&[(
            if model_width < 30 {
                " No catalog"
            } else {
                " no model catalog on the wire"
            },
            theme.style(Tone::Muted),
        )])),
        Some(_) if filtered.is_empty() => {
            let message = if picker.filter.is_empty() {
                if model_width < 31 {
                    " No models"
                } else {
                    " no models under this provider"
                }
            } else {
                if model_width < 37 {
                    " No models match"
                } else {
                    " No models match the current filter."
                }
            };
            model_body.push(styled_segments(&[(message, theme.style(Tone::Muted))]));
        }
        Some(_) => {
            let labels = model_list_labels(filtered, model_width - 6, symbols);
            let half = body_rows / 2;
            let mut start = picker.selected.saturating_sub(half);
            if start + body_rows > filtered.len() {
                start = filtered.len().saturating_sub(body_rows);
            }
            for (index, row) in filtered.iter().enumerate().skip(start).take(body_rows) {
                let selected = index == picker.selected;
                let marker = if selected && !focus_providers {
                    symbols.select_marker
                } else {
                    ' '
                };
                let marker_style = if selected {
                    theme.styled(Tone::Accent, Modifier::BOLD)
                } else {
                    Style::default()
                };
                let current = row.model_id.is_some()
                    && picker.current_model.as_deref() == row.model_id.as_deref();
                let mut segments: Vec<(String, Style)> = Vec::new();
                segments.push((" ".to_string(), Style::default()));
                segments.push((format!("{marker} "), marker_style));
                if current {
                    segments.push((
                        format!("{} ", icon(symbols, "\u{2713}", "*")),
                        theme.styled(Tone::Success, Modifier::BOLD),
                    ));
                } else {
                    segments.push(("  ".to_string(), Style::default()));
                }
                let label = row
                    .model_id
                    .as_deref()
                    .and_then(|id| labels.get(id))
                    .cloned()
                    .unwrap_or_else(|| picker_label(&row.display, model_width - 6, symbols, true));
                let mut room = (model_width - 6).saturating_sub(visible_len(&label));
                segments.push((
                    label,
                    if selected {
                        theme.styled(Tone::Accent, Modifier::BOLD)
                    } else {
                        theme.style(Tone::Fg)
                    },
                ));
                let mut append = |text: String, tone| {
                    let cells = visible_len(&text);
                    if cells <= room {
                        segments.push((text, theme.style(tone)));
                        room -= cells;
                    }
                };
                if let Some(entry) = model_entry_for_row(catalog_rows, row) {
                    if let Some(window) = entry.context_window {
                        append(format!("  {}", humanize_context(window)), Tone::Muted);
                    }
                    for (badge, tone) in model_capability_badges(entry, symbols) {
                        append(format!(" {badge}"), tone);
                    }
                    if let Some(input) = entry.input_price.as_deref() {
                        append(format!("  {input}"), Tone::Info);
                    }
                }
                model_body.push(styled_segments(
                    &segments
                        .iter()
                        .map(|(text, style)| (text.as_str(), *style))
                        .collect::<Vec<_>>(),
                ));
            }
        }
    }

    // Keep the selected provider and the newest typed characters readable.
    let attached = providers
        .iter()
        .filter(|provider| provider.attached)
        .count();
    let summary = if inner_width >= 52
        || inner_width >= 34 && visible_len(provider_label) + 16 <= inner_width
    {
        format!("  {attached}/{} attached", providers.len())
    } else {
        String::new()
    };
    let label_room = inner_width.saturating_sub(2 + visible_len(&summary));
    let provider = picker_label(provider_label, label_room, symbols, false);
    let mut content = vec![chrome.row_styled(&[
        (" ", Style::default()),
        (
            &pad(&provider, label_room, symbols),
            theme.style(Tone::Info),
        ),
        (&summary, theme.style(Tone::Muted)),
    ])];

    let total_models = catalog_rows
        .get(picker.provider)
        .map_or(0, |p| p.models.len())
        .max(filtered.len());
    let badge = format!("{}/{}", filtered.len(), total_models);
    let search = icon(symbols, "⌕ ", "/ ");
    let query_room = inner_width.saturating_sub(3 + visible_len(search) + 1 + visible_len(&badge));
    let placeholder = picker.filter.is_empty();
    let (prefix, query, cursor) = if focus_providers {
        // This pane cannot accept typing. Keep an existing filter visible
        // without drawing an insertion caret or inviting an ignored key.
        let query = if !placeholder {
            format!(
                "filter: {}",
                tail_fit(&picker.filter, query_room.saturating_sub(5), symbols)
            )
        } else if providers.get(picker.provider).is_some_and(|p| !p.attached) {
            if inner_width < 24 {
                "Offline"
            } else {
                "Not connected"
            }
            .to_string()
        } else {
            if inner_width < 24 {
                "Models"
            } else {
                "Available models"
            }
            .to_string()
        };
        ("", query, String::new())
    } else {
        let query = if placeholder {
            if query_room >= 14 {
                "type to filter"
            } else {
                "filter"
            }
            .to_string()
        } else {
            tail_fit(&picker.filter, query_room, symbols)
        };
        (search, query, symbols.cursor.to_string())
    };
    let used =
        visible_len(prefix) + visible_len(&query) + visible_len(&cursor) + visible_len(&badge);
    content.push(chrome.row_styled(&[
        (" ", Style::default()),
        (prefix, theme.style(Tone::Accent)),
        (
            &query,
            theme.style(if placeholder { Tone::Muted } else { Tone::Fg }),
        ),
        (&cursor, theme.style(Tone::Accent)),
        (
            &" ".repeat(inner_width.saturating_sub(used + 2)),
            Style::default(),
        ),
        (&badge, theme.style(Tone::Info)),
    ]));
    if search_rule {
        content.push(chrome.divider());
    }

    // Pane headers: the focused pane is accent bold, the other muted.
    let providers_header = format!(" providers ({})", providers.len());
    let models_header = format!(" models ({})", filtered.len());
    if wide {
        let left_width = provider_width;
        content.push(chrome.two_pane_row(
            &[(
                &providers_header,
                if focus_providers {
                    theme.styled(Tone::Accent, Modifier::BOLD)
                } else {
                    theme.style(Tone::Muted)
                },
            )],
            left_width,
            &[(
                &models_header,
                if focus_providers {
                    theme.style(Tone::Muted)
                } else {
                    theme.styled(Tone::Accent, Modifier::BOLD)
                },
            )],
        ));
        let count = provider_body.len().max(model_body.len()).max(1);
        for index in 0..count {
            let left = provider_body
                .get(index)
                .cloned()
                .unwrap_or_else(|| FrameRow::plain(String::new()));
            let right = model_body
                .get(index)
                .cloned()
                .unwrap_or_else(|| FrameRow::plain(String::new()));
            content.push(chrome.two_pane_frames(&left, left_width, &right));
        }
        content.push(chrome.split_divider(left_width, false));
    } else {
        let (pane, other) = if focus_providers {
            (providers_header, "models")
        } else {
            (models_header, "providers")
        };
        let header = if inner_width >= 32 {
            format!("{pane}  Tab: {other}")
        } else {
            if focus_providers {
                " providers  Tab"
            } else {
                " models  Tab"
            }
            .to_string()
        };
        content.push(chrome.row_styled(&[(&header, theme.styled(Tone::Accent, Modifier::BOLD))]));
        let source = if focus_providers {
            &provider_body
        } else {
            &model_body
        };
        for index in 0..body_rows {
            let row = source
                .get(index)
                .cloned()
                .unwrap_or_else(|| FrameRow::plain(String::new()));
            content.push(chrome.wrap_inner(row));
        }
        content.push(chrome.divider());
    }

    content.extend(details);

    // Mirror the real key routes. Enter does nothing on a disconnected
    // provider or a miss; Esc only clears a query on the models side.
    let action = if focus_providers {
        if total_models > 0 {
            "Enter models  "
        } else {
            ""
        }
    } else if picker.chosen_model(filtered).is_some() {
        "Enter select  "
    } else {
        ""
    };
    let escape = if !focus_providers && !placeholder {
        "Esc clear"
    } else {
        "Esc close"
    };
    let movement =
        if focus_providers && !providers.is_empty() || !focus_providers && !filtered.is_empty() {
            "Up/Down  "
        } else {
            ""
        };
    let page = if movement.is_empty() {
        ""
    } else {
        "PgUp/PgDn  Home/End  "
    };
    let hints = [
        format!("Tab pane  {movement}{page}{action}{escape}"),
        format!("Tab pane  {movement}{action}{escape}"),
        format!("{movement}{action}{escape}"),
        format!("{action}{escape}"),
        if action.is_empty() {
            escape.to_string()
        } else {
            "Enter  Esc".to_string()
        },
    ];
    let hint = hints
        .iter()
        .find(|line| visible_len(line) + 2 <= inner_width)
        .map_or(escape, String::as_str);
    content.push(chrome.plain(&format!(" {hint}"), Tone::Fg));

    // A full-height picker also owns the last row: no stray footer
    // characters may survive outside its lower corners.
    let reserve_status = usize::from(content.len() + 2 < rows_count);
    clear_picker_page(frame, columns, rows_count - reserve_status);
    render_panel(
        frame,
        columns,
        rows_count,
        &chrome,
        icon(symbols, "\u{25c8}", "*"),
        scope_label,
        content,
    );
}

/// The list, editor and input dispatcher must agree on when edits are safe.
pub(crate) fn settings_fit(columns: usize, rows: usize) -> bool {
    columns >= 30 && rows >= 8
}

pub(crate) fn overlay_settings_pause(
    frame: &mut [FrameRow],
    columns: usize,
    rows: usize,
    editing: bool,
    filtered: bool,
    symbols: &Symbols,
    theme: UiTheme,
) {
    let title = if editing { "Edit setting" } else { "Settings" };
    let escape = if editing {
        "Esc cancel"
    } else if filtered {
        "Esc clear filter"
    } else {
        "Esc close"
    };
    let glyph = icon(symbols, "⚙", "*");
    // Reserve the live status strip when there's space. Never leave Chat's
    // controls or composer target behind a modal that still owns the keys.
    let height = rows.saturating_sub(usize::from(rows >= 4));
    clear_picker_page(frame, columns, height);
    if columns >= 20 && height >= 6 {
        let chrome = PanelChrome::new((columns - 2).min(24), symbols, theme);
        let content = vec![
            chrome.plain(" Changes paused", Tone::Muted),
            chrome.plain(" Resize to 30x8", Tone::Info),
            chrome.divider(),
            chrome.plain(&format!(" {escape}"), Tone::Fg),
        ];
        render_panel(frame, columns, height, &chrome, glyph, title, content);
    } else {
        // On very short splits, keep the escape route before anything else.
        let hints = [(escape, "Esc"), ("Resize to 30x8", "30x8"), (title, glyph)];
        for (row, &(full, short)) in frame.iter_mut().zip(hints[..height.min(3)].iter().rev()) {
            let text = if visible_len(full) <= columns {
                full
            } else {
                short
            };
            if visible_len(text) <= columns {
                *row = FrameRow::plain(pad(text, columns, symbols));
            }
        }
    }
}

/// Shared by the projector, panel chrome and mouse hit testing.
pub(crate) fn settings_width(columns: usize) -> usize {
    96usize.min(columns.saturating_sub(6))
}

pub(crate) fn settings_body_rows(rows: usize) -> usize {
    // Two borders, filter, footer, two dividers and the live status strip.
    rows.saturating_sub(7).max(1)
}

pub(crate) fn settings_max_scroll(rows: usize, content_len: usize) -> usize {
    content_len.saturating_sub(2 + settings_body_rows(rows))
}

fn settings_body_start(
    rows: usize,
    content_len: usize,
    scroll: usize,
    row_lines: &[usize],
) -> usize {
    let start = 1 + scroll.min(settings_max_scroll(rows, content_len));
    // A filter reset starts at the section heading. With only one body
    // line, paint and hit-test the first result rather than the heading.
    if start == 1 && settings_body_rows(rows) == 1 {
        return row_lines.first().copied().unwrap_or(start);
    }
    start
}

/// Advertise direct adjustment only while the adjustable row's label is
/// painted. Wheel scrolling can leave the keyboard selection off-screen.
pub(crate) fn settings_adjustment_legend(
    content: &mut [FrameRow],
    row_lines: &[usize],
    size: (usize, usize),
    scroll: usize,
    adjustable: Option<usize>,
    query: &str,
    symbols: &Symbols,
) {
    let Some(&line) = adjustable.and_then(|index| row_lines.get(index)) else {
        return;
    };
    let start = settings_body_start(size.1, content.len(), scroll, row_lines);
    if (start..start + settings_body_rows(size.1)).contains(&line) {
        if let Some(footer) = content.last_mut() {
            *footer = FrameRow::plain(crate::slash::settings_footer(size, query, true, symbols));
        }
    }
}

/// A setting always owns a label and a hanging detail. The pinned filter,
/// dividers and footer never activate a setting.
pub fn settings_row_hit(
    columns: usize,
    rows_count: usize,
    content_len: usize,
    scroll: usize,
    row_lines: &[usize],
    mouse_row: usize,
    mouse_column: usize,
) -> Option<usize> {
    if !settings_fit(columns, rows_count) {
        return None;
    }
    let panel_width = settings_width(columns) + 2;
    let left = (columns - panel_width) / 2;
    if mouse_column <= left || mouse_column >= left + panel_width - 1 {
        return None;
    }
    let visible = settings_body_rows(rows_count);
    let top = rows_count.saturating_sub(visible + 6) / 2;
    let offset = mouse_row.checked_sub(top + 3)?;
    if offset >= visible {
        return None;
    }
    let line = settings_body_start(rows_count, content_len, scroll, row_lines) + offset;
    row_lines
        .iter()
        .position(|&start| line == start || (offset > 0 && line == start + 1))
}

fn clear_picker_page(frame: &mut [FrameRow], columns: usize, rows_count: usize) {
    for row in frame.iter_mut().take(rows_count) {
        *row = FrameRow::plain(" ".repeat(columns));
    }
}

pub fn overlay_settings_panel(
    frame: &mut [FrameRow],
    columns: usize,
    rows_count: usize,
    (content, row_lines): (&[FrameRow], &[usize]),
    scroll: usize,
    symbols: &Symbols,
    theme: UiTheme,
) {
    if !settings_fit(columns, rows_count) || content.len() < 2 {
        return;
    }
    let chrome = PanelChrome::new(settings_width(columns), symbols, theme);
    let visible = settings_body_rows(rows_count);
    let start = settings_body_start(rows_count, content.len(), scroll, row_lines);
    let section = || {
        content[..start]
            .iter()
            .rev()
            .map(|row| row.text.as_str())
            .find(|row| matches!(*row, "run limits" | "selections"))
    };
    let mut rows = vec![
        chrome.plain(&format!(" {}", content[0].text), Tone::Info),
        chrome.divider(),
    ];
    let body = &content[start..content.len() - 1];
    for (offset, line) in body.iter().take(visible).enumerate() {
        let line_index = start + offset;
        if row_lines.binary_search(&line_index).is_ok() {
            rows.push(chrome.wrap_inner(prefix_rich(" ", line.clone())));
            continue;
        }
        let detail = row_lines
            .binary_search(&line_index.saturating_sub(1))
            .is_ok();
        // Never start with a detail whose label has scrolled out of view.
        // Its replaced heading is not a hit target (see settings_row_hit).
        let line = if offset == 0 && detail {
            section().unwrap_or(&line.text)
        } else {
            &line.text
        };
        let tone = if matches!(line, "run limits" | "selections") {
            Tone::Info
        } else if detail {
            Tone::Muted
        } else {
            Tone::Fg
        };
        if matches!(line, "run limits" | "selections") {
            rows.push(studio::section(&chrome, line));
        } else {
            rows.push(chrome.plain(&format!(" {line}"), tone));
        }
    }
    rows.resize(2 + visible, chrome.blank());
    let reflect_detail = (visible == 1 && row_lines.contains(&start))
        || (visible == 2 && start == 1 && row_lines.first() == Some(&(start + 1)));
    if let Some(detail) = body.get(visible).filter(|_| reflect_detail) {
        // At eight rows only the label fits. At nine rows the initial
        // heading and label fill both body lines. Reuse the spare lower
        // rule for the hidden detail without creating a click target.
        rows.push(chrome.plain(&format!(" {}", detail.text), Tone::Muted));
    } else {
        rows.push(chrome.divider());
    }
    rows.push(studio::page_line(&chrome, &content[content.len() - 1].text));
    // Settings owns the page. Don't leave slivers of Chat in the side
    // gutters; retain the live status strip below the panel.
    clear_picker_page(frame, columns, rows_count - 1);
    render_panel(
        frame,
        columns,
        rows_count,
        &chrome,
        icon(symbols, "⚙", "*"),
        "HARNESS SETTINGS",
        rows,
    );
}

/// Keep a real document table scrollable, but don't paginate a missing
/// projection or an empty workspace. They have no operation to act on.
pub fn overlay_documents_panel(
    frame: &mut [FrameRow],
    columns: usize,
    rows_count: usize,
    state: &ClientState,
    selected: Option<usize>,
    scroll: usize,
    symbols: &Symbols,
    theme: UiTheme,
) {
    if columns < 24 || rows_count < 8 {
        return;
    }
    let glyph = icon(symbols, "▤", "D");
    let panel = state.documents_panel.as_ref();
    let inner = if columns < 30 {
        columns - 2
    } else {
        72usize.min(columns - 6)
    };
    if let Some(panel) = panel.filter(|p| !p.files.is_empty() || !p.operations.is_empty()) {
        if columns >= 30 {
            let (content, _) =
                crate::slash::documents_panel_view(state, selected, symbols, inner - 1);
            return overlay_paged_panel(
                frame,
                columns,
                rows_count,
                "documents",
                glyph,
                &content,
                scroll,
                symbols,
                theme,
            );
        }

        // Documents already owns the keys here, below the general pager's
        // width floor. Keep the same line indexes and scroll-follow window.
        let chrome = PanelChrome::new(inner, symbols, theme);
        let (mut content, starts) =
            crate::slash::documents_panel_view(state, selected, symbols, inner);
        let operation = selected.and_then(|i| panel.operations.get(i));
        content[0] = format!(
            " Files {}   Ops {}",
            panel.files.len(),
            panel.operations.len()
        );
        // A visible selection adds an ID line not counted by scrolling.
        // Spend the old footer on it; the compact key hints stay pinned.
        let marked = starts
            .into_iter()
            .find(|&i| content[i].starts_with(symbols.select_marker));
        if let Some((op, row)) = operation.zip(marked) {
            content[row + 1] = format!(" id {}", picker_label(&op.id, inner - 4, symbols, true));
            content.pop();
        }
        if let Some(last) = content.last_mut() {
            *last = " End of list".to_string();
        }
        let visible = rows_count.saturating_sub(8).max(1);
        let start = scroll.min(content.len().saturating_sub(visible));
        let end = (start + visible).min(content.len());

        // The current operation stays actionable even after scrolling away.
        let target = if let Some(op) = operation {
            let kind = format!(" {} ", op.kind);
            let room = inner.saturating_sub(visible_len(&kind));
            format!("{kind}{}", picker_label(&op.path, room, symbols, true))
        } else {
            format!(
                " {}",
                picker_label(&panel.workspace, inner - 1, symbols, true)
            )
        };
        let mut rows = vec![chrome.plain(&target, Tone::Accent), chrome.divider()];
        for line in &content[start..end] {
            let text = crate::slash::settings_excerpt(line.trim_end(), inner, symbols);
            rows.push(chrome.plain(&text, Tone::Fg));
        }
        let scroll_keys = icon(symbols, "↑↓ scroll", "^v scroll");
        let position = format!(" {end}/{}  {scroll_keys}", content.len());
        rows.push(chrome.plain(&position, Tone::Info));
        let hint = if operation.is_some() {
            " j/k select  Esc close"
        } else {
            " Esc close"
        };
        rows.push(chrome.plain(hint, Tone::Fg));
        clear_picker_page(frame, columns, rows_count - 1);
        return render_panel(
            frame,
            columns,
            rows_count,
            &chrome,
            glyph,
            "DOCUMENTS",
            rows,
        );
    }

    let width = inner - 2;
    let chrome = PanelChrome::new(inner, symbols, theme);
    let mut rows = Vec::new();
    if let Some(panel) = panel {
        let workspace = picker_label(&panel.workspace, width, symbols, true);
        if rows_count >= 9 {
            rows.push(chrome.plain(" Workspace", Tone::Info));
        }
        rows.push(chrome.plain(&format!(" {workspace}"), Tone::Fg));
        if rows_count >= 10 {
            rows.push(chrome.blank());
        }
        let (documents, operations) = if width >= 25 {
            ("No managed documents yet.", "No operations recorded.")
        } else {
            ("No documents yet.", "No operations yet.")
        };
        rows.push(chrome.plain(&format!(" {documents}"), Tone::Fg));
        rows.push(chrome.plain(&format!(" {operations}"), Tone::Fg));
    } else {
        let message = if state.session_id.is_empty() {
            "No active session."
        } else if width >= 26 {
            "Document list unavailable."
        } else {
            "Data unavailable."
        };
        rows.push(chrome.plain(&format!(" {message}"), Tone::Info));
    }
    rows.push(chrome.divider());
    rows.push(chrome.plain(" Esc close", Tone::Fg));
    let title = if inner >= 27 {
        "DOCUMENTS & OPERATIONS"
    } else {
        "DOCUMENTS"
    };
    // Preserve the last row: it can carry a live status or refusal notice.
    clear_picker_page(frame, columns, rows_count - 1);
    render_panel(frame, columns, rows_count, &chrome, glyph, title, rows);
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
    theme: UiTheme,
) {
    overlay_paged_panel(
        frame,
        columns,
        rows_count,
        "todos",
        icon(symbols, "\u{2713}", "T"),
        content,
        scroll,
        symbols,
        theme,
    )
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
    theme: UiTheme,
) {
    overlay_paged_panel(
        frame,
        columns,
        rows_count,
        "ledger",
        icon(symbols, "\u{26d3}", "L"),
        content,
        scroll,
        symbols,
        theme,
    )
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
    theme: UiTheme,
) {
    overlay_paged_panel(
        frame,
        columns,
        rows_count,
        "runs",
        icon(symbols, "\u{21bb}", "R"),
        content,
        scroll,
        symbols,
        theme,
    )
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
    theme: UiTheme,
) {
    overlay_paged_panel(
        frame,
        columns,
        rows_count,
        "tools",
        icon(symbols, "\u{2692}", "T"),
        content,
        scroll,
        symbols,
        theme,
    )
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
    theme: UiTheme,
) {
    overlay_paged_panel(
        frame,
        columns,
        rows_count,
        "memory",
        icon(symbols, "\u{25c8}", "M"),
        content,
        scroll,
        symbols,
        theme,
    )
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
    theme: UiTheme,
) {
    overlay_paged_panel(
        frame,
        columns,
        rows_count,
        "context",
        icon(symbols, "\u{25c9}", "C"),
        content,
        scroll,
        symbols,
        theme,
    )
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
    theme: UiTheme,
) {
    overlay_paged_panel(
        frame,
        columns,
        rows_count,
        "policy",
        icon(symbols, "\u{2696}", "Y"),
        content,
        scroll,
        symbols,
        theme,
    )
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
    theme: UiTheme,
) {
    overlay_paged_panel(
        frame,
        columns,
        rows_count,
        "projects",
        icon(symbols, "\u{21ea}", "J"),
        content,
        scroll,
        symbols,
        theme,
    )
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
    theme: UiTheme,
) {
    if columns < 30 || rows_count < 8 {
        return;
    }
    let inner_width = 72usize.min(columns.saturating_sub(6));
    let visible_rows = rows_count.saturating_sub(8).max(1);
    let chrome = PanelChrome::new(inner_width, symbols, theme);
    let health_style = |lane: &str| -> Style {
        match lane {
            "ok" => theme.style(Tone::Success),
            "warn" => theme.style(Tone::Warning),
            "fail" => theme.style(Tone::Error),
            // unmeasured, unknown and skipped are dim in every mode:
            // absent evidence must never read as a pass.
            _ => Style::default().add_modifier(Modifier::DIM),
        }
    };
    let max_scroll = rows.len().saturating_sub(visible_rows);
    let start = scroll.min(max_scroll);
    let mut content: Vec<FrameRow> = Vec::with_capacity(visible_rows);
    for index in 0..visible_rows {
        let global = start + index;
        let Some(row) = rows.get(global) else {
            content.push(chrome.blank());
            continue;
        };
        if row.state.is_none()
            && matches!(
                row.text.as_str(),
                "HEALTH" | "runtime" | "records" | "integrations"
            )
        {
            content.push(studio::section(&chrome, &row.text));
            continue;
        }
        let lane = row.state.as_deref().map(health_style);
        let mut spans: Vec<(usize, usize, Style)> = Vec::new();
        if let Some(lane_style) = lane {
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
        content.push(chrome.wrap_inner(fitted));
    }
    let position = if rows.len() > visible_rows {
        format!("{}/{}", (start + visible_rows).min(rows.len()), rows.len())
    } else {
        String::new()
    };
    if !position.is_empty() {
        content.push(chrome.plain(&position, Tone::Muted));
    }
    render_panel(
        frame,
        columns,
        rows_count,
        &chrome,
        icon(symbols, "\u{25c9}", "h"),
        "health",
        content,
    );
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
    theme: UiTheme,
) {
    overlay_paged_panel(
        frame,
        columns,
        rows_count,
        "usage",
        icon(symbols, "\u{25a4}", "#"),
        content,
        scroll,
        symbols,
        theme,
    );
}

/// A framed, windowed reading surface: used by the usage, ledger, documents,
/// settings and sessions panels. The footer border carries the honest
/// position indicator; content never paints over the frame.
#[allow(clippy::too_many_arguments)]
pub fn overlay_paged_panel(
    frame: &mut [FrameRow],
    columns: usize,
    rows_count: usize,
    title: &str,
    icon: &str,
    content: &[String],
    scroll: usize,
    symbols: &Symbols,
    theme: UiTheme,
) {
    if columns < 30 || rows_count < 8 {
        return;
    }
    let inner_width = 72usize.min(columns.saturating_sub(6));
    let visible_rows = rows_count.saturating_sub(8).max(1);
    let chrome = PanelChrome::new(inner_width, symbols, theme);
    let max_scroll = content.len().saturating_sub(visible_rows);
    let start = scroll.min(max_scroll);
    let end = (start + visible_rows).min(content.len());
    let mut rows: Vec<FrameRow> = content[start..end]
        .iter()
        .map(|line| {
            // Selected rows (the projection's own marker) and section
            // headings carry the accent; body rows stay readable text.
            let heading = line.chars().any(|ch| ch.is_ascii_uppercase())
                && line.chars().all(|ch| !ch.is_ascii_lowercase());
            if heading && visible_len(line) + 10 < inner_width {
                studio::section(&chrome, line)
            } else {
                studio::page_line(&chrome, line)
            }
        })
        .collect();
    rows.resize(visible_rows, chrome.blank());
    if content.len() > visible_rows {
        rows.push(studio::page_position(&chrome, start, end, content.len()));
    }
    render_panel(frame, columns, rows_count, &chrome, icon, title, rows);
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
    theme: UiTheme,
) -> Option<bool> {
    if columns < 30 || rows_count < 10 {
        return None;
    }
    // Recovery rows carry long contract sentences, the overlay takes the
    // width it needs rather than clipping the operator's only copy of the
    // mutation contract.
    let inner_width = 110usize.min(columns.saturating_sub(6));
    let content_width = inner_width.saturating_sub(1).max(1);
    let chrome = PanelChrome::new(inner_width, symbols, theme);
    // The overlay caps its height: long plans scroll off honestly rather
    // than swallowing the screen, the digest is what the confirmation binds.
    let max_rows = rows_count.saturating_sub(4).max(6);
    let mut content: Vec<FrameRow> = Vec::new();
    for row in lines {
        if row.is_empty() {
            content.push(chrome.blank());
        } else {
            for piece in wrap_words(row, content_width, symbols) {
                content.push(chrome.plain(&format!(" {piece}"), Tone::Fg));
            }
        }
    }
    let complete = content.len() <= max_rows;
    if !complete {
        let kept = max_rows.saturating_sub(1);
        content.truncate(kept);
        content.push(chrome.plain(
            &format!(" ... {} more rows stay server-side", lines.len()),
            Tone::Muted,
        ));
    }
    let drawn_complete = render_panel_with_coverage(
        frame,
        columns,
        rows_count,
        &chrome,
        icon(symbols, "\u{21ba}", "R"),
        "recovery",
        content,
    );
    Some(complete && drawn_complete)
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
    theme: UiTheme,
) {
    if columns < 30 || rows_count < 8 {
        return;
    }
    overlay_paged_panel(
        frame,
        columns,
        rows_count,
        "diff",
        icon(symbols, "\u{00b1}", "+-"),
        content,
        0,
        symbols,
        theme,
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
        return a
            .iter()
            .map(|line| MyersOp::Removed(line.clone()))
            .collect();
    }
    if n.checked_mul(m).is_none_or(|product| product > 4_000_000) {
        let mut ops: Vec<MyersOp> = a
            .iter()
            .map(|line| MyersOp::Removed(line.clone()))
            .collect();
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
            if k == -di
                || (k != di && v[(index as isize - 1) as usize] < v[(index as isize + 1) as usize])
            {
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
        let down = k == -d
            || (k != d && prev[(offset + k - 1) as usize] < prev[(offset + k + 1) as usize]);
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
fn hunk_header_line(
    hunk: &DiffHunkState,
    hunk_index: usize,
    total: usize,
    is_cursor: bool,
) -> String {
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
        let (mut a_line, mut b_line) =
            parse_hunk_header(hunk.rows.first().map(String::as_str).unwrap_or(""));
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
        format!(
            "DIFF {} of {}: {} ({} {})",
            index + 1,
            count,
            path,
            kind,
            short_id
        ),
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

/// Private reasoning keys, mirroring TS PRIVATE_TOOL_DETAIL_KEY exactly:
/// chain-of-thought and private/internal reasoning never render.
pub fn is_private_tool_detail_key(key: &str) -> bool {
    static PRIVATE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)(?:^|[_-])(?:chain[_-]?of[_-]?thought|(?:private|internal)[_-]?(?:reasoning|thoughts?)|reasoning|thoughts?)(?:$|[_-])")
            .expect("static regex compiles")
    });
    PRIVATE.is_match(key)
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
            let safe = crate::rail::redact_tool_detail(text);
            let lines: Vec<&str> = safe.split('\n').collect();
            let code_or_payload = matches!(
                key.to_ascii_lowercase().as_str(),
                "content"
                    | "text"
                    | "body"
                    | "prompt"
                    | "patch"
                    | "diff"
                    | "script"
                    | "command"
                    | "old_str"
                    | "new_str"
                    | "source"
                    | "replacement"
                    | "code"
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
                    out.extend(tool_detail_value_lines(
                        child,
                        child_value,
                        expanded,
                        depth + 1,
                    ));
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
            vec![format!("{key}: {{ {} }}", keys.join(", "))]
                .into_iter()
                .map(|line| {
                    if suffix.is_empty() {
                        line
                    } else {
                        line.replacen(" }", &format!("{suffix} }}"), 1)
                    }
                })
                .collect()
        }
        _ => vec![format!("{key}: unavailable")],
    }
}

/// Argument keys in the TS priority order exactly.
fn argument_rank(key: &str) -> usize {
    const PRIORITY: [&str; 14] = [
        "command",
        "cmd",
        "script",
        "path",
        "file_path",
        "filename",
        "file",
        "uri",
        "patch",
        "diff",
        "old_str",
        "new_str",
        "content",
        "query",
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
            let summary = crate::rail::redact_tool_detail(&row.text)
                .trim()
                .to_string();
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
        let output = crate::rail::tool_output_text(result).join("\n");
        if !output.trim().is_empty() {
            let safe = crate::rail::redact_tool_detail(&output);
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
        let summary = crate::rail::redact_tool_detail(&row.text)
            .trim()
            .to_string();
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
    let verb = match tool_status_word(row) {
        "requested" => "Requested",
        "failed" => "Failed",
        "completed" => "Completed",
        _ => "Result",
    };
    if row.wire_type == "tool.started" {
        if let Some(args) = row
            .payload
            .as_ref()
            .and_then(|payload| payload.get("arguments"))
            .and_then(|value| value.as_object())
        {
            for key in [
                "command",
                "cmd",
                "script",
                "path",
                "file_path",
                "filename",
                "file",
                "uri",
            ] {
                if let Some(value) = args.get(key).and_then(|v| v.as_str()) {
                    if value.trim().is_empty() {
                        continue;
                    }
                    let first_line = crate::rail::redact_tool_detail(value)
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
    // The output branch exactly the TypeScript compactToolText: the result's
    // own output text leads, and the omission summary names both the hidden
    // lines and the hidden characters rather than silently cutting.
    let output = row
        .payload
        .as_ref()
        .and_then(|payload| payload.get("result"))
        .map(|result| crate::rail::tool_output_text(result).join("\n"))
        .unwrap_or_default();
    let output = output.trim();
    if !output.is_empty() {
        let redacted = crate::rail::redact_tool_detail(output);
        let lines: Vec<&str> = redacted.split('\n').collect();
        let first_line = lines.first().copied().unwrap_or("").trim();
        let mut omitted: Vec<String> = Vec::new();
        if lines.len() > 1 {
            omitted.push(format!("{} more lines", lines.len() - 1));
        }
        if first_line.chars().count() > 140 {
            omitted.push(format!("{} more chars", first_line.chars().count() - 140));
        }
        let head: String = first_line.chars().take(140).collect();
        return if omitted.is_empty() {
            format!("{verb} · {tool_name} · {head}")
        } else {
            format!("{verb} · {tool_name} · {head} · {}", omitted.join(" · "))
        };
    }
    let text = row.text.trim().chars().take(140).collect::<String>();
    if tool_name.is_empty() {
        format!("{verb} · {text}")
    } else {
        format!("{verb} · {tool_name} · {text}")
    }
}

/// Sessions owns a cursor window, not a paged document. Keep actions out
/// of the body budget: a second Enter can open a different conversation.
pub fn overlay_browser_panel(
    frame: &mut [FrameRow],
    columns: usize,
    rows_count: usize,
    state: &ClientState,
    browser: &crate::slash::SessionBrowser,
    symbols: &Symbols,
    theme: UiTheme,
) {
    use crate::slash::{
        browser_model, browser_row_line, flatten_browser, session_browser_hint,
        session_inspector_lines, session_section_chevron, BrowserRow, SessionSection,
    };
    if columns < 24 || rows_count < 8 {
        return;
    }
    // The browser already owns input at 24x8. Spend the outer margins
    // first, then the right inset, so 21 cells remain for titles and keys.
    let width = (columns - 8).clamp(21, 94);
    let inner = (width + 2).min(columns - 2);
    let chrome = PanelChrome::new(inner, symbols, theme);
    let model = browser_model(state, &browser.filter);
    let flat = flatten_browser(&model, &browser.collapsed);
    let cursor = browser.cursor.min(flat.len().saturating_sub(1));
    let current = flat.get(cursor);
    let sep = icon(symbols, " · ", " | ");
    let mut rows = Vec::new();
    let mut title = "SESSIONS".to_string();
    let hint;
    if let Some(id) = browser.inspecting.as_deref() {
        let heading = format!("SESSIONS{sep}conversation");
        if visible_len(&heading) + 5 <= inner {
            title = heading;
        }
        // A fresh snapshot can move or remove the selected row while
        // inspecting it. Never offer "open" for the wrong conversation.
        if matches!(current, Some(BrowserRow::Entry(entry)) if entry.id == id) {
            let body = session_inspector_lines(state, id, width, rows_count - 4, symbols);
            for (index, line) in body.iter().enumerate() {
                let style = if index == 0 {
                    theme.styled(Tone::Accent, Modifier::BOLD)
                } else if line == "recent events" {
                    theme.style(Tone::Info)
                } else {
                    theme.style(Tone::Fg)
                };
                rows.push(chrome.row_styled(&[(" ", Style::default()), (line, style)]));
            }
            let wide = "Enter opens this conversation in Chat.  Esc back";
            let short = "Enter open in Chat  Esc back";
            hint = if wide.len() <= width {
                wide
            } else if short.len() <= width {
                short
            } else {
                "Enter open  Esc back"
            }
            .to_string();
        } else {
            rows.push(chrome.plain(" Selection changed.", Tone::Info));
            hint = "Esc back".to_string();
        }
    } else {
        let running = model
            .iter()
            .filter(|(section, _)| *section == SessionSection::Active)
            .flat_map(|(_, entries)| entries.iter())
            .filter(|entry| {
                let key = entry.status.to_lowercase();
                key.contains("run") || key.contains("active")
            })
            .count();
        let attention = model
            .iter()
            .filter(|(section, _)| *section == SessionSection::Attention)
            .map(|(_, entries)| entries.len())
            .sum::<usize>();
        let shown: usize = model.iter().map(|(_, entries)| entries.len()).sum();
        let count = if shown == 1 {
            "conversation"
        } else {
            "conversations"
        };
        let short = format!("SESSIONS{sep}{shown} {count}");
        let full = format!("{short}{sep}{running} running{sep}{attention} attention");
        title = if shown > 0 && visible_len(&full) + 5 <= inner {
            full
        } else if visible_len(&short) + 5 <= inner {
            short
        } else {
            format!("SESSIONS {shown}")
        };

        let filtering = !browser.filter.is_empty();
        let filter = if filtering {
            format!(
                "filter: {}{}",
                tail_fit(&browser.filter, width - 9, symbols),
                symbols.cursor
            )
        } else {
            if width >= 52 && !flat.is_empty() {
                "type to filter    /    click a row to inspect".to_string()
            } else {
                "type to filter".to_string()
            }
        };
        rows.push(chrome.plain(&format!(" {filter}"), Tone::Info));
        rows.push(chrome.divider());

        let expanded = |section: &SessionSection| {
            !browser
                .collapsed
                .contains(&format!("section:{}", section.word()))
        };
        let available = (rows_count - 6).min(18);
        let start = (cursor + 1).saturating_sub(available);
        for (index, row) in flat.iter().enumerate().skip(start).take(available) {
            let selected = cursor == index;
            let marker = if selected {
                icon(symbols, "› ", "> ")
            } else {
                "  "
            };
            let (line, tone) = match row {
                BrowserRow::Section { id, count } => {
                    let arrow = session_section_chevron(expanded(id), symbols.ascii);
                    (format!("{arrow} {} ({count})", id.word()), Tone::Info)
                }
                BrowserRow::Entry(entry) => (
                    browser_row_line(entry, width - 2, symbols.ascii, symbols),
                    Tone::Fg,
                ),
            };
            let style = if selected {
                theme.styled(Tone::Accent, Modifier::BOLD)
            } else {
                theme.style(tone)
            };
            if matches!(row, BrowserRow::Section { .. }) && visible_len(&line) + 6 <= inner {
                rows.push(studio::section(&chrome, &format!("{marker}{line}")));
            } else {
                rows.push(chrome.row_styled(&[
                    (" ", Style::default()),
                    (marker, style),
                    (&line, style),
                ]));
            }
            if let Some(rendered) = rows.last_mut() {
                rendered.overlay_role = OverlayRole::Session(index, 0, 0);
            }
        }

        if let Some(row) = current {
            let action = match row {
                BrowserRow::Section { id, .. } if expanded(id) => "collapse",
                BrowserRow::Section { .. } => "expand",
                BrowserRow::Entry(_) => "inspect",
            };
            hint = session_browser_hint(width, symbols.ascii, action, filtering);
        } else if filtering {
            let text = format!("No matches for {}.", browser.filter);
            let message = if visible_len(&text) <= width {
                &text
            } else {
                "No matches"
            };
            rows.push(chrome.plain(&format!(" {message}"), Tone::Fg));
            let wide = "Backspace edits the filter. Esc clears it.";
            let short = "Backspace edit  Esc clear";
            hint = if wide.len() <= width {
                wide
            } else if short.len() <= width {
                short
            } else {
                "Backspace  Esc clear"
            }
            .to_string();
        } else {
            let message = if width >= 56 {
                "No sessions yet. Your first message starts one."
            } else {
                "No sessions yet."
            };
            rows.push(chrome.plain(&format!(" {message}"), Tone::Muted));
            if width >= 38 && available >= 3 {
                rows.push(chrome.blank());
                rows.push(studio::page_line(
                    &chrome,
                    "In Chat    Tab compose   Enter send",
                ));
            }
            hint = "Esc close".to_string();
        }
        // Keep the search and key rows stationary as groups fold and
        // queries narrow. No placeholder page count for a fixed cursor.
        rows.resize(2 + available.min(state.sessions.len() + 4), chrome.blank());
    }
    rows.push(chrome.divider());
    rows.push(studio::page_line(&chrome, &hint));
    clear_picker_page(frame, columns, rows_count);
    render_panel(
        frame,
        columns,
        rows_count,
        &chrome,
        icon(symbols, "▤", "o"),
        &title,
        rows,
    );
}
