//! Read-only navigation over the server's verification snapshot.
use crate::{
    render::*,
    slash,
    state::ClientState,
    theme::{Tone, UiTheme},
};
use crossterm::event::KeyCode;
use ratatui::style::Modifier;

#[derive(Default)]
pub struct Ledger {
    cursor: usize,
    detail: Option<String>,
    report: bool,
    scroll: usize,
    page: usize,
    max: usize,
    hits: Vec<(usize, usize)>,
    bounds: std::ops::Range<usize>,
}

fn verdict(value: &str) -> Tone {
    match value {
        "verified" => Tone::Success,
        "corrupt" => Tone::Error,
        "unverified" => Tone::Warning,
        _ => Tone::Muted,
    }
}

impl Ledger {
    pub fn key(&mut self, key: KeyCode, app: &ClientState) -> bool {
        use KeyCode::*;
        let chains = app.ledger_chains.as_deref().unwrap_or_default();
        let reading = self.detail.is_some() || self.report;
        let (at, last) = if reading {
            (&mut self.scroll, self.max)
        } else {
            (&mut self.cursor, chains.len().saturating_sub(1))
        };
        match key {
            Esc | Left if reading => {
                self.detail = None;
                self.report = false;
                self.scroll = 0;
            }
            Esc | Char('l') => return true,
            Tab | BackTab => {
                self.report = !self.report;
                self.detail = None;
                self.scroll = 0;
            }
            Enter | Right if !reading => {
                self.detail = chains.get(self.cursor).map(|c| c.workspace.clone());
                self.scroll = 0;
            }
            Home => *at = 0,
            End => *at = last,
            Up | Char('k') => *at = at.saturating_sub(1),
            Down | Char('j') => *at = at.saturating_add(1).min(last),
            PageUp => *at = at.saturating_sub(self.page),
            PageDown => *at = at.saturating_add(self.page).min(last),
            _ => {}
        }
        false
    }

    pub fn click(&mut self, x: usize, y: usize, app: &ClientState) {
        if self.bounds.contains(&x) {
            if let Some(&(_, i)) = self.hits.iter().find(|(row, _)| *row == y) {
                self.cursor = i;
                self.key(KeyCode::Enter, app);
            }
        }
    }

