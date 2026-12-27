//! Motion and effects, ported 1:1 from the TypeScript source of truth
//! `packages/cli/src/tui/motion.ts`.
//!
//! Two rules shape everything here, exactly as in TypeScript. First, every
//! animation is a pure function of a frame counter, so two renders at the
//! same counter are byte identical and a paused frame is reproducible.
//! Second, no effect ever carries meaning that text does not already carry:
//! motion and colour both fail the same way on a monochrome terminal and on
//! a screen reader, so the shape of every effect must read on its own.
//!
//! One deliberate deviation from the TypeScript: `waveAt` there accepts a
//! `frame` parameter its body never uses, so the wave can never travel
//! despite every caller passing the motion frame and the doc comment
//! promising "one lit cell per column, moving right". The Rust port honours
//! the evident intent - the frame participates in the phase - and tests pin
//! the travelling behaviour.
//!
//! Width discipline: plain-text effects never exceed their requested cell
//! width (`fit`/`pad` semantics from `render.rs`); painted effects return
//! ratatui spans whose concatenated content respects the same cap.
//!
//! ASCII degradation: every glyph set has an honest ascii-tier form keyed
//! off `symbols.ascii`, exactly the pattern `render.rs` already uses for
//! sparklines and the activity strip.
#![allow(dead_code)] // wired into render.rs/main.rs by the integrator

use ratatui::style::Modifier;
use ratatui::text::Span;

use crate::render::{fit, pad, visible_len, Symbols};
use crate::theme::{Tone, UiTheme};

/// The workspace motion budget: at most one animation frame per 100 ms.
pub const MOTION_TICK_MS: u64 = 100;

/// Match /config at launch: an explicitly set current name wins even
/// when empty. Monochrome terminals can still animate.
pub fn enabled_from_env(env: &[(String, String)]) -> bool {
    let get = |name: &str| {
        env.iter()
            .find_map(|(key, value)| (key == name).then_some(value.as_str()))
    };
    let preference = get("NOMO_TUI_MOTION").or_else(|| get("VOID_TUI_MOTION"));
    get("TERM") != Some("dumb") && preference != Some("0")
}

/// The motion frame for elapsed time under the shared 100 ms budget,
/// exactly the TypeScript `motionFrameAt`.
pub fn motion_frame_at(elapsed_ms: u64) -> u64 {
    elapsed_ms / MOTION_TICK_MS
}

/// A frame counter. Every effect is a pure function of this.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Motion {
    pub frame: u64,
    /// `NOMO_TUI_MOTION=0` sets this false. Effects then render their base frame.
    pub enabled: bool,
    /// When true, effects hold their first frame instead of animating.
    pub reduced: bool,
}

impl Motion {
    pub fn new(frame: u64, enabled: bool, reduced: bool) -> Self {
        Self {
            frame,
            enabled,
            reduced,
        }
    }

    /// True while the effect may animate: motion enabled and not reduced.
    fn live(&self) -> bool {
        self.enabled && !self.reduced
    }
}

// Braille spinner: ten frames, one cell each, exactly the TypeScript SPINNER.
pub const SPINNER: [char; 10] = [
    '\u{28cb}', '\u{2819}', '\u{2839}', '\u{2838}', '\u{283c}', '\u{2834}', '\u{2826}', '\u{2827}',
    '\u{2807}', '\u{280f}',
];

/// The TypeScript HEAVY_SPINNER: heavier glyphs for destructive states.
pub const HEAVY_SPINNER: [char; 4] = ['\u{25d0}', '\u{25d3}', '\u{25d1}', '\u{25d2}'];

// The wave used by the running indicator, exactly the TypeScript WAVE.
const WAVE: [f64; 8] = [0.0, 0.25, 0.5, 0.75, 1.0, 0.75, 0.5, 0.25];

/// One wave sample. Deviation from TypeScript documented at the module
/// header: the frame participates so the wave actually travels right.
fn wave_at(column: u64, frame: u64, phase: u64) -> f64 {
    // Reduce the frame first: modular arithmetic makes this identical to
    // the raw sum, and huge frame counters can never overflow.
    let position = ((column + (frame % WAVE.len() as u64) + phase) % WAVE.len() as u64) as usize;
    WAVE[position]
}

// ---------------------------------------------------------------------------
// Painted-output helpers
// ---------------------------------------------------------------------------

/// Style one segment with the theme, exactly the TypeScript
/// `paint(text, tone, bold?)` contract: foreground colour when enabled,
/// bold as a modifier, never a background.
fn paint(text: impl Into<String>, tone: Tone, bold: bool, theme: &UiTheme) -> Span<'static> {
    let style = if bold {
        theme.styled(tone, Modifier::BOLD)
    } else {
        theme.style(tone)
    };
    Span::styled(text.into(), style)
}

