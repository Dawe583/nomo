//! Foreground-only artwork. Every control keeps its cell footprint across frames.
use super::*;
use crate::theme::ColorTheme;
use ratatui::style::Color;

fn tint(theme: UiTheme, phase: f32) -> Style {
    if !theme.color {
        return Style::default();
    }
    let stops = if theme.name == ColorTheme::Default {
        [
            (65, 209, 198),
            (164, 244, 241),
            (142, 165, 255),
            (255, 131, 109),
        ]
    } else {
        [
            theme.palette.info,
            theme.palette.fg,
            theme.palette.accent,
            theme.palette.success,
        ]
    };
    let t = phase.clamp(0., 1.) * 3.;
    let i = (t as usize).min(2);
    let mix = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * (t - i as f32)) as u8;
    let (a, b, c) = stops[i];
    let (d, e, f) = stops[i + 1];
    Style::default().fg(Color::Rgb(mix(a, d), mix(b, e), mix(c, f)))
}

fn push(row: &mut FrameRow, text: &str, style: Style) {
    let start = row.text.len();
    row.text.push_str(text);
    if style != Style::default() && !text.is_empty() {
        row.spans.push((start, row.text.len(), style));
    }
}

// A single continuous outline replaces the old block lettering and dot mesh.
pub(super) fn banner(width: usize, s: &Symbols, theme: UiTheme, tick: u64) -> Vec<FrameRow> {
    let g = border_glyphs(s);
    let mut rows = Vec::new();
    for y in 0..6 {
        let mut row = FrameRow::plain(String::new());
        if y == 0 || y == 5 {
            let (left, right) = if y == 0 {
                (g.top_left, g.top_right)
            } else {
                (g.bottom_left, g.bottom_right)
            };
            push(&mut row, &left.to_string(), tint(theme, 0.));
            for x in 0..width - 2 {
                let t = x as f32 / (width - 2) as f32;
                let wave = (t * std::f32::consts::TAU - tick as f32 * 0.16).sin();
                push(
                    &mut row,
                    &g.horizontal.to_string(),
                    tint(theme, t * 0.8 + 0.1 + wave * 0.1),
                );
            }
            push(&mut row, &right.to_string(), tint(theme, 1.));
        } else {
            push(&mut row, &g.vertical.to_string(), tint(theme, 0.));
            let (left, right) = match y {
                2 => ("NOMO", "Chat"),
                3 => ("Workspace", "Ctrl+P  Commands"),
                _ => ("", ""),
            };
            push(&mut row, "  ", Style::default());
            push(
                &mut row,
                &pad(left, width - 6 - right.len(), s),
                if y == 2 {
                    theme.styled(Tone::Accent, Modifier::BOLD)
                } else {
                    theme.style(Tone::Muted)
                },
            );
            push(&mut row, right, theme.style(Tone::Fg));
            push(&mut row, "  ", Style::default());
            push(&mut row, &g.vertical.to_string(), tint(theme, 1.));
        }
        rows.push(row);
    }
    rows
}

const LINKS: [(char, &str); 12] = [
    ('o', "Sessions"),
    ('m', "Models"),
    ('S', "Settings"),
    ('T', "Tools"),
    ('R', "Runs"),
    ('D', "Documents"),
    ('A', "Approvals"),
    ('l', "Ledger"),
    ('u', "Usage"),
    ('M', "Memory"),
    ('C', "Context"),
    ('Y', "Policy"),
];

