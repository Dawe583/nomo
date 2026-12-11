//! Mouse text selection: port of `packages/cli/src/tui/mouse-selection.ts`
//! plus the selection lifecycle of the TS workspace-runner mouse handler
//! (`workspace-runner.ts` onMouse, lines 3055-3141).
//!
//! Pure module, no IO. Three pieces:
//!
//! 1. `MouseSelection`, the drag state machine: press anchors, drag extends,
//!    release either clears a motionless click or keeps a visible selection
//!    whose text the caller copies (exactly the TS lifecycle, where a moved
//!    selection stays painted until the next press).
//! 2. Extraction: `selected_text` reads visible cells out of painted frame
//!    rows in reading order, one output line per screen row joined with
//!    `\n`, trailing padding included, never splitting a wide glyph - the
//!    exact TS rules (`selectedMouseText`).
//! 3. Highlight math: `row_range` computes the selected cell interval of
//!    one row and `apply_reverse_highlight` composites reverse-video into a
//!    `FrameRow`'s span list at cell precision, splitting existing spans so
//!    `draw_lines` never sees overlaps.
//!
//! Divergences from TS, all documented and deliberate:
//! - Input is `&[FrameRow]` (the crate's span model) instead of one ANSI
//!   frame string. Rust rows carry no ANSI, so the TS escape-scanning in
//!   `paintSelectedRow`/`stripAnsi` has no counterpart; the cell math is
//!   identical.
//! - Widths come from the crate-wide `unicode-width` table (render.rs
//!   `char_cells`), not the TS hand-rolled `cellWidth`. Both count East
//!   Asian wide/fullwidth as 2 and combining marks as 0; the crate already
//!   renders with this table, so selection geometry agrees with paint.
//! - Double-click word expansion does not exist in the TS mouse handler
//!   (there double-click activates interactive rows instead; a press on
//!   passive text simply re-anchors). `word_selection_at` is an additive
//!   helper using the TS composer's character classes exactly
//!   (`WorkspaceInput.isWordChar` = `[A-Za-z0-9]`,
//!   `isPunctuationChar` = printable ASCII punctuation): expansion covers
//!   the maximal run of the hit character's own class, whitespace never
//!   expands.

use ratatui::style::{Modifier, Style as RatatuiStyle};

use crate::render::{char_cells, FrameRow};

/// Zero-based screen cell, exactly the TS `MousePoint` (SGR one-based
/// coordinates are converted by the caller, as in the TS onMouse handler).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MousePoint {
    pub x: usize,
    pub y: usize,
}

impl MousePoint {
    pub const fn new(x: usize, y: usize) -> Self {
        Self { x, y }
    }
}

/// The geometry the renderer publishes for the frame it just drew, a direct
/// port of the TS `MouseSelectionBounds`. Every field is optional: a frame
/// without a rail keeps the full terminal width. One-based columns/rows
/// exactly as TS (SGR mouse reports are one-based; points are zero-based).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct MouseSelectionBounds {
    /// Visible transcript cells per row. The rail is painted right of them.
    pub text_width: Option<usize>,
    /// One-based column of the first rail cell, when a rail is painted.
    pub rail_start: Option<usize>,
    /// One-based first row of the rail band.
    pub rail_top: Option<usize>,
    /// Rows the rail band paints below `rail_top`.
    pub rail_rows: Option<usize>,
    /// One-based outermost transcript minimap column, when painted.
    pub minimap_start: Option<usize>,
    /// One-based first row of the minimap band.
    pub minimap_top: Option<usize>,
    /// Rows the minimap band paints below `minimap_top`.
    pub minimap_rows: Option<usize>,
    /// Total transcript rows and visible transcript height, for minimap
    /// navigation.
    pub total: Option<usize>,
    pub height: Option<usize>,
}

