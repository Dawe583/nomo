//! Thematic icon registry: one unique, meaningful glyph per command, panel,
//! tool, status and filetype, exactly the density a modern agent TUI carries.
//!
//! Three tiers exactly like the symbol presets they ride with:
//!
//! - **unicode** (default): pictographs from Unicode proper - Miscellaneous
//!   Symbols, Dingbats, Miscellaneous Technical and the geometric blocks.
//!   They render in any reasonably complete terminal font, so the default
//!   preset never shows a placeholder box.
//! - **ascii**: single printable ASCII characters for the plainest tier.
//!
//! The Rust client ships two symbol presets (ascii/unicode); the unicode
//! pictographs are the default tier and carry the full density.
//!
//! The uniqueness contract is per lookup table, not global: no two commands
//! share a glyph, no two panels share a glyph, no two tools share a glyph.
//! `tests.rs` pins the contract so a future addition cannot silently collide.

use crate::render::Symbols;

/// Preset icon: one glyph per thinking level. The ascii tier encodes the
/// rank digit because the levels are an ordered scale, and order is the
/// meaning a glyph has to carry when there is no color or shape to spare.
pub fn preset_icon(level: &str, symbols: &Symbols) -> &'static str {
    if symbols.ascii {
        return preset_icon_ascii(level);
    }
    match level {
        "low" => "·",
        "medium" => ".",
        "high" => ":",
        "xhigh" => ";",
        // Two dot leader: the dot count keeps escalating past the colon.
        "max" => "\u{204a}",
        // Full block: the ceiling of the scale, distinct from every dot.
        "absolute" => "█",
        _ => "□",
    }
}

fn preset_icon_ascii(level: &str) -> &'static str {
    match level {
        "low" => "1",
        "medium" => "2",
        "high" => "3",
        "xhigh" => "4",
        "max" => "5",
        "absolute" => "6",
        _ => "-",
    }
}

/// The slash command catalog icon. Keys are the command verbs exactly as the
/// wire palette names them (see RUST_PALETTE in rust-frontend.ts). Every
/// command owns its glyph; related commands get related but distinct shapes.
pub fn command_icon(verb: &str, symbols: &Symbols) -> &'static str {
    if symbols.ascii {
        return command_icon_ascii(verb);
    }
    // Callers pass the verb with or without the leading slash: the palette
    // catalog carries bare verbs, the autocomplete rows carry `/verb`.
    let verb = verb.strip_prefix('/').unwrap_or(verb);
    match verb {
        "new" => "✚",
        "clear" => "⟲",
        "stop" => "■",
        "sessions" => "☰",
        "approvals" => "✋",
        "help" => "❔",
        "bottom" => "⤓",
        "chat" => "❝",
        "exit" | "quit" => "⏻",
        "status" => "ℹ",
        "cost" => "¢",
        "usage" => "\u{25eb}",
        "ledger" => "❏",
        "runs" => "➤",
        "documents" => "\u{25a2}",
        "learned" => "❖",
        "harness scores" => "★",
        "health" => "♥",
        "tools" => "⚒",
        "models" => "◆",
        "model" => "◇",
        "memory" => "▣",
        "context" => "❄",
        "policy" | "permissions" => "⚿",
        "projects" => "▤",
        "project" => "▥",
        "agent" => "♟",
        "settings" => "⚙",
        "undo" => "↩",
        "rename" => "✎",
        "archive" => "▩",
        "compact" => "➡",
        "export" => "⤴",
        "share" => "⌗",
        "rewind" => "⏪",
        "todos" => "☑",
        "expand" => "⤢",
        "recovery" => "⚕",
        "queue" => "⏳",
        "cancel" => "✕",
        "resume" => "⏵",
        "open" => "⏏",
        "branch" => "⑂",
        "retry" => "↻",
        "diff" => "±",
        "diff-next" => "↠",
        "edit" => "✏",
        "filter" => "⧩",
        "verify" => "✓",
        "find" => "⌕",
        "approve" => "✔",
        "deny" => "✗",
        "history" => "⏱",
        "keybindings" => "⌨",
        "theme" => "◐",
        "pet" => "♞",
        "discover" => "✦",
        "plan" => "▦",
        "revoke-agent" => "⦻",
        "preset" => "✪",
        "presets" => "✫",
        _ => "·",
    }
}

