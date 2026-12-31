//! Provider connect overlay: pick a provider, type its API key (masked), and
//! hand both to the server. The key lives only in this struct until it is sent;
//! it never enters the composer, its history or the draft store.

use crossterm::event::{Event, KeyCode, KeyEventKind, KeyModifiers};
use ratatui::{
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph},
    Frame,
};

/// (preset id, label, needs a key). Ids match the server's PROVIDER_PRESETS.
pub const PROVIDERS: &[(&str, &str, bool)] = &[
    ("opencode-zen", "OpenCode Zen", true),
    ("opencode-go", "OpenCode Go", true),
    ("anthropic", "Anthropic (API key)", true),
    ("openai", "OpenAI (API key)", true),
    ("chatgpt", "ChatGPT sign-in (Plus or Pro)", false),
    ("google", "Google Gemini", true),
    ("openrouter", "OpenRouter", true),
    ("groq", "Groq", true),
    ("deepseek", "DeepSeek", true),
    ("mistral", "Mistral", true),
    ("xai", "xAI", true),
    ("together", "Together AI", true),
    ("cerebras", "Cerebras", true),
    ("fireworks", "Fireworks", true),
    ("qwen", "Qwen (DashScope)", true),
    ("tokenrouter", "TokenRouter", true),
    ("gateway", "Vercel AI Gateway", true),
    ("ollama", "Ollama (local)", false),
    ("lmstudio", "LM Studio (local)", false),
    ("pollinations", "Pollinations (no key)", false),
];

const MAX_KEY: usize = 4096;

#[derive(Default)]
pub struct Connect {
    selected: usize,
    entering: bool,
    key: String,
    /// Set while the browser sign-in is running.
    sign_in_url: Option<String>,
}

pub enum Outcome {
    Stay,
    Close,
    Submit {
        provider_id: &'static str,
        label: &'static str,
        api_key: String,
    },
}

impl Connect {
    /// `/connect anthropic` goes straight to the key field.
    pub fn open(argument: &str) -> Self {
        let mut connect = Self::default();
        let wanted = argument.trim().to_ascii_lowercase();
        if let Some(index) = PROVIDERS.iter().position(|row| row.0 == wanted) {
            connect.selected = index;
            connect.entering = PROVIDERS[index].2;
        }
        connect
    }

    pub fn signing_in(url: String) -> Self {
        Self {
            sign_in_url: Some(url),
            ..Self::default()
        }
    }

    pub fn is_signing_in(&self) -> bool {
        self.sign_in_url.is_some()
    }

    fn submit(&mut self) -> Outcome {
        let (provider_id, label, _) = PROVIDERS[self.selected];
        Outcome::Submit {
            provider_id,
            label,
            api_key: std::mem::take(&mut self.key),
        }
    }

    fn push(&mut self, text: &str) {
        for ch in text.chars().filter(|ch| !ch.is_control() && !ch.is_whitespace()) {
            if self.key.len() < MAX_KEY {
                self.key.push(ch);
            }
        }
    }

