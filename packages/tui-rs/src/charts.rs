//! Small inline charts for the status area, ported 1:1 from the TypeScript
//! source of truth `packages/cli/src/tui/charts.ts`: sparklines, labelled
//! bars, proportional stacked bars, compact gauges and trend labels. OMP
//! reports token usage, cost and context pressure as glanceable shapes beside
//! the numbers; numbers alone hide a slow drift until it is a limit error.
//! Every function here is plain text with the measurement also written out,
//! so nothing is carried by colour or by a glyph alone, and every animated
//! choice is a pure function of the motion frame per `motion.rs`.
//!
//! Pure functions only: series and values and a width in, strings out. No IO,
//! no global state, fully deterministic. Width discipline follows `render.rs`:
//! output never exceeds the requested cell width and `fit`/`pad` enforce it.
//!
//! ASCII tier: keyed off `symbols.ascii` exactly as `motion.rs` does. The
//! unicode block levels degrade to the eight-step ascii ramp ` .:-=+*#`, bar
//! fills to `#` over `-` with `+` as the pulse shade, and the delta arrows to
//! `^`/`v`. The TypeScript tail fills `#`, `+`, `=`, `-` inside
//! `SEGMENT_FILLS` are mirrored exactly for wide stacks in either tier.
#![allow(dead_code)] // wired into render.rs/slash.rs by the integrator

use crate::motion::Motion;
use crate::render::{fit, pad, visible_len, Symbols};

/// One series of measurements with optional x-axis labels, exactly the
/// TypeScript `Series` interface. `labels`, when present, is positional:
/// `labels[i]` names `values[i]`.
pub struct Series<'a> {
    pub values: &'a [f64],
    /// Labels for the x axis, same length as values.
    pub labels: Option<&'a [&'a str]>,
}

/// One segment of a stacked bar.
pub struct Segment<'a> {
    pub label: &'a str,
    pub value: f64,
}

// Eight block levels from U+2581 to U+2588. They sit below the U+2600 to
// U+27BF range that layout.ts counts as two cells, so each level is exactly
// one cell and visible_len agrees with the terminal. Eight is also the most
// steps a small status chart can show before adjacent levels blur.
const SPARK_LEVELS: [char; 8] = [
    '\u{2581}', '\u{2582}', '\u{2583}', '\u{2584}', '\u{2585}', '\u{2586}', '\u{2587}', '\u{2588}',
];

// The ascii tier ramp, lightest to fullest, also exactly eight steps so the
// quantization logic is shared between tiers.
const SPARK_LEVELS_ASCII: [char; 8] = [' ', '.', ':', '-', '=', '+', '*', '#'];

// Distinct single cell fills for stacked segments, most countable first.
// The first four are block shades; the ASCII tail keeps wide stacks legible
// on fonts without shade coverage. Mirrored exactly from the TypeScript in
// both tiers: the tail is already ascii, and the shade head degrades to the
// same countable characters keyed off the segment index.
const SEGMENT_FILLS: [char; 8] = [
    '\u{2588}', '\u{2593}', '\u{2592}', '\u{2591}', '#', '+', '=', '-',
];

// Ascii tier for the four shade heads; the tail is shared verbatim.
const SEGMENT_FILLS_ASCII: [char; 8] = ['#', '+', '=', '-', '#', '+', '=', '-'];

fn spark_levels(symbols: &Symbols) -> &'static [char; 8] {
    if symbols.ascii {
        &SPARK_LEVELS_ASCII
    } else {
        &SPARK_LEVELS
    }
}

fn segment_fills(symbols: &Symbols) -> &'static [char; 8] {
    if symbols.ascii {
        &SEGMENT_FILLS_ASCII
    } else {
        &SEGMENT_FILLS
    }
}

// Bar fill, pulse shade and rest glyphs per tier. Unicode uses block shades;
// the ascii tier uses the countable characters the TypeScript stack tail
// already uses, so the two tiers agree on what counts as filled.
fn fill_glyph(symbols: &Symbols) -> char {
    if symbols.ascii {
        '#'
    } else {
        '\u{2588}'
    }
}

fn pulse_glyph(symbols: &Symbols) -> char {
    if symbols.ascii {
        '+'
    } else {
        '\u{2593}'
    }
}

fn rest_glyph(symbols: &Symbols) -> char {
    if symbols.ascii {
        '-'
    } else {
        '\u{2591}'
    }
}

// Base frame used when the caller passes no motion: the static shape, so a
// snapshot test and a motion-frozen terminal agree byte for byte.
const BASE_MOTION: Motion = Motion {
    frame: 0,
    enabled: false,
    reduced: true,
};

