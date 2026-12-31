//! Review recorded workspace operations. Only the existing revision-checked editor can save.
use crate::{
    protocol::{WireDocumentContent, WireDocumentOperation, WireDocumentsDiffResult},
    rail::sanitize_text as clean,
    render::*,
    state::ClientState,
    theme::{Tone, UiTheme},
};
use crossterm::event::KeyCode;
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Vote {
    #[default]
    Open,
    Keep,
    Revert,
}

struct Chunk {
    start: usize,
    old: Vec<String>,
    new: Vec<String>,
    vote: Vote,
}
impl Chunk {
    fn lines(&self) -> Vec<String> {
        let mut lines = vec![format!(
            "@@ +{},{}   before {} lines @@",
            self.start + 1,
            self.new.len(),
            self.old.len()
        )];
        lines.extend(self.old.iter().map(|l| format!("-{l}")));
        lines.extend(self.new.iter().map(|l| format!("+{l}")));
        lines
    }
}

// Use the existing line diff, retaining exact post-image offsets and trailing newlines.
// Bound the trace allocation on very uneven inputs. Large edits stay one review unit.
fn chunks(before: &str, after: &str) -> Vec<Chunk> {
    if before == after {
        return vec![];
    }
    let a: Vec<_> = before.split('\n').map(str::to_owned).collect();
    let b: Vec<_> = after.split('\n').map(str::to_owned).collect();
    if a.len() + b.len() > 1800 || [before, after].contains(&"[does not exist]") {
        return vec![Chunk {
            start: 0,
            old: a,
            new: b,
            vote: Vote::Open,
        }];
    }
    let mut list = Vec::new();
    let mut pos = 0;
    let mut active = None;
    for op in myers_ops(&a, &b) {
        if let MyersOp::Context(_) = op {
            if let Some(chunk) = active.take() {
                list.push(chunk);
            }
            pos += 1;
            continue;
        }
        let chunk = active.get_or_insert_with(|| Chunk {
            start: pos,
            old: vec![],
            new: vec![],
            vote: Vote::Open,
        });
        match op {
            MyersOp::Added(row) => {
                chunk.new.push(row);
                pos += 1;
            }
            MyersOp::Removed(row) => chunk.old.push(row),
            MyersOp::Context(_) => unreachable!(),
        }
    }
    list.extend(active);
    list
}

struct Loaded {
    diff: WireDocumentsDiffResult,
    parts: Vec<Chunk>,
    cursor: usize,
    scroll: usize,
    max: usize,
    selected: Vec<bool>,
}
impl Loaded {
    fn replacement(&self, current: &str) -> Result<String, &'static str> {
        if self.diff.after != current {
            return Err("Document changed. Reopen the latest operation.");
        }
        if self.diff.before == "[does not exist]" || self.diff.after == "[does not exist]" {
            return Err("File creation or deletion: use Documents undo for the entire operation.");
        }
        let mut lines: Vec<_> = current.split('\n').map(str::to_owned).collect();
        for part in self.parts.iter().rev().filter(|p| p.vote == Vote::Revert) {
            let range = part.start..part.start + part.new.len();
            if lines.get(range.clone()) != Some(part.new.as_slice()) {
                return Err("Diff no longer matches. Refresh the review.");
            }
            lines.splice(range, part.old.iter().cloned());
        }
        Ok(lines.join("\n"))
    }
}

#[derive(Default)]
pub struct Review {
    pub open: bool,
    pub loading: Option<String>,
    pub checking: Option<String>,
    pub message: String,
    pub pinned: Option<String>,
    focus: Option<String>,
    loaded: Option<Loaded>,
    index: usize,
    step: usize,
    decisions: BTreeMap<String, Vec<Vote>>,
}

pub enum Action {
    Close,
    Fetch(String),
    Draft(String),
    Check(String),
    Project,
    Undo(String),
    Timeline(String),
    Stay,
}

fn ops(app: &ClientState) -> impl DoubleEndedIterator<Item = &WireDocumentOperation> {
    app.documents_panel
        .iter()
        .filter(|p| p.session_id.as_ref().is_none_or(|id| id == &app.session_id))
        .flat_map(|p| p.operations.iter())
        .rev()
}

