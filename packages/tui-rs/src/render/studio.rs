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

pub(super) fn border(theme: UiTheme) -> Style {
    if theme.color && theme.name == ColorTheme::Default {
        Style::default().fg(Color::Rgb(105, 139, 173))
    } else {
        theme.style(Tone::Border)
    }
}

pub(super) fn edge(width: usize, top: bool, s: &Symbols, theme: UiTheme, _tick: u64) -> FrameRow {
    let g = border_glyphs(s);
    let (a, b) = if top {
        (g.top_left, g.top_right)
    } else {
        (g.bottom_left, g.bottom_right)
    };
    let mut row = FrameRow::plain(format!(
        "{a}{}{b}",
        g.horizontal.to_string().repeat(width.saturating_sub(2))
    ));
    paint_whole(&mut row, border(theme));
    row
}

// Join a recessed rail to its sides using the existing padding cells.
// Only touch trusted frame rows, never draft or transcript content.
pub(crate) fn round(rows: &mut [FrameRow], s: &Symbols, theme: UiTheme) {
    if s.ascii || rows.len() < 4 {
        return;
    }
    let n = rows.len();
    for (rail, side, top) in [(0, 1, true), (n - 1, n - 2, false)] {
        let r = &rows[rail].text;
        let v = &rows[side].text;
        if !v.starts_with("│ ")
            || !v.ends_with(" │")
            || !r.starts_with(if top { "╭─" } else { "╰─" })
            || !r.ends_with(if top { "─╮" } else { "─╯" })
        {
            continue;
        }
        let (a, b, c, d) = if top {
            (" ╭", "╮ ", "╭╯", "╰╮")
        } else {
            (" ╰", "╯ ", "╰╮", "╭╯")
        };
        let edge = format!("{a}{}{b}", &r[6..r.len() - 6]);
        let mut line = FrameRow::plain(String::new());
        push(&mut line, c, border(theme));
        let end = v.len() - 4;
        line.text.push_str(&v[4..end]);
        for &(from, to, style) in &rows[side].spans {
            let lo = from.max(4);
            let hi = to.min(end);
            if lo < hi {
                line.spans.push((lo + 2, hi + 2, style));
            }
        }
        push(&mut line, d, border(theme));
        rows[side].text = line.text;
        rows[side].spans = line.spans;
        rows[rail].text = edge;
        rows[rail].spans.clear();
        paint_whole(&mut rows[rail], border(theme));
    }
}

// Two orbiting ribbons, rasterized into 12 × 4 terminal cells.
fn orbit(tick: u64) -> [String; 4] {
    let mut pixels = [[0u32; 12]; 4];
    for i in 0..96 {
        let t = i as f32 * std::f32::consts::TAU / 96.;
        let angle = (tick % 64) as f32 * std::f32::consts::TAU / 64.;
        for tilt in [-1., 1.] {
            let x = (11.5 + 11. * t.cos()).round() as usize;
            let y = (7.5 + 4. * t.sin() + tilt * (2. + angle.cos()) * t.cos()).round() as usize;
            pixels[y / 4][x / 2] |= 1 << [[0, 1, 2, 6], [3, 4, 5, 7]][x % 2][y % 4];
        }
    }
    pixels.map(|row| {
        row.map(|dots| char::from_u32(0x2800 + dots).unwrap())
            .into_iter()
            .collect()
    })
}

fn pulse(tick: u64) -> String {
    let bars = ['▁', '▂', '▃', '▅', '▇', '▅', '▃', '▂'];
    (0..11)
        .map(|i| bars[(i + 8 - (tick % 8) as usize) % 8])
        .collect()
}

