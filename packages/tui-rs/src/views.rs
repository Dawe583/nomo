//! Read-only projections of the current session. No filesystem walk or additional requests.
use crate::{
    rail::sanitize_text as clean,
    render::*,
    state::ClientState,
    theme::{Tone, UiTheme},
};
use crossterm::event::KeyCode;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Timeline,
    Map,
    Window,
}

struct Item<'a> {
    id: String,
    label: String,
    tone: Tone,
    details: Box<dyn Fn(usize) -> Vec<String> + 'a>,
}

fn timeline(app: &ClientState) -> Vec<Item<'_>> {
    let mut events = BTreeMap::new();
    for row in &app.transcript {
        let kind = if row.wire_type.is_empty() {
            &row.kind
        } else {
            &row.wire_type
        };
        events.insert(
            row.seq,
            (
                kind.as_str(),
                row.at.as_str(),
                row.text.as_str(),
                row.run_id.as_deref(),
            ),
        );
    }
    for event in &app.run_events {
        events.entry(event.seq).or_insert((
            event.event_type.as_deref().unwrap_or(&event.kind),
            &event.at,
            &event.text,
            event.run_id.as_deref(),
        ));
    }
    let mut list: Vec<_> = events
        .into_iter()
        .map(|(seq, (kind, at, text, id))| {
            let tone = match kind.split('.').next().unwrap_or("") {
                "approval" => Tone::Warning,
                "tool" => Tone::Info,
                "user" => Tone::User,
                "usage" => Tone::Success,
                "run" => Tone::Accent,
                _ => Tone::Fg,
            };
            let time = at
                .split_once('T')
                .map_or(at, |(_, v)| v)
                .chars()
                .take(8)
                .collect::<String>();
            (
                parse_iso_ms(at),
                Item {
                    id: seq.to_string(),
                    tone,
                    label: format!(
                        "{seq:>4}  {time:8}  {kind:<19}  {}",
                        clean(&text.chars().take(110).collect::<String>())
                    ),
                    details: Box::new(move |width| {
                        let mut rows = vec![format!("#{seq}   {kind}   {at}")];
                        rows.extend(text.lines().map(str::to_owned));
                        if let Some(id) = id {
                            rows.push(format!("Run  {id}"));
                            if let Some(run) = app.runs_panel.as_ref().and_then(|p| {
                                p.rows
                                    .iter()
                                    .find(|r| r.run_id == id && r.session_id == app.session_id)
                            }) {
                                rows.extend(crate::slash::run_inspector_lines(app, run, width));
                            }
                        }
                        rows
                    }),
                },
            )
        })
        .collect();
    for op in app.documents_panel.iter().flat_map(|d| &d.operations) {
        let at = parse_iso_ms(&op.at);
        let time = op
            .at
            .split_once('T')
            .map_or("", |(_, v)| v)
            .chars()
            .take(8)
            .collect::<String>();
        list.push((
            at,
            Item {
                id: format!("edit:{}", op.id),
                tone: Tone::Warning,
                label: format!("EDIT  {time:8}  {:<19}  {}", op.kind, clean(&op.path)),
                details: Box::new(move |_| {
                    let mut rows = vec![
                        format!("{}   {}    {}", op.path, op.at, op.digest_short),
                        "r  Review full change".into(),
                    ];
                    rows.extend(op.diff.iter().flatten().cloned());
                    rows
                }),
            },
        ));
    }
    list.sort_by_key(|(at, _)| at.unwrap_or(i64::MAX));
    list.into_iter().map(|(_, item)| item).collect()
}

#[derive(Default)]
struct File<'a> {
    bytes: Option<u64>,
    context: Option<u64>,
    edits: Vec<&'a crate::protocol::WireDocumentOperation>,
}