/// Both review surfaces prepare an editable draft. A submission requires a separate Enter.
pub fn compose(
    composer: &mut Option<Composer>,
    saved: &str,
    context: &str,
) -> Result<(), &'static str> {
    let original = composer.as_ref().map_or(saved, |b| b.text.as_str());
    if original.trim_start().starts_with('/') {
        return Err("Finish the slash command before composing a review.");
    }
    let addition = format!(
        "{}{}",
        if original.is_empty() { "" } else { "\n\n" },
        context
    );
    if original.encode_utf16().count() + addition.encode_utf16().count() > 32000 {
        return Err("Review exceeds the prompt limit. Select fewer changes.");
    }
    let buffer = composer.get_or_insert_with(|| {
        let mut b = Composer::new();
        b.set(saved);
        b
    });
    buffer.cursor = buffer.text.len();
    buffer.insert_str(&addition);
    Ok(())
}

pub fn project_prompt(message: &str, pin: Option<&str>) -> String {
    let mut draft = "Review the proposed project diff. Preserve unrelated edits.\n".to_string();
    if let Some(event) = pin {
        draft.push_str(&format!("Selected session event:\n{event}\n"));
    }
    // Keep selection context outside the strict unified-diff grammar.
    let (patch, selection) = message.split_once("\nSelected in Neovim · c to ask NOMO\n").unwrap_or((message, ""));
    for line in patch.lines() {
        draft.push_str(&clean(line));
        draft.push('\n');
    }
    draft.push_str("Requested change: ");
    if !selection.is_empty() {
        draft.push_str("Focus on the following selected lines as code context:\n");
        draft.push_str(&clean(selection));
        draft.push_str("\nInstruction: ");
    }
    draft
}

