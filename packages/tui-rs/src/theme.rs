//! Color themes and tone resolution for the Rust client.
//!
//! The palette values are ported 1:1 from the TypeScript source of truth,
//! `packages/cli/src/tui/theme-config.ts` (`COLOR_THEMES`). The client never
//! paints a terminal background: `bg` exists for parity and data
//! completeness only, every style this module returns is foreground or a
//! text modifier.

use ratatui::style::{Color, Modifier, Style};
use std::ffi::OsStr;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// The eight color themes (6 original TS + Omp + Prime), with exactly the TS ids.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ColorTheme {
    #[default]
    Default,
    Paper,
    Dark,
    HighContrast,
    SolarizedLight,
    SolarizedDark,
    Omp,
    Prime,
}

impl ColorTheme {
    pub const ALL: [Self; 8] = [
        Self::Default,
        Self::Paper,
        Self::Dark,
        Self::HighContrast,
        Self::SolarizedLight,
        Self::SolarizedDark,
        Self::Omp,
        Self::Prime,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Paper => "paper",
            Self::Dark => "dark",
            Self::HighContrast => "high-contrast",
            Self::SolarizedLight => "solarized-light",
            Self::SolarizedDark => "solarized-dark",
            Self::Omp => "omp",
            Self::Prime => "prime",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        let needle = value.trim().to_lowercase();
        Self::ALL.into_iter().find(|theme| theme.id() == needle)
    }
}

/// One semantic tone a rendered fact can carry.
#[allow(dead_code)] // full TS palette parity; some tones are not painted yet
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Tone {
    Fg,
    User,
    Accent,
    Muted,
    Border,
    Rule,
    Success,
    Warning,
    Error,
    Info,
    R0,
    R1,
    R2,
    R3,
    Ink,
}

type Rgb = (u8, u8, u8);

/// The TS palette shape. `bg` is carried for parity and is never applied.
#[derive(Clone, Copy, Debug)]
pub struct ColorPalette {
    /// Parity only: the client never paints a background.
    #[allow(dead_code)]
    pub bg: Rgb,
    pub fg: Rgb,
    pub user: Rgb,
    pub accent: Rgb,
    pub muted: Rgb,
    pub border: Rgb,
    pub rule: Rgb,
    pub success: Rgb,
    pub warning: Rgb,
    pub error: Rgb,
    pub info: Rgb,
    pub r0: Rgb,
    pub r1: Rgb,
    pub r2: Rgb,
    pub r3: Rgb,
    pub ink: Rgb,
}

impl ColorPalette {
    pub fn tone(self, tone: Tone) -> Rgb {
        match tone {
            Tone::Fg => self.fg,
            Tone::User => self.user,
            Tone::Accent => self.accent,
            Tone::Muted => self.muted,
            Tone::Border => self.border,
            Tone::Rule => self.rule,
            Tone::Success => self.success,
            Tone::Warning => self.warning,
            Tone::Error => self.error,
            Tone::Info => self.info,
            Tone::R0 => self.r0,
            Tone::R1 => self.r1,
            Tone::R2 => self.r2,
            Tone::R3 => self.r3,
            Tone::Ink => self.ink,
        }
    }
}

