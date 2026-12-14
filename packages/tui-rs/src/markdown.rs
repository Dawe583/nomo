//! Deliberately narrow markdown rendering for assistant transcript rows.
//!
//! Subset (hand-rolled, no dependencies):
//! - fenced code blocks ```lang … ```, delimiters render dim; content is
//!   verbatim, never inline-parsed, never reflowed beyond the same hard
//!   width wrap every row gets; an unclosed fence at the streaming tail
//!   simply remains an open block (there is no close-state to flicker into)
//! - inline spans in prose: **bold**, *italic*, _italic_, `code`, parsed
//!   left-to-right, NON-NESTED: markers inside a styled span are literal
//!   text; unmatched markers and underscores inside identifiers stay literal
//! - ATX headers #..####, the line keeps its marker verbatim and renders
//!   bold; no reflow change
//! - lists `- `/`* `/`N. `, marker verbatim, line treated as prose
//! - links [text](url), render as `text (url)` in the same run
//!
//! Style choice: bold/italic/code are ratatui MODIFIERS only (BOLD, ITALIC,
//! DIM). Modifiers are color-independent, so NO_COLOR needs no degradation
//! path, italic stays italic. Nesting is explicitly out of scope.

use crate::render::{char_cells, sanitize, Symbols};
use ratatui::style::{Modifier, Style};

pub fn bold_style() -> Style {
    Style::default().add_modifier(Modifier::BOLD)
}

pub fn italic_style() -> Style {
    Style::default().add_modifier(Modifier::ITALIC)
}

pub fn code_style() -> Style {
    Style::default().add_modifier(Modifier::DIM)
}

/// One logical line as a flat list of (text, style) runs.
pub type Runs = Vec<(String, Style)>;

/// A parsed GFM pipe table. Cells are raw text (inline-parsed at render
/// time would nest styling inside fixed-width padding, deliberately out
/// of scope; table cells render as plain text runs).
#[derive(Clone, Debug)]
pub struct Table {
    pub header: Vec<String>,
    /// 0 none, 1 left, 2 center, 3 right, per column, from the delimiter.
    pub align: Vec<u8>,
    pub rows: Vec<Vec<String>>,
}

/// One logical output line of the block parser.
#[derive(Clone)]
pub enum MdLine {
    /// Prose/verbatim line, styled runs.
    Runs(Runs),
    /// A table block, laid out at WRAP time because the grid is
    /// width-adaptive: padding drops, then widest columns truncate.
    Table(Table),
    /// One physical line inside a fenced code block. The fence delimiters
    /// never print as literal backticks: `lang` rides the block's first
    /// row so the renderer can cap it, `close` marks the row after which
    /// the block ends. Content stays verbatim, never inline-parsed; an
    /// unclosed fence at the streaming tail simply never sets `close`.
    Code {
        line: String,
        lang: Option<String>,
        close: bool,
    },
}

pub fn dim_style() -> Style {
    Style::default().add_modifier(Modifier::DIM)
}

/// Add DIM to every run, quoted content mutes without losing bold/italic.
fn dim_runs(runs: Runs) -> Runs {
    runs.into_iter()
        .map(|(text, style)| (text, style.add_modifier(Modifier::DIM)))
        .collect()
}