    pub fn handle(&mut self, input: &Event) -> Outcome {
        if let Some(url) = &self.sign_in_url {
            if let Event::Key(key) = input {
                if key.kind == KeyEventKind::Press {
                    match key.code {
                        KeyCode::Esc => return Outcome::Close,
                        KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                            return Outcome::Close
                        }
                        KeyCode::Char('c') => {
                            let _ = crate::clipboard::copy_detached(url.clone());
                        }
                        _ => {}
                    }
                }
            }
            return Outcome::Stay;
        }
        match input {
            Event::Paste(text) if self.entering => self.push(text),
            Event::Key(key) if key.kind == KeyEventKind::Press => {
                let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
                match key.code {
                    KeyCode::Char('c') if ctrl => return Outcome::Close,
                    KeyCode::Esc if self.entering => {
                        self.entering = false;
                        self.key.clear();
                    }
                    KeyCode::Esc => return Outcome::Close,
                    KeyCode::Up if !self.entering => {
                        self.selected = (self.selected + PROVIDERS.len() - 1) % PROVIDERS.len()
                    }
                    KeyCode::Down if !self.entering => {
                        self.selected = (self.selected + 1) % PROVIDERS.len()
                    }
                    KeyCode::Enter if !self.entering => {
                        if PROVIDERS[self.selected].2 {
                            self.entering = true;
                        } else {
                            return self.submit();
                        }
                    }
                    KeyCode::Enter if !self.key.is_empty() => return self.submit(),
                    KeyCode::Char('u') if ctrl && self.entering => self.key.clear(),
                    KeyCode::Backspace if self.entering => {
                        self.key.pop();
                    }
                    KeyCode::Char(ch) if self.entering && !ctrl => {
                        self.push(ch.encode_utf8(&mut [0u8; 4]))
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        Outcome::Stay
    }

    pub fn lines(&self, height: usize) -> Vec<Line<'static>> {
        let bold = Style::default().add_modifier(Modifier::BOLD);
        let dim = Style::default().add_modifier(Modifier::DIM);
        if let Some(url) = &self.sign_in_url {
            let mut lines = vec![
                Line::from(Span::styled("Finish signing in in your browser", bold)),
                Line::from(Span::styled("c copy the link  Esc hide", dim)),
                Line::raw(""),
            ];
            // Cut into rows that fit the box, so the whole link stays readable.
            let chars: Vec<char> = url.chars().collect();
            lines.extend(chars.chunks(48).map(|row| Line::raw(row.iter().collect::<String>())));
            return lines;
        }
        if self.entering {
            let mask: String = "*".repeat(self.key.chars().count().min(48));
            return vec![
                Line::from(Span::styled(PROVIDERS[self.selected].1.to_string(), bold)),
                Line::raw(""),
                Line::raw(format!("API key: {mask}_")),
                Line::from(Span::styled(
                    format!("{} characters", self.key.chars().count()),
                    dim,
                )),
                Line::raw(""),
                Line::from(Span::styled("Enter connect  Ctrl+U clear  Esc back", dim)),
            ];
        }
        let room = height.saturating_sub(2).max(1);
        let first = self.selected.saturating_sub(room - 1);
        let mut lines: Vec<Line<'static>> = PROVIDERS
            .iter()
            .enumerate()
            .skip(first)
            .take(room)
            .map(|(index, row)| {
                if index == self.selected {
                    Line::from(Span::styled(format!("> {}", row.1), bold))
                } else {
                    Line::raw(format!("  {}", row.1))
                }
            })
            .collect();
        lines.push(Line::raw(""));
        lines.push(Line::from(Span::styled(
            "Up/Down choose  Enter select  Esc close",
            dim,
        )));
        lines
    }

    pub fn draw(&self, frame: &mut Frame) {
        let area = frame.area();
        let width = area.width.min(52);
        let height = area.height.min(if self.sign_in_url.is_some() { 24 } else { 20 });
        let rect = Rect::new(
            area.x + (area.width - width) / 2,
            area.y + (area.height - height) / 2,
            width,
            height,
        );
        frame.render_widget(Clear, rect);
        frame.render_widget(
            Paragraph::new(self.lines(height.saturating_sub(2) as usize)).block(
                Block::default()
                    .borders(Borders::ALL)
                    .title(" Connect a provider "),
            ),
            rect,
        );
    }
}

#[cfg(test)]
mod connect_tests {
    use super::*;
    use crossterm::event::KeyEvent;

    fn press(connect: &mut Connect, code: KeyCode) -> Outcome {
        connect.handle(&Event::Key(KeyEvent::new(code, KeyModifiers::NONE)))
    }

    #[test]
    fn key_is_masked_and_leaves_the_overlay_on_submit() {
        let mut connect = Connect::open("anthropic");
        connect.handle(&Event::Paste("sk-test-123\n".to_string()));
        let shown: String = connect
            .lines(18)
            .iter()
            .map(|line| line.to_string())
            .collect();
        assert!(!shown.contains("sk-test"));
        match press(&mut connect, KeyCode::Enter) {
            Outcome::Submit {
                provider_id,
                api_key,
                ..
            } => {
                assert_eq!(provider_id, "anthropic");
                assert_eq!(api_key, "sk-test-123");
            }
            _ => panic!("expected submit"),
        }
        assert!(connect.key.is_empty());
    }

    #[test]
    fn local_providers_need_no_key_and_escape_closes() {
        let mut connect = Connect::open("");
        assert!(matches!(press(&mut connect, KeyCode::Esc), Outcome::Close));
        let mut local = Connect::open("ollama");
        assert!(matches!(
            press(&mut local, KeyCode::Enter),
            Outcome::Submit { .. }
        ));
    }
}