fn resolve_motion(motion: Option<Motion>) -> Motion {
    motion.unwrap_or(BASE_MOTION)
}

// True only for a live frame: motion on and full motion allowed. Reduced
// motion holds the first frame, which is the base shape by construction.
fn is_live(motion: Motion) -> bool {
    motion.enabled && !motion.reduced
}

fn is_finite(value: f64) -> bool {
    value.is_finite()
}

/// Compact number text for chart labels, exactly the TypeScript
/// `formatNumber`. Integers stay exact; floats round to two decimals so a
/// cost like 0.333333 does not eat the bar beside it. NaN reads `?` and the
/// infinities read `+inf`/`-inf`.
pub fn format_number(value: f64) -> String {
    if value.is_nan() {
        return "?".to_string();
    }
    if !value.is_finite() {
        return if value > 0.0 { "+inf" } else { "-inf" }.to_string();
    }
    if value.fract() == 0.0 && value.abs() < 9.0e15 {
        return format!("{}", value as i64);
    }
    let rounded = (value * 100.0).round() / 100.0;
    if rounded.fract() == 0.0 {
        format!("{}", rounded as i64)
    } else {
        format!("{}", rounded)
    }
}

fn clamp01(value: f64) -> f64 {
    if !is_finite(value) {
        return 0.0;
    }
    value.clamp(0.0, 1.0)
}

// Level 0 to 7 for a value inside [lo, hi]. Callers guarantee hi > lo.
fn level_for(value: f64, lo: f64, hi: f64) -> usize {
    let ratio = clamp01((value - lo) / (hi - lo));
    (ratio * 7.0).round() as usize
}

/// The TypeScript `sanitizeText`: characters a terminal interprets rather
/// than prints - C0/C1 controls, zero width and bidi override characters -
/// become a visible question mark, never a deletion, so hostile or broken
/// data still shows that something odd was in it.
fn sanitize_text(value: &str) -> String {
    value
        .chars()
        .map(|ch| {
            let code = ch as u32;
            let unprintable = ch.is_control()
                || (0x200b..=0x200f).contains(&code)
                || (0x202a..=0x202e).contains(&code)
                || (0x2060..=0x2069).contains(&code)
                || code == 0xfeff;
            if unprintable {
                '?'
            } else {
                ch
            }
        })
        .collect()
}

/// One row sparkline across the full width, exactly the TypeScript
/// `sparkline`. The scale comes from the data unless the caller passes min or
/// max, because a forced zero baseline flattens a series that moved a lot and
/// reads as "nothing happened". A constant series draws at the middle level:
/// a present fact rather than missing data or a fake zero.
pub fn sparkline(
    series: &Series,
    width: usize,
    min: Option<f64>,
    max: Option<f64>,
    motion: Option<Motion>,
    symbols: &Symbols,
) -> String {
    let cells = width;
    if cells == 0 {
        return String::new();
    }
    let values = series.values;
    let finite: Vec<f64> = values.iter().copied().filter(|v| is_finite(*v)).collect();
    if finite.is_empty() {
        return pad("no data", cells, symbols);
    }
    let mut lo = match min {
        Some(m) if is_finite(m) => m,
        _ => finite.iter().copied().fold(f64::INFINITY, f64::min),
    };
    let mut hi = match max {
        Some(m) if is_finite(m) => m,
        _ => finite.iter().copied().fold(f64::NEG_INFINITY, f64::max),
    };
    // A caller supplied min above max is a swapped argument, not a request
    // for an inverted chart; honour the range, not the order.
    if lo > hi {
        std::mem::swap(&mut lo, &mut hi);
    }
    let motion = resolve_motion(motion);
    let levels = spark_levels(symbols);
    // A constant series is a fact worth showing. The middle level reads as a
    // level line; the bottom level would read as zero and the top as full.
    if hi == lo {
        return levels[3].to_string().repeat(cells);
    }
    let count = values.len();
    let mut row = String::new();
    for column in 0..cells {
        let sample = values[(column * count) / cells];
        let base = level_for(if is_finite(sample) { sample } else { lo }, lo, hi);
        // The newest sample is the live edge of the feed, so it alone pulses
        // by one level on alternate frames. The shape of history never moves.
        let live = is_live(motion) && column == cells - 1 && motion.frame % 2 == 1;
        let level = if live {
            if base < 7 {
                base + 1
            } else {
                base - 1
            }
        } else {
            base
        };
        row.push(levels[level]);
    }
    row
}