/// Concatenated plain content of a span set - what a monochrome reader sees.
pub fn spans_text(spans: &[Span<'static>]) -> String {
    spans.iter().map(|span| span.content.as_ref()).collect()
}

// ---------------------------------------------------------------------------
// Spinners and markers
// ---------------------------------------------------------------------------

/// The running indicator, exactly the TypeScript `runningIndicator`: one
/// braille frame while live, the first frame when frozen. ASCII tier falls
/// back to the classic four-glyph wheel, the pre-motion spinner shape.
pub fn running_indicator(motion: Motion, symbols: &Symbols) -> String {
    if symbols.ascii {
        const WHEEL: [char; 4] = ['-', '\\', '|', '/'];
        let index = if motion.live() { motion.frame % 4 } else { 0 };
        return WHEEL[index as usize].to_string();
    }
    let index = if motion.live() {
        motion.frame % SPINNER.len() as u64
    } else {
        0
    };
    SPINNER[index as usize].to_string()
}

/// A pulsing marker for a pending approval, exactly the TypeScript
/// `approvalPulse`. Pulse, never blink: blink reads as an alarm.
pub fn approval_pulse(motion: Motion, symbols: &Symbols) -> String {
    if symbols.ascii {
        const STEPS: [char; 4] = ['*', 'o', '.', 'o'];
        let index = if motion.live() { motion.frame % 4 } else { 0 };
        return STEPS[index as usize].to_string();
    }
    const STEPS: [char; 4] = ['\u{25c9}', '\u{25ce}', '\u{25cb}', '\u{25ce}'];
    let index = if motion.live() {
        motion.frame % STEPS.len() as u64
    } else {
        0
    };
    STEPS[index as usize].to_string()
}

/// The marker for a state whose outcome is a refusal rather than a result,
/// exactly the TypeScript `cautionSpinner`: half the speed of the running
/// spinner on purpose. ASCII tier mirrors `render::caution_spinner_glyph`.
pub fn caution_spinner(motion: Motion, symbols: &Symbols) -> String {
    if symbols.ascii {
        return "!".to_string();
    }
    let index = if motion.live() {
        (motion.frame / 2) % HEAVY_SPINNER.len() as u64
    } else {
        0
    };
    HEAVY_SPINNER[index as usize].to_string()
}

/// A stable selection marker for list rows, exactly the TypeScript
/// `cursorMarker`. Selection is structural state, not activity: the glyph
/// never animates, so a static panel never flickers.
pub fn cursor_marker(selected: bool, symbols: &Symbols) -> String {
    if !selected {
        return "  ".to_string();
    }
    format!("{} ", symbols.select_marker)
}

/// A breathing dot for idle attention, exactly the TypeScript `idleBreath`.
/// Slow sine cadence, so it reads as calm rather than as activity.
pub fn idle_breath(motion: Motion, symbols: &Symbols) -> String {
    if symbols.ascii {
        if !motion.live() {
            return ".".to_string();
        }
        const STEPS: [char; 4] = ['.', 'o', 'O', 'o'];
        return STEPS[((motion.frame / 3) % 4) as usize].to_string();
    }
    if !motion.live() {
        return "\u{b7}".to_string();
    }
    const STEPS: [char; 4] = ['\u{b7}', '\u{2022}', '\u{25cf}', '\u{2022}'];
    STEPS[((motion.frame / 3) % STEPS.len() as u64) as usize].to_string()
}

/// A type-on cursor, exactly the TypeScript `typeCursor`. The block cursor
/// blinks on a slow cycle; a fast blink is the most common source of visual
/// noise in a terminal UI.
pub fn type_cursor(editing: bool, motion: Motion, symbols: &Symbols) -> String {
    if !editing {
        return " ".to_string();
    }
    let cycle = if motion.live() {
        (motion.frame / 4) % 2
    } else {
        1
    };
    if symbols.ascii {
        return if cycle == 0 { "|" } else { "_" }.to_string();
    }
    if cycle == 0 {
        "\u{258c}".to_string() // ▌
    } else {
        "\u{2588}".to_string() // █
    }
}

// ---------------------------------------------------------------------------
// Bars and meters
// ---------------------------------------------------------------------------

/// A progress bar with a lit wave travelling across the filled portion,
/// exactly the TypeScript `animatedBar`. The bar is plain text, so the shape
/// is readable without colour and the motion is decoration on top of a real
/// measurement. Never exceeds `width` cells.
pub fn animated_bar(
    value: f64,
    max: f64,
    width: usize,
    motion: Motion,
    tone: Tone,
    theme: &UiTheme,
    symbols: &Symbols,
) -> Vec<Span<'static>> {
    let (fill, _, empty) = if symbols.ascii {
        ('#', '=', '.')
    } else {
        ('\u{2588}', '\u{2593}', '\u{2591}') // █ ▓ ░
    };
    animated_bar_text(value, max, width, motion, symbols)
        .chars()
        .map(|glyph| {
            if glyph == empty {
                return paint(empty.to_string(), Tone::Muted, false, theme);
            }
            paint(glyph.to_string(), tone, glyph == fill, theme)
        })
        .collect()
}