/// Parse inline spans of one prose line. Non-nested, left-to-right.
/// Unmatched markers are literal. Links flatten to `text (url)`.
pub fn parse_inline(line: &str) -> Runs {
    let mut runs: Runs = Vec::new();
    let mut plain = String::new();
    let mut i = 0usize;

    fn flush(runs: &mut Runs, plain: &mut String) {
        if !plain.is_empty() {
            runs.push((std::mem::take(plain), Style::default()));
        }
    }

    /// Find the next occurrence of `marker` at or after byte `from`
    /// that has at least one character of content before it.
    fn close(haystack: &str, from: usize, marker: &str) -> Option<usize> {
        haystack[from..].find(marker).map(|at| from + at)
    }

    // A single underscore must face content inside and a word boundary
    // outside. Otherwise identifiers change both on screen and on copy.
    fn underscore_edge(outside: Option<char>, inside: Option<char>) -> bool {
        inside.is_some_and(|c| c != '_' && !c.is_whitespace())
            && outside.is_none_or(|c| {
                c.is_whitespace() || (c != '_' && !c.is_alphanumeric() && char_cells(c) > 0)
            })
    }

    fn close_underscore(line: &str, from: usize) -> Option<usize> {
        for (offset, _) in line[from..].match_indices('_') {
            let at = from + offset;
            let before = line[..at].chars().next_back();
            let after = line[at + 1..].chars().next();
            if underscore_edge(after, before) {
                return Some(at);
            }
            // A new opener owns its own span: "_private and _ready_".
            // Stopping here also avoids rescanning unmatched openers.
            if underscore_edge(before, after) {
                break;
            }
        }
        None
    }

    while i < line.len() {
        let rest = &line[i..];
        // Links first: [text](url)
        if rest.starts_with('[') {
            if let Some(close_bracket) = rest.find(']') {
                let after = &rest[close_bracket + 1..];
                if after.starts_with('(') {
                    if let Some(close_paren) = after.find(')') {
                        let text = &rest[1..close_bracket];
                        let url = &after[1..close_paren];
                        if !text.is_empty() && !url.is_empty() {
                            flush(&mut runs, &mut plain);
                            runs.push((format!("{text} ({url})"), Style::default()));
                            i += close_bracket + 1 + close_paren + 1;
                            continue;
                        }
                    }
                }
            }
        }
        // Bold **...**
        if rest.starts_with("**") {
            if let Some(at) = close(line, i + 2, "**") {
                if at > i + 2 {
                    flush(&mut runs, &mut plain);
                    runs.push((line[i + 2..at].to_string(), bold_style()));
                    i = at + 2;
                    continue;
                }
            }
        }
        // Inline code `...`
        if rest.starts_with('`') && !rest.starts_with("```") {
            if let Some(at) = close(line, i + 1, "`") {
                if at > i + 1 {
                    flush(&mut runs, &mut plain);
                    runs.push((line[i + 1..at].to_string(), code_style()));
                    i = at + 1;
                    continue;
                }
            }
        }
        let italic_end = if rest.starts_with('*') && !rest.starts_with("**") {
            close(line, i + 1, "*")
        } else if rest.starts_with('_')
            && underscore_edge(line[..i].chars().next_back(), rest[1..].chars().next())
        {
            close_underscore(line, i + 1)
        } else {
            None
        };
        if let Some(at) = italic_end {
            flush(&mut runs, &mut plain);
            runs.push((line[i + 1..at].to_string(), italic_style()));
            i = at + 1;
            continue;
        }
        let ch = rest.chars().next().expect("non-empty rest");
        plain.push(ch);
        i += ch.len_utf8();
    }
    flush(&mut runs, &mut plain);
    if runs.is_empty() {
        runs.push((String::new(), Style::default()));
    }
    runs
}

fn is_header(line: &str) -> bool {
    let hashes = line.chars().take_while(|ch| *ch == '#').count();
    (1..=4).contains(&hashes) && line[hashes..].starts_with(' ')
}

/// Split a table row into trimmed cells. A leading or trailing pipe is
/// optional per side. Returns None when the line is not pipe-shaped at all.
fn table_cells(line: &str) -> Option<Vec<String>> {
    let trimmed = line.trim();
    if !trimmed.contains('|') {
        return None;
    }
    let body = trimmed
        .strip_prefix('|')
        .unwrap_or(trimmed)
        .strip_suffix('|')
        .map(|rest| rest.to_string())
        .unwrap_or_else(|| trimmed.strip_prefix('|').unwrap_or(trimmed).to_string());
    let cells: Vec<String> = body
        .split('|')
        .map(|cell| cell.trim().to_string())
        .collect();
    if cells.is_empty() {
        None
    } else {
        Some(cells)
    }
}