/// True when a zero-based screen point lands on the rail. The rail carries
/// status, never conversation text, so a click there must not open a
/// selection: the highlight would repaint a column the transcript never
/// owned. Direct port of the TS `railOwnsPoint`.
pub fn rail_owns_point(bounds: &MouseSelectionBounds, point: MousePoint) -> bool {
    let (Some(rail_start), Some(rail_top)) = (bounds.rail_start, bounds.rail_top) else {
        return false;
    };
    let rail_rows = bounds.rail_rows.unwrap_or(0);
    if rail_rows < 1 {
        return false;
    }
    // SGR mouse reports are one-based; `point` is zero-based.
    let column = point.x + 1;
    let row = point.y + 1;
    column >= rail_start && row >= rail_top && row < rail_top + rail_rows
}

/// True when a zero-based screen point lands on the transcript minimap.
pub fn minimap_owns_point(bounds: &MouseSelectionBounds, point: MousePoint) -> bool {
    let (Some(minimap_start), Some(minimap_top)) = (bounds.minimap_start, bounds.minimap_top)
    else {
        return false;
    };
    let minimap_rows = bounds.minimap_rows.unwrap_or(0);
    if minimap_rows < 1 {
        return false;
    }
    point.x + 1 == minimap_start
        && point.y + 1 >= minimap_top
        && point.y + 1 < minimap_top + minimap_rows
}

/// Transcript offset represented by a minimap row, a direct port of the TS
/// `minimapOffsetAtPoint`: the row is inverted through the same proportional
/// scale the minimap renderer uses, then centred in the viewport and clamped
/// to the valid scroll range.
pub fn minimap_offset_at_point(
    bounds: &MouseSelectionBounds,
    point: MousePoint,
    clamp_y: bool,
) -> Option<usize> {
    let (Some(minimap_top), Some(minimap_rows), Some(total), Some(height)) = (
        bounds.minimap_top,
        bounds.minimap_rows,
        bounds.total,
        bounds.height,
    ) else {
        return None;
    };
    if minimap_rows < 1 || total < 1 {
        return None;
    }
    if !clamp_y && !minimap_owns_point(bounds, point) {
        return None;
    }
    let maximum_row = minimap_top + minimap_rows - 1;
    let one_based_row = if clamp_y {
        (point.y + 1).clamp(minimap_top, maximum_row)
    } else {
        point.y + 1
    };
    let row_index = one_based_row
        .saturating_sub(minimap_top)
        .min(minimap_rows - 1);
    let position = if total > minimap_rows {
        (row_index as f64 + 0.5) / minimap_rows as f64
    } else if minimap_rows == 1 {
        0.0
    } else {
        row_index as f64 / (minimap_rows - 1) as f64
    };
    let transcript_row = ((position * total as f64).floor() as usize).min(total - 1);
    let maximum_offset = total.saturating_sub(height);
    if row_index == 0 {
        return Some(0);
    }
    if row_index == minimap_rows - 1 {
        return Some(maximum_offset);
    }
    Some(transcript_row.saturating_sub(height / 2).min(maximum_offset))
}

/// The widest selectable cell count. The rail column is the exclusive end of
/// everything a selection may cover: copying stops at the transcript edge so
/// a drag ending on the rail never pastes status text into the prompt.
pub fn mouse_selection_limit(columns: usize, bounds: &MouseSelectionBounds) -> usize {
    let width = columns.max(1);
    match bounds.rail_start {
        None => width,
        Some(rail_start) => width.min(rail_start.saturating_sub(1)).max(1),
    }
}

fn clamp_x(point: MousePoint, width: usize) -> MousePoint {
    MousePoint {
        x: point.x.min(width.saturating_sub(1)),
        y: point.y,
    }
}

/// Normalize a drag into reading order: the reversed drag selects exactly
/// the cells the forward drag over the same endpoints would.
fn ordered(anchor: MousePoint, focus: MousePoint) -> (MousePoint, MousePoint) {
    if anchor.y < focus.y || (anchor.y == focus.y && anchor.x <= focus.x) {
        (anchor, focus)
    } else {
        (focus, anchor)
    }
}

/// The selected inclusive cell interval of one row, or None when the row is
/// outside the selection. First and last rows carry the endpoints; every
/// row between them selects the full width. Direct port of the TS
/// `rowRange`.
pub fn row_range(
    row: usize,
    start: MousePoint,
    end: MousePoint,
    width: usize,
) -> Option<(usize, usize)> {
    if row < start.y || row > end.y {
        return None;
    }
    Some((
        if row == start.y { start.x } else { 0 },
        if row == end.y {
            end.x
        } else {
            width.saturating_sub(1)
        },
    ))
}

