//! Transcript search over the retained in-memory window.
//!
//! Boundary honesty: search covers only rows the client currently retains
//! (the 2000-row window plus whatever transcript.page already pulled in).
//! Notices always say `retained window` so the operator sees the boundary.
//! Matching is case-insensitive substring over event text; rows the renderer
//! treats as non-content (empty/whitespace text) are skipped identically.

use crate::state::TranscriptRow;

/// Sequence numbers of rows matching `query`, case-insensitive substring
/// over row text, oldest first. Seqs rather than indices: the transcript
/// window shifts under paging, cap drops and streaming, and an index
/// captured at search time would silently point at a different row minutes
/// later - a stale jump is worse than an honest miss.
pub fn find_matches<'a>(
    rows: impl IntoIterator<Item = &'a TranscriptRow>,
    query: &str,
) -> Vec<u64> {
    let needle = query.to_lowercase();
    if needle.is_empty() {
        return Vec::new();
    }
    rows.into_iter()
        .filter(|row| !row.text.trim().is_empty() && row.text.to_lowercase().contains(&needle))
        .map(|row| row.seq)
        .collect()
}

/// Active search state. `input_open` distinguishes the editing phase from
/// the navigation phase: after Enter the input closes but the search stays
/// active for n/N jumping until Esc or an empty query clears it.
pub struct Search {
    pub query: String,
    /// Sequence numbers in the retained transcript, oldest first. Rows
    /// that fell out of the window simply fail to resolve on jump.
    pub matches: Vec<u64>,
    /// Position within `matches` of the most recently jumped-to match.
    pub current: usize,
}

impl Search {
    /// Run a fresh query; returns the state plus a human notice. First match
    /// means the OLDEST match, per the TypeScript /find semantics.
    pub fn run<'a>(
        rows: impl IntoIterator<Item = &'a TranscriptRow>,
        query: &str,
    ) -> (Option<Self>, String) {
        if query.trim().is_empty() {
            return (None, "search cleared".to_string());
        }
        let matches = find_matches(rows, query);
        if matches.is_empty() {
            return (None, format!("no matches for '{query}' in retained window"));
        }
        let count = matches.len();
        (
            Some(Self {
                query: query.to_string(),
                matches,
                current: 0,
            }),
            format!(
                "{count} match{} for '{query}' in retained window",
                if count == 1 { "" } else { "es" }
            ),
        )
    }

    /// Folded cards cannot own a jump. Keep the query active even if all hits
    /// vanish: Esc still clears search, and a reveal restores those hits.
    pub fn refilter<'a>(&mut self, rows: impl Iterator<Item = &'a TranscriptRow>) {
        let target = self.target_seq();
        self.matches = find_matches(rows, &self.query);
        self.current = target
            .and_then(|seq| self.matches.iter().position(|&n| n >= seq))
            .unwrap_or(0);
    }

    pub fn describe(&self) -> String {
        if self.matches.is_empty() {
            return "no visible matches in retained window".to_string();
        }
        format!(
            "match {}/{} for '{}'",
            self.current + 1,
            self.matches.len(),
            self.query
        )
    }

    pub fn target_seq(&self) -> Option<u64> {
        self.matches.get(self.current).copied()
    }

    /// Advance to the next NEWER match, wrapping at the tail.
    pub fn next(&mut self) {
        if !self.matches.is_empty() {
            self.current = (self.current + 1) % self.matches.len();
        }
    }

    /// Step to the previous OLDER match, wrapping at the oldest.
    pub fn previous(&mut self) {
        if !self.matches.is_empty() {
            self.current = if self.current == 0 {
                self.matches.len() - 1
            } else {
                self.current - 1
            };
        }
    }
}

/// Convert a bottom-relative scroll offset for placing `line` (an index into
/// the wrapped transcript lines) at the top of the viewport.
pub fn scroll_to_line(total_lines: usize, budget: usize, line: usize) -> usize {
    let max_scroll = total_lines.saturating_sub(budget);
    (total_lines.saturating_sub(budget + line)).min(max_scroll)
}