/// Delimiter-row cell shape: optional colon, one or more dashes, optional colon.
/// Returns alignment: 0 none, 1 left, 2 center, 3 right.
fn delimiter_align(cell: &str) -> Option<u8> {
    let cell = cell.trim();
    if cell.is_empty() {
        return None;
    }
    let left = cell.starts_with(':');
    let right = cell.ends_with(':') && cell.len() > 1;
    let core = cell.trim_matches(':');
    if core.is_empty() || !core.chars().all(|ch| ch == '-') {
        return None;
    }
    Some(match (left, right) {
        (true, true) => 2,
        (true, false) => 1,
        (false, true) => 3,
        (false, false) => 0,
    })
}

/// Parse a table starting at `lines[start]`: header row + delimiter row +
/// body rows. Returns the table and the number of consumed source lines.
/// Any structural mismatch, delimiter shape, column count, ragged body ,
/// yields None and the caller renders those lines as verbatim prose.
fn parse_table(lines: &[&str], start: usize) -> Option<(Table, usize)> {
    let header = table_cells(lines.get(start)?)?;
    let delimiter = table_cells(lines.get(start + 1)?)?;
    if header.len() != delimiter.len() {
        return None;
    }
    let mut align = Vec::new();
    for cell in &delimiter {
        align.push(delimiter_align(cell)?);
    }
    let columns = header.len();
    if columns == 0 {
        return None;
    }
    let mut rows = Vec::new();
    let mut consumed = 2;
    while let Some(line) = lines.get(start + consumed) {
        if line.trim().is_empty() {
            break;
        }
        let Some(cells) = table_cells(line) else {
            break;
        };
        if cells.len() != columns {
            // Ragged body row: the whole table degrades honestly rather
            // than rendering a half-grid that lies about the structure.
            return None;
        }
        rows.push(cells);
        consumed += 1;
    }
    Some((
        Table {
            header,
            align,
            rows,
        },
        consumed,
    ))
}

/// True when the line can start a block-level construct, lazy quote
/// continuation does not swallow these (GFM paragraph continuation only).
fn starts_block_construct(line: &str) -> bool {
    let trimmed = line.trim_start();
    trimmed.starts_with('#')
        || trimmed.starts_with("```")
        || trimmed.starts_with('|')
        || trimmed.starts_with('>')
        || trimmed.starts_with("- ")
        || trimmed.starts_with("* ")
        || (trimmed
            .chars()
            .next()
            .map(|ch| ch.is_ascii_digit())
            .unwrap_or(false)
            && trimmed.contains(". "))
}

/// Strip one quote level: `>` plus at most one following space.
fn strip_quote_marker(line: &str) -> Option<&str> {
    let trimmed = line.trim_start();
    let rest = trimmed.strip_prefix('>')?;
    Some(rest.strip_prefix(' ').unwrap_or(rest))
}