/// Clamped, reading-ordered endpoints of one selection, exactly like the TS
/// entry points (`clampX` then `ordered`).
fn normalized_endpoints(
    anchor: MousePoint,
    focus: MousePoint,
    limit: usize,
) -> (MousePoint, MousePoint) {
    let width = limit.max(1);
    ordered(clamp_x(anchor, width), clamp_x(focus, width))
}

/// Walk one row's characters, calling `visit(byte_start, byte_end, column,
/// cells, selected)` for each. Zero-width characters ride the preceding
/// cell, exactly the TS rule: selected iff the cell before them is inside
/// the interval. Wide characters are selected when any of their cells
/// overlaps the interval, and are always taken whole - a selection never
/// corrupts a wide glyph.
fn scan_row_cells(
    text: &str,
    from: usize,
    to: usize,
    mut visit: impl FnMut(usize, usize, usize, usize, bool),
) {
    let mut column = 0usize;
    let mut byte = 0usize;
    for ch in text.chars() {
        let cells = char_cells(ch);
        let selected = if cells == 0 {
            column > 0 && column - 1 >= from && column - 1 <= to
        } else {
            column <= to && column + cells - 1 >= from
        };
        let end = byte + ch.len_utf8();
        visit(byte, end, column, cells, selected);
        column += cells;
        byte = end;
    }
}

/// Extract selected visible cells from painted frame rows, one output line
/// per screen row in reading order joined with `\n`. Direct port of the TS
/// `selectedMouseText`: trailing padding is part of the frame and copies
/// with the selection, rows outside the vertical span contribute nothing,
/// and rows past the end of the frame are simply absent. `limit` clamps
/// both endpoints horizontally before normalization (pass
/// `mouse_selection_limit` so a drag ending on the rail copies no status
/// text).
pub fn selected_text(
    rows: &[FrameRow],
    anchor: MousePoint,
    focus: MousePoint,
    limit: usize,
) -> String {
    let width = limit.max(1);
    let (start, end) = normalized_endpoints(anchor, focus, width);
    let mut selected: Vec<String> = Vec::new();
    let mut y = start.y;
    while y <= end.y && y < rows.len() {
        let Some((from, to)) = row_range(y, start, end, width) else {
            y += 1;
            continue;
        };
        let mut text = String::new();
        scan_row_cells(&rows[y].text, from, to, |byte_start, byte_end, _, _, sel| {
            if sel {
                text.push_str(&rows[y].text[byte_start..byte_end]);
            }
        });
        selected.push(text);
        y += 1;
    }
    selected.join("\n")
}

/// Byte ranges of `row_text` covered by the inclusive cell interval
/// `[from, to]`, merged into contiguous runs of complete characters. This
/// is the exact selection predicate of `selected_text` projected onto byte
/// ranges, so highlight and copy can never disagree about which glyphs are
/// inside.
pub fn highlight_byte_ranges(row_text: &str, from: usize, to: usize) -> Vec<(usize, usize)> {
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    scan_row_cells(row_text, from, to, |byte_start, byte_end, _, _, sel| {
        if !sel {
            return;
        }
        if let Some(last) = ranges.last_mut() {
            if last.1 == byte_start {
                last.1 = byte_end;
                return;
            }
        }
        ranges.push((byte_start, byte_end));
    });
    ranges
}