fn project(app: &ClientState, ascii: bool) -> Vec<Item<'_>> {
    let mut files = BTreeMap::<&str, File>::new();
    if let Some(docs) = &app.documents_panel {
        for file in &docs.files {
            files.entry(&file.path).or_default().bytes = Some(file.bytes);
        }
        for op in &docs.operations {
            files.entry(&op.path).or_default().edits.push(op);
        }
    }
    if let Some(context) = &app.context_panel {
        for file in context.files.iter().flatten() {
            files.entry(&file.path).or_default().context = Some(file.bytes);
        }
    }
    let peak = files
        .values()
        .map(|f| f.edits.len())
        .max()
        .unwrap_or(0)
        .max(1);

    files
        .into_iter()
        .map(|(path, file)| {
            let count = file.edits.len();
            let meter = if ascii { "#" } else { "▰" }.repeat((count * 6).div_ceil(peak));
            let badge = match (file.context, file.bytes) {
                (Some(_), Some(_)) => "DOC+CTX",
                (Some(_), _) => "CTX",
                (_, Some(_)) => "DOC",
                _ => "HISTORY",
            };
            let tone = if count > 0 {
                Tone::Warning
            } else if file.context.is_some() {
                Tone::Info
            } else {
                Tone::Fg
            };
            let branch = if ascii { "+-" } else { "├─" };
            Item {
                id: path.to_string(),
                tone,
                label: format!("{badge:<7} {meter:<6} {count:>2}  {branch} {path}"),
                details: Box::new(move |_| {
                    let mut rows = vec![path.to_owned()];
                    if let Some(bytes) = file.bytes {
                        rows.push(format!("Managed document   {bytes} bytes"));
                    }
                    if let Some(bytes) = file.context {
                        rows.push(format!("Workspace file   {bytes} bytes"));
                    }
                    rows.push(format!("{count} recorded operations"));
                    for op in file.edits.iter().rev() {
                        rows.push(format!("{}   {}   {}", op.at, op.kind, op.digest_short));
                        if let Some(diff) = &op.diff {
                            rows.extend(diff.iter().cloned());
                            if op.diff_truncated == Some(true) {
                                rows.push("Preview truncated".into());
                            }
                        } else {
                            rows.push("No diff preview supplied".into());
                        }
                    }
                    rows
                }),
            }
        })
        .collect()
}

fn window(app: &ClientState, width: usize, ascii: bool) -> Vec<String> {
    let mut rows = vec![format!("Model   {}", app.model)];
    let cap = app
        .model_catalog
        .iter()
        .flatten()
        .flat_map(|p| &p.models)
        .find(|m| m.id == app.model || m.name == app.model)
        .and_then(|m| m.context_window)
        .filter(|n| *n > 0);
    let prompt = app.prompt_tokens;
    rows.push(format!(
        "Last prompt   {}    Model window   {}",
        prompt.map_or("?".into(), |v| v.to_string()),
        cap.map_or("?".into(), |v| v.to_string())
    ));
    if let (Some(n), Some(limit)) = (prompt, cap) {
        let ratio = n as f64 / limit as f64;
        let cells = width.saturating_sub(9);
        let used = (ratio.min(1.) * cells as f64).round() as usize;
        let (full, free) = if ascii { ("#", ".") } else { ("█", "░") };
        rows.push(format!(
            "{}{}  {:.1}%",
            full.repeat(used),
            free.repeat(cells - used),
            ratio * 100.
        ));
        rows.push(format!(
            "{} tokens remaining at last prompt",
            limit.saturating_sub(n)
        ));
    } else {
        rows.push("Capacity needs both prompt tokens and model window.".into());
    }
    if let Some(panel) = &app.usage_panel {
        let inputs: Vec<_> = panel
            .records
            .iter()
            .rev()
            .filter_map(|r| r.input_tokens)
            .take(width.saturating_sub(16))
            .collect();
        if !inputs.is_empty() {
            rows.push("Input history   oldest to newest".into());
            let peak = inputs.iter().copied().fold(1., f64::max);
            let scale = if ascii { b".:-=+*#%".as_slice() } else { &[] };
            let chart: String = inputs
                .iter()
                .rev()
                .map(|v| {
                    let level = ((v / peak * 7.).round() as usize).min(7);
                    if ascii {
                        scale[level] as char
                    } else {
                        char::from_u32(0x2581 + level as u32).unwrap()
                    }
                })
                .collect();
            rows.push(format!("{chart}   peak {peak:.0}"));
        }
    }
    rows.extend(crate::slash::context_panel_render(app).into_iter().skip(2));
    rows
}