/// The glyph sequence of `animated_bar` as plain text, for surfaces like the
/// status strip that paint a single colour across the whole bar. Same cells,
/// same travelling wave, never exceeds `width` cells.
pub fn animated_bar_text(
    value: f64,
    max: f64,
    width: usize,
    motion: Motion,
    symbols: &Symbols,
) -> String {
    let (fill, mid, empty) = if symbols.ascii {
        ('#', '=', '.')
    } else {
        ('\u{2588}', '\u{2593}', '\u{2591}') // █ ▓ ░
    };
    let safe_max = max.max(1.0);
    let cells = ((value / safe_max) * width as f64)
        .round()
        .clamp(0.0, width as f64) as usize;
    let mut out = String::with_capacity(width);
    for column in 0..width {
        if column >= cells {
            out.push(empty);
            continue;
        }
        let lit = if motion.live() {
            wave_at(column as u64, motion.frame, 0) > 0.6
        } else {
            column % 2 == 0
        };
        out.push(if lit { fill } else { mid });
    }
    out
}

/// A completion ring for a verified object, exactly the TypeScript
/// `completionRing`. The ring closes as the value approaches its maximum, so
/// the shape itself reports the measurement. A frozen frame still reports
/// the measured completion. ASCII tier: `o` empty, `O` partial, `#` full.
pub fn completion_ring(value: f64, max: f64, symbols: &Symbols) -> String {
    let safe_max = max.max(1.0);
    let filled = ((value / safe_max) * 8.0).round().clamp(0.0, 8.0);
    if symbols.ascii {
        if filled <= 0.0 {
            return "o".to_string();
        }
        if filled >= 8.0 {
            return "#".to_string();
        }
        return "O".to_string();
    }
    const FRAMES: [char; 5] = ['\u{25ef}', '\u{25d4}', '\u{25d1}', '\u{25d5}', '\u{25cf}'];
    let index =
        (((filled / 8.0) * (FRAMES.len() - 1) as f64).ceil() as usize).min(FRAMES.len() - 1);
    FRAMES[index].to_string()
}

/// A bar that fills left to right and loops while a run is active, exactly
/// the TypeScript `indeterminateBar`. When motion is off the shape says
/// "unknown" - a static fill would read as a fraction.
pub fn indeterminate_bar(width: usize, motion: Motion, symbols: &Symbols) -> String {
    let (fill, trail, rest) = if symbols.ascii {
        ('#', '-', '.')
    } else {
        ('\u{2588}', '\u{2591}', '\u{b7}') // █ ░ ·
    };
    if !motion.live() {
        let mut out = String::from("?");
        out.push_str(&rest.to_string().repeat(width.saturating_sub(1)));
        return out;
    }
    let cells = width as u64;
    let head = motion.frame % (cells + 6);
    let mut bar = String::new();
    for column in 0..cells {
        let distance = column as i64 - head as i64;
        bar.push(if (0..4).contains(&distance) {
            fill
        } else if (-3..0).contains(&distance) {
            trail
        } else {
            rest
        });
    }
    bar
}

/// A level meter for token or context usage, exactly the TypeScript
/// `levelMeter`. Segments rather than a bar, so a high value is countable at
/// a glance and the segments survive a narrow terminal.
pub fn level_meter(
    value: f64,
    max: f64,
    segments: usize,
    theme: &UiTheme,
    symbols: &Symbols,
) -> Vec<Span<'static>> {
    let (on, off) = if symbols.ascii {
        ('#', '-')
    } else {
        ('\u{25b0}', '\u{25b1}') // ▰ ▱
    };
    let safe_max = max.max(1.0);
    let filled = ((value / safe_max) * segments as f64)
        .round()
        .clamp(0.0, segments as f64) as usize;
    let ratio = value / safe_max;
    let tone = if ratio > 0.9 {
        Tone::R3
    } else if ratio > 0.7 {
        Tone::R2
    } else {
        Tone::Accent
    };
    let mut spans = Vec::with_capacity(segments);
    for index in 0..segments {
        if index < filled {
            spans.push(paint(on.to_string(), tone, false, theme));
        } else {
            spans.push(paint(off.to_string(), Tone::Muted, false, theme));
        }
    }
    spans
}

// ---------------------------------------------------------------------------
// Rows, waves and separators
// ---------------------------------------------------------------------------