    pub fn paint(
        &mut self,
        frame: &mut [FrameRow],
        cols: usize,
        s: &Symbols,
        t: UiTheme,
        app: &ClientState,
    ) {
        self.hits.clear();
        let h = frame.len().saturating_sub(2);
        if cols < 30 || h < 8 {
            if let Some(row) = frame.first_mut() {
                *row = FrameRow::plain(pad("Ledger  Esc back", cols, s));
            }
            return;
        }
        let w = (cols - 6).min(116);
        let c = PanelChrome::new(w, s, t);
        let left = (cols - w - 2) / 2;
        self.bounds = left + 1..left + w + 1;
        let chains = app.ledger_chains.as_deref().unwrap_or_default();
        self.cursor = self.cursor.min(chains.len().saturating_sub(1));
        let reading = self.detail.is_some() || self.report;
        let mark = if s.ascii {
            "#"
        } else if crate::preferences::nerd() {
            ""
        } else {
            "◈"
        };
        let title = if w < 32 {
            if self.report {
                "Verification"
            } else if reading {
                "Inspector"
            } else {
                "Integrity"
            }
        } else if self.report {
            "Verification report"
        } else if reading {
            "Chain inspector"
        } else {
            "Workspace integrity"
        };
        let mut rows = vec![
            c.top("", ""),
            c.row_styled(&[
                (
                    &format!(" {mark} LEDGER  "),
                    t.styled(Tone::Accent, Modifier::BOLD),
                ),
                (title, t.style(Tone::Info)),
            ]),
            c.divider(),
        ];
        let body = h - 6;
        let mut details = Vec::<(String, Tone)>::new();
        let mut add = |line: String, tone: Tone| {
            for part in wrap_cells(&line, w - 2, s) {
                details.push((part, tone));
            }
        };
        if let Some(id) = &self.detail {
            if let Some(chain) = chains.iter().find(|chain| &chain.workspace == id) {
                add(format!("Workspace  {id}"), Tone::Info);
                add(
                    format!(
                        "{} entries   {} verified   {} corrupt   {} unverified",
                        chain.entries, chain.verified, chain.corrupt, chain.unverified
                    ),
                    Tone::Fg,
                );
                if let Some(reason) = &chain.key_error {
                    add(format!("Key unresolved  {reason}"), Tone::Warning);
                }
                if let Some(seq) = chain.head_seq {
                    add(format!("Head  #{seq}   {}", chain.head), Tone::Info);
                }
                add(
                    format!(
                        "{} of {} records supplied",
                        chain.records.len(),
                        chain.entries
                    ),
                    Tone::Muted,
                );
                for r in &chain.records {
                    add(
                        format!("#{}   {}   {}", r.seq, r.status, r.id),
                        verdict(&r.status),
                    );
                    add(format!("Hash  {}", r.hash), Tone::Fg);
                    if let Some(reason) = &r.reason {
                        add(format!("Reason  {reason}"), Tone::Warning);
                    }
                }
            } else {
                add("Workspace no longer reported".into(), Tone::Warning);
            }
        } else if self.report || chains.is_empty() {
            for line in slash::ledger_panel_lines(app).into_iter().skip(2) {
                for part in wrap_words(&line, w - 2, s) {
                    add(part, Tone::Fg);
                }
            }
        } else {
            let sum = |f: fn(&crate::protocol::WireLedgerChain) -> u64| {
                chains.iter().map(|chain| f(chain) as u128).sum::<u128>()
            };
            let total = sum(|a| a.entries);
            let good = sum(|a| a.verified);
            let bad = sum(|a| a.corrupt);
            let pending = sum(|a| a.unverified);
            let keys = chains.iter().filter(|a| a.key_error.is_some()).count();
            let tall = body >= 8;
            if tall {
                let metrics = [
                    ("Entries", total, Tone::Fg),
                    ("Verified", good, Tone::Success),
                    ("Corrupt", bad, Tone::Error),
                    ("Unverified", pending, Tone::Warning),
                ];
                let per = if w >= 56 { 4 } else { 2 };
                for group in metrics.chunks(per) {
                    let cells: Vec<_> = group
                        .iter()
                        .map(|(name, n, tone)| {
                            (
                                pad(&format!(" {name} {n}"), w / per, s),
                                t.styled(*tone, Modifier::BOLD),
                            )
                        })
                        .collect();
                    rows.push(
                        c.row_styled(
                            &cells
                                .iter()
                                .map(|(v, st)| (v.as_str(), *st))
                                .collect::<Vec<_>>(),
                        ),
                    );
                }
                if total > 0 {
                    let len = w - 10;
                    let lit = (good.min(total) * len as u128 / total) as usize;
                    let pct = good * 100 / total;
                    rows.push(c.row_styled(&[
                        (" ", t.style(Tone::Muted)),
                        (
                            &(if s.ascii { "#" } else { "━" }).repeat(lit),
                            t.style(Tone::Success),
                        ),
                        (
                            &(if s.ascii { "-" } else { "─" }).repeat(len - lit),
                            t.style(Tone::Rule),
                        ),
                        (&format!(" {pct:>3}%"), t.style(Tone::Fg)),
                    ]));
                }
                rows.push(c.divider());
            }
            rows.push(c.plain(
                &format!(" {} chains   {} key errors", chains.len(), keys),
                if keys > 0 { Tone::Warning } else { Tone::Info },
            ));
            let available = h - rows.len() - 3;
            let stride = if available >= 9 {
                3
            } else if available >= 4 {
                2
            } else {
                1
            };
            self.page = (available / stride).max(1);
            let start = self
                .cursor
                .saturating_sub(self.page / 2)
                .min(chains.len().saturating_sub(self.page));
            for (i, a) in chains.iter().enumerate().skip(start).take(self.page) {
                let (badge, tone) = if a.key_error.is_some() {
                    ("KEY ERROR", Tone::Warning)
                } else if a.corrupt > 0 {
                    ("CORRUPT", Tone::Error)
                } else if a.unverified > 0 || a.verified != a.entries {
                    ("UNVERIFIED", Tone::Warning)
                } else if a.entries == 0 {
                    ("EMPTY", Tone::Muted)
                } else {
                    ("VERIFIED", Tone::Success)
                };
                let selected = i == self.cursor;
                let prefix = match (selected, s.ascii) {
                    (true, true) => " > ",
                    (true, false) => " ▸ ",
                    (false, false) => " ◇ ",
                    _ => "   ",
                };
                let label = pad(&a.workspace, w - 15, s);
                let style = if selected {
                    t.styled(Tone::Accent, Modifier::BOLD | Modifier::UNDERLINED)
                } else {
                    t.style(Tone::Fg)
                };
                let first = rows.len();
                rows.push(c.row_styled(&[
                    (prefix, style),
                    (&label, style),
                    (&format!("{badge:>11}"), t.styled(tone, Modifier::BOLD)),
                ]));
                if stride >= 2 {
                    let mut line = vec![
                        ("   ".to_string(), t.style(Tone::Muted)),
                        (
                            format!("{}/{} verified  ", a.verified, a.entries),
                            t.style(Tone::Muted),
                        ),
                    ];
                    let room = w.saturating_sub(line[1].0.len() + 5);
                    for r in a.records.iter().rev().take(room).rev() {
                        line.push((
                            match r.status.as_str() {
                                "verified" => {
                                    if s.ascii {
                                        "+"
                                    } else {
                                        "◆"
                                    }
                                }
                                "corrupt" => {
                                    if s.ascii {
                                        "!"
                                    } else {
                                        "×"
                                    }
                                }
                                _ => {
                                    if s.ascii {
                                        "?"
                                    } else {
                                        "○"
                                    }
                                }
                            }
                            .into(),
                            t.style(verdict(&r.status)),
                        ));
                    }
                    rows.push(
                        c.row_styled(
                            &line
                                .iter()
                                .map(|(v, st)| (v.as_str(), *st))
                                .collect::<Vec<_>>(),
                        ),
                    );
                }
                if stride == 3 {
                    let head = match (&a.key_error, a.head_seq) {
                        (Some(error), _) => format!("Key unresolved  {error}"),
                        (_, Some(seq)) => format!("Head #{seq}   {}", a.head),
                        _ => "No head reported".into(),
                    };
                    rows.push(c.plain(&format!("   {}", fit(&head, w - 4, s)), Tone::Muted));
                }
                for y in first..rows.len() {
                    self.hits.push((y, i));
                }
            }
            let free = h.saturating_sub(rows.len() + 3);
            if free >= 4 && w >= 48 {
                let active = &chains[self.cursor];
                rows.push(c.divider());
                rows.push(c.plain(
                    &format!(
                        "  Recent records    {} supplied / {} entries",
                        active.records.len(),
                        active.entries
                    ),
                    Tone::Info,
                ));
                if active.records.is_empty() {
                    rows.push(c.plain("  No records in this snapshot", Tone::Muted));
                }
                for record in active.records.iter().rev().take(free - 2) {
                    let seq = format!("  #{:<7} ", record.seq);
                    let status = format!("{:<12}", record.status);
                    let room = w.saturating_sub(seq.len() + status.len() + 3);
                    let reason = record.reason.as_deref().unwrap_or("");
                    let text = if reason.is_empty() {
                        fit(&record.hash, room, s)
                    } else {
                        fit(reason, room, s)
                    };
                    rows.push(c.row_styled(&[
                        (&seq, t.style(Tone::Muted)),
                        (&status, t.style(verdict(&record.status))),
                        (&text, t.style(Tone::Fg)),
                    ]));
                }
            }
        }
        if reading || chains.is_empty() {
            self.page = body;
            self.max = details.len().saturating_sub(body);
            self.scroll = self.scroll.min(self.max);
            for (line, tone) in details.iter().skip(self.scroll).take(body) {
                rows.push(c.plain(&format!(" {line}"), *tone));
            }
        }
        let pos = if reading {
            format!(
                "{}/{}",
                (self.scroll + body).min(details.len()),
                details.len()
            )
        } else {
            format!("{}/{}", (self.cursor + 1).min(chains.len()), chains.len())
        };
        let nav = if chains.is_empty() && !reading {
            "Esc  Back"
        } else if reading {
            "PgUp/Dn  Esc back"
        } else if w >= 68 {
            "Up/Down  Move   Enter  Inspect   Tab  Report   Esc  Back"
        } else {
            "Enter  Tab  Esc"
        };
        rows.push(c.divider());
        rows.push(c.plain(&format!(" {nav}  {pos}"), Tone::Info));
        rows.push(c.bottom());
        let top = (h - rows.len()) / 2;
        for (y, _) in &mut self.hits {
            *y += top;
        }
        splice_panel_styled(frame, cols, rows, w + 2, left, top, s);
    }
}