/// Composite reverse video into a row's span list over the inclusive cell
/// interval `[from, to]`. Existing spans are split at highlight boundaries
/// and their styles kept with `REVERSED` added; previously unstyled gaps
/// gain a default-style reversed span. The output never overlaps, so
/// `draw_lines` paints it verbatim. Total on degenerate input: empty rows,
/// reversed or out-of-frame intervals and malformed spans clamp or drop
/// rather than panic.
pub fn apply_reverse_highlight(row: &mut FrameRow, from: usize, to: usize) {
    if from > to || row.text.is_empty() {
        return;
    }
    let ranges = highlight_byte_ranges(&row.text, from, to);
    if ranges.is_empty() {
        return;
    }
    // Split the text at every existing span boundary plus every highlight
    // boundary, then reassemble: each piece keeps the style of the span
    // covering it (default when unstyled) and gains REVERSED inside the
    // highlight.
    let mut boundaries: Vec<usize> = vec![0, row.text.len()];
    for (start, end, _) in &row.spans {
        boundaries.push((*start).min(row.text.len()));
        boundaries.push((*end).min(row.text.len()));
    }
    for (start, end) in &ranges {
        boundaries.push(*start);
        boundaries.push(*end);
    }
    boundaries.sort_unstable();
    boundaries.dedup();
    let highlighted = |start: usize, end: usize| {
        ranges.iter().any(|(hs, he)| start >= *hs && end <= *he)
    };
    let mut spans: Vec<(usize, usize, RatatuiStyle)> = Vec::new();
    for pair in boundaries.windows(2) {
        let (start, end) = (pair[0], pair[1]);
        if end <= start || !row.text.is_char_boundary(start) || !row.text.is_char_boundary(end) {
            continue;
        }
        let base = row
            .spans
            .iter()
            .find(|(ss, se, _)| start >= *ss && end <= *se)
            .map(|(_, _, style)| *style)
            .unwrap_or_default();
        let style = if highlighted(start, end) {
            base.add_modifier(Modifier::REVERSED)
        } else {
            base
        };
        // A piece that was unstyled and stays unstyled needs no span:
        // `draw_lines` fills gaps with raw text.
        if style == RatatuiStyle::default() {
            continue;
        }
        if let Some(last) = spans.last_mut() {
            if last.1 == start && last.2 == style {
                last.1 = end;
                continue;
            }
        }
        spans.push((start, end, style));
    }
    row.spans = spans;
}

/// The drag lifecycle, a direct port of the TS workspace-runner pair
/// `mouseSelection` + `selectionDragging`. A press anchors a one-cell
/// selection and starts the drag; drag events move the focus; release ends
/// the drag - a motionless click clears the selection and copies nothing,
/// a moved drag keeps the highlight painted (TS never clears it on release)
/// and hands the caller the endpoints to extract and copy.
#[derive(Clone, Copy, Debug, Default)]
pub struct MouseSelection {
    /// The visible selection, present while dragging and after a moved
    /// release until the next press or explicit `clear`.
    pub active: Option<(MousePoint, MousePoint)>,
    pub dragging: bool,
}

/// What a release resolved to, mirroring the TS `moved` branch exactly.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Release {
    /// The pointer never moved off its press cell: selection cleared, copy
    /// nothing.
    Cleared,
    /// A real drag finished: the selection stays painted and the caller
    /// extracts these endpoints (already including the release point) and
    /// copies non-empty text.
    Copy {
        anchor: MousePoint,
        focus: MousePoint,
    },
    /// No drag was in progress (the release belongs to the minimap or an
    /// interactive row); nothing happened.
    Idle,
}

impl MouseSelection {
    /// Press on passive text: anchor and focus at the point, drag starts.
    /// The caller checks rail/minimap/hit-target ownership first, exactly
    /// like TS - this struct is the passive-text branch only. Shift+press
    /// selects through interactive hit targets, so callers route those here
    /// too.
    pub fn press(&mut self, point: MousePoint) {
        self.active = Some((point, point));
        self.dragging = true;
    }

    /// Motion while dragging extends the focus. Motion without a drag is a
    /// no-op (TS routes it to row hover instead).
    pub fn drag(&mut self, point: MousePoint) {
        if self.dragging {
            if let Some((anchor, _)) = self.active {
                self.active = Some((anchor, point));
            }
        }
    }

    /// Button release, exactly the TS non-pressed branch.
    pub fn release(&mut self, point: MousePoint) -> Release {
        if !self.dragging {
            return Release::Idle;
        }
        self.dragging = false;
        let Some((anchor, _)) = self.active else {
            return Release::Idle;
        };
        let moved = anchor.x != point.x || anchor.y != point.y;
        if !moved {
            self.active = None;
            return Release::Cleared;
        }
        // TS sets focus to the release point verbatim and keeps the
        // selection painted.
        let focus = point;
        self.active = Some((anchor, focus));
        Release::Copy { anchor, focus }
    }

