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
    Git,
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
    let local = files.is_empty();
    if local {
        for file in &app.checkout.tracked {
            files.entry(file.as_str()).or_default();
        }
    }
    let mut languages = BTreeMap::new();
    for path in files.keys() {
        let ext = std::path::Path::new(path)
            .extension()
            .and_then(|v| v.to_str())
            .unwrap_or("other");
        *languages.entry(ext).or_insert(0usize) += 1;
    }
    let mut distribution: Vec<_> = languages.into_iter().collect();
    distribution.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    let breakdown = distribution
        .iter()
        .take(6)
        .map(|(ext, n)| format!("{ext} {n}"))
        .collect::<Vec<_>>()
        .join("   ");
    let mut frequency: Vec<_> = files
        .iter()
        .filter(|(_, f)| !f.edits.is_empty())
        .map(|(path, f)| (f.edits.len(), *path))
        .collect();
    frequency.sort_by_key(|(n, _)| std::cmp::Reverse(*n));
    let peak = files
        .values()
        .map(|f| f.edits.len())
        .max()
        .unwrap_or(0)
        .max(1);

    // Sort by components to keep a directory together even beside foo.rs.
    let mut paths: Vec<_> = files.into_iter().collect();
    paths.sort_by(|a, b| a.0.split('/').cmp(b.0.split('/')));
    let mut result = Vec::new();
    if !paths.is_empty() {
        let summary = format!("File types   {breakdown}");
        result.push(Item {
            id: String::new(),
            tone: Tone::Info,
            label: summary.clone(),
            details: Box::new(move |_| {
                let mut rows = vec![
                    summary.clone(),
                    "Most edited  /  recorded operations".to_string(),
                ];
                rows.extend(
                    frequency
                        .iter()
                        .take(12)
                        .map(|(n, path)| format!("{n:>3}   {path}")),
                );
                rows
            }),
        });
    }
    let mut prev = Vec::new();
    let mut last_child = BTreeMap::new();
    for (path, _) in &paths {
        for (i, _) in path
            .match_indices('/')
            .chain(std::iter::once((path.len(), "")))
        {
            let full = &path[..i];
            last_child.insert(full.rsplit_once('/').map_or("", |p| p.0), full);
        }
    }
    for (path, file) in paths {
        let parts: Vec<_> = path.split('/').collect();
        let same = parts.iter().zip(&prev).take_while(|(a, b)| a == b).count();
        let mut prefix = String::new();
        let mut parent = String::new();
        for (i, name) in parts.iter().enumerate() {
            let full = parts[..=i].join("/");
            let last = last_child.get(parent.as_str()).copied() == Some(full.as_str());
            let edge = match (ascii, last) {
                (true, true) => "`-",
                (true, false) => "+-",
                (false, true) => "╰─",
                _ => "├─",
            };
            if i + 1 == parts.len() {
                prefix.push_str(edge);
                break;
            }
            if i >= same {
                let folder = full.clone();
                let glyph = if ascii {
                    "+"
                } else if crate::preferences::nerd() {
                    ""
                } else {
                    "▾"
                };
                result.push(Item {
                    id: format!("{full}/"),
                    tone: Tone::Accent,
                    label: format!("{prefix}{edge} {glyph} {name}/"),
                    details: Box::new(move |_| vec![folder.clone()]),
                });
            }
            prefix.push_str(if last {
                "   "
            } else if ascii {
                "|  "
            } else {
                "│  "
            });
            parent = full;
        }
        let leaf = parts.last().copied().unwrap_or(path);
        prev = parts;
        let count = file.edits.len();
        let meter = if ascii { "#" } else { "▰" }.repeat((count * 6).div_ceil(peak));
        let badge = match (file.context, file.bytes) {
            (Some(_), Some(_)) => "DOC+CTX",
            (Some(_), _) => "CTX",
            (_, Some(_)) => "DOC",
            _ if local => "GIT",
            _ => "HISTORY",
        };
        let tone = if count > 0 {
            Tone::Warning
        } else if file.context.is_some() {
            Tone::Info
        } else {
            Tone::Fg
        };
        let glyph = if ascii {
            "-"
        } else if crate::preferences::nerd() {
            match leaf.rsplit('.').next() {
                Some("rs") => "",
                Some("ts") => "",
                _ => "",
            }
        } else {
            "◇"
        };
        result.push(Item {
            id: path.to_string(),
            tone,
            label: format!("{prefix} {glyph} {leaf}  {badge} {count} {meter}"),
            details: Box::new(move |_| {
                let mut rows = vec![path.to_owned()];
                if let Some(bytes) = file.bytes {
                    rows.push(format!("Managed document   {bytes} bytes"));
                }
                if let Some(bytes) = file.context {
                    rows.push(format!("Workspace file   {bytes} bytes"));
                }
                if local {
                    rows.push("Local Git index · first 1000 paths".into());
                    rows.extend(
                        app.checkout
                            .imports
                            .iter()
                            .filter(|line| line.starts_with(&format!("{path} -> ")))
                            .cloned(),
                    );
                } else {
                    rows.push(format!("{count} recorded operations"));
                }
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
        });
    }
    result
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
    if let Some(rate) = app.stream.summary() {
        rows.push(rate);
    }
    let pairing = scan_tool_pairing(&app.transcript);
    let elapsed: Vec<_> = app
        .transcript
        .iter()
        .filter_map(|row| paired_duration_ms(row, &pairing))
        .collect();
    let calls = app
        .transcript
        .iter()
        .filter(|row| row.wire_type == "tool.started")
        .count();
    rows.push(format!(
        "Activity in view   {calls} calls   {} timed",
        elapsed.len()
    ));
    if let Some(peak) = elapsed.iter().max() {
        let bars: String = elapsed
            .iter()
            .rev()
            .take(width.saturating_sub(24))
            .rev()
            .map(|ms| {
                let level = (*ms as f64 / (*peak).max(1) as f64 * 7.).round() as usize;
                if ascii {
                    b".:-=+*#@"[level] as char
                } else {
                    char::from_u32(0x2581 + level as u32).unwrap()
                }
            })
            .collect();
        rows.push(format!("{bars}   peak {peak} ms"));
    }
    rows.extend(crate::slash::context_panel_render(app).into_iter().skip(2));
    rows
}

pub struct Explorer {
    folded: std::collections::BTreeSet<String>,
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
            folded: Default::default(),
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
            Page::Git | Page::Window => None,
        }
    }
    pub fn needs_checkout(&self) -> bool {
        matches!(self.page, Page::Map | Page::Git)
    }
    pub fn selected_pr(&self) -> Option<u64> {
        if self.page != Page::Git {
            return None;
        }
        self.selected
            .as_ref()?
            .strip_prefix("GitHub/#")?
            .split_whitespace()
            .next()?
            .parse()
            .ok()
    }
    pub fn git_page(&self) -> bool {
        self.page == Page::Git
    }
    pub fn worktree(&self, app: &ClientState) -> Option<String> {
        if self.page != Page::Git || self.detail {
            return None;
        }
        app.checkout.paths.get(self.index).cloned()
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
                let pages = [Page::Timeline, Page::Map, Page::Window, Page::Git];
                let delta = if matches!(key, Left | BackTab) {
                    pages.len() - 1
                } else {
                    1
                };
                let index = pages.iter().position(|p| *p == self.page).unwrap();
                *self = Self::new(pages[(index + delta) % pages.len()]);
            }
            Enter
                if self.page == Page::Map
                    && self.selected.as_ref().is_some_and(|id| id.ends_with('/')) =>
            {
                let id = self.selected.clone().unwrap();
                if !self.folded.remove(&id) {
                    self.folded.insert(id);
                }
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
            (Page::Git, "Local Git", "⑂"),
        ] {
            let active = self.page == page;
            if w < 65 && !active {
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
            Page::Map => {
                let mut tree = project(app, s.ascii);
                tree.retain_mut(|item| {
                    if self.folded.contains(&item.id) {
                        item.label.push_str("  [+]");
                    }
                    !item
                        .id
                        .match_indices('/')
                        .any(|(i, _)| i + 1 < item.id.len() && self.folded.contains(&item.id[..=i]))
                });
                tree
            }
            Page::Git => {
                let git = &app.checkout;
                [
                    ("Worktrees", &git.trees),
                    ("GitHub", &app.github_pulls),
                    ("PR refs", &git.pull_refs),
                    ("Branches", &git.refs),
                    ("History", &git.history),
                    ("Changes", &git.changes),
                    ("Imports", &git.imports),
                ]
                .into_iter()
                .flat_map(|(group, entries)| {
                    entries.iter().map(move |line| Item {
                        id: format!("{group}/{line}"),
                        label: format!("{group:<10} {line}"),
                        tone: match group {
                            "Worktrees" => Tone::Success,
                            "Changes" => Tone::Warning,
                            _ => Tone::Info,
                        },
                        details: Box::new(move |_| {
                            vec![group.to_string(), line.clone(), git.status.clone()]
                        }),
                    })
                })
                .collect()
            }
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
            Page::Map
                if !app.checkout.tracked.is_empty()
                    && app
                        .context_panel
                        .as_ref()
                        .and_then(|c| c.files.as_ref())
                        .is_none_or(|f| f.is_empty())
                    && app
                        .documents_panel
                        .as_ref()
                        .is_none_or(|d| d.files.is_empty() && d.operations.is_empty()) =>
            {
                format!(
                    "Local Git index · {} paths shown (max 1000) · {}",
                    app.checkout.tracked.len(),
                    clean(&app.checkout.branch)
                )
            }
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
                    items
                        .iter()
                        .filter(|v| !v.id.is_empty() && !v.id.ends_with('/'))
                        .count()
                )
            }
            Page::Git if app.checkout.branch.is_empty() => {
                "Local checkout unavailable or loading".into()
            }
            Page::Git => format!("{}  {}", clean(&app.checkout.branch), app.checkout.status),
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
            } else if self.page == Page::Git {
                vec!["No local Git snapshot".into()]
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
            let hint = if self.page == Page::Map {
                " Enter fold / inspect   r Review   Tab views   Esc"
            } else if self.page == Page::Git {
                " P GitHub PRs   D diff   W worktree   0 reset   Enter detail   Tab   Esc"
            } else if self.page == Page::Timeline && w < 54 {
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

#[cfg(test)]
mod orbit_tests {
    use super::*;
    #[test]
    fn local_tree_keeps_sibling_paths_and_folds_directories() {
        let mut app = ClientState::new();
        app.checkout.tracked = ["src/ui/tree.rs", "src/ui/chat.rs", "src.rs"]
            .map(str::to_owned)
            .to_vec();
        let tree = project(&app, false);
        assert!(tree
            .iter()
            .any(|r| r.id == "src/ui/" && r.label.contains("ui/")));
        assert!(tree
            .iter()
            .any(|r| r.id == "src/ui/tree.rs" && r.label.contains("╰─")));
        assert!(tree.iter().any(|r| r.id == "src.rs"));
        let mut explorer = Explorer::new(Page::Map);
        explorer.selected = Some("src/ui/".into());
        explorer.key(KeyCode::Enter);
        assert!(explorer.folded.contains("src/ui/"));
        explorer.key(KeyCode::Enter);
        assert!(explorer.folded.is_empty());
    }
}