/// Section icon: one glyph per panel section, with unicode and ascii tiers.
pub fn section_icon(section: &str, symbols: &Symbols) -> &'static str {
    if symbols.ascii {
        return section_icon_ascii(section);
    }
    match section {
        "presets" => "◉",
        "run limits" => "⏳",
        "selections" => "❑",
        _ => "□",
    }
}

fn section_icon_ascii(section: &str) -> &'static str {
    // Initials, not borrowed symbols: a section name is its identity, and a
    // glyph borrowed from a command would read as that command instead.
    match section {
        "presets" => "p",
        "run limits" => "r",
        "selections" => "s",
        _ => "-",
    }
}

fn command_icon_ascii(verb: &str) -> &'static str {
    let verb = verb.strip_prefix('/').unwrap_or(verb);
    match verb {
        "new" => "+",
        "clear" => "~",
        "stop" => "#",
        "sessions" => "=",
        "approvals" => "!",
        "help" => "?",
        "bottom" => "v",
        "chat" => "\"",
        "exit" | "quit" => "x",
        "status" => "i",
        "cost" => "c",
        "usage" => "%",
        "ledger" => "L",
        "runs" => ">",
        "documents" => "D",
        "learned" => "*",
        "harness scores" => "S",
        "health" => "H",
        "tools" => "T",
        "models" | "model" => "M",
        "memory" => "m",
        "context" => "C",
        "policy" | "permissions" => "k",
        "projects" | "project" => "P",
        "agent" => "A",
        "settings" => "s",
        "undo" => "u",
        "rename" => "r",
        "archive" => "a",
        "compact" => "<",
        "export" => "^",
        "share" => "&",
        "rewind" => "w",
        "todos" => "t",
        "expand" => "e",
        "recovery" => "R",
        "queue" => "q",
        "cancel" => "X",
        "resume" => "p",
        "open" => "o",
        "branch" => "b",
        "retry" => "@",
        "diff" => "d",
        "diff-next" => "n",
        "edit" => "E",
        "filter" => "f",
        "verify" => "V",
        "find" => "/",
        "approve" => "y",
        "deny" => "N",
        "history" => "h",
        "keybindings" => "K",
        "theme" => "z",
        "pet" => ":",
        "discover" => ".",
        "plan" => "l",
        "revoke-agent" => "0",
        "preset" => "8",
        "presets" => "9",
        _ => "-",
    }
}

/// Panel icons: one glyph per overlay/panel surface. Keys are panel slugs used
/// by the render layer; every panel owns a shape distinct from the others and
/// from the command that opens it where they differ in kind.
pub fn panel_icon(panel: &str, symbols: &Symbols) -> &'static str {
    if symbols.ascii {
        return match panel {
            "sessions" => "=",
            "models" => "M",
            "approvals" => "!",
            "usage" => "%",
            "ledger" => "L",
            "help" => "?",
            "settings" => "s",
            "documents" => "D",
            "tools" => "T",
            "health" => "H",
            "context" => "C",
            "memory" => "m",
            "policy" => "k",
            "projects" => "P",
            "runs" => ">",
            "todos" => "t",
            "diff" => "d",
            "recovery" => "R",
            "learned" => "*",
            "harness" => "S",
            "discover" => ".",
            "keybindings" => "K",
            "status" => "i",
            "theme" => "z",
            "palette" => ":",
            _ => "-",
        };
    }
    match panel {
        "sessions" => "☰",
        "models" => "◆",
        "approvals" => "✋",
        "usage" => "\u{25eb}",
        "ledger" => "❏",
        "help" => "❔",
        "settings" => "⚙",
        "documents" => "\u{25a2}",
        "tools" => "⚒",
        "health" => "♥",
        "context" => "❄",
        "memory" => "▣",
        "policy" => "⚿",
        "projects" => "▥",
        "runs" => "➤",
        "todos" => "☑",
        "diff" => "±",
        "recovery" => "⚕",
        "learned" => "❖",
        "harness" => "★",
        "discover" => "✦",
        "keybindings" => "⌨",
        "status" => "ℹ",
        "theme" => "◐",
        "palette" => "⌘",
        _ => "□",
    }
}