    /// Drop the selection without copying: the TS minimap-press and
    /// interactive-click branches both clear it.
    pub fn clear(&mut self) {
        self.active = None;
        self.dragging = false;
    }

    /// The current endpoints clamped and ordered, for highlight painting.
    pub fn endpoints(&self, limit: usize) -> Option<(MousePoint, MousePoint)> {
        self.active
            .map(|(anchor, focus)| normalized_endpoints(anchor, focus, limit))
    }
}

/// The TS composer word classes exactly: `isWordChar` is `[A-Za-z0-9]`,
/// `isPunctuationChar` is printable ASCII punctuation.
fn is_word_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric()
}

fn is_punctuation_char(ch: char) -> bool {
    ch.is_ascii_punctuation()
}

/// Double-click word expansion over one row: the maximal run of the hit
/// character's own class (word chars or punctuation) around `cell`,
/// returned as inclusive cell columns. Whitespace and zero-width characters
/// never expand. Returns None when the point lands outside the row's text.
///
/// NOTE: additive capability - the TS mouse handler defines no word
/// selection (its double-click activates interactive rows); the classes
/// come from the TS composer exactly.
pub fn word_cell_range(row_text: &str, cell: usize) -> Option<(usize, usize)> {
    // Map each character to its column, then find the one covering `cell`.
    struct Entry {
        column: usize,
        cells: usize,
        ch: char,
    }
    let mut entries: Vec<Entry> = Vec::new();
    let mut column = 0usize;
    for ch in row_text.chars() {
        let cells = char_cells(ch);
        entries.push(Entry { column, cells, ch });
        column += cells;
    }
    let hit = entries.iter().position(|entry| {
        entry.cells > 0 && cell >= entry.column && cell < entry.column + entry.cells
    })?;
    let class = entries[hit].ch;
    let matches: fn(char) -> bool = if is_word_char(class) {
        is_word_char
    } else if is_punctuation_char(class) {
        is_punctuation_char
    } else {
        return None;
    };
    let mut first = hit;
    while first > 0 && matches(entries[first - 1].ch) && entries[first - 1].cells > 0 {
        first -= 1;
    }
    let mut last = hit;
    while last + 1 < entries.len() && matches(entries[last + 1].ch) && entries[last + 1].cells > 0
    {
        last += 1;
    }
    Some((entries[first].column, entries[last].column))
}

