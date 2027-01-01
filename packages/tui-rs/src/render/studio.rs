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
            (255, 116, 214),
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
        Style::default().fg(Color::Indexed(110))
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

// Six rows of braille form a 52 by 24 dot projection of a twisted torus.
fn torus(tick: u64) -> [String; 6] {
    let mut dots = [[0u32; 26]; 6];
    let phase = (tick % 80) as f32 * std::f32::consts::TAU / 80.;
    for i in 0..96 {
        let u = i as f32 * std::f32::consts::TAU / 96.;
        let (sy, cx) = u.sin_cos();
        for j in 0..5 {
            let (z, r) = (phase + 2. * u + j as f32 * std::f32::consts::TAU / 5.).sin_cos();
            let x = (25.5 + cx * (19. + 5. * r)).round() as usize;
            let y = (11.5 + sy * (7. + r) + 3. * z).round() as usize;
            dots[y / 4][x / 2] |= 1 << [[0, 1, 2, 6], [3, 4, 5, 7]][x % 2][y % 4];
        }
    }
    dots.map(|row| {
        row.map(|cell| char::from_u32(0x2800 + cell).unwrap())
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

pub(super) const WIDE: usize = 94;
pub(super) const RAIL: usize = 26;
pub(crate) const TABS: [(char, &str); 5] = [
    (' ', "Chat"),
    ('o', "Sessions"),
    ('R', "Runs"),
    ('T', "Tools"),
    ('S', "Settings"),
];
// Each tab starts with one cell for the icon and one space.
pub(super) fn tab_layout(width: usize) -> [(usize, usize); TABS.len()] {
    let labels = TABS.iter().map(|(_, name)| name.len() + 2).sum::<usize>();
    let gap = width.saturating_sub(labels + COMMANDS.len() + 1) / TABS.len();
    let mut next = 1;
    TABS.map(|(_, name)| {
        let start = next;
        let end = start + name.len() + 2;
        next = end + gap;
        (start, end)
    })
}

pub(super) const COMMANDS: &str = "Ctrl+P  Commands ";

fn icon(s: &Symbols, plain: &'static str, nerd: &'static str) -> &'static str {
    if s.ascii {
        "*"
    } else if crate::preferences::nerd() {
        nerd
    } else {
        plain
    }
}
fn strong(t: UiTheme, tone: Tone) -> Style {
    t.styled(tone, Modifier::BOLD)
}
fn indicator(tick: u64, s: &Symbols) -> &'static str {
    if s.ascii {
        "*"
    } else {
        ["◐", "◓", "◑", "◒"][(tick as usize / 2) % 4]
    }
}
fn tab_row(width: usize, s: &Symbols, t: UiTheme, active: usize) -> FrameRow {
    let mut tabs = FrameRow::plain(String::new());
    tabs.overlay_role = OverlayRole::Tabs;
    for (i, ((_, name), (start, _))) in TABS.iter().zip(tab_layout(width)).enumerate() {
        let mark = icon(
            s,
            ["◆", "◫", "▶", "✣", "⚙"][i],
            ["\u{eac7}", "\u{ea82}", "\u{eb44}", "\u{eb6d}", "\u{eb51}"][i],
        );
        let spaces = start.saturating_sub(visible_len(&tabs.text));
        push(&mut tabs, &" ".repeat(spaces), Style::default());
        let label = format!("{mark} {name}");
        push(
            &mut tabs,
            &label,
            if i == active {
                tint(t, 0.2).add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
            } else {
                strong(t, Tone::Fg)
            },
        );
    }
    let command = if active == 0 {
        COMMANDS
    } else {
        "Alt+1-5   Esc < "
    };
    let gap = width.saturating_sub(visible_len(&tabs.text) + command.len());
    push(&mut tabs, &" ".repeat(gap), Style::default());
    push(&mut tabs, command, t.style(Tone::Muted));
    tabs
}

// Share the chat hit map. Never overwrite panel content or a notice.
pub(crate) fn page_tabs(
    rows: &mut [FrameRow],
    columns: usize,
    s: &Symbols,
    t: UiTheme,
    active: usize,
) {
    let margin = chat_panel_margin_x(columns);
    let width = columns.saturating_sub(2 * margin);
    if width < 74 || rows.len() < 12 {
        return;
    }
    let y = if matches!(rows[1].text.trim(), "" | "NOMO" | "///  NOMO") {
        1
    } else {
        0
    };
    if y == 0 && !rows[0].text.trim().is_empty() {
        return;
    }
    let mut row = tab_row(width, s, t, active);
    inset_row(&mut row, margin);
    rows[y] = row;
}

pub(super) fn header(
    width: usize,
    wide: bool,
    state: &ClientState,
    opt: &FrameOptions,
) -> Vec<FrameRow> {
    let s = opt.symbols;
    let t = opt.theme;
    let tick = opt.motion_frame;
    let active = run_active(state);
    let status = if !state.connected {
        "Offline"
    } else if matches!(state.status.as_str(), "idle" | "no-session" | "") {
        "Ready"
    } else {
        state.status.as_str()
    };
    let light = if !state.connected && !s.ascii {
        "○"
    } else if active {
        indicator(tick, s)
    } else {
        icon(s, "●", "\u{ea71}")
    };
    let status_style = if !state.connected || matches!(status, "failed" | "error") {
        Tone::Error
    } else if active {
        Tone::Info
    } else {
        Tone::Success
    };
    let name = if state.has_active_session() {
        state.session_label(&state.session_id)
    } else {
        "New conversation"
    };
    let project = state
        .location
        .as_deref()
        .unwrap_or("")
        .rsplit('/')
        .next()
        .unwrap_or("");
    let mode = state.mode.word().to_uppercase();
    let mut row = FrameRow::plain(String::new());
    push(
        &mut row,
        &format!(" {}  NOMO  ", icon(s, "◈", "\u{eabe}")),
        if t.color && t.name == ColorTheme::Default {
            Style::default()
                .fg(Color::Rgb(90, 242, 255))
                .add_modifier(Modifier::BOLD)
        } else {
            strong(t, Tone::Accent)
        },
    );
    if !s.ascii && width >= 74 {
        push(&mut row, "ORBIT   ", tint(t, 0.94));
    }
    let right = format!("{light} {status} ");
    let label = if wide && !project.is_empty() {
        format!("{project}  /  {name}")
    } else {
        name.into()
    };
    let (position, total) = state.session_position();
    let label = if position > 0 && width >= 70 {
        let model = display_model(state).unwrap_or_default();
        let suffix = format!(" {position}/{total}");
        let room =
            width.saturating_sub(visible_len(&row.text) + visible_len(&right) + mode.len() + 6);
        let mut text = format!(
            "{}{}",
            fit(&label, room.saturating_sub(suffix.len()), s),
            suffix
        );
        if visible_len(&text) + visible_len(model) + 3 <= room {
            text.push_str(&format!(" · {model}"));
        }
        text
    } else {
        label
    };
    let mode = if width >= 56 || state.mode != crate::state::Mode::Normal {
        format!("{mode}   ")
    } else {
        String::new()
    };
    let room =
        width.saturating_sub(visible_len(&row.text) + visible_len(&mode) + visible_len(&right) + 2);
    if room > 2 {
        push(&mut row, &pad(&label, room, s), strong(t, Tone::Fg));
    }
    push(&mut row, "  ", Style::default());
    push(
        &mut row,
        &mode,
        t.style(if state.mode == crate::state::Mode::Normal {
            Tone::Muted
        } else {
            Tone::Warning
        }),
    );
    push(&mut row, &right, strong(t, status_style));
    let mut rows = vec![pad_rich(&row, width, s)];
    if wide || width >= 74 {
        rows.push(tab_row(width, s, t, 0));
        if !wide {
            return rows;
        }
    }
    let line = if s.ascii { "-" } else { "─" };
    let mut rule = FrameRow::plain(String::new());
    if wide {
        push(&mut rule, &line.repeat(8), tint(t, 0.2));
    }
    push(
        &mut rule,
        &line.repeat(width.saturating_sub(if wide { 8 } else { 0 })),
        t.style(Tone::Rule),
    );
    rows.push(rule);
    rows
}

// A newly attached local server can have one catalog entry before session creation.
fn display_model(state: &ClientState) -> Option<&str> {
    let id = if state.model.is_empty() {
        let mut models = state
            .model_catalog
            .as_ref()?
            .iter()
            .filter(|provider| provider.attached)
            .flat_map(|provider| &provider.models);
        let only = models.next()?;
        if models.next().is_some() {
            return None;
        }
        only.id.as_str()
    } else {
        state.model.as_str()
    };
    Some(if id.starts_with('/') {
        id.rsplit('/').next().unwrap_or(id)
    } else {
        id
    })
}

pub(super) fn sidebar(state: &ClientState, opt: &FrameOptions, limit: usize) -> Vec<FrameRow> {
    let t = opt.theme;
    let s = opt.symbols;
    let mut rows = Vec::new();
    let muted = t.style(Tone::Muted);
    let ink = strong(t, Tone::Fg);
    let mut add = |name: &str, value: &str, style: Style| {
        if rows.len() >= limit {
            return;
        }
        let mut row = FrameRow::plain(String::new());
        push(&mut row, if s.ascii { "|  " } else { "│  " }, border(t));
        let value = fit(value, RAIL - 5, s);
        let room = RAIL - 4 - visible_len(&value);
        push(
            &mut row,
            &pad(name, room, s),
            if value.is_empty() { style } else { muted },
        );
        push(&mut row, &value, style);
        rows.push(row);
    };
    let section = |mark: &str, name: &str| format!("{mark}  {name}");
    add(
        &section(icon(s, "◩", "\u{ea83}"), "Workspace"),
        "",
        tint(t, 0.22),
    );
    let (current, total) = state.session_position();
    add(
        "Sessions",
        &if current > 0 {
            format!("{current} / {total}")
        } else {
            total.to_string()
        },
        ink,
    );
    let pending = state.pending_approvals().len();
    add(
        "Approvals",
        &pending.to_string(),
        if pending > 0 {
            strong(t, Tone::Warning)
        } else {
            ink
        },
    );
    add("Profile", &crate::slash::current_preset_name(state), ink);
    add("Theme", t.name.id(), ink);
    let rule = if s.ascii { "-" } else { "─" }.repeat(RAIL - 4);
    add(&rule, "", t.style(Tone::Rule));
    add(
        &section(icon(s, "◈", "\u{ebd2}"), "Context"),
        "",
        tint(t, 0.58),
    );
    let cap = state
        .model_catalog
        .iter()
        .flatten()
        .flat_map(|p| &p.models)
        .find(|m| m.id == state.model || m.name == state.model)
        .and_then(|m| m.context_window)
        .filter(|n| *n > 0);
    if let (Some(n), Some(max)) = (state.prompt_tokens, cap) {
        let part = (n as f64 / max as f64).min(1.0);
        let blocks = (part * 14.).round() as usize;
        let bar = format!(
            "{}{}",
            if s.ascii { "#" } else { "▰" }.repeat(blocks),
            if s.ascii { "." } else { "▱" }.repeat(14 - blocks)
        );
        add(&bar, &format!("{:.0}%", 100. * part), t.style(Tone::Info));
    }
    if let Some(n) = state.prompt_tokens {
        add("Prompt", &humanize_context(n), ink);
    }
    if let Some(n) = state.usage_tokens {
        add("Tokens", &humanize_context(n), ink);
    }
    add("In view", &state.transcript.len().to_string(), ink);
    add("Model", "", muted);
    add(
        &tail_fit(display_model(state).unwrap_or("Not selected"), RAIL - 4, s),
        "",
        ink,
    );
    add(&rule, "", t.style(Tone::Rule));
    add(
        &section(icon(s, "◉", "\u{eb31}"), "Activity"),
        "",
        tint(t, 0.8),
    );
    if state.transcript.is_empty() {
        add(
            if state.connected {
                "Waiting for input"
            } else {
                "Connecting…"
            },
            "",
            muted,
        );
        add(&rule, "", t.style(Tone::Rule));
        add(
            &section(icon(s, "▤", "\u{eabe}"), "Resources"),
            "",
            tint(t, 0.27),
        );
        if let Some(panel) = &state.tools_panel {
            add("Tools", &panel.rows.len().to_string(), ink);
        }
        if let Some(panel) = &state.runs_panel {
            add("Runs", &panel.total.to_string(), ink);
        }
        if let Some(panel) = &state.documents_panel {
            add("Documents", &panel.files.len().to_string(), ink);
        }
        if let Some(panel) = &state.memory_panel {
            add("Events", &panel.events.to_string(), ink);
        }
        add(
            "Providers",
            &state
                .model_catalog
                .as_ref()
                .map_or_else(|| "-".into(), |p| p.len().to_string()),
            ink,
        );
        if let Some(p) = &state.model_catalog {
            add(
                "Models",
                &p.iter().map(|x| x.models.len()).sum::<usize>().to_string(),
                ink,
            );
        }
        add(&rule, "", t.style(Tone::Rule));
        add(
            &section(icon(s, "▣", "\u{ea85}"), "Interface"),
            "",
            tint(t, 0.55),
        );
        add("Layout", "Workspace", ink);
        add(
            "Icons",
            if s.ascii {
                "ASCII"
            } else if crate::preferences::nerd() {
                "Nerd Font"
            } else {
                "Unicode"
            },
            ink,
        );
        add("Palette", if t.color { "Color" } else { "Mono" }, ink);
        add("Settings", "S", ink);
    } else {
        add(
            &activity_strip_row(&state.transcript, RAIL - 4, s.ascii),
            "",
            t.style(Tone::Info),
        );
        for event in state.transcript.iter().rev().take(limit.saturating_sub(12)) {
            add(&event.kind, &format!("#{}", event.seq), ink);
        }
    }
    while rows.len() < limit {
        rows.push(styled_segments(&[(
            if s.ascii { "|" } else { "│" },
            border(t),
        )]));
    }
    rows
}
pub(super) fn join(mut left: FrameRow, right: &FrameRow) -> FrameRow {
    let base = left.text.len();
    left.text.push_str(&right.text);
    left.spans.extend(
        right
            .spans
            .iter()
            .map(|(a, b, style)| (a + base, b + base, *style)),
    );
    left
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

pub(super) fn launch(body: &mut [FrameRow], width: usize, opt: &FrameOptions, state: &ClientState) {
    if width < 36 && width >= 20 && !body.is_empty() {
        body[0] = FrameRow::plain("Start a conversation".into());
        if body.len() >= 2 {
            body[1] = FrameRow::plain(
                if opt.composer.is_some() {
                    "Ctrl+J New line   Esc Close"
                } else {
                    "Enter Chat   Ctrl+P Commands"
                }
                .into(),
            );
        }
        return;
    }
    if width < 36 || body.is_empty() {
        return;
    }
    let s = opt.symbols;
    let t = opt.theme;
    let tick = opt.motion_frame;
    let count = if width >= 57 { 3 } else { 2 };
    let slot = width / count;
    let n = (LINKS.len() / count).min(body.len());
    let mut at = 0;
    let muted = t.style(Tone::Muted);
    if body.len() < n + 6 || width < 52 || s.ascii {
        body[0] = FrameRow::plain("Start a conversation".into());
        at = 1;
    }
    let n = n.min(body.len().saturating_sub(at));
    if body.len() >= n + 6 && width >= 52 && !s.ascii {
        let big = width >= 64 && body.len() >= n + 12;
        let glyph = if big {
            torus(tick).to_vec()
        } else {
            orbit(tick).to_vec()
        };
        if big {
            at = 1;
        }
        for (i, piece) in glyph.iter().enumerate() {
            let mut r = FrameRow::plain(" ".into());
            push(&mut r, piece, tint(t, 0.12 + i as f32 * 0.16));
            match i {
                0 if big => push(&mut r, "   ◈  NOMO   /   ORBIT", tint(t, 0.9)),
                1 => push(&mut r, "   Start a conversation", strong(t, Tone::Fg)),
                4 if big => push(
                    &mut r,
                    &format!(
                        "   ◐  {}",
                        fit(&display_model(state).unwrap_or_default(), width - 34, s)
                    ),
                    tint(t, 0.1),
                ),
                5 if big => push(&mut r, "   /map   /timeline   /window", tint(t, 0.65)),
                2 => push(&mut r, "   Type a prompt or browse commands", muted),
                _ => {}
            }
            body[at] = pad_rich(&r, width, s);
            at += 1;
        }
    }
    let heading = |label: &str| {
        let mut r = FrameRow::plain(String::new());
        push(&mut r, label, strong(t, Tone::Info));
        let dash = if s.ascii { "-" } else { "─" };
        push(
            &mut r,
            &dash.repeat(width.saturating_sub(visible_len(label))),
            t.style(Tone::Rule),
        );
        r
    };
    if body.len() > at + n {
        body[at] = heading("Quick actions  ");
        at += 1;
    }
    for r in 0..n {
        let mut row = FrameRow::plain(String::new());
        row.overlay_role = OverlayRole::Launch(r, count, slot, 0);
        for col in 0..count {
            let idx = r * count + col;
            let (key, title) = LINKS[idx];
            let glyph = icon(
                s,
                ["◫", "◈", "⚙", "✣", "▶", "▤", "◆", "▥", "◒", "◉", "▣", "⬟"][idx],
                [
                    "\u{eac7}", "\u{eb5b}", "\u{eb51}", "\u{eb6d}", "\u{eb44}", "\u{ea7b}",
                    "\u{eab2}", "\u{ea82}", "\u{eb31}", "\u{eabe}", "\u{ebd2}", "\u{ea75}",
                ][idx],
            );
            let ink = if tick != 0 && tick as usize / 3 % 12 == idx {
                t.style(Tone::Accent)
            } else {
                tint(t, 0.12 + 0.29 * col as f32)
            };
            push(
                &mut row,
                &format!(" {glyph}  "),
                if t.color {
                    ink.add_modifier(Modifier::BOLD)
                } else {
                    ink
                },
            );
            push(&mut row, &pad(title, slot - 8, s), strong(t, Tone::Fg));
            push(
                &mut row,
                &if s.ascii {
                    format!("[{key}] ")
                } else {
                    format!("‹{key}› ")
                },
                ink,
            );
        }
        body[at] = row;
        at += 1;
    }
    if at + 1 < body.len() {
        body[at] = heading("Recent sessions  ");
        at += 1;
        for (index, session) in state
            .sessions
            .iter()
            .enumerate()
            .rev()
            .filter(|(_, s)| s.archived != Some(true))
            .take(body.len() - at)
        {
            let mut r = FrameRow::plain(String::new());
            push(&mut r, &format!(" {}  ", icon(s, "◷", "\u{ea82}")), muted);
            r.overlay_role = OverlayRole::Recent(index, width);
            let status = fit(
                &format!(
                    "{} {}",
                    crate::icons::status_icon(&session.status, s),
                    session.status
                ),
                12,
                s,
            );
            push(
                &mut r,
                &pad(
                    state.session_label(&session.id),
                    width - 6 - visible_len(&status),
                    s,
                ),
                t.style(Tone::Fg),
            );
            push(&mut r, &status, muted);
            body[at] = r;
            at += 1;
        }
        if !state.sessions.iter().any(|s| s.archived != Some(true)) {
            body[at] = styled_segments(&[(" No saved conversations yet", muted)]);
            at += 1;
        }
    }
    if at + 1 < body.len() {
        body[at] = heading("Shortcuts  ");
        at += 1;
        for (key, desc) in [
            ("Ctrl+P", "Command palette"),
            ("Ctrl+J", "New line"),
            ("Ctrl+S", "Stash or restore draft"),
            ("Esc", "Navigation mode"),
            ("Ctrl+R", "Find a previous prompt"),
        ] {
            if at >= body.len() {
                break;
            }
            body[at] =
                styled_segments(&[(&format!(" {key:<10}"), t.style(Tone::Info)), (desc, muted)]);
            at += 1;
        }
    }
    if at + 1 < body.len() {
        body[at] = heading("Explore  ");
        at += 1;
        for cmd in [
            "/project",
            "/agent",
            "/plan",
            "/diff",
            "/history",
            "/health",
            "/config",
            "/cost",
            "/discover",
            "/theme",
            "/keybindings",
            "/new",
            "/queue",
            "/help",
        ] {
            if at >= body.len() {
                break;
            }
            if let Some((_, desc)) = crate::slash::COMMAND_ROWS.iter().find(|(id, _)| *id == cmd) {
                if visible_len(desc) + 18 > width {
                    continue;
                }
                let glyph = match cmd {
                    "/config" => icon(s, "⚙", "\u{eb51}"),
                    "/agent" => icon(s, "♟", "\u{eb99}"),
                    "/project" => icon(s, "▤", "\u{ea83}"),
                    "/history" => icon(s, "◷", "\u{ea82}"),
                    "/cost" => icon(s, "◕", "\u{eb31}"),
                    "/queue" => icon(s, "▥", "\u{ebd2}"),
                    "/help" => icon(s, "?", "\u{eaf4}"),
                    "/health" => crate::icons::panel_icon("health", s),
                    _ => crate::icons::command_icon(cmd, s),
                };
                body[at] = styled_segments(&[
                    (&format!(" {glyph}  "), tint(t, 0.58)),
                    (&format!("{cmd:<14}"), strong(t, Tone::Fg)),
                    (desc, muted),
                ]);
                at += 1;
            }
        }
    }
}
pub(super) fn link(index: usize) -> char {
    LINKS[index].0
}

pub(super) fn toolbar(
    width: usize,
    state: &ClientState,
    opt: &FrameOptions,
    dock: &str,
) -> FrameRow {
    let s = opt.symbols;
    let t = opt.theme;
    let chrome = PanelChrome::new(width - 2, s, t);
    let chat = format!(" {} Chat   ", icon(s, "◆", "\u{eac7}"));
    let send = if width >= 65 {
        if s.ascii {
            "Ctrl+J New line   Enter send "
        } else {
            "Ctrl+J New line   Enter send ↵ "
        }
    } else {
        "Enter send "
    };
    let room = width - 2 - visible_len(&chat) - visible_len(send);
    let model = display_model(state).unwrap_or("No model");
    let chars = opt.composer.map_or(0, |c| c.text.chars().count());
    let info = if chars > 0 {
        let n = opt
            .composer
            .map_or(1, |b| b.text.bytes().filter(|c| *c == b'\n').count() + 1);
        if n > 1 {
            format!("{n} lines   {chars} chars    ")
        } else {
            format!("{chars} chars    ")
        }
    } else if !dock.is_empty() {
        format!("{dock}    ")
    } else {
        String::new()
    };
    let level = state.effort.as_deref().unwrap_or("auto");
    let effort = if room >= 32 { format!("Thinking {level}   ") }
        else if room >= 16 {format!("{level}  ")} else {String::new()};
    let room = room.saturating_sub(visible_len(&effort));
    let info = if visible_len(&info) + 18 <= room {
        info
    } else {
        String::new()
    };
    let left = room - visible_len(&info);
    let model = pad(&tail_fit(model, left.saturating_sub(2), s), left, s);
    chrome.row_styled(&[
        (&chat, tint(t, 0.2)),
        (&model, t.style(Tone::Fg)),
        (&effort, strong(t,Tone::Success)),
        (&info, t.style(Tone::Muted)),
        (send, strong(t, Tone::Info)),
    ])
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
        format!("ORBIT {}   ", indicator(tick, s))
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
    let dash = if chrome.symbols.ascii { "-" } else { "─" };
    push(&mut inner, &dash.repeat(n), chrome.theme.style(Tone::Rule));
    chrome.wrap_inner(inner)
}

// Keep the status strip and notice band available. The frame is cleared
// before laying out any full page, so chat never leaks into side gutters.
pub(crate) fn page(frame: &mut [FrameRow], columns: usize, notice: bool) {
    let h = frame.len().saturating_sub(1 + usize::from(notice));
    for row in &mut frame[..h] {
        if !matches!(row.overlay_role, OverlayRole::Toast(_)) {
            *row = FrameRow::plain(" ".repeat(columns));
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
            "verified" | "ready" | "connected" | "completed" => theme.style(Tone::Success),
            "corrupt" | "failed" | "denied" | "error" => theme.style(Tone::Error),
            "unverified" | "pending" | "queued" => theme.style(Tone::Warning),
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

// NOMO Arc Mono has four quarter circles, each spanning three cells
// along the edge and one more cell on the side. Other fonts keep ╭─╮.
pub(super) fn round_composer(rows: &mut [FrameRow], width: usize, s: &Symbols, theme: UiTheme) {
    static ARC: std::sync::LazyLock<bool> =
        std::sync::LazyLock::new(|| std::env::var("NOMO_TUI_CORNERS").as_deref() == Ok("arc"));
    if s.ascii || !*ARC || rows.len() < 4 || width < 8 {
        return;
    }
    let last = rows.len() - 1;
    let line = "─".repeat(width - 6);
    for (i, left, right, side, l, r) in [
        (
            0,
            "\u{e00b}\u{e00c}\u{e00d}",
            "\u{e011}\u{e010}\u{e00f}",
            1,
            "\u{e00e}",
            "\u{e012}",
        ),
        (
            last,
            "\u{e013}\u{e014}\u{e015}",
            "\u{e019}\u{e018}\u{e017}",
            last - 1,
            "\u{e016}",
            "\u{e01a}",
        ),
    ] {
        let row = &mut rows[side];
        if row.text.starts_with('│') && row.text.ends_with('│') && row.text.len() >= 6 {
            // These glyphs and │ all occupy three UTF-8 bytes and one cell,
            // so the content's style ranges and cursor position stay valid.
            row.text.replace_range(row.text.len() - '│'.len_utf8().., r);
            row.text.replace_range(..'│'.len_utf8(), l);
            rows[i] = FrameRow::plain(format!("{left}{line}{right}"));
            paint_whole(&mut rows[i], border(theme));
        }
    }
}

/// Optional studio band. It uses only free rows above the actual panel so
/// selection coordinates, scroll budgets and confirmation text stay intact.
#[derive(Clone, Copy)]
pub(crate) enum Surface {
    Sessions,
    Runs,
    Tools,
    Settings,
    Models,
    Memory,
    Policy,
    Context,
    Projects,
    Documents,
    Usage,
    Health,
    Approvals,
    Commands,
    Help,
    Todos,
    Evidence,
    Diff,
    Detail,
}

impl Surface {
    fn identity(self) -> (&'static str, &'static str, &'static str) {
        use Surface::*;
        match self {
            Sessions => ("◫", "Conversations", "Enter inspect"),
            Runs => ("▶", "Run monitor", "j/k select   Enter inspect"),
            Tools => ("✣", "Tool catalog", "j/k select   Enter schema"),
            Settings => ("⚙", "Preferences", "Type to filter   Enter select"),
            Models => ("◈", "Model catalog", "Tab switch pane"),
            Memory => ("◉", "Memory", "Up/Down scroll"),
            Policy => ("⚖", "Connector policy", "Up/Down scroll"),
            Context => ("▣", "Context", "Up/Down scroll"),
            Projects => ("▤", "Projects", "Up/Down scroll"),
            Documents => ("▥", "Documents", "Esc back"),
            Usage => ("◒", "Usage", "Up/Down scroll"),
            Health => ("✚", "Diagnostics", "Up/Down scroll"),
            Approvals => ("◇", "Review queue", "Esc back"),
            Commands => ("⌘", "Commands", "Type to filter"),
            Help => ("?", "Keyboard guide", "PgUp/PgDn scroll"),
            Todos => ("✓", "Tasks", "Up/Down scroll"),
            Evidence => ("◈", "Evidence", "Tab report"),
            Diff => ("±", "Changes", "Esc back"),
            Detail => ("▧", "Details", "Esc back"),
        }
    }

    fn metrics(
        self,
        a: &ClientState,
        t: UiTheme,
        s: &Symbols,
    ) -> Option<[(&'static str, String); 3]> {
        use Surface::*;
        let number = |n: Option<u64>| n.map(|n| n.to_string()).unwrap_or_else(|| "n/a".into());
        Some(match self {
            Sessions => [
                ("Sessions", a.sessions.len().to_string()),
                (
                    "Pinned",
                    a.sessions
                        .iter()
                        .filter(|r| r.pinned == Some(true))
                        .count()
                        .to_string(),
                ),
                (
                    "Archived",
                    a.sessions
                        .iter()
                        .filter(|r| r.archived == Some(true))
                        .count()
                        .to_string(),
                ),
            ],
            Runs => {
                let p = a.runs_panel.as_ref()?;
                [
                    ("Reported", p.total.to_string()),
                    (
                        "Running in view",
                        p.rows
                            .iter()
                            .filter(|r| r.state == "running")
                            .count()
                            .to_string(),
                    ),
                    (
                        "Reconcile in view",
                        p.rows
                            .iter()
                            .filter(|r| r.reconcile_required)
                            .count()
                            .to_string(),
                    ),
                ]
            }
            Tools => {
                let p = &a.tools_panel.as_ref()?.rows;
                [
                    ("Tools", p.len().to_string()),
                    (
                        "With schema",
                        p.iter()
                            .filter(|r| r.input_schema.is_some())
                            .count()
                            .to_string(),
                    ),
                    (
                        "Undo captured",
                        p.iter().filter(|r| r.captured_undo).count().to_string(),
                    ),
                ]
            }
            Memory => {
                let p = a.memory_panel.as_ref()?;
                [
                    ("Conversations", p.conversations.to_string()),
                    ("Events", p.events.to_string()),
                    ("Documents", p.documents.to_string()),
                ]
            }
            Context => {
                let p = a.context_panel.as_ref()?;
                [
                    ("Transcript", p.transcript_messages.to_string()),
                    ("In context", number(p.context_messages)),
                    ("Token limit", number(p.context_limit_tokens)),
                ]
            }
            Health => {
                let p = &a.health_panel.as_ref()?.checks;
                [
                    ("Checks", p.len().to_string()),
                    (
                        "Warnings",
                        p.iter().filter(|r| r.state == "warn").count().to_string(),
                    ),
                    (
                        "Failures",
                        p.iter().filter(|r| r.state == "fail").count().to_string(),
                    ),
                ]
            }
            Usage => {
                let p = a.usage_panel.as_ref()?;
                [
                    ("Records", p.record_count.to_string()),
                    (
                        "Tokens",
                        p.total_tokens
                            .map(|n| n.to_string())
                            .unwrap_or_else(|| "n/a".into()),
                    ),
                    (
                        "Cost USD",
                        p.total_cost
                            .map(|n| n.to_string())
                            .unwrap_or_else(|| "n/a".into()),
                    ),
                ]
            }
            Policy => {
                let p = a.policy_panel.as_ref()?;
                [
                    ("Confirmed", p.confirmed.to_string()),
                    ("Probed", p.probed.to_string()),
                    ("Staged", p.staged.to_string()),
                ]
            }
            Models => {
                let p = a.model_catalog.as_ref()?;
                [
                    ("Providers", p.len().to_string()),
                    (
                        "Attached",
                        p.iter().filter(|r| r.attached).count().to_string(),
                    ),
                    (
                        "Models listed",
                        p.iter().map(|r| r.models.len()).sum::<usize>().to_string(),
                    ),
                ]
            }
            Projects | Documents => {
                let d = a.documents_panel.as_ref();
                [
                    (
                        "Projects",
                        number(a.projects_panel.as_ref().map(|p| p.total)),
                    ),
                    ("Files", number(d.map(|p| p.files.len() as u64))),
                    ("Operations", number(d.map(|p| p.operations.len() as u64))),
                ]
            }
            Settings => [
                ("Profile", crate::slash::current_preset_name(a)),
                ("Theme", t.name.id().into()),
                (
                    "Icons",
                    if s.ascii {
                        "ASCII"
                    } else if crate::preferences::nerd() {
                        "Nerd Font"
                    } else {
                        "Unicode"
                    }
                    .into(),
                ),
            ],
            Help | Commands | Approvals | Todos | Detail | Diff => [
                ("Sessions", a.sessions.len().to_string()),
                ("Events in view", a.transcript.len().to_string()),
                ("Pending approvals", a.pending_approvals().len().to_string()),
            ],
            Evidence => return None,
        })
    }

    pub(crate) fn decorate(
        self,
        rows: &mut [FrameRow],
        w: usize,
        s: &Symbols,
        t: UiTheme,
        a: &ClientState,
        tick: u64,
    ) {
        if w < 48 || rows.len() < 12 {
            return;
        }
        let Some(y) = (0..2)
            .find(|&y| matches!(rows[y].text.trim(), "NOMO" | "///  NOMO"))
            .or_else(|| (0..2).find(|&y| rows[y].text.trim().is_empty()))
        else {
            return;
        };
        let (glyph, title, keys) = self.identity();
        let mut band = FrameRow::plain("  ".into());
        push(&mut band, "NOMO", strong(t, Tone::Accent));
        push(
            &mut band,
            if s.ascii { "  /  " } else { "  ›  " },
            t.style(Tone::Muted),
        );
        if !s.ascii {
            push(&mut band, &format!("{glyph}  "), strong(t, Tone::Info));
        }
        push(&mut band, title, strong(t, Tone::Fg));
        let room = w.saturating_sub(visible_len(&band.text) + keys.len() + 4);
        if room > 2 {
            let signal = if !s.ascii && room >= 20 {
                format!("  {}  ", pulse(tick))
            } else {
                String::new()
            };
            push(&mut band, &signal, tint(t, 0.42));
            push(
                &mut band,
                &" ".repeat(room.saturating_sub(visible_len(&signal)) + 2),
                Style::default(),
            );
            push(&mut band, keys, t.style(Tone::Muted));
        }
        rows[y] = pad_rich(&band, w, s);
        if w < 68 {
            return;
        }
        // Preserve the last two rows for status and notices. Only draw an
        // activity history when it fits with the legend and has real events.
        let bottom = rows.len() - 2;
        if matches!(
            self,
            Self::Usage
                | Self::Context
                | Self::Memory
                | Self::Sessions
                | Self::Runs
                | Self::Tools
                | Self::Todos
        ) && !a.transcript.is_empty()
            && w >= 76
            && rows[bottom - 4..bottom]
                .iter()
                .all(|r| r.text.trim().is_empty())
        {
            let recent = &a.transcript[a.transcript.len().saturating_sub(w)..];
            let marks = activity_strip_row(recent, w - 5, s.ascii);
            let mut strip = FrameRow::plain("  ".into());
            for ch in marks.chars() {
                let tone = match ch {
                    '×' | 'x' => Tone::Error,
                    '◆' | '*' => Tone::Warning,
                    '●' | '=' => Tone::Success,
                    '▸' | '>' => Tone::Info,
                    _ => Tone::Muted,
                };
                push(&mut strip, &ch.to_string(), t.style(tone));
            }
            rows[bottom - 3] = pad_rich(
                &styled_segments(&[
                    ("  Recent activity   ", strong(t, Tone::Info)),
                    (&activity_summary_row(recent), t.style(Tone::Muted)),
                ]),
                w,
                s,
            );
            rows[bottom - 2] = pad_rich(&strip, w, s);
            rows[bottom - 1] = pad_rich(
                &styled_segments(&[(
                    &format!("  {}", activity_legend_row(s.ascii)),
                    t.style(Tone::Muted),
                )]),
                w,
                s,
            );
        }
        let Some(data) = self.metrics(a, t, s) else {
            return;
        };
        let start = 2;
        let free = rows[start..]
            .iter()
            .take_while(|r| r.text.trim().is_empty())
            .count();
        if free == 0 {
            return;
        }
        // Keep the summary with the panel, leaving the tab hit targets untouched.
        let inset = if w > 106 { (w - 102) / 2 } else { 2 };
        let gap = if free >= 12 { 2 } else { 0 };
        let start = start + gap;
        let free = free - gap;
        let mut ribbon = FrameRow::plain(" ".repeat(inset));
        for (i, (label, value)) in data.iter().enumerate() {
            let mark = match *label {
                "Pinned" => icon(s, "☆", ""),
                "Archived" => icon(s, "▤", ""),
                "Sessions" => icon(s, "◫", ""),
                "Theme" => icon(s, "◐", ""),
                _ => icon(s, ["◈", "◇", "◉"][i], ["", "", ""][i]),
            };
            let tone = match (*label, value.as_str()) {
                (_, "n/a" | "0") => Tone::Muted,
                ("Failures" | "Reconcile in view", _) => Tone::Error,
                ("Pending approvals" | "Warnings", _) => Tone::Warning,
                _ => [Tone::Accent, Tone::Info, Tone::Success][i],
            };
            let target = inset + i * ((w - inset * 2) / 3);
            let spaces = target.saturating_sub(visible_len(&ribbon.text));
            push(&mut ribbon, &" ".repeat(spaces), Style::default());
            push(&mut ribbon, &format!("{mark} "), strong(t, tone));
            push(&mut ribbon, &format!("{label} "), t.style(Tone::Fg));
            push(&mut ribbon, &format!("{value}    "), strong(t, tone));
        }
        rows[start] = pad_rich(&ribbon, w, s);
        if free < 2 {
            return;
        }
        let mut slot = start + if free >= 10 { 2 } else { 1 };
        let git = &a.checkout;
        if matches!(self, Self::Sessions) && !git.branch.is_empty() {
            let mut repo = FrameRow::plain("  Local  ".into());
            push(
                &mut repo,
                &format!(
                    "{} {}   ",
                    icon(s, "⑂", ""),
                    fit(&crate::rail::sanitize_text(&git.branch), w / 4, s)
                ),
                strong(t, Tone::Success),
            );
            if !git.trees.is_empty() {
                push(
                    &mut repo,
                    &format!("{} {} worktrees   ", icon(s, "▤", ""), git.trees.len()),
                    strong(t, Tone::Info),
                );
            }
            push(&mut repo, &git.status, t.style(Tone::Fg));
            rows[slot] = pad_rich(&repo, w, s);
            slot += 1;
        }
        if start + free >= slot + 4 && !s.ascii {
            let recent = &a.transcript[a.transcript.len().saturating_sub(100)..];
            let marks = activity_strip_row(recent, w - 29, false);
            let calls = recent
                .iter()
                .filter(|e| e.wire_type == "tool.started")
                .count();
            let errors = recent.iter().filter(|e| e.kind == "error").count();
            let large = w >= 94 && start + free >= slot + 6;
            let art = if large {
                torus(tick).to_vec()
            } else {
                orbit(tick).to_vec()
            };
            let mut stats = [
                format!("ORBIT   /   Current chat   ·   {}", a.status),
                format!(
                    "{} recent events   ·   {calls} tool calls   ·   {errors} errors",
                    recent.len()
                ),
                if recent.is_empty() {
                    "Waiting for activity".into()
                } else {
                    marks
                },
                format!("Activity   {}   ·   Ctrl+O in chat", a.activity_mode.word()),
                a.usage.as_ref().map_or_else(
                    || "Token usage unavailable".to_string(),
                    |u| {
                        format!(
                            "{} run tokens   ·   {} context messages",
                            u.run_token_count, u.context_messages
                        )
                    },
                ),
                format!("{} pending approvals", a.pending_approvals().len()),
            ];
            if matches!(self, Self::Settings) {
                stats = [
                    "ORBIT   /   Preferences".into(),
                    format!("{}   ·   {}", data[0].1, data[1].1),
                    "◆  Focus      ◇  Choice      ✓  Active".into(),
                    format!("{} icons   ·   Enter to change", data[2].1),
                    "↑↓  Navigate    /  Filter".into(),
                    "Esc  Return to workspace".into(),
                ];
            }
            for (i, pixels) in art.iter().enumerate() {
                rows[slot + i] = pad_rich(
                    &styled_segments(&[
                        (&" ".repeat(inset), Style::default()),
                        (
                            pixels,
                            tint(t, (i as f32 / 4. + (tick % 64) as f32 / 64.) % 1.),
                        ),
                        ("     ", Style::default()),
                        (
                            &stats[i],
                            strong(
                                t,
                                [
                                    Tone::Accent,
                                    Tone::Fg,
                                    Tone::Info,
                                    Tone::Muted,
                                    Tone::Success,
                                    Tone::Info,
                                ][i],
                            ),
                        ),
                    ]),
                    w,
                    s,
                );
            }
            slot += art.len();
        }
        if matches!(self, Self::Sessions) {
            for (line, (mark, text)) in rows[slot..start + free].iter_mut().zip(
                git.trees
                    .iter()
                    .take(3)
                    .map(|v| (icon(s, "⑂", ""), v))
                    .chain(git.history.iter().take(6).map(|v| (icon(s, "◇", ""), v))),
            ) {
                *line = pad_rich(
                    &styled_segments(&[
                        (&format!("  {mark}  "), strong(t, Tone::Info)),
                        (&crate::rail::sanitize_text(text), t.style(Tone::Fg)),
                    ]),
                    w,
                    s,
                );
            }
        }
    }
}