impl Review {
    pub fn cancel_requests(&mut self) {
        self.loading = None;
        self.checking = None;
    }
    pub fn show(&mut self, focus: Option<String>) {
        self.open = true;
        self.focus = focus;
        self.index = 0;
        self.loaded = None;
        self.message.clear();
    }
    pub fn receive(&mut self, d: &WireDocumentsDiffResult, app: &ClientState) {
        if self.loading.as_deref() != Some(&d.operation_id) {
            return;
        }
        self.loading = None;
        if !self.open
            || self.focus.as_ref() != Some(&d.operation_id)
            || !ops(app).any(|op| op.id == d.operation_id && op.path == d.path)
        {
            return;
        }
        let mut parts = chunks(&d.before, &d.after);
        if let Some(saved) = self.decisions.get(&d.operation_id) {
            for (p, v) in parts.iter_mut().zip(saved) {
                p.vote = *v;
            }
        }
        self.loaded = Some(Loaded {
            diff: d.clone(),
            cursor: 0,
            scroll: 0,
            max: 0,
            selected: vec![false; parts.len()],
            parts,
        });
        self.message.clear();
    }
    pub fn checked(&mut self, r: &WireDocumentContent, app: &ClientState) -> Option<String> {
        if self.checking.as_deref() != Some(&r.path) {
            return None;
        }
        self.checking = None;
        let v = self.loaded.as_ref()?;
        if !self.open
            || v.diff.path != r.path
            || !ops(app).any(|o| o.id == v.diff.operation_id && o.path == r.path)
        {
            return None;
        }
        match v.replacement(&r.content) {
            Ok(new) if new != r.content => Some(new),
            Ok(_) => {
                self.message = "No changes to save".into();
                None
            }
            Err(msg) => {
                self.message = msg.into();
                None
            }
        }
    }
    pub fn key(&mut self, k: KeyCode, app: &ClientState) -> Action {
        use KeyCode::*;
        if k == Esc {
            if self.checking.is_some() || self.loading.is_some() {
                self.focus = None;
                self.open = false;
                self.loaded = None;
                return Action::Close;
            }
            if self.loaded.take().is_none() {
                self.open = false;
                return Action::Close;
            }
            self.message.clear();
            return Action::Stay;
        }
        if self.loading.is_some() || self.checking.is_some() {
            return Action::Stay;
        }
        if k == Char('p') && self.loaded.is_none() {
            return Action::Project;
        }
        let Some(id) = self.focus.clone() else {
            return Action::Stay;
        };
        let Some(op) = ops(app).find(|o| o.id == id) else {
            return Action::Stay;
        };
        self.message.clear();
        if k == Char('u') {
            if op.recoverable == "recoverable" {
                return Action::Undo(id);
            }
            self.message = format!(
                "Whole-operation undo unavailable: {}",
                clean(&op.recoverable)
            );
            return Action::Stay;
        }
        if k == Char('t') {
            self.open = false;
            return Action::Timeline(id);
        }
        if let Some(v) = self.loaded.as_mut() {
            let last = v.parts.len().saturating_sub(1);
            match k {
                Up | Char('k') => v.scroll = v.scroll.saturating_sub(1),
                Down | Char('j') => v.scroll = (v.scroll + 1).min(v.max),
                PageUp => v.scroll = v.scroll.saturating_sub(self.step),
                PageDown => v.scroll = (v.scroll + self.step).min(v.max),
                Left | Right | Home | End => {
                    v.cursor = match k {
                        Left => v.cursor.saturating_sub(1),
                        Right => (v.cursor + 1).min(last),
                        Home => 0,
                        _ => last,
                    };
                    v.scroll = 0;
                }
                Char(' ') if !v.parts.is_empty() => v.selected[v.cursor] ^= true,
                Char('a') | Char('x') if !v.parts.is_empty() => {
                    let vote = if k == Char('a') {
                        Vote::Keep
                    } else {
                        Vote::Revert
                    };
                    let p = &mut v.parts[v.cursor];
                    p.vote = if p.vote == vote { Vote::Open } else { vote };
                    self.decisions
                        .insert(id, v.parts.iter().map(|p| p.vote).collect());
                }
                Char('v') if v.parts.iter().any(|p| p.vote == Vote::Revert) => {
                    if ops(app)
                        .find(|o| o.path == op.path)
                        .is_some_and(|o| o.id != op.id)
                    {
                        self.message = "A newer operation exists. Review the latest edit.".into();
                    } else if v.diff.before == "[does not exist]"
                        || v.diff.after == "[does not exist]"
                    {
                        self.message = "Create/delete: u previews whole-operation undo.".into();
                    } else {
                        return Action::Check(op.path.clone());
                    }
                }
                Char('c') if !v.parts.is_empty() => {
                    let mut draft = format!(
                        "Review the following managed document change. Preserve unrelated edits.\nFile: {}\nOperation: {}  {}\n",
                        clean(&op.path),clean(&id),clean(&op.at)
                    );
                    if let Some(event) = &self.pinned {
                        draft.push_str(&format!("Selected session event:\n{event}\n"));
                    }
                    let any = v.selected.iter().any(|x| *x);
                    for (i, p) in v.parts.iter().enumerate() {
                        let include = if any { v.selected[i] } else { i == v.cursor };
                        if include {
                            draft.push_str(&format!(
                                "Hunk {}\n{}\n",
                                i + 1,
                                p.lines()
                                    .iter()
                                    .map(|line| clean(line))
                                    .collect::<Vec<_>>()
                                    .join("\n")
                            ));
                        }
                    }
                    draft.push_str("Requested change: ");
                    return Action::Draft(draft);
                }
                _ => {}
            }
        } else {
            let last = ops(app).count().saturating_sub(1);
            match k {
                Enter => return Action::Fetch(id),
                Up | Char('k') | Down | Char('j') | PageUp | PageDown | Home | End => {
                    self.index = match k {
                        Home => 0,
                        End => last,
                        Up | Char('k') => self.index.saturating_sub(1),
                        PageUp => self.index.saturating_sub(self.step),
                        PageDown => (self.index + self.step).min(last),
                        _ => (self.index + 1).min(last),
                    };
                    self.focus = ops(app).nth(self.index).map(|op| op.id.clone());
                }
                _ => {}
            }
        }
        Action::Stay
    }
    pub fn paint(
        &mut self,
        frame: &mut [FrameRow],
        cols: usize,
        s: &Symbols,
        t: UiTheme,
        app: &ClientState,
    ) {
        // The list and the detail have different heights. Clear the previous overlay first.
        if cols > 0 {
            frame.fill(FrameRow::plain(" ".repeat(cols)));
        }
        if cols < 34 || frame.len() < 12 {
            if let Some(row) = frame.first_mut() {
                *row = FrameRow::plain(pad("Review   Esc back", cols, s));
            }
            return;
        }
        let w = (cols - 6).min(134);
        let h = (frame.len() - 2).min(56);
        let c = PanelChrome::new(w, s, t);
        let files: Vec<_> = ops(app).collect();
        if let Some(i) = files
            .iter()
            .position(|o| Some(&o.id) == self.focus.as_ref())
        {
            self.index = i
        } else {
            if self.focus.is_some() {
                self.message = "Operation expired. Select an available edit.".into();
            }
            self.index = 0;
            self.loaded = None;
            self.focus = files.first().map(|o| o.id.clone());
        }
        let icon = if s.ascii { ">" } else { "◈" };
        let total = files
            .iter()
            .map(|o| &o.path)
            .collect::<std::collections::BTreeSet<_>>()
            .len();
        let mut rows = vec![
            c.top("", ""),
            c.row_styled(&[
                (
                    &format!(" {icon} REVIEW  "),
                    t.styled(Tone::Accent, ratatui::style::Modifier::BOLD),
                ),
                (
                    &format!("{total} files   {} operations", files.len()),
                    t.style(Tone::Info),
                ),
                (
                    if self.pinned.is_some() {
                        "   + event pinned"
                    } else {
                        ""
                    },
                    t.style(Tone::Warning),
                ),
            ]),
            c.divider(),
        ];
        let body = h - 7;
        self.step = body;
        let mut hints = if w >= 72 {
            " Enter full diff   p project changes   t Timeline   u undo preview   Esc"
        } else {
            " Enter diff  p project  t time  Esc"
        };
        if let Some(v) = &mut self.loaded {
            let keep = v.parts.iter().filter(|p| p.vote == Vote::Keep).count();
            let revert = v.parts.iter().filter(|p| p.vote == Vote::Revert).count();
            let picked = v.selected.iter().filter(|b| **b).count();
            rows.push(c.plain(
                &format!(
                    " {}   {keep} kept   {revert} revert   {picked} pinned",
                    clean(&v.diff.path)
                ),
                Tone::Info,
            ));
            let mut lines = Vec::new();
            if let Some(part) = v.parts.get(v.cursor) {
                let meter = if s.ascii { "#" } else { "▰" };
                let mut strip = vec![(" ", t.style(Tone::Fg))];
                let cells = w.saturating_sub(19);
                let start = v
                    .cursor
                    .saturating_sub(cells / 2)
                    .min(v.parts.len().saturating_sub(cells));
                for (i, p) in v.parts.iter().enumerate().skip(start).take(cells) {
                    let tone = match p.vote {
                        Vote::Keep => Tone::Success,
                        Vote::Revert => Tone::Error,
                        Vote::Open => Tone::Muted,
                    };
                    strip.push((
                        if i == v.cursor {
                            if s.ascii {
                                "@"
                            } else {
                                "◆"
                            }
                        } else if v.selected[i] {
                            "*"
                        } else {
                            meter
                        },
                        t.style(if i == v.cursor { Tone::Accent } else { tone }),
                    ));
                }
                let pos = format!("   {}/{} hunks", v.cursor + 1, v.parts.len());
                strip.push((&pos, t.style(Tone::Info)));
                rows.push(c.row_styled(&strip));
                let vote = match part.vote {
                    Vote::Open => "OPEN",
                    Vote::Keep => "KEEP",
                    Vote::Revert => "REVERT",
                };
                rows.push(c.row_styled(&[
                    (&format!(" {vote}   "), t.style(Tone::Accent)),
                    (&format!("+{}  ", part.new.len()), t.style(Tone::Success)),
                    (&format!("-{}  ", part.old.len()), t.style(Tone::Error)),
                    (
                        &format!(
                            "line {}   {}",
                            part.start + 1,
                            if v.selected[v.cursor] { "PINNED" } else { "" }
                        ),
                        t.style(Tone::Warning),
                    ),
                ]));
                // Keep nearby unchanged lines visible without including them in the reversal.
                let after: Vec<_> = v.diff.after.split('\n').collect();
                let end = part.start + part.new.len();
                let previous = v
                    .cursor
                    .checked_sub(1)
                    .map_or(0, |i| v.parts[i].start + v.parts[i].new.len());
                let next = v.parts.get(v.cursor + 1).map_or(after.len(), |p| p.start);
                let mut visible = vec![];
                for (n, line) in after
                    .iter()
                    .enumerate()
                    .take(part.start)
                    .skip(part.start.saturating_sub(3).max(previous))
                {
                    visible.push(format!(" {:>5}  {}", n + 1, line));
                }
                visible.extend(part.lines().into_iter().skip(1));
                for (n, line) in after.iter().enumerate().take((end + 3).min(next)).skip(end) {
                    visible.push(format!(" {:>5}  {}", n + 1, line));
                }
                for row in visible {
                    let tone = match row.as_bytes().first() {
                        Some(b'+') => Tone::Success,
                        Some(b'-') => Tone::Error,
                        _ => Tone::Info,
                    };
                    for line in wrap_cells(&clean(&row), w - 3, s) {
                        lines.push((line, tone));
                    }
                }
            } else {
                lines.push(("No line changes".into(), Tone::Muted));
            }
            let room = (h - 3).saturating_sub(rows.len());
            v.max = lines.len().saturating_sub(room);
            v.scroll = v.scroll.min(v.max);
            for (line, tone) in lines.into_iter().skip(v.scroll).take(room) {
                rows.push(c.plain(&format!("  {line}"), tone));
            }
            hints = " Left/Right hunk   a keep   x reject   Space pin   c compose   v preview revert   t Timeline   Esc list";
            if w < 104 {
                hints = " < > hunk   a keep   x reject   Space pin   c draft   v revert   Esc";
            }
            if w < 68 {
                hints = " a keep  x reject  c draft  v revert  Esc";
            }
        } else {
            rows.push(c.plain(
                "    Added  Removed   Activity      Operation   Managed path",
                Tone::Info,
            ));
            let start = self
                .index
                .saturating_sub(body / 2)
                .min(files.len().saturating_sub(body));
            if files.is_empty() {
                rows.push(c.plain(
                    " No managed workspace changes recorded for this session.",
                    Tone::Muted,
                ));
            }
            for (i, op) in files.iter().enumerate().skip(start).take(body) {
                let active = i == self.index;
                let marker = if active { icon } else { " " };
                let mut count = String::from("        ?        ");
                let mut meter = String::new();
                if let Some(diff) = op.diff.as_ref().filter(|_| op.diff_truncated != Some(true)) {
                    let (a, b) = diff_stats(diff);
                    count = format!(" +{a:<6} -{b:<6}");
                    if a + b > 0 {
                        let n = (a * 10).div_ceil(a + b);
                        meter = format!(
                            "{}{}",
                            if s.ascii { "+" } else { "▰" }.repeat(n),
                            if s.ascii { "-" } else { "▱" }.repeat(10 - n)
                        );
                    }
                }
                let votes = self.decisions.get(&op.id);
                let badge = if votes.is_some_and(|v| v.contains(&Vote::Revert)) {
                    "REJECT"
                } else if votes.is_some_and(|v| !v.is_empty() && v.iter().all(|x| *x == Vote::Keep))
                {
                    "KEPT"
                } else {
                    &op.kind
                };
                let path = clean(&op.path);
                let label = if w >= 65 {
                    format!("{count} {meter:10}    {badge:<10}  {path}")
                } else {
                    format!("{badge:<8} {path}")
                };
                rows.push(c.row_styled(&[
                    (&format!(" {marker} "), t.style(Tone::Accent)),
                    (
                        &label,
                        if active {
                            t.styled(Tone::Accent, ratatui::style::Modifier::BOLD)
                        } else {
                            t.style(Tone::Fg)
                        },
                    ),
                ]));
            }
        }
        let h = (rows.len() + 3).clamp(h.min(13), h);
        while rows.len() < h - 3 {
            rows.push(c.blank());
        }
        rows.push(c.divider());
        let status = if self.loading.is_some() {
            " Loading full diff..."
        } else if self.checking.is_some() {
            " Checking revision..."
        } else if !self.message.is_empty() {
            &self.message
        } else {
            hints
        };
        rows.push(c.plain(&clean(status), Tone::Info));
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
mod tests {
    use super::*;
    fn loaded(before: &str, after: &str) -> Loaded {
        let parts = chunks(before, after);
        Loaded {
            diff: WireDocumentsDiffResult {
                operation_id: "op".into(),
                path: "a.rs".into(),
                kind: "write".into(),
                before: before.into(),
                after: after.into(),
            },
            cursor: 0,
            scroll: 0,
            max: 0,
            selected: vec![false; parts.len()],
            parts,
        }
    }
    #[test]
    fn selective_revert_preserves_unrelated_changes_and_exact_endings() {
        let mut v = loaded("old\r\nkeep\r\nlast\n", "new\r\nkeep\r\nlast2\n");
        assert_eq!(v.parts.len(), 2);
        v.parts[0].vote = Vote::Revert;
        assert_eq!(
            v.replacement(&v.diff.after).unwrap(),
            "old\r\nkeep\r\nlast2\n"
        );
        assert!(v.replacement("drift").is_err());
        assert!(loaded("[does not exist]", "file")
            .replacement("file")
            .is_err());
    }
    #[test]
    fn reverting_all_reconstructs_both_insertion_and_removal_boundaries() {
        for old in ["", "a", "a\n", "\na", "a\na\nb", "x\ny\nz", "中\n\n💡\n"] {
            for new in ["", "a", "a\n", "\na", "a\na\nb", "x\ny\nz", "中\n\n💡\n"] {
                let mut v = loaded(old, new);
                for part in &mut v.parts {
                    part.vote = Vote::Revert;
                }
                assert_eq!(v.replacement(new).unwrap(), old);
            }
        }
    }
}

#[cfg(test)]
mod interaction {
    use super::*;
    use KeyCode::*;

    #[test]
    fn project_feedback_preserves_draft_and_refuses_overflow_atomically() {
        let mut composer = None;
        let change = project_prompt("write  a.rs\n-old\n+new", Some("#4 build failed"));
        compose(&mut composer, "keep this", &change).unwrap();
        let original = composer.as_ref().unwrap().text.clone();
        assert!(original.starts_with("keep this\n\nReview"));
        assert!(original.contains("#4 build failed") && original.contains("-old\n+new"));
        assert!(compose(&mut composer, "", &"🍎".repeat(16000)).is_err());
        assert_eq!(composer.unwrap().text, original);
        let mut cmd = None;
        assert!(compose(&mut cmd, "/undo", &change).is_err());
        assert!(cmd.is_none());
    }
    #[test]
    fn empty_review_stays_inside_resized_terminal_and_shows_project_route() {
        let app = ClientState::new();
        let mut review = Review::default();
        review.show(None);
        for (width, height) in [(12, 5), (34, 12), (64, 20), (112, 34), (180, 62)] {
            for ascii in [true, false] {
                let mut s = symbols_from_env();
                s.ascii = ascii;
                let mut frame = vec![FrameRow::plain(" ".repeat(width)); height];
                review.paint(&mut frame, width, &s, UiTheme::default(), &app);
                assert!(frame.iter().all(|r| visible_len(&r.text) <= width));
                if width >= 80 {
                    assert!(frame.iter().any(|r| r.text.contains("project changes")));
                }
            }
        }
        assert!(matches!(review.key(Char('p'), &app), Action::Project));
    }
    #[test]
    fn review_correlates_operations_and_scopes_drafts_and_edits() {
        let mut app = ClientState::new();
        app.session_id = "s".into();
        app.documents_panel=Some(serde_json::from_value(serde_json::json!({
            "sessionId":"s","workspace":"w","files":[],"operations":[
                {"id":"op-1","path":"src/a.rs","kind":"write","at":"2026-01-01T10:03:00Z","digestShort":"abcd","recoverable":"recoverable"}
            ]
        })).unwrap());
        let mut review = Review::default();
        review.show(Some("op-1".into()));
        let mut d = WireDocumentsDiffResult {
            operation_id: "other".into(),
            path: "src/a.rs".into(),
            kind: "write".into(),
            before: "first\nkeep\nold".into(),
            after: "second\nkeep\nnew".into(),
        };
        review.loading = review.focus.clone();
        review.receive(&d, &app);
        assert!(review.loaded.is_none());
        d.operation_id = "op-1".into();
        review.receive(&d, &app);
        review.pinned = Some("#12 tests failed".into());
        review.key(Char(' '), &app);
        review.key(Char('x'), &app);
        review.key(Right, &app);
        review.key(Char('a'), &app);
        let Action::Draft(draft) = review.key(Char('c'), &app) else {
            panic!()
        };
        assert!(
            draft.contains("tests failed") && draft.contains("+second") && !draft.contains("+new")
        );
        let Action::Check(path) = review.key(Char('v'), &app) else {
            panic!()
        };
        review.checking = Some(path.clone());
        let result = WireDocumentContent {
            path,
            content: d.after.clone(),
            revision: "r".into(),
        };
        assert_eq!(
            review.checked(&result, &app).as_deref(),
            Some("first\nkeep\nnew")
        );
        app.session_id = "other".into();
        review.checking = Some(result.path.clone());
        assert!(review.checked(&result, &app).is_none());
        assert!(matches!(review.key(Char('u'), &app), Action::Stay));
    }
}