/// Exact TS palettes (`theme-config.ts:404-513`).
pub fn palette(theme: ColorTheme) -> ColorPalette {
    match theme {
        ColorTheme::Default => ColorPalette {
            bg: (0x0d, 0x0d, 0x0f),
            fg: (0xe8, 0xe8, 0xeb),
            user: (0xf5, 0xf5, 0xf7),
            accent: (0x56, 0xf1, 0xff),
            muted: (0xbc, 0xc9, 0xe6),
            border: (0x95, 0xb5, 0xff),
            rule: (0x73, 0x91, 0xc7),
            success: (0x83, 0xf5, 0xc1),
            warning: (0xff, 0xbe, 0x83),
            error: (0xf4, 0x7a, 0x88),
            info: (0xff, 0x95, 0xda),
            r0: (0x5c, 0xc0, 0x94),
            r1: (0x29, 0x97, 0xff),
            r2: (0xdc, 0xbc, 0x63),
            r3: (0xf4, 0x7a, 0x88),
            ink: (0xf5, 0xf5, 0xf7),
        },
        ColorTheme::Paper => ColorPalette {
            bg: (0xf6, 0xf0, 0xe3),
            fg: (0x12, 0x10, 0x0a),
            user: (0x12, 0x10, 0x0a),
            accent: (0xbd, 0x42, 0x06),
            muted: (0x78, 0x6c, 0x5c),
            border: (0xd4, 0xc4, 0xa8),
            rule: (0xd4, 0xc4, 0xa8),
            success: (0x36, 0x7c, 0x36),
            warning: (0x8e, 0x67, 0x08),
            error: (0xc0, 0x39, 0x2b),
            info: (0x25, 0x73, 0xa7),
            r0: (0x36, 0x7c, 0x36),
            r1: (0x25, 0x73, 0xa7),
            r2: (0x8e, 0x67, 0x08),
            r3: (0xc0, 0x39, 0x2b),
            ink: (0x1d, 0x1d, 0x1f),
        },
        ColorTheme::Dark => ColorPalette {
            bg: (0x00, 0x00, 0x00),
            fg: (0xff, 0xff, 0xff),
            user: (0xff, 0xff, 0xff),
            accent: (0xff, 0x6b, 0x00),
            muted: (0x88, 0x88, 0x88),
            border: (0x33, 0x33, 0x33),
            rule: (0x33, 0x33, 0x33),
            success: (0x00, 0xff, 0x00),
            warning: (0xff, 0xff, 0x00),
            error: (0xff, 0x00, 0x00),
            info: (0x00, 0xff, 0xff),
            r0: (0x00, 0xff, 0x00),
            r1: (0x00, 0xff, 0xff),
            r2: (0xff, 0xff, 0x00),
            r3: (0xff, 0x00, 0x00),
            ink: (0xff, 0xff, 0xff),
        },
        ColorTheme::HighContrast => ColorPalette {
            bg: (0x00, 0x00, 0x00),
            fg: (0xff, 0xff, 0xff),
            user: (0xff, 0xff, 0xff),
            accent: (0xff, 0xff, 0x00),
            muted: (0xaa, 0xaa, 0xaa),
            border: (0xff, 0xff, 0xff),
            rule: (0xff, 0xff, 0xff),
            success: (0x00, 0xff, 0x00),
            warning: (0xff, 0xff, 0x00),
            error: (0xff, 0x00, 0x00),
            info: (0x00, 0xff, 0xff),
            r0: (0x00, 0xff, 0x00),
            r1: (0x00, 0xff, 0xff),
            r2: (0xff, 0xff, 0x00),
            r3: (0xff, 0x00, 0x00),
            ink: (0xff, 0xff, 0xff),
        },
        ColorTheme::SolarizedLight => ColorPalette {
            bg: (0xfd, 0xf6, 0xe3),
            fg: (0x5f, 0x74, 0x7b),
            user: (0x4d, 0x62, 0x69),
            accent: (0xc3, 0x48, 0x15),
            muted: (0x93, 0xa1, 0xa1),
            border: (0x93, 0xa1, 0xa1),
            rule: (0x93, 0xa1, 0xa1),
            success: (0x68, 0x77, 0x00),
            warning: (0x8f, 0x6c, 0x00),
            error: (0xd5, 0x31, 0x2e),
            info: (0x20, 0x76, 0xb3),
            r0: (0x68, 0x77, 0x00),
            r1: (0x20, 0x76, 0xb3),
            r2: (0x8f, 0x6c, 0x00),
            r3: (0xd5, 0x31, 0x2e),
            ink: (0x5f, 0x74, 0x7b),
        },
        ColorTheme::SolarizedDark => ColorPalette {
            bg: (0x00, 0x2b, 0x36),
            fg: (0x83, 0x94, 0x96),
            user: (0xee, 0xe8, 0xd5),
            accent: (0xd6, 0x71, 0x47),
            muted: (0x58, 0x6e, 0x75),
            border: (0x07, 0x36, 0x42),
            rule: (0x07, 0x36, 0x42),
            success: (0x85, 0x99, 0x00),
            warning: (0xb5, 0x89, 0x00),
            error: (0xe5, 0x65, 0x63),
            info: (0x37, 0x94, 0xd6),
            r0: (0x85, 0x99, 0x00),
            r1: (0x37, 0x94, 0xd6),
            r2: (0xb5, 0x89, 0x00),
            r3: (0xe5, 0x65, 0x63),
            ink: (0x83, 0x94, 0x96),
        },
        ColorTheme::Omp => ColorPalette {
            bg: (0x0d, 0x0d, 0x10),
            fg: (0xeb, 0xeb, 0xeb),
            user: (0xfb, 0xc5, 0x47),
            accent: (0x00, 0x88, 0xfa),
            muted: (0x77, 0x7d, 0x88),
            border: (0x3d, 0x42, 0x4a),
            rule: (0x5f, 0x66, 0x73),
            success: (0x89, 0xd2, 0x81),
            warning: (0xe4, 0xc0, 0x0f),
            error: (0xfc, 0x3a, 0x4b),
            info: (0x17, 0x8f, 0xb9),
            r0: (0x89, 0xd2, 0x81),
            r1: (0x00, 0x88, 0xfa),
            r2: (0xfc, 0x3a, 0x4b),
            r3: (0xe4, 0xc0, 0x0f),
            ink: (0xff, 0xeb, 0xc1),
        },

        ColorTheme::Prime => ColorPalette {
            bg: (0x05, 0x05, 0x06),
            fg: (0xf4, 0xf4, 0xf5),
            user: (0xd4, 0xd4, 0xd8),
            accent: (0x7c, 0x6f, 0xaf),
            muted: (0xa1, 0xa1, 0xaa),
            border: (0x52, 0x52, 0x5b),
            rule: (0x52, 0x52, 0x5b),
            success: (0x7d, 0xa8, 0x76),
            warning: (0xf5, 0x9e, 0x0b),
            error: (0xd0, 0x6f, 0x82),
            info: (0x38, 0xbd, 0xf8),
            r0: (0x7d, 0xa8, 0x76),
            r1: (0x38, 0xbd, 0xf8),
            r2: (0xf5, 0x9e, 0x0b),
            r3: (0xd0, 0x6f, 0x82),
            ink: (0xf4, 0xf4, 0xf5),
        },
    }
}