/// Parse one assistant event text into logical lines. Source newlines split
/// logical lines (assistant rows only; other roles keep the legacy
/// single-line ⏎ pipeline). Block constructs: fenced code, ATX headers,
/// pipe tables (width-adaptive grids laid out at wrap time), blockquotes
/// with nesting depth and lazy continuation.
pub fn parse_markdown(text: &str) -> Vec<MdLine> {
    let mut out: Vec<MdLine> = Vec::new();
    let lines: Vec<&str> = text.split('\n').collect();
    let mut in_code = false;
    let mut quote_depth = 0usize;
    let mut quote_in_code = false;
    let mut index = 0usize;
    while index < lines.len() {
        let line = lines[index];
        let trimmed = line.trim_start();

        // Blank line ends any open quote (and is a plain empty line).
        if trimmed.is_empty() {
            quote_depth = 0;
            quote_in_code = false;
            // A blank line inside a fenced block is code content: the box
            // gutter must never break mid-block.
            if in_code {
                out.push(MdLine::Code {
                    line: String::new(),
                    lang: None,
                    close: false,
                });
            } else {
                out.push(MdLine::Runs(parse_inline(line)));
            }
            index += 1;
            continue;
        }

        // Blockquote line (possibly nested).
        if let Some(after) = strip_quote_marker(line) {
            let mut depth = 1;
            let mut rest = after;
            while let Some(deeper) = strip_quote_marker(rest) {
                depth += 1;
                rest = deeper;
            }
            quote_depth = depth;
            // Quoted fences toggle their own code state; content verbatim.
            let content: Runs = if rest.trim_start().starts_with("```") {
                quote_in_code = !quote_in_code;
                vec![(rest.to_string(), code_style())]
            } else if quote_in_code {
                vec![(rest.to_string(), dim_style())]
            } else {
                dim_runs(parse_inline(rest))
            };
            out.push(MdLine::Runs(quote_line(depth, content)));
            index += 1;
            continue;
        }

        // Lazy continuation: inside a quote, a non-blank line that does not
        // start a new block construct continues the quote.
        if quote_depth > 0 && !starts_block_construct(line) {
            let content: Runs = if quote_in_code {
                vec![(line.to_string(), dim_style())]
            } else {
                dim_runs(parse_inline(line))
            };
            out.push(MdLine::Runs(quote_line(quote_depth, content)));
            index += 1;
            continue;
        }
        quote_depth = 0;
        quote_in_code = false;

        if trimmed.starts_with("```") {
            in_code = !in_code;
            if in_code {
                // The opening fence carries its language tag (possibly
                // empty) as a synthetic zero-width marker row; the content
                // rows follow as their own Code lines.
                let lang = trimmed.trim_start_matches('`').trim().to_string();
                out.push(MdLine::Code {
                    line: String::new(),
                    lang: Some(lang),
                    close: false,
                });
            } else {
                // The closing fence is a marker row too: it prints no
                // content, it only caps the block the rows before it drew.
                out.push(MdLine::Code {
                    line: String::new(),
                    lang: None,
                    close: true,
                });
            }
            index += 1;
            continue;
        }
        if in_code {
            out.push(MdLine::Code {
                line: line.to_string(),
                lang: None,
                close: false,
            });
            index += 1;
            continue;
        }
        // Pipe table: header + delimiter decide; failure degrades the
        // header line (and following lines, reparsed individually) to prose.
        if trimmed.starts_with('|') {
            if let Some((table, consumed)) = parse_table(&lines, index) {
                out.push(MdLine::Table(table));
                index += consumed;
                continue;
            }
        }
        if is_header(line) {
            out.push(MdLine::Runs(vec![(line.to_string(), bold_style())]));
            index += 1;
            continue;
        }
        out.push(MdLine::Runs(parse_inline(line)));
        index += 1;
    }
    if out.is_empty() {
        out.push(MdLine::Runs(vec![(String::new(), Style::default())]));
    }
    out
}

/// Prepend the quote gutter runs to dimmed content. Depth = gutter bars.
fn quote_line(depth: usize, mut content: Runs) -> Runs {
    let gutter = "▍".repeat(depth.max(1));
    let mut runs: Runs = vec![(format!("{gutter} "), dim_style())];
    runs.append(&mut content);
    runs
}

/// Width-aware wrapping of styled runs. Characters sanitize exactly like the
/// plain pipeline (control characters can never corrupt geometry); wide
/// characters straddling the boundary are dropped. Style travels with text.
pub fn wrap_runs(runs: &Runs, width: usize, symbols: &Symbols) -> Vec<Runs> {
    let width = width.max(1);
    let mut lines: Vec<Runs> = Vec::new();
    let mut current: Runs = Vec::new();
    let mut used = 0usize;
    let mut open_run: Option<usize> = None;
    for (text, style) in runs {
        for raw in text.chars() {
            let point = sanitize(raw, symbols);
            let cell = char_cells(point);
            if used + cell > width {
                lines.push(std::mem::take(&mut current));
                used = 0;
                open_run = None;
                if cell > width {
                    continue; // wide char cannot fit even alone: drop
                }
            }
            used += cell;
            let append = match open_run {
                Some(index) if current[index].1 == *style => {
                    current[index].0.push(point);
                    true
                }
                _ => false,
            };
            if !append {
                current.push((point.to_string(), *style));
                open_run = Some(current.len() - 1);
            }
        }
    }
    lines.push(current);
    lines
}