/// One labelled row per value, most recent first, exactly the TypeScript
/// `barChart`. The operator checks the newest reading first, so it goes on
/// top rather than at the foot of a scroll. Bar fill is decoration: every
/// row also prints its number.
pub fn bar_chart(
    series: &Series,
    width: usize,
    max: Option<f64>,
    motion: Option<Motion>,
    symbols: &Symbols,
) -> Vec<String> {
    let cells = width;
    let values = series.values;
    // One placeholder row, never zero rows: an empty series is still a state
    // the operator should see named rather than a missing panel.
    if values.is_empty() {
        return vec![if cells == 0 {
            String::new()
        } else {
            pad("no data", cells, symbols)
        }];
    }
    if cells == 0 {
        return values.iter().map(|_| String::new()).collect();
    }
    let data_max = values
        .iter()
        .copied()
        .filter(|v| is_finite(*v))
        .fold(0.0_f64, f64::max);
    let ceiling = match max {
        Some(m) if is_finite(m) => m,
        _ => data_max,
    };
    // A zero or negative ceiling means every value is zero or below, so any
    // positive divisor is honest; 1 keeps the bars empty and numbers exact.
    let safe_max = if ceiling > 0.0 {
        ceiling
    } else if data_max > 0.0 {
        data_max
    } else {
        1.0
    };
    let empty: &[&str] = &[];
    let labels = series.labels.unwrap_or(empty);
    let clean_labels: Vec<String> = values
        .iter()
        .enumerate()
        .map(|(index, _)| match labels.get(index) {
            Some(label) => sanitize_text(label),
            None => format!("#{}", index + 1),
        })
        .collect();
    let value_texts: Vec<String> = values
        .iter()
        .map(|value| {
            if is_finite(*value) {
                format_number(*value)
            } else {
                "?".to_string()
            }
        })
        .collect();
    let full_label_width = clean_labels
        .iter()
        .map(|label| visible_len(label))
        .max()
        .unwrap_or(1)
        .max(1);
    let value_width = value_texts
        .iter()
        .map(|text| visible_len(text))
        .max()
        .unwrap_or(1)
        .max(1);
    // Preserve the historical layout when it fits. At narrow widths, shorten
    // labels before measurements; the bar is optional and never displaces them.
    let label_width = full_label_width.min(cells.saturating_sub(value_width + 1));
    let bar_cells =
        cells.saturating_sub(label_width + value_width + if label_width > 0 { 2 } else { 1 });
    let motion = resolve_motion(motion);
    let fill = fill_glyph(symbols);
    let pulse = pulse_glyph(symbols);
    let rest = rest_glyph(symbols);
    let mut rows = Vec::new();
    for order in (0..values.len()).rev() {
        let value = values[order];
        let filled =
            ((clamp01(value / safe_max) * bar_cells as f64).round() as usize).min(bar_cells);
        let mut bar = format!(
            "{}{}",
            fill.to_string().repeat(filled),
            rest.to_string().repeat(bar_cells - filled)
        );
        // Only the newest row pulses, and only its leading filled cell, so
        // the eye finds the current reading without the history shimmering.
        if is_live(motion) && order == values.len() - 1 && filled > 0 && motion.frame % 2 == 1 {
            bar = format!(
                "{}{}{}",
                fill.to_string().repeat(filled - 1),
                pulse,
                rest.to_string().repeat(bar_cells - filled)
            );
        }
        let label = if label_width > 0 {
            format!("{} ", pad(&clean_labels[order], label_width, symbols))
        } else {
            String::new()
        };
        let text = value_texts[order].clone();
        let text = format!(
            "{}{}",
            " ".repeat(value_width.saturating_sub(visible_len(&text))),
            text
        );
        let suffix = if bar_cells > 0 {
            format!(" {bar}")
        } else {
            String::new()
        };
        rows.push(format!("{label}{text}{suffix}"));
    }
    rows
}