/// A progress wave for the header, exactly the TypeScript `phaseWave`: one
/// styled row - the mark, a phase label, and the wave across the remaining
/// width. The label is always present so the motion never carries the
/// meaning on its own. Output is capped at `width` cells.
pub fn phase_wave(
    label: &str,
    width: usize,
    motion: Motion,
    theme: &UiTheme,
    symbols: &Symbols,
) -> Vec<Span<'static>> {
    let (heavy, mid, light) = if symbols.ascii {
        ('=', '-', '.')
    } else {
        ('\u{2501}', '\u{2500}', '\u{254c}') // ━ ─ ╌
    };
    let head = format!(" {label} ");
    let tail = width.saturating_sub(visible_len(&head));
    let mut spans = vec![paint(head, Tone::Accent, true, theme)];
    for column in 0..tail {
        let level = if motion.live() {
            wave_at(column as u64, motion.frame, 2)
        } else {
            (column % 4) as f64 / 4.0
        };
        let glyph = if level > 0.75 {
            heavy
        } else if level > 0.4 {
            mid
        } else {
            light
        };
        let tone = if level > 0.75 {
            Tone::Accent
        } else {
            Tone::Muted
        };
        spans.push(paint(glyph.to_string(), tone, false, theme));
    }
    // The tail math is cell-exact, but a wide character in the label could
    // still straddle; enforce the cap honestly like the TypeScript `fit`.
    let capped = fit(&spans_text(&spans), width, symbols);
    if capped == spans_text(&spans) {
        spans
    } else {
        vec![Span::raw(capped)]
    }
}

/// A tab underline that animates its weight, exactly the TypeScript
/// `tabUnderline`. The active tab keeps a filled bar and the inactive ones a
/// thin one, so the selected panel is visible without colour.
pub fn tab_underline(active: bool, width: usize, motion: Motion, symbols: &Symbols) -> String {
    let (thin, thick) = if symbols.ascii {
        ('-', '=')
    } else {
        ('\u{254c}', '\u{2501}')
    };
    if !active {
        return thin.to_string().repeat(width);
    }
    // The TypeScript pattern is four identical glyphs, so the frozen and the
    // live frame are the same bar - the weight is constant, the cadence slot
    // is what matters. Mirror it exactly.
    let _ = motion;
    thick.to_string().repeat(width)
}

/// A sweeping highlight across a row, exactly the TypeScript `sweepRow`.
/// Used when a result set changes; returns the row unchanged when motion is
/// off. The sweep is bounded so it never widens the row.
pub fn sweep_row(
    row: &str,
    width: usize,
    motion: Motion,
    theme: &UiTheme,
    symbols: &Symbols,
) -> Vec<Span<'static>> {
    if !motion.live() {
        return vec![Span::raw(fit(row, width, symbols))];
    }
    let span = visible_len(row) as u64;
    let cursor = motion.frame % (span + 4);
    let mut spans: Vec<Span<'static>> = Vec::new();
    // Exactly the TypeScript: the index is a character index while the span
    // and cursor count cells - the quirk is mirrored, not corrected.
    for (index, ch) in row.chars().enumerate() {
        let near = (index as i64 - cursor as i64).abs() < 2;
        if near && ch != ' ' {
            spans.push(paint(ch.to_string(), Tone::Warning, true, theme));
        } else {
            spans.push(Span::raw(ch.to_string()));
        }
    }
    // The sweep never widens the row, but the caller's cap still applies.
    let text = spans_text(&spans);
    if visible_len(&text) <= width {
        spans
    } else {
        vec![Span::raw(fit(&text, width, symbols))]
    }
}

/// A separator that carries activity, exactly the TypeScript `separator`.
/// A running session gets a lit separator so the boundary between panes is
/// visible while work is in flight.
pub fn separator(width: usize, motion: Motion, active: bool, symbols: &Symbols) -> String {
    let (light, mid, heavy) = if symbols.ascii {
        ('.', '-', '=')
    } else {
        ('\u{254c}', '\u{2500}', '\u{2501}') // ╌ ─ ━
    };
    if !active {
        return mid.to_string().repeat(width);
    }
    let glyphs = [light, mid, heavy, mid];
    let index = if motion.live() {
        (motion.frame % glyphs.len() as u64) as usize
    } else {
        1
    };
    glyphs[index].to_string().repeat(width)
}

// ---------------------------------------------------------------------------
// Labels, steppers and scrolling text
// ---------------------------------------------------------------------------

/// A padded status label, exactly the TypeScript `pill`. Its text stays
/// meaningful without colour. Motion-independent by design - the context is
/// accepted for a uniform call shape and never read.
pub fn pill(label: &str, tone: Tone, filled: bool, theme: &UiTheme) -> Span<'static> {
    paint(format!(" {label} "), tone, filled, theme)
}

/// A stepper for multi-phase work, exactly the TypeScript `stepper`. Each
/// phase gets a glyph: done, active, or pending. The active phase pulses,
/// and the phase name is always printed beside it.
pub fn stepper(phases: &[&str], current: usize, motion: Motion, symbols: &Symbols) -> Vec<String> {
    phases
        .iter()
        .enumerate()
        .map(|(index, phase)| {
            if index < current {
                format!("[{phase}]")
            } else if index == current {
                let marker = if motion.live() {
                    approval_pulse(motion, symbols)
                } else if symbols.ascii {
                    ">".to_string()
                } else {
                    "\u{25b8}".to_string() // ▸
                };
                format!("<{marker} {phase}>")
            } else {
                format!("  {phase}  ")
            }
        })
        .collect()
}