// ---------------------------------------------------------------------------
// Table layout, width-adaptive grid rendering
// ---------------------------------------------------------------------------

use unicode_width::UnicodeWidthStr;

fn cell_width(text: &str) -> usize {
    UnicodeWidthStr::width(text)
}

fn align_cell(text: &str, width: usize, align: u8, ellipsis: char) -> String {
    let mut content = text.to_string();
    if cell_width(&content) > width {
        // Truncate at the display-width boundary with an ellipsis marker.
        let mut out = String::new();
        let mut used = 0usize;
        for ch in content.chars() {
            let cell = UnicodeWidthStr::width(ch.to_string().as_str());
            if used + cell + 1 > width {
                break;
            }
            out.push(ch);
            used += cell;
        }
        out.push(ellipsis);
        content = out;
    }
    let pad = width.saturating_sub(cell_width(&content));
    match align {
        3 => format!("{}{}", " ".repeat(pad), content), // right
        2 => {
            // center: extra space goes right
            let left = pad / 2;
            format!("{}{}{}", " ".repeat(left), content, " ".repeat(pad - left))
        }
        _ => format!("{}{}", content, " ".repeat(pad)),
    }
}

fn grid_row(
    cells: &[String],
    widths: &[usize],
    align: &[u8],
    separator: &str,
    ellipsis: char,
) -> String {
    cells
        .iter()
        .enumerate()
        .map(|(index, cell)| {
            align_cell(
                cell,
                widths[index],
                align.get(index).copied().unwrap_or(0),
                ellipsis,
            )
        })
        .collect::<Vec<_>>()
        .join(separator)
}

/// Lay out a table to at most `width` display cells. Compression stages:
/// padded separators first, then tight separators, then the widest columns
/// truncate down to a floor of 3 cells each. The grid NEVER exceeds width:
/// the final fallback hard-clips. Returns single-run lines (plain style).
#[cfg(test)]
pub fn render_table(table: &Table, width: usize, symbols: &Symbols) -> Vec<Runs> {
    render_table_reserved(table, width, 0, symbols).0
}