/// Tool icons for the lifecycle cards: one glyph per tool family, matched on
/// the tool name the wire reports. Families share a stroke but never a glyph.
pub fn tool_icon(tool: &str, symbols: &Symbols) -> &'static str {
    if symbols.ascii {
        return match tool {
            t if t.contains("bash") || t.contains("shell") => "$",
            t if t.contains("read") => "r",
            t if t.contains("write") => "W",
            t if t.contains("edit") => "E",
            t if t.contains("grep") || t.contains("search") => "/",
            t if t.contains("glob") => "g",
            t if t.contains("find") => "f",
            t if t.contains("web") => "w",
            t if t.contains("task") || t.contains("agent") => "A",
            t if t.contains("eval") => "e",
            t if t.contains("todo") => "t",
            t if t.contains("ask") => "?",
            t if t.contains("lsp") => "l",
            _ => "#",
        };
    }
    let lower = tool.to_lowercase();
    let lower = lower.as_str();
    match lower {
        t if t.contains("bash") || t.contains("shell") => "⌘",
        t if t.contains("read") => "≡",
        t if t.contains("write") => "✎",
        t if t.contains("edit") => "✏",
        t if t.contains("grep") => "⌕",
        t if t.contains("glob") => "❄",
        t if t.contains("find") => "⧉",
        t if t.contains("web") || t.contains("search") => "☁",
        t if t.contains("task") || t.contains("agent") => "♟",
        t if t.contains("eval") => "λ",
        t if t.contains("todo") => "☑",
        t if t.contains("ask") => "❓",
        t if t.contains("lsp") => "⌬",
        t if t.contains("commit") || t.contains("git") => "⑂",
        t if t.contains("browser") => "◍",
        _ => "⚙",
    }
}

/// Run/session status icons for the strip and the sessions browser.
pub fn status_icon(status: &str, symbols: &Symbols) -> &'static str {
    if symbols.ascii {
        return match status {
            "running" => ">",
            "queued" => "q",
            "idle" => "-",
            "error" | "failed" => "x",
            "done" | "completed" => "y",
            "cancelled" => "X",
            "awaiting-approval" => "!",
            _ => ".",
        };
    }
    match status {
        "running" => "\u{23f5}",
        // Half-filled circle: waiting its turn. The hourglass codepoints
        // render two cells in most terminal fonts, breaking the one-cell
        // icon column, so the geometric shape carries the meaning instead.
        "queued" => "\u{25d1}",
        "idle" => "○",
        "error" | "failed" => "✗",
        "done" | "completed" => "✔",
        "cancelled" => "⊘",
        // The approvals tab glyph: the run is literally waiting on one.
        "awaiting-approval" => "\u{25c9}",
        _ => "?",
    }
}

/// Document filetype icons for the documents panel: extension-keyed, one
/// glyph per family, falling back to a generic page.
pub fn file_icon(path: &str, symbols: &Symbols) -> &'static str {
    let ext = path.rsplit('.').next().unwrap_or("");
    if symbols.ascii {
        return match ext {
            "rs" => "R",
            "ts" | "tsx" | "mts" => "T",
            "js" | "jsx" | "mjs" => "J",
            "py" => "P",
            "md" => "M",
            "json" => "j",
            "toml" => "t",
            "yml" | "yaml" => "y",
            "sh" => "$",
            "css" => "c",
            "html" => "h",
            "lock" => "L",
            "txt" | "log" => "x",
            "sql" => "q",
            _ => "-",
        };
    }
    match ext {
        "rs" => "⚙",
        "ts" | "tsx" | "mts" => "⊠",
        "js" | "jsx" | "mjs" => "⊡",
        "py" => "π",
        "md" => "▼",
        "json" => "❄",
        "toml" => "▦",
        "yml" | "yaml" => "≣",
        "sh" | "bash" | "zsh" => "⌘",
        "css" => "◈",
        "html" => "◧",
        "lock" => "⚿",
        "txt" | "log" => "≡",
        "sql" => "▤",
        "svg" => "✦",
        "png" | "jpg" | "jpeg" | "gif" | "webp" => "▨",
        "diff" | "patch" => "±",
        "env" => "⏣",
        _ => "□",
    }
}