fn positive(value: Option<&str>) -> bool {
    matches!(value, Some(value) if !value.is_empty() && value != "0")
}

/// Color enablement with the TS precedence (`caps.ts`): an explicit
/// `NOMO_TUI_COLOR=0` wins over everything, otherwise `NO_COLOR` disables
/// unless `FORCE_COLOR` is positive.
pub fn color_enabled_from_env(env: &[(String, String)]) -> bool {
    let get = |name: &str| {
        env.iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    };
    if get("NOMO_TUI_COLOR") == Some("0") {
        return false;
    }
    // Match the TS caps gates: a dumb terminal or CI never gets ANSI.
    if get("TERM") == Some("dumb") || positive(get("CI")) {
        return false;
    }
    !(positive(get("NO_COLOR")) && !positive(get("FORCE_COLOR")))
}

/// Terminal capability verdict, the part of the TS `caps.ts` shape this
/// client consumes. `interactive` false means the client must not own the
/// terminal: no raw mode, no alternate screen, no mouse capture.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Caps {
    pub interactive: bool,
    pub color: bool,
    pub reason: &'static str,
}

/// Capability detection with the TS `caps.ts` precedence: a non-TTY, a dumb
/// terminal or CI is non-interactive and colorless; otherwise color follows
/// the same env rule the renderer already used.
pub fn detect_caps(env: &[(String, String)], tty: bool) -> Caps {
    let get = |name: &str| {
        env.iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    };
    if !tty {
        return Caps {
            interactive: false,
            color: false,
            reason: "not-tty",
        };
    }
    if get("TERM") == Some("dumb") {
        return Caps {
            interactive: false,
            color: false,
            reason: "dumb",
        };
    }
    if positive(get("CI")) {
        return Caps {
            interactive: false,
            color: false,
            reason: "ci",
        };
    }
    let color = color_enabled_from_env(env);
    Caps {
        interactive: true,
        color,
        reason: if color { "interactive" } else { "no-color" },
    }
}

/// Version stored in the saved default theme record. Only the palette
/// identifier is persisted; color support, symbol settings and every other
/// preference stay untouched.
pub const SAVED_THEME_VERSION: u64 = 1;

#[derive(serde::Serialize, serde::Deserialize)]
struct SavedThemeRecord {
    version: u64,
    theme: String,
}

/// Resolve the local TUI state directory exactly like the pet preference:
/// `$NOMO_DATA_DIR`, else `$NOMO_LEDGER_DIR` plus `workbench`, else the
/// product data dir (`$HOME/.nomo`, or the legacy `$HOME/.void` tree when
/// that exists) plus `workbench`, then `tui/state`. The legacy `VOID_`
/// spellings answer when the current spelling is absent, and an empty value
/// is a value.
pub(crate) fn tui_state_dir() -> Option<PathBuf> {
    let env_value = |nomo: &str, legacy: &str| {
        std::env::var(nomo)
            .ok()
            .or_else(|| std::env::var(legacy).ok())
    };
    let base = if let Some(dir) = env_value("NOMO_DATA_DIR", "VOID_DATA_DIR") {
        PathBuf::from(dir)
    } else {
        let ledger = env_value("NOMO_LEDGER_DIR", "VOID_LEDGER_DIR")
            .map(PathBuf::from)
            .or_else(|| {
                let home = std::env::var("HOME").ok().map(PathBuf::from)?;
                let current = home.join(".nomo");
                if current.exists() {
                    Some(current)
                } else {
                    let legacy = home.join(".void");
                    Some(if legacy.exists() { legacy } else { current })
                }
            })?;
        ledger.join("workbench")
    };
    Some(base.join("tui").join("state"))
}

