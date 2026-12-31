//! A single projection for settings keyboard navigation, hit testing and paint.
use crate::{
    render::*,
    slash,
    state::ClientState,
    theme::{ColorTheme, Tone, UiTheme},
};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::style::Modifier;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Profile,
    Reviewer,
    Theme,
    Motion,
    Icons,
}
use Field::*;
struct Item {
    field: Field,
    name: String,
    value: String,
    hint: String,
    active: bool,
}
#[derive(Default)]
pub struct Menu {
    field: Option<Field>,
    cursor: usize,
    query: String,
    parent: Option<(usize, String)>,
    hits: Vec<(usize, usize)>,
    left: usize,
    right: usize,
}
pub struct View<'a> {
    pub app: &'a ClientState,
    pub theme: UiTheme,
    pub motion: bool,
    pub symbols: &'a Symbols,
}
impl View<'_> {
    fn items(&self, field: Option<Field>, query: &str) -> Vec<Item> {
        let mut items = Vec::new();
        let mut add = |id: Field, label: &str, value: &str, hint: &str, options: Vec<String>| {
            if field.is_none() {
                items.push(Item {
                    field: id,
                    name: label.into(),
                    value: if value.is_empty() {
                        "Conversation model".into()
                    } else {
                        value.into()
                    },
                    hint: hint.into(),
                    active: false,
                });
            } else if field == Some(id) {
                for (i, key) in options.into_iter().enumerate() {
                    let help = match id {
                        Profile => [
                            "Minimal limits · features off",
                            "Balanced · review on, web off",
                            "Extended limits · web on",
                            "Web and session search on",
                            "Most limits at maximum · all features",
                            "All limits at maximum · all features",
                        ][i],
                        Icons if key == "Nerd Font" => "Requires a Nerd Font in your terminal",
                        _ => hint,
                    };
                    items.push(Item {
                        field: id,
                        name: if key.is_empty() {
                            "Conversation model".into()
                        } else {
                            key.clone()
                        },
                        active: key == value,
                        value: key,
                        hint: help.into(),
                    });
                }
            }
        };
        if let Some(panel) = self.app.settings_panel.as_ref() {
            if !panel.numeric.is_empty() {
                add(
                    Profile,
                    "Run profile",
                    &slash::current_preset_name(self.app),
                    "Replaces all run limits and feature flags",
                    slash::HARNESS_PRESET_LEVELS
                        .iter()
                        .map(|s| s.to_string())
                        .collect(),
                );
            }
            if let Some(row) = panel.text.iter().find(|r| r.key == "refinementModel") {
                let mut models = vec![String::new()];
                if field == Some(Reviewer) {
                    for m in self
                        .app
                        .model_catalog
                        .iter()
                        .flatten()
                        .flat_map(|p| &p.models)
                    {
                        models.push(m.id.clone());
                    }
                    models.push(row.value.clone());
                    models.sort();
                    models.dedup();
                }
                add(
                    Reviewer,
                    "Reviewer model",
                    &row.value,
                    "Model used for review calls",
                    models,
                );
            }
        }
        add(
            Theme,
            "Color theme",
            self.theme.name.id(),
            "Palette for this session",
            ColorTheme::ALL.map(|t| t.id().to_owned()).to_vec(),
        );
        add(
            Motion,
            "Motion",
            if self.motion { "On" } else { "Off" },
            "Animate the workspace and composer",
            vec!["On".into(), "Off".into()],
        );
        add(
            Icons,
            "Icon family",
            if self.symbols.ascii {
                "ASCII"
            } else if nerd() {
                "Nerd Font"
            } else {
                "Unicode"
            },
            "Glyphs for this session",
            vec!["Unicode".into(), "Nerd Font".into(), "ASCII".into()],
        );
        items.retain(|i| slash::fuzzy_text_score(query, &[&i.name, &i.value, &i.hint]).is_some());
        items
    }
}

static NERD: std::sync::OnceLock<std::sync::atomic::AtomicBool> = std::sync::OnceLock::new();
fn choice() -> &'static std::sync::atomic::AtomicBool {
    NERD.get_or_init(|| {
        std::sync::atomic::AtomicBool::new(match std::env::var("NOMO_TUI_ICONS").as_deref() {
            Ok(value) => value == "nerd",
            Err(_) => {
                std::env::var("TERM_PROGRAM").is_ok_and(|v| v.eq_ignore_ascii_case("ghostty"))
            }
        })
    })
}
pub fn nerd() -> bool {
    choice().load(std::sync::atomic::Ordering::Relaxed)
}
pub fn set_nerd(on: bool) {
    choice().store(on, std::sync::atomic::Ordering::Relaxed)
}