pub(super) fn banner(
    width: usize,
    s: &Symbols,
    theme: UiTheme,
    tick: u64,
    state: &ClientState,
) -> Vec<FrameRow> {
    let g = border_glyphs(s);
    let mut rows = vec![edge(width, true, s, theme, tick)];
    let sessions = state.sessions.len().to_string();
    let holds = state.pending_approvals().len().to_string();
    let events = state.transcript.len().to_string();
    let lanes = [
        ("NOMO", "Workspace"),
        (&sessions[..], "Sessions"),
        (&events[..], "In view"),
        (&holds[..], "Pending"),
    ];
    let logo = orbit(tick);
    let span = (width - 2) / lanes.len();
    for y in 0..4 {
        let mut row = FrameRow::plain(String::new());
        push(&mut row, &g.vertical.to_string(), border(theme));
        for (i, (value, label)) in lanes.iter().enumerate() {
            let w = if i == 3 { width - 2 - 3 * span } else { span };
            let text = match y {
                1 => *value,
                2 => *label,
                _ => "",
            };
            let hot = if i == 0 {
                theme.style(Tone::Accent)
            } else {
                tint(theme, i as f32 / 3.)
            };
            let style = if y == 1 && theme.color {
                hot.add_modifier(Modifier::BOLD)
            } else {
                theme.style(Tone::Muted)
            };
            if i > 0 {
                push(
                    &mut row,
                    if y == 1 || y == 2 {
                        if s.ascii {
                            "|"
                        } else {
                            "│"
                        }
                    } else {
                        " "
                    },
                    border(theme),
                );
            }
            let mut room = w - usize::from(i > 0);
            if i == 0 && !s.ascii && room >= 26 {
                push(&mut row, "  ", style);
                push(&mut row, &logo[y], hot);
                room -= 14;
            }
            let icon = if !s.ascii && y == 1 && room >= 12 {
                if crate::preferences::nerd() {
                    ["", "  ", "  ", "  "][i]
                } else {
                    ["", "◫  ", "≋  ", "◇  "][i]
                }
            } else {
                ""
            };
            push(&mut row, &pad(&format!("  {icon}{text}"), room, s), style);
        }
        push(&mut row, &g.vertical.to_string(), border(theme));
        rows.push(row);
    }
    rows.push(edge(width, false, s, theme, tick));
    round(&mut rows, s, theme);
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
    let slot = (width - 1) / count;
    let offset = (width - count * slot - 1) / 2;
    let n = body.len().saturating_sub(2).min(LINKS.len() / count);
    let split = body.len() >= 2 * n + 1;
    let height = if split { 2 * n + 1 } else { n + 2 };
    let start = (body.len() - height) / 2;
    let g = border_glyphs(s);
    if start >= 2 && width >= 40 && !s.ascii {
        let wave = pulse(tick);
        let head = format!("{wave}   QUICK ACCESS   {wave}");
        body[start - 2] = styled_segments(&[
            (
                &" ".repeat(width.saturating_sub(visible_len(&head)) / 2),
                Style::default(),
            ),
            (&wave, tint(theme, 0.)),
            ("   QUICK ACCESS   ", theme.styled(Tone::Fg, Modifier::BOLD)),
            (&wave, tint(theme, 0.65)),
        ]);
    }
    for (y, line) in body[start..start + height].iter_mut().enumerate() {
        let mut row = FrameRow::plain(String::new());
        let top = y == 0;
        let bottom = y + 1 == height;
        let rule = top || bottom || (split && y % 2 == 0);
        let r = if split { y / 2 } else { y.saturating_sub(1) };
        for col in 0..count {
            let hot = tint(theme, col as f32 / 3. + y as f32 / height as f32 * 0.29);
            if rule {
                let junction = match (top, bottom, col == 0) {
                    (true, _, true) => g.top_left,
                    (true, _, false) => g.top_tee,
                    (_, true, true) => g.bottom_left,
                    (_, true, false) => g.bottom_tee,
                    (_, _, true) => g.left_tee,
                    _ => g.cross,
                };
                push(&mut row, &junction.to_string(), border(theme));
                push(
                    &mut row,
                    &g.horizontal.to_string().repeat(slot - 1),
                    border(theme),
                );
            } else {
                let idx = r * count + col;
                let (key, title) = LINKS[idx];
                let icon = if crate::preferences::nerd() {
                    ["", "", "", "", "", "", "", "", "", "", "", ""][idx]
                } else {
                    ["◫", "◈", "⚙", "✣", "▷", "▤", "◇", "≡", "▥", "◎", "◌", "◆"][idx]
                };
                push(&mut row, &g.vertical.to_string(), border(theme));
                let prefix = if !s.ascii && slot >= 19 {
                    format!("  {icon}  ")
                } else {
                    " ".into()
                };
                let suffix = if s.ascii {
                    format!(" {key} > ")
                } else {
                    format!(" {key} › ")
                };
                let available = slot - 1 - visible_len(&prefix) - visible_len(&suffix);
                let flash = tick != 0 && (tick % 36) as usize / 3 == idx;
                push(
                    &mut row,
                    &prefix,
                    if flash {
                        theme.style(Tone::Accent)
                    } else {
                        hot
                    },
                );
                push(
                    &mut row,
                    &pad(title, available, s),
                    theme.styled(Tone::Fg, Modifier::BOLD),
                );
                push(&mut row, &suffix, hot);
            }
        }
        let end = if top {
            g.top_right
        } else if bottom {
            g.bottom_right
        } else if rule {
            g.right_tee
        } else {
            g.vertical
        };
        push(&mut row, &end.to_string(), border(theme));
        if !rule {
            row.overlay_role = OverlayRole::Launch(r, count, slot, offset + 1);
        }
        *line = row;
    }
    let grid = &mut body[start..start + height];
    round(grid, s, theme);
    for line in grid {
        line.text.insert_str(0, &" ".repeat(offset));
        for (a, b, _) in &mut line.spans {
            *a += offset;
            *b += offset;
        }
    }
}

pub(super) fn link(index: usize) -> char {
    LINKS[index].0
}

pub(super) fn caption(
    width: usize,
    label: &str,
    buffer: Option<&Composer>,
    s: &Symbols,
    theme: UiTheme,
    style: Style,
    tick: u64,
) -> FrameRow {
    let chrome = PanelChrome::new(width - 2, s, theme);
    let mut stats = String::new();
    if let Some(buffer) = buffer {
        let before = &buffer.text[..buffer.text.floor_char_boundary(buffer.cursor)];
        let line = before.bytes().filter(|b| *b == b'\n').count() + 1;
        let col = visible_len(before.rsplit('\n').next().unwrap_or("")) + 1;
        let mode = if buffer.text.trim_start().starts_with('/') {
            "COMMAND"
        } else {
            "PROMPT"
        };
        let chars = buffer.text.chars().count();
        for candidate in [
            format!("{mode}   {chars} chars   Ln {line}  Col {col}"),
            format!("Ln {line}  Col {col}"),
        ] {
            if visible_len(label) + candidate.len() + 6 <= width {
                stats = candidate;
                break;
            }
        }
    }
    let room = width - 4 - stats.len();
    let signal = if !s.ascii && room >= visible_len(label) + 14 {
        format!("{}   ", pulse(tick))
    } else {
        String::new()
    };
    let logo = if s.ascii || room < visible_len(label) + visible_len(&signal) + 4 {
        ""
    } else if crate::preferences::nerd() {
        "   "
    } else {
        "❯   "
    };
    let left = pad(label, room - visible_len(&signal) - visible_len(logo), s);
    chrome.row_styled(&[
        (" ", Style::default()),
        (logo, style),
        (&signal, tint(theme, 0.)),
        (&left, style),
        (&stats, tint(theme, 0.42)),
    ])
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