pub struct Explorer {
    page: Page,
    selected: Option<String>,
    index: usize,
    last: usize,
    follow: bool,
    detail: bool,
    offset: usize,
    max: usize,
    step: usize,
}
impl Explorer {
    pub fn new(page: Page) -> Self {
        Self {
            page,
            selected: None,
            index: 0,
            last: 0,
            follow: page == Page::Timeline,
            detail: false,
            offset: 0,
            max: 0,
            step: 1,
        }
    }
    pub fn locate(&mut self, id: String) {
        self.follow = false;
        self.selected = Some(format!("edit:{id}"));
    }
    pub fn selection(&self, app: &ClientState) -> Option<String> {
        let id = self.selected.as_deref()?;
        match self.page {
            Page::Timeline => id.strip_prefix("edit:").map(str::to_owned),
            Page::Map => app
                .documents_panel
                .as_ref()?
                .operations
                .iter()
                .rev()
                .find(|o| o.path == id)
                .map(|o| o.id.clone()),
            Page::Window => None,
        }
    }
    pub fn undo_seq(&self) -> Option<u64> {
        if self.page != Page::Timeline {
            return None;
        }
        self.selected.as_ref()?.parse().ok()
    }
    pub fn event(&self, app: &ClientState) -> Option<String> {
        if self.page != Page::Timeline {
            return None;
        }
        let seq = self.selected.as_ref()?.parse::<u64>().ok()?;
        if let Some(event) = app.run_events.iter().find(|r| r.seq == seq) {
            return Some(format!(
                "#{seq} {} {}\n{}",
                clean(&event.kind),
                clean(&event.at),
                clean(&event.text)
            ));
        }
        let row = app.transcript.iter().find(|r| r.seq == seq)?;
        Some(format!(
            "#{seq} {} {}\n{}",
            clean(&row.kind),
            clean(&row.at),
            clean(&row.text)
        ))
    }
    pub fn key(&mut self, key: KeyCode) -> bool {
        use KeyCode::*;
        let reading = self.detail || self.page == Page::Window;
        let (position, end) = if reading {
            (&mut self.offset, self.max)
        } else {
            (&mut self.index, self.last)
        };
        match key {
            Esc if self.detail => {
                self.detail = false;
                self.offset = 0;
            }
            Esc => return true,
            Tab | BackTab | Left | Right => {
                let pages = [Page::Timeline, Page::Map, Page::Window];
                let delta = if matches!(key, Left | BackTab) { 2 } else { 1 };
                let index = pages.iter().position(|p| *p == self.page).unwrap();
                *self = Self::new(pages[(index + delta) % 3]);
            }
            Enter if !reading && self.selected.is_some() => {
                self.detail = true;
                self.follow = false;
                self.offset = 0;
            }
            Up | Char('k') | Down | Char('j') | PageUp | PageDown | Home | End => {
                *position = match key {
                    Home => 0,
                    End => end,
                    PageUp => position.saturating_sub(self.step),
                    PageDown => position.saturating_add(self.step).min(end),
                    Up | Char('k') => position.saturating_sub(1),
                    _ => position.saturating_add(1).min(end),
                };
                if !reading {
                    self.selected = None;
                    self.follow = key == End && self.page == Page::Timeline;
                }
            }
            _ => {}
        }
        false
    }