pub(super) fn launch(body: &mut [FrameRow], width: usize, theme: UiTheme, s: &Symbols, tick: u64) {
    if width < 36 || body.len() < 3 {
        return;
    }
    let count = if width >= 54 { 3 } else { 2 };
    let slot = (width / count).min(36);
    let offset = (width - count * slot) / 2;
    let n = body.len().saturating_sub(1).min(LINKS.len() / count);
    let tile = slot >= 22 && body.len() >= 3 * n;
    let stride = if tile { 3 } else { 1 };
    let start = (body.len() - n * stride) / 2;
    let g = border_glyphs(s);
    for (index, line) in body[start..start + n * stride].iter_mut().enumerate() {
        let r = index / stride;
        let mut row = FrameRow::plain(" ".repeat(offset));
        for col in 0..count {
            let at = r * count + col;
            let (key, title) = LINKS[at];
            let hot = tint(theme, col as f32 / count as f32 + r as f32 * 0.08);
            let edge = theme.style(Tone::Rule);
            if tile && index % 3 != 1 {
                let (l, h) = if index % 3 == 0 {
                    (g.top_left, g.top_right)
                } else {
                    (g.bottom_left, g.bottom_right)
                };
                push(&mut row, &l.to_string(), hot);
                if index % 3 == 0 {
                    let head = ((tick / 2 + at as u64 * 3) % (slot - 6) as u64) as usize;
                    let rule = g.horizontal.to_string();
                    push(&mut row, &rule.repeat(head), edge);
                    push(&mut row, if s.ascii { "==" } else { "━━" }, hot);
                    push(&mut row, &rule.repeat(slot - 6 - head), edge);
                } else {
                    push(&mut row, &g.horizontal.to_string().repeat(slot - 4), edge);
                }
                push(&mut row, &format!("{h}  "), edge);
                continue;
            }
            if tile {
                push(&mut row, &format!("{} ", g.vertical), edge);
            }
            let style = if theme.color {
                hot.add_modifier(Modifier::BOLD)
            } else {
                hot
            };
            push(&mut row, &format!("[{key}] "), style);
            let label_width = slot - if tile { 11 } else { 7 };
            push(&mut row, &pad(title, label_width, s), theme.style(Tone::Fg));
            push(&mut row, if s.ascii { ">" } else { "›" }, hot);
            if tile {
                push(&mut row, &format!(" {}", g.vertical), edge);
            }
            row.text.push_str("  ");
        }
        row.overlay_role = OverlayRole::Launch(r, count, slot, offset);
        *line = row;
    }
}

pub(super) fn link(index: usize) -> char {
    LINKS[index].0
}

// Meter units are explicit editor coordinates, never a token estimate.
pub(super) fn draft_bar(
    width: usize,
    buffer: &Composer,
    s: &Symbols,
    theme: UiTheme,
    tick: u64,
) -> FrameRow {
    let before = &buffer.text[..buffer.text.floor_char_boundary(buffer.cursor)];
    let line = before.bytes().filter(|b| *b == b'\n').count() + 1;
    let col = visible_len(before.rsplit('\n').next().unwrap_or("")) + 1;
    let mode = if buffer.text.trim_start().starts_with('/') {
        "COMMAND"
    } else {
        "PROMPT"
    };
    let short = format!(" Ln {line}  Col {col} ");
    let long = format!(
        " {mode}  /  {} chars  /  Ln {line}  Col {col} ",
        buffer.text.chars().count()
    );
    let label = if long.len() + 17 <= width {
        long
    } else if short.len() + 5 <= width {
        short
    } else {
        String::new()
    };
    let g = border_glyphs(s);
    let mut row = FrameRow::plain(String::new());
    push(
        &mut row,
        &g.bottom_left.to_string(),
        theme.style(Tone::Accent),
    );
    let n = width - label.len() - 3;
    for x in 0..n {
        let shape = g.horizontal;
        let phase = (x as f32 / n as f32 * 0.72
            + 0.14
            + 0.14 * (tick as f32 * 0.42 - x as f32 * 0.2).sin())
        .clamp(0., 1.);
        push(&mut row, &shape.to_string(), tint(theme, phase));
    }
    push(&mut row, &label, theme.style(Tone::Info));
    push(
        &mut row,
        &format!("{}{}", g.horizontal, g.bottom_right),
        theme.style(Tone::Accent),
    );
    row
}

pub(super) fn signature(
    row: &mut FrameRow,
    fill: usize,
    theme: UiTheme,
    s: &Symbols,
    _title: &str,
) {
    if fill < 13 {
        return;
    }
    let g = border_glyphs(s);
    let start = row.text.len() - g.top_right.len_utf8() - 11 * g.horizontal.len_utf8();
    row.text.truncate(start);
    for (_, end, _) in &mut row.spans {
        *end = (*end).min(start);
    }
    let glyphs = if s.ascii {
        "--------"
    } else {
        "────────"
    };
    for (i, c) in glyphs.chars().enumerate() {
        push(row, &c.to_string(), tint(theme, i as f32 / 7.));
    }
    push(
        row,
        &format!(
            "{}{}",
            g.horizontal.to_string().repeat(11 - visible_len(glyphs)),
            g.top_right
        ),
        theme.style(Tone::Border),
    );
}

pub(super) fn section(chrome: &PanelChrome, label: &str) -> FrameRow {
    let mut inner = FrameRow::plain(String::new());
    push(
        &mut inner,
        &format!(" {label} "),
        chrome.theme.styled(Tone::Info, Modifier::BOLD),
    );
    let n = chrome
        .inner_width
        .saturating_sub(visible_len(&inner.text) + 1);
    let dash = if chrome.symbols.ascii { "-" } else { "┄" };
    push(&mut inner, &dash.repeat(n), chrome.theme.style(Tone::Rule));
    chrome.wrap_inner(inner)
}