/// `reserve` cells are subtracted from the budget: the frame prepends the
/// role label to the first table row when a table opens the event, and the
/// grid must still never exceed width.
/// Returns the grid lines and the budget actually consumed by the grid
/// itself, the frame needs it to hard-clip a label-prefixed first row at
/// the original width.
pub fn render_table_reserved(
    table: &Table,
    width: usize,
    reserve: usize,
    symbols: &Symbols,
) -> (Vec<Runs>, usize) {
    let width = width.max(1).saturating_sub(reserve).max(1);
    let ascii = symbols.scroll_thumb == '#';
    let ellipsis = if ascii { '.' } else { '\u{2026}' };
    let rule = if ascii { '-' } else { '\u{2500}' };
    let junction_tight = if ascii { "|" } else { "\u{2502}" };
    let junction_pad = if ascii { " | " } else { " \u{2502} " };
    let cross_tight = if ascii { "+" } else { "\u{253c}" };
    let cross_pad = if ascii {
        "-+-"
    } else {
        "\u{2500}\u{253c}\u{2500}"
    };

    let columns = table.header.len();
    // Natural column widths across header and body.
    let mut natural: Vec<usize> = table.header.iter().map(|cell| cell_width(cell)).collect();
    for row in &table.rows {
        for (index, cell) in row.iter().enumerate() {
            natural[index] = natural[index].max(cell_width(cell));
        }
    }

    // Compression stage selection: padded separators → tight → shrink widest.
    let total_for = |widths: &[usize], sep_width: usize| -> usize {
        widths.iter().sum::<usize>() + widths.len().saturating_sub(1) * sep_width
    };
    let sep_cells = |sep: &str| UnicodeWidthStr::width(sep);
    let mut use_widths = natural.clone();
    let (mut separator, mut cross) = (junction_pad.to_string(), cross_pad.to_string());
    if total_for(&use_widths, sep_cells(&separator)) > width {
        separator = junction_tight.to_string();
        cross = cross_tight.to_string();
    }
    if total_for(&use_widths, sep_cells(&separator)) > width {
        // Shrink the widest column repeatedly down to a floor of 3.
        loop {
            let sep_width = sep_cells(&separator);
            if total_for(&use_widths, sep_width) <= width {
                break;
            }
            // Shrink the widest column that is still above the floor ,
            // stopping at the first floored column while others remain wide
            // would strand the table over budget.
            let candidate = use_widths
                .iter()
                .enumerate()
                .filter(|(_, width)| **width > 3)
                .max_by_key(|(_, width)| *width)
                .map(|(index, width)| (index, *width));
            let Some((widest_index, widest)) = candidate else {
                break;
            };
            use_widths[widest_index] = widest - 1;
        }
    }
    let _ = columns;

    let mut lines: Vec<Runs> = Vec::new();
    let header_row = grid_row(
        &table.header,
        &use_widths,
        &table.align,
        &separator,
        ellipsis,
    );
    lines.push(vec![(clip_line(&header_row, width), Style::default())]);
    // Separator line: rule runs per column joined with the cross glyph.
    let separator_row = use_widths
        .iter()
        .map(|column| rule.to_string().repeat(*column))
        .collect::<Vec<_>>()
        .join(&cross);
    lines.push(vec![(clip_line(&separator_row, width), dim_style())]);
    for row in &table.rows {
        let body_row = grid_row(row, &use_widths, &table.align, &separator, ellipsis);
        lines.push(vec![(clip_line(&body_row, width), Style::default())]);
    }
    (lines, width)
}

/// Absolute final guard: a table row never exceeds the budget, even when
/// the floor widths still overflow tiny panels.
fn clip_line(line: &str, width: usize) -> String {
    let mut out = String::new();
    let mut used = 0usize;
    for ch in line.chars() {
        let cell = UnicodeWidthStr::width(ch.to_string().as_str());
        if used + cell > width {
            break;
        }
        out.push(ch);
        used += cell;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prose_preserves_identifiers_verbatim() {
        for line in [
            "NOMO_TUI_COLOR",
            "číslo_objednávky_id",
            "cafe\u{301}_suffix_",
            "first_name and last_name",
            "src/api_v1/user_service.rs",
            "__init__.py",
            "_leading_name and trailing_name_2",
            "x _ y _ z",
        ] {
            assert_eq!(parse_inline(line), [(line.to_owned(), Style::default())]);
        }
    }

    #[test]
    fn real_emphasis_keeps_inner_underscores_and_neighboring_names() {
        assert_eq!(
            parse_inline("user_id (_net_total_czk_), _hotovo_."),
            [
                ("user_id (".to_owned(), Style::default()),
                ("net_total_czk".to_owned(), italic_style()),
                ("), ".to_owned(), Style::default()),
                ("hotovo".to_owned(), italic_style()),
                (".".to_owned(), Style::default()),
            ]
        );
    }

    #[test]
    fn an_unmatched_prefix_cannot_steal_a_later_emphasis_span() {
        assert_eq!(
            parse_inline("_private_name and _hotovo_"),
            [
                ("_private_name and ".to_owned(), Style::default()),
                ("hotovo".to_owned(), italic_style()),
            ]
        );
    }
}