    pub fn paint(
        &mut self,
        frame: &mut [FrameRow],
        cols: usize,
        s: &Symbols,
        t: UiTheme,
        app: &ClientState,
    ) {
        if cols < 32 || frame.len() < 11 {
            if let Some(row) = frame.first_mut() {
                *row = FrameRow::plain(pad("NOMO   Tab views   Esc back", cols, s));
            }
            return;
        }
        let w = (cols - 6).min(120);
        let h = (frame.len() - 2).min(52);
        let c = PanelChrome::new(w, s, t);
        let mut rows = vec![c.top("", "")];
        let mut tabs = Vec::new();
        for (page, name, icon) in [
            (Page::Timeline, "Timeline", "◉"),
            (Page::Map, "Project map", "⌘"),
            (Page::Window, "Context window", "◒"),
        ] {
            let active = self.page == page;
            if w < 49 && !active {
                continue;
            }
            let mark = if s.ascii {
                if active {
                    ">"
                } else {
                    " "
                }
            } else {
                icon
            };
            tabs.push((
                format!(" {mark} {name}  "),
                t.style(if active { Tone::Accent } else { Tone::Muted }),
            ));
        }
        rows.push(
            c.row_styled(
                &tabs
                    .iter()
                    .map(|(v, style)| (v.as_str(), *style))
                    .collect::<Vec<_>>(),
            ),
        );
        rows.push(c.divider());
        let items = match self.page {
            Page::Timeline => timeline(app),
            Page::Map => project(app, s.ascii),
            Page::Window => vec![],
        };
        self.last = items.len().saturating_sub(1);
        if self.follow {
            self.index = self.last;
        } else if let Some(id) = &self.selected {
            if let Some(i) = items.iter().position(|r| r.id == *id) {
                self.index = i;
            } else {
                self.detail = false;
                self.offset = 0;
            }
        }
        self.index = self.index.min(self.last);
        let current = items.get(self.index);
        self.selected = current.map(|v| v.id.clone());
        let heading = match self.page {
            Page::Timeline => format!(
                "{}  {}/{} events   {} linked runs",
                if self.follow { "FOLLOW" } else { "BROWSE" },
                self.index + usize::from(current.is_some()),
                items.len(),
                app.transcript
                    .iter()
                    .filter_map(|r| r.run_id.as_ref())
                    .collect::<std::collections::HashSet<_>>()
                    .len()
            ),
            Page::Map => {
                let ops = app
                    .documents_panel
                    .as_ref()
                    .map_or(0, |p| p.operations.len());
                let coverage = app
                    .context_panel
                    .as_ref()
                    .and_then(|p| p.files.as_ref().zip(p.files_total))
                    .map_or_else(
                        || "workspace unknown".into(),
                        |(files, total)| format!("CTX {}/{} workspace", files.len(), total),
                    );
                format!(
                    "{} paths   {ops} ops   {coverage}   DOC managed",
                    items.len()
                )
            }
            Page::Window => "Last reported prompt  /  model capacity".into(),
        };
        rows.push(c.plain(&format!(" {heading}"), Tone::Info));
        let mut body = h - 7;
        if !items.is_empty() && !self.detail && body >= 6 {
            // One cell per event or path, with the cursor kept inside the visible range.
            let cells = w - 2;
            let start = self
                .index
                .saturating_sub(cells / 2)
                .min(items.len().saturating_sub(cells));
            let mut strip = vec![(" ", t.style(Tone::Muted))];
            for (i, item) in items.iter().enumerate().skip(start).take(cells) {
                let cell = match (s.ascii, i == self.index) {
                    (true, true) => "@",
                    (true, false) => "-",
                    (false, true) => "◆",
                    _ => "━",
                };
                strip.push((
                    cell,
                    t.style(if i == self.index {
                        Tone::Accent
                    } else {
                        item.tone
                    }),
                ));
            }
            rows.push(c.row_styled(&strip));
            body -= 1;
        }
        let reading = self.detail || self.page == Page::Window;
        self.step = body;
        if reading || items.is_empty() {
            let lines = if self.page == Page::Window {
                window(app, w - 2, s.ascii)
            } else if let Some(item) = current {
                (item.details)(w - 2)
            } else if self.page == Page::Timeline {
                vec!["Waiting for session events".into()]
            } else {
                vec!["No managed files, reported context files or edits yet.".into()]
            };
            let lines = lines.iter().enumerate().flat_map(|(i, line)| {
                let tone = match line.chars().next() {
                    Some('+') => Tone::Success,
                    Some('-') => Tone::Error,
                    _ if i == 0 => Tone::Accent,
                    _ if self.page == Page::Window && line.starts_with(['█', '░', '#', '.']) => {
                        Tone::Success
                    }
                    _ if self.page == Page::Window && line.contains("peak ") => Tone::Info,
                    _ => Tone::Fg,
                };
                wrap_cells(&clean(line), w - 2, s)
                    .into_iter()
                    .map(move |part| (part, tone))
            });
            let lines: Vec<_> = lines.collect();
            self.max = lines.len().saturating_sub(body);
            self.offset = self.offset.min(self.max);
            for (line, tone) in lines.into_iter().skip(self.offset).take(body) {
                if self.page == Page::Window && line.starts_with(['█', '░', '#']) {
                    let filled = line.chars().take_while(|v| matches!(v, '█' | '#')).count();
                    let split = line
                        .char_indices()
                        .nth(filled)
                        .map_or(line.len(), |(i, _)| i);
                    let (used, rest) = line.split_at(split);
                    rows.push(c.row_styled(&[
                        (" ", t.style(Tone::Fg)),
                        (used, t.style(Tone::Success)),
                        (rest, t.style(Tone::Muted)),
                    ]));
                    continue;
                }
                rows.push(c.plain(&format!(" {line}"), tone));
            }
        } else {
            let preview = if body >= 8 { 3 } else { 0 };
            self.step = body - preview;
            let start = (self.index.saturating_sub(self.step / 2))
                .min(items.len().saturating_sub(self.step));
            for (i, item) in items.iter().enumerate().skip(start).take(self.step) {
                let active = i == self.index;
                let marker = match (active, s.ascii) {
                    (true, true) => " > ",
                    (true, false) => " ◆ ",
                    (false, true) => " | ",
                    _ => " │ ",
                };
                let label = fit(&clean(&item.label), w - 4, s);
                rows.push(c.row_styled(&[
                    (
                        marker,
                        t.style(if active { Tone::Accent } else { Tone::Muted }),
                    ),
                    (
                        &label,
                        if active {
                            t.styled(item.tone, ratatui::style::Modifier::BOLD)
                        } else {
                            t.style(item.tone)
                        },
                    ),
                ]));
            }
            if preview > 0 {
                while rows.len() < 4 + self.step.min(items.len()) {
                    rows.push(c.blank());
                }
                rows.push(c.divider());
                if let Some(item) = current {
                    for line in (item.details)(w - 2).iter().take(2) {
                        rows.push(c.plain(&format!(" {}", clean(line)), Tone::Info));
                    }
                }
            }
        }
        // Keep the footer beside the data when there are only a few records.
        let h = (rows.len() + 3).clamp(h.min(12), h);
        while rows.len() < h - 3 {
            rows.push(c.blank());
        }
        rows.push(c.divider());
        let nav = if w < 54 {
            if reading {
                " Tab views  Esc back"
            } else {
                " Enter  Tab views  Esc"
            }
        } else if reading {
            " Up/Down scroll    Tab views    Esc back"
        } else {
            " Up/Down move   Enter inspect   Tab views   Esc back"
        };
        rows.push(c.plain(
            &format!(
                "{nav}{}{}",
                if w >= 80 { "   l Ledger" } else { "" },
                if w >= 70 && self.page == Page::Timeline && !reading {
                    "   End follow"
                } else {
                    ""
                }
            ),
            Tone::Info,
        ));
        if self.page != Page::Window {
            let hint = if self.page == Page::Timeline && w < 54 {
                " E/D Nvim  G Git  U Undo  Esc"
            } else if w < 54 {
                " r Review  Enter  Esc"
            } else if self.page == Page::Timeline {
                " E/D Neovim   G Git   U Undo   r Review   f pin   Enter detail   Tab   Esc"
            } else {
                " r Review latest edit   Enter history   Tab views   Esc"
            };
            rows.pop();
            rows.push(c.plain(hint, Tone::Info));
        }
        rows.push(c.bottom());
        splice_panel_styled(
            frame,
            cols,
            rows,
            w + 2,
            (cols - w - 2) / 2,
            (frame.len() - h) / 2,
            s,
        );
    }
}