// Only borders emitted by the panel compositor can opt into this pass.
// Never infer controls from user text or cover a mouse selection.
pub(crate) fn light_edges(rows: &mut [FrameRow], theme: UiTheme, s: &Symbols, tick: u64) {
    if !theme.color {
        return;
    }
    let bytes = border_glyphs(s).horizontal.len_utf8();
    for row in rows {
        let OverlayRole::PanelEdge(base, n) = row.overlay_role else {
            continue;
        };
        if n < 12
            || row
                .spans
                .iter()
                .any(|(_, _, style)| style.add_modifier.contains(Modifier::REVERSED))
        {
            continue;
        }
        let a = base + bytes;
        let b = a + n * bytes;
        if b + bytes > row.text.len() {
            continue;
        }
        row.spans.clear();
        let border = theme.style(Tone::Border);
        paint_range(row, base, a, border);
        let head = (tick % 36) as usize * n / 36;
        for i in 0..n {
            let distance = (i + n - head) % n;
            let style = if distance < 9 {
                tint(theme, distance as f32 / 8.)
            } else {
                border
            };
            paint_range(row, a + i * bytes, a + (i + 1) * bytes, style);
        }
        paint_range(row, b, b + bytes, border);
    }
}

// Keep the status strip and notice band available. The frame is cleared
// before laying out any full page, so chat never leaks into side gutters.
pub(crate) fn page(
    frame: &mut [FrameRow],
    columns: usize,
    notice: bool,
    theme: UiTheme,
    s: &Symbols,
    _tick: u64,
) {
    let h = frame.len().saturating_sub(1 + usize::from(notice));
    for (y, row) in frame[..h].iter_mut().enumerate() {
        if matches!(row.overlay_role, OverlayRole::Toast(_)) {
            continue;
        }
        *row = FrameRow::plain(" ".repeat(columns));
        if y == 1 && h >= 16 && columns >= 58 {
            let name = if s.ascii { "  ///  NOMO" } else { "  NOMO" };
            *row = pad_rich(
                &styled_segments(&[(name, theme.styled(Tone::Accent, Modifier::BOLD))]),
                columns,
                s,
            );
        }
    }
}

pub(super) fn page_line(chrome: &PanelChrome, line: &str) -> FrameRow {
    let theme = chrome.theme;
    let clean = line.trim_start();
    let selected = clean.starts_with(['▸', '▶', '>']);
    let mut inner = FrameRow::plain(" ".into());
    // Keep tool names and signed data verbatim. Accent only risk labels
    // and key names, never invent a state for a missing connector.
    let fitted = fit(line, chrome.inner_width.saturating_sub(1), chrome.symbols);
    for token in fitted.split_inclusive(' ') {
        let word = token.trim();
        let style = match word {
            "(r0)" | "(R0)" => theme.style(Tone::R0),
            "(r1)" | "(R1)" => theme.style(Tone::R1),
            "(r2)" | "(R2)" => theme.style(Tone::R2),
            "(r3)" | "(R3)" => theme.style(Tone::R3),
            "Esc" | "Enter" | "j/k" | "Tab" | "Up/Down" | "PgUp/PgDn" | "Backspace"
            | "Left/Right" => theme.styled(Tone::Info, Modifier::BOLD),
            _ if selected => theme.styled(Tone::Accent, Modifier::BOLD),
            _ => theme.style(Tone::Fg),
        };
        push(&mut inner, token, style);
    }
    chrome.wrap_inner(inner)
}

pub(super) fn page_position(
    chrome: &PanelChrome,
    start: usize,
    end: usize,
    total: usize,
) -> FrameRow {
    let mut row = FrameRow::plain(" ".into());
    let caption = format!(" {}-{end} / {total} ", start + 1);
    let n = chrome.inner_width.saturating_sub(caption.len() + 2);
    let (active, empty) = if chrome.symbols.ascii {
        ("=", "-")
    } else {
        ("━", "─")
    };
    for i in 0..n {
        let at = i * total / n;
        if at >= start && at < end || i == start * n / total {
            push(&mut row, active, tint(chrome.theme, i as f32 / n as f32));
        } else {
            push(&mut row, empty, chrome.theme.style(Tone::Rule));
        }
    }
    push(&mut row, &caption, chrome.theme.style(Tone::Muted));
    chrome.wrap_inner(row)
}