pub enum Action {
    Close,
    Apply(Field, String),
    Stay,
}
impl Menu {
    pub fn editing(&self) -> bool {
        self.field.is_some()
    }
    pub fn filtering(&self) -> bool {
        !self.query.is_empty()
    }
    pub fn click(&mut self, x: usize, y: usize) -> Option<usize> {
        if x <= self.left || x >= self.right {
            return None;
        }
        let &(_, i) = self.hits.iter().find(|(row, _)| *row == y)?;
        self.cursor = i;
        Some(i)
    }
    fn back(&mut self) {
        self.field = None;
        (self.cursor, self.query) = self.parent.take().unwrap_or_default();
    }
    pub fn key(&mut self, k: KeyEvent, v: &View) -> Action {
        use KeyCode::*;
        let items = v.items(self.field, &self.query);
        let last = items.len().saturating_sub(1);
        self.cursor = self.cursor.min(last);
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        match k.code {
            Esc if self.filtering() => {
                self.query.clear();
                self.cursor = 0;
            }
            Esc | Left if self.editing() => self.back(),
            Esc => {
                *self = Self::default();
                return Action::Close;
            }
            Up | BackTab => self.cursor = self.cursor.saturating_sub(1),
            Down | Tab => self.cursor = (self.cursor + 1).min(last),
            PageUp => self.cursor = self.cursor.saturating_sub(6),
            PageDown => self.cursor = (self.cursor + 6).min(last),
            Home => self.cursor = 0,
            End => self.cursor = last,
            Right if self.editing() => self.cursor = (self.cursor + 1).min(last),
            // Space selects only when there is no search in progress.
            Char(' ') if self.filtering() => {
                self.query.push(' ');
                self.cursor = 0;
            }
            Enter | Right | Char(' ') => {
                if let Some(item) = items.get(self.cursor) {
                    if self.editing() {
                        let action = if item.active {
                            Action::Stay
                        } else {
                            Action::Apply(item.field, item.value.clone())
                        };
                        self.back();
                        return action;
                    }
                    self.parent = Some((self.cursor, std::mem::take(&mut self.query)));
                    self.field = Some(item.field);
                    self.cursor = v
                        .items(self.field, "")
                        .iter()
                        .position(|i| i.active)
                        .unwrap_or(0);
                }
            }
            Backspace => {
                self.query.pop();
                self.cursor = 0;
            }
            Char('u') if ctrl => {
                self.query.clear();
                self.cursor = 0;
            }
            Char(c) if !ctrl && !c.is_control() => {
                self.query.push(c);
                self.cursor = 0;
            }
            _ => {}
        }
        Action::Stay
    }
    pub fn paint(&mut self, frame: &mut [FrameRow], w: usize, h: usize, v: &View, tick: u64) {
        if !settings_fit(w, h) {
            return;
        }
        let s = v.symbols;
        let t = v.theme;
        let width = (w - 6).min(100);
        let chrome = PanelChrome::new(width, s, t);
        let mut items = v.items(self.field, &self.query);
        self.cursor = self.cursor.min(items.len().saturating_sub(1));
        let stride = if h >= 19 && items.len() <= 8 { 2 } else { 1 };
        // Reserve both rails, title, filter, footer, dividers and status.
        // On the shortest viewport the lower divider yields to the choice.
        let capacity = ((h - 8) / stride).max(1);
        let start =
            (self.cursor.saturating_sub(capacity / 2)).min(items.len().saturating_sub(capacity));
        let title = match self.field {
            None => "Settings",
            Some(Profile) => "Run profile",
            Some(Reviewer) => "Reviewer model",
            Some(Theme) => "Color theme",
            Some(Motion) => "Motion",
            Some(Icons) => "Icon family",
        };
        let mut lines = vec![chrome.top("", title)];
        let focus = t.styled(Tone::Accent, Modifier::BOLD);
        let quiet = t.style(Tone::Muted);
        let mark = if s.ascii {
            "*"
        } else if nerd() {
            ""
        } else {
            "⚙"
        };
        let spin = if s.ascii {
            ""
        } else {
            ["✦", "✧", "⋆", "✧"][(tick as usize / 3) % 4]
        };
        let count = if items.is_empty() {
            "0/0".to_string()
        } else {
            format!("{}/{}", self.cursor + 1, items.len())
        };
        let name = pad(title, (width - 10).saturating_sub(count.len()), s);
        lines.push(chrome.row_styled(&[
            ("  ", quiet),
            (mark, focus),
            ("  ", quiet),
            (&name, t.styled(Tone::Fg, Modifier::BOLD)),
            (&count, quiet),
            (" ", quiet),
            (spin, t.style(Tone::Info)),
        ]));
        let query = if self.filtering() {
            tail_fit(&self.query, width - 6, s)
        } else {
            "Type to filter".into()
        };
        lines.push(chrome.plain(
            &format!(
                "  {}  {query}",
                if s.ascii {
                    "/"
                } else if nerd() {
                    ""
                } else {
                    "⌕"
                }
            ),
            Tone::Muted,
        ));
        lines.push(chrome.divider());
        let chosen = items.get(self.cursor).map(|item| item.field);
        self.hits.clear();
        if items.is_empty() {
            lines.push(chrome.plain("  No matches", Tone::Warning));
        }
        for (i, item) in items.drain(..).enumerate().skip(start).take(capacity) {
            let selected = i == self.cursor;
            let index = item.field as usize;
            let icon = if s.ascii {
                "*"
            } else if self.editing() {
                if item.active {
                    "◉"
                } else {
                    "○"
                }
            } else if nerd() {
                ["", "", "", "", ""][index]
            } else {
                ["✦", "◈", "◐", "ϟ", "▦"][index]
            };
            let pointer = if selected {
                if s.ascii {
                    " > "
                } else {
                    " ▸ "
                }
            } else {
                "   "
            };
            let suffix = if self.editing() {
                if item.active && width < 39 {
                    "*"
                } else if item.active {
                    "Active"
                } else {
                    ""
                }
            } else {
                &item.value
            };
            let value = if width < 39 && !self.editing() {
                String::new()
            } else {
                fit(suffix, (width / 2).min(34), s)
            };
            let space = width - 10 - visible_len(&value);
            let name = if visible_len(&item.name) > space {
                pad(&tail_fit(&item.name, space, s), space, s)
            } else {
                pad(&item.name, space, s)
            };
            let arrow = if self.editing() {
                " "
            } else if s.ascii {
                ">"
            } else {
                "›"
            };
            self.hits.push((lines.len(), i));
            lines.push(chrome.row_styled(&[
                (pointer, focus),
                (icon, t.style(Tone::Info)),
                ("  ", quiet),
                (&name, if selected { focus } else { t.style(Tone::Fg) }),
                (" ", quiet),
                (&value, t.style(Tone::Success)),
                (" ", quiet),
                (arrow, quiet),
            ]));
            if stride == 2 {
                self.hits.push((lines.len(), i));
                let hint = if width < 39 && !self.editing() {
                    &item.value
                } else {
                    &item.hint
                };
                if self.field == Some(Theme) && !s.ascii {
                    let sample =
                        UiTheme::new(ColorTheme::parse(&item.value).unwrap_or_default(), t.color);
                    lines.push(chrome.row_styled(&[
                        ("      ", quiet),
                        ("━━ ", sample.style(Tone::Accent)),
                        ("━━ ", sample.style(Tone::Info)),
                        ("━━ ", sample.style(Tone::Success)),
                        ("━━ ", sample.style(Tone::Warning)),
                        ("━━", sample.style(Tone::Fg)),
                    ]));
                } else {
                    let short = if visible_len(hint) > width - 7 {
                        match item.field {
                            Profile if self.editing() => match item.value.as_str() {
                                "low" => "Features off",
                                "medium" => "Review on",
                                "high" => "Web on",
                                "xhigh" => "Web + search",
                                _ => "All features on",
                            },
                            Profile => "All run limits",
                            Reviewer => "Review calls",
                            Motion => "UI animation",
                            Icons => "Terminal glyphs",
                            Theme => "Session palette",
                        }
                    } else {
                        hint
                    };
                    lines.push(
                        chrome.plain(&format!("      {}", fit(short, width - 7, s)), Tone::Muted),
                    );
                }
            }
        }
        if h > 8 {
            lines.push(chrome.divider());
        }
        let keys = if width < 44 && self.field == Some(Profile) {
            " Enter sets all limits"
        } else if width < 44 {
            " Enter select  Esc back"
        } else if self.field == Some(Profile) {
            " Enter replaces all limits   Esc cancel"
        } else if s.ascii {
            " Up/Down move   Enter select   Esc back"
        } else {
            "  ↑↓  Move     ↵  Select     Esc  Back"
        };
        if !self.editing() && self.query.is_empty() && width >= 62 && h >= 51 {
            if let Some(field) = chosen {
                let choices = v.items(Some(field), "");
                if !choices.is_empty()
                    && choices.len() <= 10
                    && lines.len() + choices.len() + 20 < h
                {
                    lines.push(
                        chrome.plain("  Available choices    ·    Enter to edit", Tone::Info),
                    );
                    for option in choices {
                        let mark = if option.active {
                            if s.ascii {
                                "*"
                            } else {
                                "◆"
                            }
                        } else if s.ascii {
                            "-"
                        } else {
                            "◇"
                        };
                        let label = pad(&option.name, 20, s);
                        let text =
                            format!("  {mark}  {label}  {}", fit(&option.hint, width - 28, s));
                        lines.push(chrome.plain(
                            &text,
                            if option.active {
                                Tone::Success
                            } else {
                                Tone::Muted
                            },
                        ));
                    }
                    lines.push(chrome.divider());
                }
            }
        }
        lines.push(chrome.plain(keys, Tone::Info));
        lines.push(chrome.bottom());
        let spare = (h - 1).saturating_sub(lines.len());
        let top = (spare / 2).min(14);
        self.left = (w - width - 2) / 2;
        self.right = self.left + width + 1;
        for (y, _) in &mut self.hits {
            *y += top;
        }
        for row in frame.iter_mut().take(h - 1) {
            *row = FrameRow::plain(" ".repeat(w));
        }
        splice_panel_styled(frame, w, lines, width + 2, self.left, top, s);
    }
}