/// Path of the saved default color palette, beside the pet preference.
pub fn saved_theme_path() -> Option<PathBuf> {
    tui_state_dir().map(|dir| dir.join("theme.json"))
}

/// Read a saved palette record. Missing, unreadable, malformed, unknown
/// version and unknown palette all read as absent: a saved preference must
/// never prevent the session from starting with the safe default.
pub fn read_saved_theme(path: &Path) -> Option<ColorTheme> {
    let text = fs::read_to_string(path).ok()?;
    let record: SavedThemeRecord = serde_json::from_str(&text).ok()?;
    if record.version != SAVED_THEME_VERSION {
        return None;
    }
    ColorTheme::parse(&record.theme)
}

/// Atomically write the versioned palette record: a private temporary file
/// in the same directory is fsynced and renamed over the target, so a failed
/// write leaves any previous record intact. Returns the error so the caller
/// can report it without changing the active theme.
pub fn write_saved_theme(path: &Path, theme: ColorTheme) -> io::Result<()> {
    let parent = path.parent().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "theme path has no parent directory",
        )
    })?;
    fs::create_dir_all(parent)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
    }
    static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);
    let name = path
        .file_name()
        .and_then(OsStr::to_str)
        .unwrap_or("theme.json");
    let tmp = path.with_file_name(format!(
        ".{name}.{}.{}.tmp",
        std::process::id(),
        TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let body = format!(
        "{{\n  \"version\": {SAVED_THEME_VERSION},\n  \"theme\": \"{}\"\n}}\n",
        theme.id()
    );
    let result = (|| -> io::Result<()> {
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&tmp)?;
        file.write_all(body.as_bytes())?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, path)?;
        #[cfg(unix)]
        if let Some(dir) = path.parent() {
            if let Ok(handle) = fs::File::open(dir) {
                let _ = handle.sync_all();
            }
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// Remove the saved palette record. Missing is already forgotten; any other
/// failure is returned so the caller can report it instead of claiming the
/// preference was removed.
pub fn forget_saved_theme(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Ok(()) => {
            #[cfg(unix)]
            if let Some(dir) = path.parent() {
                if let Ok(handle) = fs::File::open(dir) {
                    let _ = handle.sync_all();
                }
            }
            Ok(())
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

/// Resolve the launch palette: a valid explicit `NOMO_TUI_THEME` wins, then
/// the saved default palette, then the default palette. An invalid saved
/// record is represented as `None` by [`read_saved_theme`] and falls through.
pub fn resolve_from_env(env: &[(String, String)], saved: Option<ColorTheme>) -> ColorTheme {
    if let Some(theme) = env
        .iter()
        .find(|(key, _)| key == "NOMO_TUI_THEME")
        .and_then(|(_, value)| ColorTheme::parse(value))
    {
        return theme;
    }
    saved.unwrap_or_default()
}

/// Immutable per-session theme: palette, active symbol preset name and the
/// resolved color flag. Passed by reference; there is no global state.
#[derive(Clone, Copy, Debug)]
pub struct UiTheme {
    pub name: ColorTheme,
    pub palette: ColorPalette,
    pub color: bool,
}

impl Default for UiTheme {
    fn default() -> Self {
        Self::new(ColorTheme::Default, true)
    }
}

impl UiTheme {
    pub fn new(name: ColorTheme, color: bool) -> Self {
        Self {
            name,
            palette: palette(name),
            color,
        }
    }

    /// Resolve the launch palette from `NOMO_TUI_THEME`, then any saved
    /// default, then the built-in default. Color support still follows the
    /// TS caps rule and is never affected by saving a palette.
    pub fn from_env() -> Self {
        let env: Vec<(String, String)> = std::env::vars().collect();
        let saved = saved_theme_path().and_then(|path| read_saved_theme(&path));
        let name = resolve_from_env(&env, saved);
        Self::new(name, color_enabled_from_env(&env))
    }

    /// Foreground color for a tone, or None in monochrome mode.
    pub fn fg(&self, tone: Tone) -> Option<Color> {
        if !self.color {
            return None;
        }
        let (r, g, b) = self.palette.tone(tone);
        Some(Color::Rgb(r, g, b))
    }

    /// Foreground-only style for a tone. Never sets a background.
    pub fn style(&self, tone: Tone) -> Style {
        match self.fg(tone) {
            Some(color) => Style::default().fg(color),
            None => Style::default(),
        }
    }

    /// Style for a tone plus text modifiers.
    pub fn styled(&self, tone: Tone, modifiers: Modifier) -> Style {
        self.style(tone).add_modifier(modifiers)
    }
}