/// Double-click word selection as selection endpoints: anchor at the word's
/// first cell, focus at its last, on the hit row. `limit` clamps the hit
/// point horizontally exactly like any other endpoint. Returns None when
/// the row or the word does not exist.
pub fn word_selection_at(
    rows: &[FrameRow],
    point: MousePoint,
    limit: usize,
) -> Option<(MousePoint, MousePoint)> {
    let row = rows.get(point.y)?;
    let clamped = clamp_x(point, limit.max(1));
    let (from, to) = word_cell_range(&row.text, clamped.x)?;
    Some((
        MousePoint::new(from, point.y),
        MousePoint::new(to, point.y),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(lines: &[&str]) -> Vec<FrameRow> {
        lines
            .iter()
            .map(|line| FrameRow::plain((*line).to_string()))
            .collect()
    }

    #[test]
    fn single_cell_selection_extracts_one_cell() {
        let frame = rows(&["do the work"]);
        // "d" sits at cell 0.
        assert_eq!(
            selected_text(&frame, MousePoint::new(0, 0), MousePoint::new(0, 0), 20),
            "d"
        );
        // A single-cell selection copies exactly the hit glyph.
        assert_eq!(
            selected_text(&frame, MousePoint::new(4, 0), MousePoint::new(4, 0), 20),
            "h"
        );
    }

    #[test]
    fn extraction_matches_ts_word_range() {
        // Mirror of the TS parity test: "do the work" from cell 0 to the
        // last cell copies the whole string.
        let frame = rows(&["do the work"]);
        let end = "do the work".len() - 1;
        assert_eq!(
            selected_text(&frame, MousePoint::new(0, 0), MousePoint::new(end, 0), 20),
            "do the work"
        );
    }

    #[test]
    fn multi_line_extraction_joins_visual_rows_with_newlines() {
        // TS joins every selected screen row with "\n" verbatim - wrapped
        // rows keep the newline and middle rows carry their padding.
        let frame = rows(&["abcdefghij", "klmnopqrst", "uvwxyz    "]);
        let text = selected_text(&frame, MousePoint::new(0, 0), MousePoint::new(5, 2), 10);
        assert_eq!(text, "abcdefghij\nklmnopqrst\nuvwxyz");
    }

    #[test]
    fn wrapped_row_middle_rows_span_full_width_including_padding() {
        // A drag covering a whole padded row copies the padding too - the
        // TS frame is padded and extraction never trims.
        let frame = rows(&["abcde     ", "fghi      ", "j         "]);
        let text = selected_text(&frame, MousePoint::new(2, 0), MousePoint::new(3, 2), 10);
        // First row: cells 2..=9 -> "cde" plus its five padding spaces;
        // middle row full width; last row cells 0..=3 -> "j" plus three.
        assert_eq!(text, "cde     \nfghi      \nj   ");
    }

    #[test]
    fn reversed_drag_normalizes_to_reading_order() {
        let frame = rows(&["abcdefghij", "klmnopqrst"]);
        let forward = selected_text(&frame, MousePoint::new(2, 0), MousePoint::new(5, 1), 10);
        let reversed = selected_text(&frame, MousePoint::new(5, 1), MousePoint::new(2, 0), 10);
        assert_eq!(forward, reversed);
        assert_eq!(forward, "cdefghij\nklmnop");
        // Same-row reversal normalizes too.
        let back = selected_text(&frame, MousePoint::new(5, 0), MousePoint::new(2, 0), 10);
        assert_eq!(back, "cdef");
    }

    #[test]
    fn endpoints_clamp_to_the_limit() {
        // Mirror of the TS rail test: a drag ending past the limit reads
        // only up to the last in-limit cell.
        let frame = rows(&["abcdefghij"]);
        let text = selected_text(&frame, MousePoint::new(0, 0), MousePoint::new(9, 0), 5);
        assert_eq!(text, "abcde");
    }

    #[test]
    fn wide_chars_are_never_split() {
        // U+4E2D is East Asian wide: cells 0-1, then 'a' at cell 2.
        let frame = rows(&["\u{4e2d}ab"]);
        // Selecting only the second cell of the wide glyph still copies
        // the whole glyph.
        assert_eq!(
            selected_text(&frame, MousePoint::new(1, 0), MousePoint::new(1, 0), 10),
            "\u{4e2d}"
        );
        // Selecting cell 2 copies only the narrow glyph there.
        assert_eq!(
            selected_text(&frame, MousePoint::new(2, 0), MousePoint::new(2, 0), 10),
            "a"
        );
        // A selection ending inside a wide glyph includes it whole.
        assert_eq!(
            selected_text(&frame, MousePoint::new(0, 0), MousePoint::new(1, 0), 10),
            "\u{4e2d}"
        );
        // A selection starting inside a wide glyph includes it whole too:
        // cells 1..=2 cover the wide glyph's second cell and the 'a'.
        assert_eq!(
            selected_text(&frame, MousePoint::new(1, 0), MousePoint::new(2, 0), 10),
            "\u{4e2d}a"
        );
    }


    #[test]
    fn zero_width_combining_marks_ride_their_base_cell() {
        // "e\u{301}x": the combining acute is zero-width and copies exactly
        // when its base cell is selected.
        let frame = rows(&["e\u{301}x"]);
        assert_eq!(
            selected_text(&frame, MousePoint::new(0, 0), MousePoint::new(0, 0), 10),
            "e\u{301}"
        );
        // Selecting only cell 1 (the x) leaves the mark behind.
        assert_eq!(
            selected_text(&frame, MousePoint::new(1, 0), MousePoint::new(1, 0), 10),
            "x"
        );
    }

    #[test]
    fn empty_and_degenerate_selections_are_total() {
        let frame = rows(&["abc"]);
        // Rows past the frame end contribute nothing.
        assert_eq!(
            selected_text(&frame, MousePoint::new(0, 5), MousePoint::new(2, 9), 10),
            ""
        );
        // Empty frame, any drag.
        let empty: Vec<FrameRow> = Vec::new();
        assert_eq!(
            selected_text(&empty, MousePoint::new(0, 0), MousePoint::new(3, 3), 10),
            ""
        );
        // Zero limit degenerates to width 1, never panics.
        assert_eq!(
            selected_text(&frame, MousePoint::new(0, 0), MousePoint::new(4, 0), 0),
            "a"
        );
    }

    #[test]
    fn state_machine_click_without_movement_clears() {
        let mut sel = MouseSelection::default();
        sel.press(MousePoint::new(3, 2));
        assert!(sel.dragging);
        assert_eq!(sel.release(MousePoint::new(3, 2)), Release::Cleared);
        assert_eq!(sel.active, None);
        assert!(!sel.dragging);
    }

    #[test]
    fn state_machine_moved_drag_copies_and_stays_painted() {
        let mut sel = MouseSelection::default();
        sel.press(MousePoint::new(1, 0));
        sel.drag(MousePoint::new(4, 0));
        assert_eq!(
            sel.active,
            Some((MousePoint::new(1, 0), MousePoint::new(4, 0)))
        );
        match sel.release(MousePoint::new(5, 1)) {
            Release::Copy { anchor, focus } => {
                assert_eq!(anchor, MousePoint::new(1, 0));
                assert_eq!(focus, MousePoint::new(5, 1));
            }
            other => panic!("expected Copy, got {other:?}"),
        }
        // The TS lifecycle keeps the highlight painted after release.
        assert!(sel.active.is_some());
        assert!(!sel.dragging);
        // A release with no drag in progress is idle.
        assert_eq!(sel.release(MousePoint::new(0, 0)), Release::Idle);
    }

    #[test]
    fn word_expansion_uses_ts_classes() {
        // Word chars run together; the expansion covers the maximal run.
        assert_eq!(word_cell_range("foo bar", 1), Some((0, 2)));
        assert_eq!(word_cell_range("foo bar", 5), Some((4, 6)));
        // Whitespace never expands.
        assert_eq!(word_cell_range("foo bar", 3), None);
        // Punctuation forms its own class exactly like the TS composer.
        assert_eq!(word_cell_range("a--b", 1), Some((1, 2)));
        // Mixed alnum stays one word ([A-Za-z0-9] exactly).
        assert_eq!(word_cell_range("ab12x", 0), Some((0, 4)));
        // Outside the row's text: None.
        assert_eq!(word_cell_range("ab", 9), None);
    }

    #[test]
    fn word_selection_endpoints_hit_the_row() {
        let frame = rows(&["hello world"]);
        let (anchor, focus) =
            word_selection_at(&frame, MousePoint::new(7, 0), 20).expect("word hit");
        assert_eq!(anchor, MousePoint::new(6, 0));
        assert_eq!(focus, MousePoint::new(10, 0));
        assert!(word_selection_at(&frame, MousePoint::new(0, 9), 20).is_none());
    }

    #[test]
    fn highlight_byte_ranges_merge_contiguous_glyphs() {
        let ranges = highlight_byte_ranges("abcdef", 1, 3);
        assert_eq!(ranges, vec![(1, 4)]);
        // Wide glyph partially overlapped is included whole:  is bytes
        // 1..4 at cells 1-2.
        let wide = highlight_byte_ranges("a\u{4e2d}b", 2, 2);
        assert_eq!(wide, vec![(1, 4)]);
    }

    #[test]
    fn reverse_highlight_splits_existing_spans() {
        let mut row = FrameRow::plain("abcdef".to_string());
        let style = RatatuiStyle::default().add_modifier(Modifier::BOLD);
        row.spans.push((0, 6, style));
        apply_reverse_highlight(&mut row, 2, 3);
        // The bold span splits into three: plain-bold, reversed-bold,
        // plain-bold.
        assert_eq!(row.spans.len(), 3);
        let reversed: Vec<_> = row
            .spans
            .iter()
            .filter(|(_, _, s)| s.add_modifier.contains(Modifier::REVERSED))
            .collect();
        assert_eq!(reversed.len(), 1);
        assert_eq!((reversed[0].0, reversed[0].1), (2, 4));
        // The un-reversed pieces keep BOLD.
        let plain: Vec<_> = row
            .spans
            .iter()
            .filter(|(_, _, s)| !s.add_modifier.contains(Modifier::REVERSED))
            .collect();
        assert_eq!(plain.len(), 2);
        assert!(plain
            .iter()
            .all(|(_, _, s)| s.add_modifier.contains(Modifier::BOLD)));
    }

    #[test]
    fn reverse_highlight_on_unstyled_row_creates_only_reversed_spans() {
        let mut row = FrameRow::plain("abcdef".to_string());
        apply_reverse_highlight(&mut row, 1, 2);
        assert_eq!(row.spans.len(), 1);
        assert_eq!((row.spans[0].0, row.spans[0].1), (1, 3));
        assert!(row.spans[0].2.add_modifier.contains(Modifier::REVERSED));
        // Degenerate input never panics and never writes spans.
        let mut empty = FrameRow::plain(String::new());
        apply_reverse_highlight(&mut empty, 0, 5);
        assert!(empty.spans.is_empty());
        apply_reverse_highlight(&mut row, 5, 2);
        assert_eq!(row.spans.len(), 1);
    }

    #[test]
    fn rail_and_minimap_ownership() {
        let bounds = MouseSelectionBounds {
            rail_start: Some(100),
            rail_top: Some(5),
            rail_rows: Some(10),
            minimap_start: Some(120),
            minimap_top: Some(5),
            minimap_rows: Some(10),
            total: Some(100),
            height: Some(20),
            ..Default::default()
        };
        // Zero-based point (99, 5) is one-based (100, 6): inside the rail.
        assert!(rail_owns_point(&bounds, MousePoint::new(99, 5)));
        assert!(!rail_owns_point(&bounds, MousePoint::new(98, 5)));
        assert!(!rail_owns_point(&bounds, MousePoint::new(99, 3)));
        assert!(!rail_owns_point(&bounds, MousePoint::new(99, 14)));
        assert!(minimap_owns_point(&bounds, MousePoint::new(119, 5)));
        assert!(!minimap_owns_point(&bounds, MousePoint::new(118, 5)));
        // No rail painted: nothing owns the point.
        let bare = MouseSelectionBounds::default();
        assert!(!rail_owns_point(&bare, MousePoint::new(99, 5)));
        assert_eq!(mouse_selection_limit(120, &bare), 120);
        assert_eq!(mouse_selection_limit(120, &bounds), 99);
    }

    #[test]
    fn minimap_offset_math_matches_ts() {
        let bounds = MouseSelectionBounds {
            minimap_start: Some(120),
            minimap_top: Some(5),
            minimap_rows: Some(10),
            total: Some(100),
            height: Some(20),
            ..Default::default()
        };
        // First row maps to offset 0, last row to the maximum offset.
        assert_eq!(
            minimap_offset_at_point(&bounds, MousePoint::new(119, 4), false),
            Some(0)
        );
        assert_eq!(
            minimap_offset_at_point(&bounds, MousePoint::new(119, 13), false),
            Some(80)
        );
        // A middle row: rowIndex 5 of 10, position (5.5/10)*100 = row 55,
        // centred by height/2 = 10 -> 45.
        assert_eq!(
            minimap_offset_at_point(&bounds, MousePoint::new(119, 9), false),
            Some(45)
        );
        // Outside the minimap column without clamping: None.
        assert_eq!(
            minimap_offset_at_point(&bounds, MousePoint::new(0, 9), false),
            None
        );
        // With clamping the row snaps into the band.
        assert_eq!(
            minimap_offset_at_point(&bounds, MousePoint::new(0, 0), true),
            Some(0)
        );
    }
}