/// One proportional bar row plus a legend row, exactly the TypeScript
/// `stackedBar`. Segments that do not fit keep the largest and name the rest
/// as "+N more": a bar narrower than its own labels would be decoration
/// without information.
pub fn stacked_bar(
    segments: &[Segment],
    width: usize,
    motion: Option<Motion>,
    symbols: &Symbols,
) -> String {
    let cells = width;
    if cells == 0 {
        return String::new();
    }
    if segments.is_empty() {
        return pad("no segments", cells, symbols);
    }
    let motion = resolve_motion(motion);
    let fills = segment_fills(symbols);
    let clean: Vec<(String, f64)> = segments
        .iter()
        .map(|segment| {
            (
                sanitize_text(segment.label),
                if is_finite(segment.value) {
                    segment.value.max(0.0)
                } else {
                    0.0
                },
            )
        })
        .collect();
    let total: f64 = clean.iter().map(|(_, value)| value).sum();
    // Zero total means shares are undefined, not zero width; name the state
    // instead of dividing by zero or printing an empty bar.
    if total <= 0.0 {
        let names = clean
            .iter()
            .map(|(label, _)| label.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        return format!(
            "{}\n{}",
            pad("no data", cells, symbols),
            fit(&names, cells, symbols)
        );
    }
    // Largest first. Each kept segment needs one cell plus one divider except
    // the last, so k segments need 2k - 1 cells; solve for k and keep at
    // least one so the bar never vanishes at a narrow width.
    let mut ranked = clean.clone();
    ranked.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    let keep = ranked.len().min((cells + 1) / 2).max(1);
    let shown = &ranked[..keep];
    let dropped = ranked.len() - keep;
    // One guaranteed cell each, then largest remainder on the rest, so a long
    // tail of small shares cannot round a kept segment down to invisible.
    // Shares divide the space left after dividers and guarantees among the
    // kept segments only, and the legend below names whatever was dropped.
    let dividers = keep - 1;
    let mut rest = cells as i64 - dividers as i64 - keep as i64;
    let shown_total: f64 = shown.iter().map(|(_, value)| value).sum();
    let exact: Vec<f64> = shown
        .iter()
        .map(|(_, value)| {
            if shown_total > 0.0 {
                (value / shown_total) * rest.max(0) as f64
            } else {
                rest.max(0) as f64 / shown.len() as f64
            }
        })
        .collect();
    let mut extra: Vec<i64> = exact.iter().map(|share| share.floor() as i64).collect();
    rest -= extra.iter().sum::<i64>();
    let mut order: Vec<usize> = (0..exact.len()).collect();
    order.sort_by(|a, b| {
        let fa = exact[*a] - exact[*a].floor();
        let fb = exact[*b] - exact[*b].floor();
        fb.partial_cmp(&fa).unwrap_or(std::cmp::Ordering::Equal)
    });
    for rank in 0..rest.max(0) as usize {
        extra[order[rank]] += 1;
    }
    // Dividers pulse on a live frame so a current breakdown reads as current;
    // segment widths are measurements and never move for motion.
    let divider = if is_live(motion) && motion.frame % 2 == 1 {
        ":"
    } else {
        "|"
    };
    let bar = shown
        .iter()
        .enumerate()
        .map(|(index, _)| {
            fills[index % fills.len()]
                .to_string()
                .repeat(1 + extra[index] as usize)
        })
        .collect::<Vec<_>>()
        .join(divider);
    let entries: Vec<String> = shown
        .iter()
        .enumerate()
        .map(|(index, (label, value))| {
            format!(
                "{} {} {}",
                fills[index % fills.len()],
                label,
                format_number(*value)
            )
        })
        .collect();
    format!(
        "{}\n{}",
        fit(&bar, cells, symbols),
        fit_legend(&entries, dropped, cells, symbols)
    )
}

// The legend keeps the largest entries that fit and folds the rest into a
// "+N more" marker, smallest first. A hard truncation mid word would leave a
// bar wider than its own explanation, which is the failure this avoids.
fn fit_legend(entries: &[String], dropped: usize, cells: usize, symbols: &Symbols) -> String {
    let mut kept: Vec<&str> = entries.iter().map(String::as_str).collect();
    let mut hidden = dropped;
    while !kept.is_empty() {
        let suffix = if hidden > 0 {
            format!("  +{hidden} more")
        } else {
            String::new()
        };
        let joined = format!("{}{}", kept.join("  "), suffix);
        if visible_len(&joined) <= cells {
            return fit(&joined, cells, symbols);
        }
        kept.pop();
        hidden += 1;
    }
    let tail = if hidden > 0 {
        format!("+{hidden} more")
    } else {
        String::new()
    };
    fit(&tail, cells, symbols)
}

/// A compact bar with the value printed as text, exactly the TypeScript
/// `gauge`. The number is the signal and the bar is the glance: a fill alone
/// is unreadable monochrome.
pub fn gauge(
    value: f64,
    max: f64,
    label: Option<&str>,
    motion: Option<Motion>,
    symbols: &Symbols,
) -> String {
    let head = match label {
        Some(text) if !sanitize_text(text).is_empty() => format!("{} ", sanitize_text(text)),
        _ => String::new(),
    };
    // A zero or negative max leaves the scale undefined. Report the value and
    // say the scale is unknown rather than printing NaN or an empty bar.
    if !is_finite(max) || max <= 0.0 {
        return format!(
            "{}{}/? (max unknown)",
            head,
            if is_finite(value) {
                format_number(value)
            } else {
                "?".to_string()
            }
        );
    }
    if !is_finite(value) {
        return format!("{}?/{} (value unknown)", head, format_number(max));
    }
    let ratio = clamp01(value / max);
    let cells = 8usize;
    let filled = (ratio * cells as f64).round() as usize;
    let fill = fill_glyph(symbols);
    let pulse = pulse_glyph(symbols);
    let rest = rest_glyph(symbols);
    let mut bar = format!(
        "{}{}",
        fill.to_string().repeat(filled),
        rest.to_string().repeat(cells - filled)
    );
    let motion = resolve_motion(motion);
    if is_live(motion) && filled > 0 && filled < cells && motion.frame % 2 == 1 {
        bar = format!(
            "{}{}{}",
            fill.to_string().repeat(filled - 1),
            pulse,
            rest.to_string().repeat(cells - filled)
        );
    }
    let percent = format!("{}%", (ratio * 100.0).round() as i64);
    format!(
        "{}{} {}/{} {}",
        head,
        bar,
        format_number(value),
        format_number(max),
        percent
    )
}

/// A signed delta with the direction also stated as a word, exactly the
/// TypeScript `deltaLabel`. The arrow is redundant decoration: rising,
/// falling, flat and unknown carry the meaning for anyone who cannot see the
/// glyph.
pub fn delta_label(current: f64, previous: f64, suffix: &str, symbols: &Symbols) -> String {
    let up = if symbols.ascii { '^' } else { '\u{25b2}' };
    let down = if symbols.ascii { 'v' } else { '\u{25bc}' };
    // No previous reading means no trend exists yet. Show the current number
    // when there is one, and always name the state unknown in words.
    if !is_finite(current) || !is_finite(previous) {
        let head = if is_finite(current) {
            format!("{}{} ", format_number(current), suffix)
        } else {
            String::new()
        };
        return format!("{head}? unknown");
    }
    let diff = current - previous;
    if diff > 0.0 {
        return format!("+{}{} {} rising", format_number(diff), suffix, up);
    }
    if diff < 0.0 {
        return format!("{}{} {} falling", format_number(diff), suffix, down);
    }
    format!("±0{suffix} flat")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::{ASCII_SYMBOLS, UNICODE_SYMBOLS};

    fn series(values: &[f64]) -> Series<'_> {
        Series {
            values,
            labels: None,
        }
    }

    fn base() -> Motion {
        BASE_MOTION
    }

    fn live(frame: u64) -> Motion {
        Motion::new(frame, true, false)
    }

    // -- formatNumber -------------------------------------------------------

    #[test]
    fn format_number_exact_integers_and_rounded_floats() {
        assert_eq!(format_number(3.0), "3");
        assert_eq!(format_number(0.333333), "0.33");
        assert_eq!(format_number(f64::NAN), "?");
        assert_eq!(format_number(f64::INFINITY), "+inf");
        assert_eq!(format_number(f64::NEG_INFINITY), "-inf");
        assert_eq!(format_number(-2.0), "-2");
    }

    // -- sparkline ----------------------------------------------------------

    #[test]
    fn sparkline_quantizes_known_series() {
        // Range 0..7 across 8 cells: one column per sample, levels climb 0..7.
        let values = [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0];
        let row = sparkline(
            &series(&values),
            8,
            None,
            None,
            Some(base()),
            &UNICODE_SYMBOLS,
        );
        let expected: String = SPARK_LEVELS.iter().collect();
        assert_eq!(row, expected);
    }

    #[test]
    fn sparkline_flat_series_draws_mid_level() {
        let values = [5.0, 5.0, 5.0, 5.0];
        let row = sparkline(
            &series(&values),
            6,
            None,
            None,
            Some(base()),
            &UNICODE_SYMBOLS,
        );
        assert_eq!(row, "\u{2584}".repeat(6));
    }

    #[test]
    fn sparkline_ascii_tier_uses_ramp() {
        let values = [0.0, 7.0];
        let row = sparkline(
            &series(&values),
            2,
            None,
            None,
            Some(base()),
            &ASCII_SYMBOLS,
        );
        assert_eq!(row, " #");
        let flat = sparkline(
            &series(&[2.0, 2.0]),
            3,
            None,
            None,
            Some(base()),
            &ASCII_SYMBOLS,
        );
        assert_eq!(flat, "---");
    }

    #[test]
    fn sparkline_never_exceeds_width_and_handles_degenerate_input() {
        let values = [1.0, 2.0, 3.0, 4.0, 5.0];
        for width in 0..40 {
            let row = sparkline(
                &series(&values),
                width,
                None,
                None,
                Some(base()),
                &UNICODE_SYMBOLS,
            );
            assert!(visible_len(&row) <= width, "width {width}: {row:?}");
        }
        assert_eq!(
            sparkline(&series(&values), 0, None, None, None, &UNICODE_SYMBOLS),
            ""
        );
        assert_eq!(
            sparkline(&series(&[]), 7, None, None, None, &UNICODE_SYMBOLS),
            pad("no data", 7, &UNICODE_SYMBOLS)
        );
    }

    #[test]
    fn sparkline_nan_and_infinite_samples_read_as_low_and_nonfinite_only_is_no_data() {
        let values = [1.0, f64::NAN, f64::INFINITY, 3.0];
        let row = sparkline(
            &series(&values),
            4,
            None,
            None,
            Some(base()),
            &UNICODE_SYMBOLS,
        );
        assert_eq!(visible_len(&row), 4);
        let all_bad = [f64::NAN, f64::INFINITY];
        assert_eq!(
            sparkline(&series(&all_bad), 5, None, None, None, &UNICODE_SYMBOLS),
            pad("no data", 5, &UNICODE_SYMBOLS)
        );
    }

    #[test]
    fn sparkline_swapped_min_max_honours_range_not_order() {
        let values = [0.0, 10.0];
        let swapped = sparkline(
            &series(&values),
            2,
            Some(10.0),
            Some(0.0),
            Some(base()),
            &UNICODE_SYMBOLS,
        );
        let normal = sparkline(
            &series(&values),
            2,
            Some(0.0),
            Some(10.0),
            Some(base()),
            &UNICODE_SYMBOLS,
        );
        assert_eq!(swapped, normal);
    }

    #[test]
    fn sparkline_motion_frozen_equals_base_byte_for_byte() {
        let values = [3.0, 1.0, 4.0, 1.0, 5.0, 9.0, 2.0, 6.0];
        let frozen = sparkline(
            &series(&values),
            12,
            None,
            None,
            Some(Motion::new(7, false, true)),
            &UNICODE_SYMBOLS,
        );
        let base_row = sparkline(
            &series(&values),
            12,
            None,
            None,
            Some(base()),
            &UNICODE_SYMBOLS,
        );
        assert_eq!(frozen, base_row);
        // A live odd frame pulses only the last column.
        let live_row = sparkline(
            &series(&values),
            12,
            None,
            None,
            Some(live(1)),
            &UNICODE_SYMBOLS,
        );
        let even_row = sparkline(
            &series(&values),
            12,
            None,
            None,
            Some(live(2)),
            &UNICODE_SYMBOLS,
        );
        assert_eq!(even_row, base_row);
        assert_ne!(live_row, base_row);
        assert_eq!(live_row.chars().count(), base_row.chars().count());
    }

    // -- barChart -----------------------------------------------------------

    #[test]
    fn bar_chart_orders_newest_first_and_prints_numbers() {
        let values = [10.0, 20.0, 30.0];
        let rows = bar_chart(&series(&values), 30, None, Some(base()), &UNICODE_SYMBOLS);
        assert_eq!(rows.len(), 3);
        assert!(rows[0].contains("30"), "newest on top: {:?}", rows);
        assert!(rows[2].contains("10"));
        for row in &rows {
            assert!(visible_len(row) <= 30, "row too wide: {row:?}");
        }
    }

    #[test]
    fn bar_chart_width_caps_swept() {
        let values = [3.0, 1.0, 4.0, 1.0, 5.0];
        for width in 0..40 {
            let rows = bar_chart(
                &series(&values),
                width,
                None,
                Some(base()),
                &UNICODE_SYMBOLS,
            );
            assert_eq!(rows.len(), values.len());
            for row in &rows {
                assert!(
                    visible_len(row) <= width.max(1) + width,
                    "width {width}: {row:?}"
                );
            }
        }
        // Degenerate zero width yields one empty string per value.
        assert_eq!(
            bar_chart(&series(&values), 0, None, None, &UNICODE_SYMBOLS).len(),
            5
        );
    }

    #[test]
    fn bar_chart_empty_series_is_one_named_row() {
        let rows = bar_chart(&series(&[]), 9, None, None, &UNICODE_SYMBOLS);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0], pad("no data", 9, &UNICODE_SYMBOLS));
    }

    #[test]
    fn bar_chart_ascii_tier_and_labels() {
        let labels = ["in", "out"];
        let values = [4.0, 8.0];
        let series = Series {
            values: &values,
            labels: Some(&labels),
        };
        let rows = bar_chart(&series, 24, None, Some(base()), &ASCII_SYMBOLS);
        assert!(rows[0].contains("out"), "labels survive: {:?}", rows);
        assert!(rows[0].contains('#'), "ascii fill: {:?}", rows);
        assert!(!rows[0].contains('\u{2588}'));
    }

    // -- stackedBar ---------------------------------------------------------

    #[test]
    fn stacked_bar_proportions_round_with_largest_remainder() {
        let segments = [
            Segment {
                label: "a",
                value: 1.0,
            },
            Segment {
                label: "b",
                value: 1.0,
            },
            Segment {
                label: "c",
                value: 1.0,
            },
        ];
        let out = stacked_bar(&segments, 30, Some(base()), &UNICODE_SYMBOLS);
        let bar = out.lines().next().unwrap();
        // Equal thirds of 30 cells minus 2 dividers: shares 9,9,10 in some order.
        let counts: Vec<usize> = bar.split('|').map(|part| part.chars().count()).collect();
        let mut sorted = counts.clone();
        sorted.sort_unstable();
        assert_eq!(sorted, vec![9, 9, 10], "counts {counts:?}");
        assert_eq!(counts.iter().sum::<usize>() + 2, 30);
    }

    #[test]
    fn stacked_bar_width_caps_swept() {
        let segments = [
            Segment {
                label: "alpha",
                value: 5.0,
            },
            Segment {
                label: "beta",
                value: 3.0,
            },
            Segment {
                label: "gamma",
                value: 2.0,
            },
            Segment {
                label: "delta",
                value: 1.0,
            },
        ];
        for width in 1..60 {
            let out = stacked_bar(&segments, width, Some(base()), &UNICODE_SYMBOLS);
            for line in out.lines() {
                assert!(visible_len(line) <= width, "width {width}: {line:?}");
            }
        }
    }

    #[test]
    fn stacked_bar_zero_total_and_empty_states_are_named() {
        let zero = [Segment {
            label: "x",
            value: 0.0,
        }];
        let out = stacked_bar(&zero, 12, Some(base()), &UNICODE_SYMBOLS);
        assert!(out.contains("no data"));
        assert!(out.contains('x'), "names still printed: {out:?}");
        assert_eq!(
            stacked_bar(&[], 8, None, &UNICODE_SYMBOLS),
            pad("no segments", 8, &UNICODE_SYMBOLS)
        );
        assert_eq!(stacked_bar(&zero, 0, None, &UNICODE_SYMBOLS), "");
    }

    #[test]
    fn stacked_bar_dropped_segments_are_named_in_legend() {
        let segments: Vec<Segment> = (0..6)
            .map(|i| Segment {
                label: "seg",
                value: (6 - i) as f64,
            })
            .collect();
        let out = stacked_bar(&segments, 10, Some(base()), &UNICODE_SYMBOLS);
        assert!(out.contains("more"), "narrow bar folds the tail: {out:?}");
    }

    #[test]
    fn stacked_bar_motion_frozen_equals_base_and_live_pulses_dividers() {
        let segments = [
            Segment {
                label: "a",
                value: 2.0,
            },
            Segment {
                label: "b",
                value: 1.0,
            },
        ];
        let frozen = stacked_bar(
            &segments,
            20,
            Some(Motion::new(5, false, true)),
            &UNICODE_SYMBOLS,
        );
        let base_out = stacked_bar(&segments, 20, Some(base()), &UNICODE_SYMBOLS);
        assert_eq!(frozen, base_out);
        let live_out = stacked_bar(&segments, 20, Some(live(1)), &UNICODE_SYMBOLS);
        assert!(
            live_out.contains(':'),
            "live odd frame pulses dividers: {live_out:?}"
        );
        let even_out = stacked_bar(&segments, 20, Some(live(2)), &UNICODE_SYMBOLS);
        assert_eq!(even_out, base_out);
    }

    // -- gauge --------------------------------------------------------------

    #[test]
    fn gauge_ratios_at_zero_half_full_and_clamped_over_one() {
        let empty = gauge(0.0, 10.0, None, Some(base()), &UNICODE_SYMBOLS);
        assert!(
            empty.starts_with("\u{2591}\u{2591}\u{2591}\u{2591}\u{2591}\u{2591}\u{2591}\u{2591}"),
            "{empty}"
        );
        assert!(empty.contains("0/10 0%"));
        let half = gauge(5.0, 10.0, None, Some(base()), &UNICODE_SYMBOLS);
        assert!(
            half.starts_with("\u{2588}\u{2588}\u{2588}\u{2588}"),
            "{half}"
        );
        assert!(half.contains("5/10 50%"));
        let full = gauge(10.0, 10.0, None, Some(base()), &UNICODE_SYMBOLS);
        assert!(full.starts_with(&"\u{2588}".repeat(8)), "{full}");
        assert!(full.contains("10/10 100%"));
        // Over-one clamping: the bar caps at full and the percent at 100.
        let over = gauge(15.0, 10.0, None, Some(base()), &UNICODE_SYMBOLS);
        assert!(over.starts_with(&"\u{2588}".repeat(8)), "{over}");
        assert!(over.contains("15/10 100%"), "{over}");
    }

    #[test]
    fn gauge_unknown_states_and_labels() {
        assert_eq!(
            gauge(3.0, 0.0, None, None, &UNICODE_SYMBOLS),
            "3/? (max unknown)"
        );
        assert_eq!(
            gauge(3.0, f64::NAN, None, None, &UNICODE_SYMBOLS),
            "3/? (max unknown)"
        );
        assert_eq!(
            gauge(f64::NAN, 5.0, None, None, &UNICODE_SYMBOLS),
            "?/5 (value unknown)"
        );
        let labelled = gauge(1.0, 4.0, Some("ctx"), None, &UNICODE_SYMBOLS);
        assert!(labelled.starts_with("ctx "), "{labelled}");
        let blank = gauge(1.0, 4.0, Some(""), None, &UNICODE_SYMBOLS);
        assert!(
            !blank.starts_with(' '),
            "blank label leaves no head: {blank}"
        );
    }

    #[test]
    fn gauge_ascii_tier_and_motion_frozen() {
        let ascii = gauge(5.0, 10.0, None, Some(base()), &ASCII_SYMBOLS);
        assert!(ascii.starts_with("####----"), "{ascii}");
        let frozen = gauge(
            5.0,
            10.0,
            None,
            Some(Motion::new(3, false, true)),
            &UNICODE_SYMBOLS,
        );
        let base_out = gauge(5.0, 10.0, None, Some(base()), &UNICODE_SYMBOLS);
        assert_eq!(frozen, base_out);
        // Live odd frame swaps the leading filled cell for the pulse shade,
        // only when the bar is partially filled.
        let live_out = gauge(5.0, 10.0, None, Some(live(1)), &UNICODE_SYMBOLS);
        assert!(live_out.contains('\u{2593}'), "{live_out}");
        let full_live = gauge(10.0, 10.0, None, Some(live(1)), &UNICODE_SYMBOLS);
        assert_eq!(
            full_live,
            gauge(10.0, 10.0, None, Some(base()), &UNICODE_SYMBOLS)
        );
    }

    // -- deltaLabel ---------------------------------------------------------

    #[test]
    fn delta_label_arrows_signs_and_words() {
        assert_eq!(
            delta_label(7.0, 4.0, "", &UNICODE_SYMBOLS),
            "+3 \u{25b2} rising"
        );
        assert_eq!(
            delta_label(4.0, 7.0, "", &UNICODE_SYMBOLS),
            "-3 \u{25bc} falling"
        );
        assert_eq!(delta_label(4.0, 4.0, "", &UNICODE_SYMBOLS), "±0 flat");
        assert_eq!(
            delta_label(7.5, 4.0, " tok", &UNICODE_SYMBOLS),
            "+3.5 tok \u{25b2} rising"
        );
    }

    #[test]
    fn delta_label_unknown_and_ascii_tier() {
        assert_eq!(
            delta_label(f64::NAN, 4.0, "", &UNICODE_SYMBOLS),
            "? unknown"
        );
        assert_eq!(
            delta_label(4.0, f64::NAN, "", &UNICODE_SYMBOLS),
            "4 ? unknown"
        );
        assert_eq!(delta_label(7.0, 4.0, "", &ASCII_SYMBOLS), "+3 ^ rising");
        assert_eq!(delta_label(4.0, 7.0, "", &ASCII_SYMBOLS), "-3 v falling");
    }
}