/// A marquee for a long single-line value such as a model id or a path,
/// exactly the TypeScript `marquee`. The text scrolls only when it does not
/// fit, and it is padded to width so the rest of the row does not jitter.
///
/// The TypeScript measures in characters, not cells; that quirk is mirrored
/// here, with the final `pad` enforcing the honest cell width regardless.
pub fn marquee(text: &str, width: usize, motion: Motion, symbols: &Symbols) -> String {
    if width == 0 {
        return String::new();
    }
    let plain: Vec<char> = text.chars().collect();
    if plain.len() <= width {
        return pad(text, width, symbols);
    }
    let start = if motion.live() {
        (motion.frame % plain.len() as u64) as usize
    } else {
        0
    };
    let mut window: Vec<char> = Vec::with_capacity(width);
    for index in start..(start + width).min(plain.len()) {
        window.push(plain[index]);
    }
    for &ch in plain.iter().take(width.saturating_sub(window.len())) {
        window.push(ch);
    }
    let window: String = window.into_iter().take(width).collect();
    pad(&window, width, symbols)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::{ASCII_SYMBOLS, UNICODE_SYMBOLS};

    fn live(frame: u64) -> Motion {
        Motion::new(frame, true, false)
    }

    fn frozen(frame: u64) -> Motion {
        Motion::new(frame, false, false)
    }

    fn reduced(frame: u64) -> Motion {
        Motion::new(frame, true, true)
    }

    fn theme() -> UiTheme {
        UiTheme::default()
    }

    // -- frame math --------------------------------------------------------

    #[test]
    fn motion_frame_at_matches_ts_budget() {
        assert_eq!(motion_frame_at(0), 0);
        assert_eq!(motion_frame_at(99), 0);
        assert_eq!(motion_frame_at(100), 1);
        assert_eq!(motion_frame_at(1_000_000), 10_000);
    }

    // -- spinners: determinism, frozen frames, ascii ------------------------

    #[test]
    fn running_indicator_is_deterministic() {
        assert_eq!(
            running_indicator(live(7), &UNICODE_SYMBOLS),
            running_indicator(live(7), &UNICODE_SYMBOLS)
        );
        assert_ne!(
            running_indicator(live(0), &UNICODE_SYMBOLS),
            running_indicator(live(1), &UNICODE_SYMBOLS)
        );
    }

    #[test]
    fn running_indicator_frozen_holds_first_frame() {
        assert_eq!(
            running_indicator(frozen(9), &UNICODE_SYMBOLS),
            running_indicator(live(0), &UNICODE_SYMBOLS)
        );
        assert_eq!(
            running_indicator(reduced(9), &UNICODE_SYMBOLS),
            running_indicator(live(0), &UNICODE_SYMBOLS)
        );
    }

    #[test]
    fn running_indicator_ascii_uses_wheel() {
        assert_eq!(running_indicator(live(0), &ASCII_SYMBOLS), "-");
        assert_eq!(running_indicator(live(1), &ASCII_SYMBOLS), "\\");
        assert_eq!(running_indicator(live(2), &ASCII_SYMBOLS), "|");
        assert_eq!(running_indicator(live(3), &ASCII_SYMBOLS), "/");
        assert_eq!(running_indicator(live(4), &ASCII_SYMBOLS), "-");
    }

    #[test]
    fn approval_pulse_cycles_and_freezes() {
        assert_eq!(approval_pulse(live(0), &UNICODE_SYMBOLS), "\u{25c9}");
        assert_eq!(approval_pulse(live(2), &UNICODE_SYMBOLS), "\u{25cb}");
        assert_eq!(approval_pulse(frozen(2), &UNICODE_SYMBOLS), "\u{25c9}");
        assert_eq!(approval_pulse(live(0), &ASCII_SYMBOLS), "*");
        assert_eq!(approval_pulse(live(2), &ASCII_SYMBOLS), ".");
    }

    #[test]
    fn caution_spinner_half_speed() {
        // Half cadence: frames 0 and 1 share a glyph, frame 2 advances.
        assert_eq!(
            caution_spinner(live(0), &UNICODE_SYMBOLS),
            caution_spinner(live(1), &UNICODE_SYMBOLS)
        );
        assert_ne!(
            caution_spinner(live(1), &UNICODE_SYMBOLS),
            caution_spinner(live(2), &UNICODE_SYMBOLS)
        );
        assert_eq!(
            caution_spinner(frozen(8), &UNICODE_SYMBOLS),
            caution_spinner(live(0), &UNICODE_SYMBOLS)
        );
        assert_eq!(caution_spinner(live(3), &ASCII_SYMBOLS), "!");
    }

    #[test]
    fn cursor_marker_is_structural() {
        assert_eq!(cursor_marker(true, &UNICODE_SYMBOLS), "\u{25b8} ");
        assert_eq!(cursor_marker(true, &ASCII_SYMBOLS), "> ");
        assert_eq!(cursor_marker(false, &UNICODE_SYMBOLS), "  ");
    }

    #[test]
    fn idle_breath_slow_cycle() {
        assert_eq!(idle_breath(frozen(99), &UNICODE_SYMBOLS), "\u{b7}");
        assert_eq!(idle_breath(live(0), &UNICODE_SYMBOLS), "\u{b7}");
        assert_eq!(idle_breath(live(6), &UNICODE_SYMBOLS), "\u{25cf}");
        assert_eq!(idle_breath(live(6), &ASCII_SYMBOLS), "O");
    }

    #[test]
    fn type_cursor_blinks_slowly() {
        assert_eq!(type_cursor(false, live(0), &UNICODE_SYMBOLS), " ");
        assert_eq!(type_cursor(true, live(0), &UNICODE_SYMBOLS), "\u{258c}");
        assert_eq!(type_cursor(true, live(4), &UNICODE_SYMBOLS), "\u{2588}");
        // Frozen editing cursor is the solid block, exactly the TS cycle=1.
        assert_eq!(type_cursor(true, frozen(0), &UNICODE_SYMBOLS), "\u{2588}");
        assert!(["|", "_"].contains(&type_cursor(true, live(0), &ASCII_SYMBOLS).as_str()));
    }

    // -- bars: width caps, frozen honesty, ascii -----------------------------

    #[test]
    fn animated_bar_never_exceeds_width() {
        for frame in [0u64, 1, 7, 1_000_000] {
            for width in [0usize, 1, 5, 40] {
                let spans = animated_bar(
                    3.0,
                    10.0,
                    width,
                    live(frame),
                    Tone::Accent,
                    &theme(),
                    &UNICODE_SYMBOLS,
                );
                assert_eq!(spans.len(), width);
                assert_eq!(visible_len(&spans_text(&spans)), width);
            }
        }
    }

    #[test]
    fn animated_bar_is_deterministic_and_animated() {
        let a = animated_bar(
            5.0,
            10.0,
            20,
            live(3),
            Tone::Accent,
            &theme(),
            &UNICODE_SYMBOLS,
        );
        let b = animated_bar(
            5.0,
            10.0,
            20,
            live(3),
            Tone::Accent,
            &theme(),
            &UNICODE_SYMBOLS,
        );
        assert_eq!(spans_text(&a), spans_text(&b));
        // The wave travels: the filled portion changes shape across frames.
        let c = animated_bar(
            5.0,
            10.0,
            20,
            live(4),
            Tone::Accent,
            &theme(),
            &UNICODE_SYMBOLS,
        );
        assert_ne!(spans_text(&a), spans_text(&c));
    }

    #[test]
    fn animated_bar_frozen_uses_alternating_fill() {
        let spans = animated_bar(
            10.0,
            10.0,
            4,
            frozen(0),
            Tone::Accent,
            &theme(),
            &UNICODE_SYMBOLS,
        );
        assert_eq!(spans_text(&spans), "\u{2588}\u{2593}\u{2588}\u{2593}");
    }

    #[test]
    fn animated_bar_empty_fill_is_all_shade() {
        let spans = animated_bar(
            0.0,
            10.0,
            3,
            live(0),
            Tone::Accent,
            &theme(),
            &UNICODE_SYMBOLS,
        );
        assert_eq!(spans_text(&spans), "\u{2591}\u{2591}\u{2591}");
    }

    #[test]
    fn animated_bar_ascii_tier() {
        let spans = animated_bar(
            10.0,
            10.0,
            4,
            frozen(0),
            Tone::Accent,
            &theme(),
            &ASCII_SYMBOLS,
        );
        assert_eq!(spans_text(&spans), "#=#=");
        let empty = animated_bar(
            0.0,
            10.0,
            2,
            live(0),
            Tone::Accent,
            &theme(),
            &ASCII_SYMBOLS,
        );
        assert_eq!(spans_text(&empty), "..");
    }

    #[test]
    fn completion_ring_reports_measurement_when_frozen() {
        assert_eq!(completion_ring(0.0, 10.0, &UNICODE_SYMBOLS), "\u{25ef}");
        assert_eq!(completion_ring(10.0, 10.0, &UNICODE_SYMBOLS), "\u{25cf}");
        assert_eq!(completion_ring(5.0, 10.0, &UNICODE_SYMBOLS), "\u{25d1}");
        assert_eq!(completion_ring(0.0, 10.0, &ASCII_SYMBOLS), "o");
        assert_eq!(completion_ring(10.0, 10.0, &ASCII_SYMBOLS), "#");
        assert_eq!(completion_ring(5.0, 10.0, &ASCII_SYMBOLS), "O");
    }

    #[test]
    fn indeterminate_bar_loops_and_caps_width() {
        for width in [0usize, 1, 8] {
            assert_eq!(
                visible_len(&indeterminate_bar(width, live(5), &UNICODE_SYMBOLS)),
                width
            );
        }
        assert_ne!(
            indeterminate_bar(10, live(0), &UNICODE_SYMBOLS),
            indeterminate_bar(10, live(1), &UNICODE_SYMBOLS)
        );
    }

    #[test]
    fn indeterminate_bar_frozen_says_unknown() {
        // Not a fraction: the frozen shape cannot be mistaken for progress.
        assert_eq!(
            indeterminate_bar(6, frozen(3), &UNICODE_SYMBOLS),
            "?\u{b7}\u{b7}\u{b7}\u{b7}\u{b7}"
        );
        assert_eq!(indeterminate_bar(1, frozen(3), &UNICODE_SYMBOLS), "?");
        assert_eq!(indeterminate_bar(0, frozen(3), &UNICODE_SYMBOLS), "?");
        assert_eq!(indeterminate_bar(4, frozen(0), &ASCII_SYMBOLS), "?...");
    }

    #[test]
    fn level_meter_counts_segments() {
        let spans = level_meter(5.0, 10.0, 8, &theme(), &UNICODE_SYMBOLS);
        let text = spans_text(&spans);
        assert_eq!(visible_len(&text), 8);
        assert_eq!(text.matches('\u{25b0}').count(), 4);
        let ascii = level_meter(10.0, 10.0, 4, &theme(), &ASCII_SYMBOLS);
        assert_eq!(spans_text(&ascii), "####");
    }

    #[test]
    fn level_meter_huge_values_clamp() {
        let spans = level_meter(1.0e9, 10.0, 8, &theme(), &UNICODE_SYMBOLS);
        assert_eq!(spans_text(&spans).matches('\u{25b0}').count(), 8);
        let zero = level_meter(-5.0, 10.0, 8, &theme(), &UNICODE_SYMBOLS);
        assert_eq!(spans_text(&zero).matches('\u{25b1}').count(), 8);
    }

    // -- rows and separators -------------------------------------------------

    #[test]
    fn phase_wave_never_exceeds_width() {
        for frame in [0u64, 3, 999_999] {
            for width in [0usize, 1, 6, 30] {
                let spans = phase_wave(
                    "Writing response",
                    width,
                    live(frame),
                    &theme(),
                    &UNICODE_SYMBOLS,
                );
                assert!(
                    visible_len(&spans_text(&spans)) <= width,
                    "frame {frame} width {width}"
                );
            }
        }
    }

    #[test]
    fn phase_wave_label_always_present() {
        let spans = phase_wave("abc", 20, live(0), &theme(), &UNICODE_SYMBOLS);
        assert!(spans_text(&spans).starts_with(" abc "));
    }

    #[test]
    fn phase_wave_is_deterministic_and_travels() {
        let a = phase_wave("x", 20, live(0), &theme(), &UNICODE_SYMBOLS);
        let b = phase_wave("x", 20, live(0), &theme(), &UNICODE_SYMBOLS);
        assert_eq!(spans_text(&a), spans_text(&b));
        let c = phase_wave("x", 20, live(1), &theme(), &UNICODE_SYMBOLS);
        assert_ne!(spans_text(&a), spans_text(&c));
    }

    #[test]
    fn tab_underline_widths() {
        assert_eq!(
            tab_underline(false, 4, live(0), &UNICODE_SYMBOLS),
            "\u{254c}\u{254c}\u{254c}\u{254c}"
        );
        assert_eq!(
            tab_underline(true, 4, live(0), &UNICODE_SYMBOLS),
            "\u{2501}\u{2501}\u{2501}\u{2501}"
        );
        assert_eq!(tab_underline(true, 3, live(9), &ASCII_SYMBOLS), "===");
        assert_eq!(tab_underline(false, 0, live(0), &UNICODE_SYMBOLS), "");
    }

    #[test]
    fn sweep_row_frozen_is_row_unchanged() {
        let spans = sweep_row("hello", 10, frozen(2), &theme(), &UNICODE_SYMBOLS);
        assert_eq!(spans_text(&spans), "hello");
        let reduced_spans = sweep_row("hello", 10, reduced(2), &theme(), &UNICODE_SYMBOLS);
        assert_eq!(spans_text(&reduced_spans), "hello");
    }

    #[test]
    fn sweep_row_never_widens() {
        for frame in 0..20u64 {
            let spans = sweep_row("abcdefgh", 6, live(frame), &theme(), &UNICODE_SYMBOLS);
            assert!(visible_len(&spans_text(&spans)) <= 6, "frame {frame}");
        }
        // Without a tighter cap the sweep returns the row's own width.
        let spans = sweep_row("abcdefgh", 100, live(0), &theme(), &UNICODE_SYMBOLS);
        assert_eq!(visible_len(&spans_text(&spans)), 8);
    }

    #[test]
    fn sweep_row_is_deterministic() {
        let a = sweep_row("result row", 100, live(4), &theme(), &UNICODE_SYMBOLS);
        let b = sweep_row("result row", 100, live(4), &theme(), &UNICODE_SYMBOLS);
        assert_eq!(spans_text(&a), spans_text(&b));
    }

    #[test]
    fn separator_inactive_is_flat() {
        assert_eq!(
            separator(3, live(5), false, &UNICODE_SYMBOLS),
            "\u{2500}\u{2500}\u{2500}"
        );
        assert_eq!(separator(0, live(5), true, &UNICODE_SYMBOLS), "");
    }

    #[test]
    fn separator_active_freezes_on_mid() {
        // Frozen index 1 exactly like the TypeScript.
        assert_eq!(
            separator(2, frozen(5), true, &UNICODE_SYMBOLS),
            "\u{2500}\u{2500}"
        );
        assert_eq!(separator(2, live(2), true, &ASCII_SYMBOLS), "==");
    }

    // -- labels, steppers, marquee --------------------------------------------

    #[test]
    fn pill_pads_label() {
        let span = pill("ok", Tone::Success, false, &theme());
        assert_eq!(span.content.as_ref(), " ok ");
    }

    #[test]
    fn stepper_marks_done_active_pending() {
        let rows = stepper(&["scan", "fix", "verify"], 1, live(0), &UNICODE_SYMBOLS);
        assert_eq!(rows[0], "[scan]");
        assert!(rows[1].starts_with('<') && rows[1].ends_with('>'));
        assert!(rows[1].contains("fix"));
        assert_eq!(rows[2], "  verify  ");
        // Frozen active marker is the static triangle, exactly the TS.
        let frozen_rows = stepper(&["a"], 0, frozen(3), &UNICODE_SYMBOLS);
        assert_eq!(frozen_rows[0], "<\u{25b8} a>");
        let ascii_rows = stepper(&["a"], 0, frozen(3), &ASCII_SYMBOLS);
        assert_eq!(ascii_rows[0], "<> a>");
    }

    #[test]
    fn marquee_fits_short_text() {
        assert_eq!(marquee("abc", 6, live(0), &UNICODE_SYMBOLS), "abc   ");
        assert_eq!(marquee("abc", 0, live(0), &UNICODE_SYMBOLS), "");
    }

    #[test]
    fn marquee_scrolls_long_text() {
        let text = "abcdefgh";
        let first = marquee(text, 4, live(0), &UNICODE_SYMBOLS);
        assert_eq!(first, "abcd");
        let scrolled = marquee(text, 4, live(1), &UNICODE_SYMBOLS);
        assert_eq!(scrolled, "bcde");
        // Wraparound: the tail concatenates the head, exactly the TS.
        let wrapped = marquee(text, 4, live(7), &UNICODE_SYMBOLS);
        assert_eq!(wrapped, "habc");
    }

    #[test]
    fn marquee_frozen_holds_start() {
        assert_eq!(marquee("abcdefgh", 4, frozen(5), &UNICODE_SYMBOLS), "abcd");
        for frame in 0..16u64 {
            assert_eq!(
                visible_len(&marquee("abcdefgh", 4, live(frame), &UNICODE_SYMBOLS)),
                4
            );
        }
    }

    // -- edge cases ------------------------------------------------------------

    #[test]
    fn huge_frame_indices_never_panic() {
        let huge = live(u64::MAX - 1);
        let _ = running_indicator(huge, &UNICODE_SYMBOLS);
        let _ = approval_pulse(huge, &UNICODE_SYMBOLS);
        let _ = caution_spinner(huge, &UNICODE_SYMBOLS);
        let _ = idle_breath(huge, &UNICODE_SYMBOLS);
        let _ = type_cursor(true, huge, &UNICODE_SYMBOLS);
        let _ = indeterminate_bar(10, huge, &UNICODE_SYMBOLS);
        let _ = separator(5, huge, true, &UNICODE_SYMBOLS);
        let _ = marquee("scrolling text", 5, huge, &UNICODE_SYMBOLS);
        let _ = animated_bar(1.0, 2.0, 10, huge, Tone::Accent, &theme(), &UNICODE_SYMBOLS);
        let _ = phase_wave("x", 10, huge, &theme(), &UNICODE_SYMBOLS);
        let _ = sweep_row("row", 10, huge, &theme(), &UNICODE_SYMBOLS);
    }

    #[test]
    fn width_zero_and_one_are_safe() {
        assert!(animated_bar(
            1.0,
            1.0,
            0,
            live(0),
            Tone::Accent,
            &theme(),
            &UNICODE_SYMBOLS
        )
        .is_empty());
        assert_eq!(
            visible_len(&indeterminate_bar(1, live(0), &UNICODE_SYMBOLS)),
            1
        );
        assert_eq!(
            visible_len(&separator(1, live(0), true, &UNICODE_SYMBOLS)),
            1
        );
        assert_eq!(
            visible_len(&tab_underline(true, 1, live(0), &UNICODE_SYMBOLS)),
            1
        );
        assert!(
            phase_wave("label", 0, live(0), &theme(), &UNICODE_SYMBOLS).is_empty()
                || visible_len(&spans_text(&phase_wave(
                    "label",
                    0,
                    live(0),
                    &theme(),
                    &UNICODE_SYMBOLS
                ))) == 0
        );
    }
}
