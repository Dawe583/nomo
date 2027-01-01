//! Read-only diff. Keep source lines intact and reflow only on resize.
use crate::{
    rail::sanitize_text,
    render::*,
    theme::{Tone, UiTheme},
};
use crossterm::event::KeyCode;

pub struct Reader {
    title: String,
    source: Vec<String>,
    rows: Vec<(String, Tone)>,
    width: usize,
    offset: usize,
    page: usize,
    stats: String,
    pending: Option<std::thread::JoinHandle<Result<String, String>>>,
}
impl Reader {
    pub fn new(title: String, source: Vec<String>) -> Self {
        Self {
            title,
            source,
            rows: Vec::new(),
            width: 0,
            offset: 0,
            page: 1,
            stats: String::new(),
            pending: None,
        }
    }
    pub fn github(number: u64) -> Self {
        let mut reader = Self::new(
            format!("GitHub  /  PR #{number}"),
            vec!["Loading diff…".into()],
        );
        reader.pending = Some(std::thread::spawn(move || crate::orbit::pull_diff(number)));
        reader
    }
    pub fn ready(&mut self) -> bool {
        if !self.pending.as_ref().is_some_and(|job| job.is_finished()) {
            return false;
        }
        let result = self
            .pending
            .take()
            .unwrap()
            .join()
            .unwrap_or_else(|_| Err("Diff worker stopped".into()));
        self.source = match result {
            Ok(text) if text.is_empty() => vec!["Empty diff".into()],
            Ok(text) => text.lines().map(str::to_owned).collect(),
            Err(reason) => vec![reason],
        };
        self.width = 0;
        true
    }
    pub fn key(&mut self, k: KeyCode) -> bool {
        use KeyCode::*;
        let max = self.rows.len().saturating_sub(self.page);
        self.offset = match k {
            Esc | Char('q') => return true,
            Home => 0,
            End => max,
            PageUp => self.offset.saturating_sub(self.page),
            PageDown => (self.offset + self.page).min(max),
            Up | Char('k') => self.offset.saturating_sub(1),
            Down | Char('j') => (self.offset + 1).min(max),
            _ => self.offset,
        };
        false
    }
    pub fn paint(&mut self, frame: &mut [FrameRow], cols: usize, s: &Symbols, t: UiTheme) {
        if cols < 14 || frame.len() < 6 {
            frame.fill(FrameRow::plain(String::new()));
            if let Some(row) = frame.first_mut() {
                *row = FrameRow::plain(fit("Resize / Esc", cols, s));
            }
            return;
        }
        let w = cols - 4;
        if self.width != w {
            self.rows.clear();
            let (mut adds, mut dels) = (0, 0);
            for line in &self.source {
                match line.as_bytes().first() {
                    Some(b'+') if !line.starts_with("+++ ") => adds += 1,
                    Some(b'-') if !line.starts_with("--- ") => dels += 1,
                    _ => {}
                }
                let tone = match line.chars().next() {
                    Some('+') => Tone::Success,
                    Some('-') => Tone::Error,
                    Some('@') => Tone::Info,
                    _ if line.starts_with("diff --git") => Tone::Accent,
                    _ => Tone::Fg,
                };
                let clean = sanitize_text(&line.replace('\t', "    "));
                self.rows
                    .extend(wrap_cells(&clean, w - 2, s).into_iter().map(|p| (p, tone)));
            }
            self.stats = format!("+{adds}  -{dels}");
            self.width = w;
        }
        self.page = frame.len() - 4;
        self.offset = self.offset.min(self.rows.len().saturating_sub(self.page));
        let c = PanelChrome::new(w, s, t);
        let progress = format!(
            "{}   {}/{}",
            self.stats,
            (self.offset + self.page).min(self.rows.len()),
            self.rows.len()
        );
        let title = fit(
            &sanitize_text(&self.title),
            w.saturating_sub(progress.len() + 3),
            s,
        );
        let mut out = vec![
            c.top("", ""),
            c.plain(&format!(" {title}  {progress}"), Tone::Accent),
        ];
        for (text, tone) in self.rows.iter().skip(self.offset).take(self.page) {
            out.push(c.plain(&format!(" {text}"), *tone))
        }
        out.resize(frame.len() - 2, c.blank());
        out.push(c.plain(
            " Esc back    PgUp/PgDn page    Home/End    j/k line",
            Tone::Info,
        ));
        out.push(c.bottom());
        frame.fill(FrameRow::plain(" ".repeat(cols)));
        splice_panel_styled(frame, cols, out, w + 2, 1, 0, s);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn full_review_reaches_long_unicode_tail() {
        let text = format!("{}TAIL", "ř".repeat(20000));
        let v = build_diff_view("", &format!("{}{}", "new\n".repeat(550), text));
        let mut r = Reader::new(
            "Patch".into(),
            v.hunks.into_iter().flat_map(|h| h.rows).collect(),
        );
        let mut frame = vec![FrameRow::plain(String::new()); 22];
        r.paint(&mut frame, 67, &UNICODE_SYMBOLS, UiTheme::default());
        assert!(r.rows.len() > 550);
        r.key(KeyCode::End);
        r.paint(&mut frame, 67, &UNICODE_SYMBOLS, UiTheme::default());
        assert!(frame.iter().any(|r| r.text.contains("TAIL")));
        assert!(frame.iter().all(|r| visible_len(&r.text) <= 67));
        r.key(KeyCode::Home);
        assert_eq!(r.offset, 0);
    }
}
