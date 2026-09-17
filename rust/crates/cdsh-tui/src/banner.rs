//! The startup splash (LogoV2.tsx): the 33×33 CuteDeepSeek sprite as
//! half-block rows, the Messages-font `DEEPSEEK`/`HARNESS` words with their
//! converge→focus→ripple light choreography, the shimmer-swept wordmark and
//! tagline, then model/effort/cwd/tips. All rows come back as styled
//! `Line`s — the caller places them in the live region (intro animation)
//! or prints them to scrollback once the transcript starts.

use crate::assets::*;
use crate::i18n::Strings;
use crate::spans::{Line, Span, Style};
use crate::theme::Palette;
use iocraft::prelude::Color;

pub type Rgb = (u8, u8, u8);

fn lerp(a: Rgb, b: Rgb, t: f64) -> Rgb {
    let t = t.clamp(0.0, 1.0);
    (
        (a.0 as f64 + (b.0 as f64 - a.0 as f64) * t).round() as u8,
        (a.1 as f64 + (b.1 as f64 - a.1 as f64) * t).round() as u8,
        (a.2 as f64 + (b.2 as f64 - a.2 as f64) * t).round() as u8,
    )
}

fn rgb(c: Rgb) -> Color {
    Color::Rgb {
        r: c.0,
        g: c.1,
        b: c.2,
    }
}

fn ease_out_cubic(v: f64) -> f64 {
    1.0 - (1.0 - v.clamp(0.0, 1.0)).powi(3)
}

fn band_strength(position: f64, center: f64, radius: f64) -> f64 {
    (1.0 - (position - center).abs() / radius).clamp(0.0, 1.0)
}

/// The Messages shimmer choreography (bigfont.ts `messagesShimmerStrength`):
/// two scans converge to center, compress, then ripple outward as particles.
fn messages_shimmer(x: f64, row: usize, width: f64, time: f64) -> f64 {
    let center = (width - 1.0) / 2.0;
    if time < MESSAGES_CONVERGE_MS {
        let progress = ease_out_cubic(time / MESSAGES_CONVERGE_MS);
        let left = -SWEEP_WINDOW + (center + SWEEP_WINDOW) * progress;
        let right = width + SWEEP_WINDOW + (center - width - SWEEP_WINDOW) * progress;
        return band_strength(x, left, SWEEP_WINDOW / 2.0).max(band_strength(
            x,
            right,
            SWEEP_WINDOW / 2.0,
        ));
    }
    let focus_end = MESSAGES_CONVERGE_MS + MESSAGES_FOCUS_MS;
    if time < focus_end {
        let progress = ease_out_cubic((time - MESSAGES_CONVERGE_MS) / MESSAGES_FOCUS_MS);
        return band_strength(x, center, (SWEEP_WINDOW / 2.0 * (1.0 - progress)).max(0.45));
    }
    let ripple_end = focus_end + MESSAGES_RIPPLE_MS;
    if time >= ripple_end {
        return 0.0;
    }
    let progress = (time - focus_end) / MESSAGES_RIPPLE_MS;
    let distance = (x - center).abs();
    let radius = (center + SWEEP_WINDOW / 2.0) * progress;
    let leading_ring = band_strength(distance, radius, 0.8);
    let trailing_motes = band_strength(distance, radius * 0.58, 0.45);
    let leading_particle = if ((x as usize * 11 + row * 7 + (progress * 12.0) as usize) % 4) == 0 {
        1.0
    } else {
        0.42
    };
    let mote_particle = if ((x as usize * 5 + row * 3 + (progress * 10.0) as usize) % 3) == 0 {
        0.75
    } else {
        0.0
    };
    leading_ring
        .max(leading_particle * leading_ring)
        .max(trailing_motes * mote_particle)
}

/// Render one Messages-font word with the source palette + shimmer
/// (bigfont.ts `renderMessagesText`): per-cell fg/bg pairs.
pub fn render_messages_text(source: &[MessagesRow], time: f64) -> Vec<Line> {
    let width = source
        .iter()
        .map(|r| r.text.chars().count())
        .max()
        .unwrap_or(0) as f64;
    source
        .iter()
        .enumerate()
        .map(|(row_index, row)| {
            let chars: Vec<char> = row.text.chars().collect();
            let styles: Vec<char> = row.styles.chars().collect();
            let mut spans: Vec<Span> = Vec::new();
            let mut piece = String::new();
            let mut current = Style::plain();
            for (x, ch) in chars.iter().enumerate() {
                let style_key = styles.get(x).copied().unwrap_or('0');
                if *ch == ' ' {
                    if !piece.is_empty() {
                        spans.push(Span::styled(std::mem::take(&mut piece), current));
                    }
                    spans.push(Span::plain(" "));
                    continue;
                }
                let mut color = match style_key {
                    '4' => MESSAGES_DARK,
                    '3' => MESSAGES_GREY,
                    _ => MESSAGES_WHITE,
                };
                let mut background = match style_key {
                    '1' => Some(MESSAGES_GREY),
                    '2' => Some(MESSAGES_CYAN),
                    _ => None,
                };
                // Original cyan pixels are part of the glyph: the shimmer
                // passes around them, never replacing them.
                let shimmer = if style_key == '2' {
                    0.0
                } else {
                    messages_shimmer(x as f64, row_index, width, time)
                };
                if shimmer > 0.0 {
                    color = lerp(color, MESSAGES_WHITE, shimmer);
                    background = Some(MESSAGES_CYAN);
                }
                let style = Style {
                    fg: Some(rgb(color)),
                    bg: background.map(rgb),
                    ..Style::plain()
                };
                if style != current && !piece.is_empty() {
                    spans.push(Span::styled(std::mem::take(&mut piece), current));
                }
                current = style;
                piece.push(*ch);
            }
            if !piece.is_empty() {
                spans.push(Span::styled(piece, current));
            }
            spans
        })
        .collect()
}

/// The CuteDeepSeek sprite as 17 half-block rows (CuteDeepSeek.tsx
/// `renderCuteDeepSeekRows`): `pulse` drives the ±9% breathing brighten.
pub fn render_cute_rows(pulse: f64) -> Vec<Line> {
    let amount = ((pulse / 570.0).sin() + 1.0) / 2.0 * 0.09;
    let brighten = |c: Rgb| -> Rgb {
        (
            (c.0 as f64 + (255.0 - c.0 as f64) * amount).round() as u8,
            (c.1 as f64 + (255.0 - c.1 as f64) * amount).round() as u8,
            (c.2 as f64 + (255.0 - c.2 as f64) * amount).round() as u8,
        )
    };
    let mut rows = Vec::new();
    let mut y = 0;
    while y < SPRITE.len() {
        let upper = SPRITE[y];
        let lower = SPRITE.get(y + 1).copied().unwrap_or("");
        let mut spans: Vec<Span> = Vec::new();
        let mut piece = String::new();
        let mut current: Option<Style> = None;
        for (x, up_ch) in upper.chars().enumerate() {
            let down_ch = lower.chars().nth(x).unwrap_or('.');
            let up = PALETTE
                .iter()
                .find(|(k, _)| k.chars().next() == Some(up_ch))
                .map(|(_, v)| *v);
            let down = PALETTE
                .iter()
                .find(|(k, _)| k.chars().next() == Some(down_ch))
                .map(|(_, v)| *v);
            let (style, glyph): (Style, char) = match (up, down) {
                (Some(u), Some(d)) => (
                    Style {
                        fg: Some(rgb(brighten(u))),
                        bg: Some(rgb(brighten(d))),
                        ..Style::plain()
                    },
                    '▀',
                ),
                (Some(u), None) => (
                    Style {
                        fg: Some(rgb(brighten(u))),
                        ..Style::plain()
                    },
                    '▀',
                ),
                (None, Some(d)) => (
                    Style {
                        fg: Some(rgb(brighten(d))),
                        ..Style::plain()
                    },
                    '▄',
                ),
                (None, None) => (Style::plain(), ' '),
            };
            if Some(style) != current {
                if let Some(c) = current.take() {
                    spans.push(Span::styled(std::mem::take(&mut piece), c));
                }
                current = Some(style);
            }
            piece.push(glyph);
        }
        if let Some(c) = current {
            spans.push(Span::styled(std::mem::take(&mut piece), c));
        }
        // Trim trailing plain spaces.
        while spans
            .last()
            .map(|s| s.text.trim().is_empty() && s.style == Style::plain())
            == Some(true)
        {
            spans.pop();
        }
        rows.push(spans);
        y += 2;
    }
    rows
}

/// The 10-column highlight sweep over `word` (shimmer.ts `sweep`): bold
/// `base` color, cells inside the window mixed toward `highlight` by the
/// brightness pulse.
pub fn sweep(word: &str, time: f64, base: Rgb, highlight: Rgb, step_ms: f64) -> Line {
    let width = crate::spans::text_width(word) as f64;
    let cycle = width + 20.0;
    let glimmer_start = (time / step_ms).floor() % cycle - 10.0;
    let opacity = ((time / (step_ms * 2.0)).sin() + 1.0) / 2.0;
    let mut spans: Vec<Span> = Vec::new();
    let mut col = 0.0f64;
    use unicode_segmentation::UnicodeSegmentation;
    for segment in word.graphemes(true) {
        let seg_width = crate::spans::text_width(segment) as f64;
        let highlighted = col >= glimmer_start && col + seg_width <= glimmer_start + 10.0;
        let color = if highlighted {
            lerp(base, highlight, opacity)
        } else {
            base
        };
        spans.push(Span::styled(
            segment.to_string(),
            Style {
                fg: Some(rgb(color)),
                bold: true,
                ..Style::plain()
            },
        ));
        col += seg_width;
    }
    spans
}

/// Total opening-animation duration (whaleFrames OPENING_SEQUENCE sum).
pub const INTRO_MS: u64 = 3_400;

/// Below this width the mascot hides and the header goes text-only.
pub const MASCOT_MIN_COLUMNS: usize = 115;

/// The header splash: mascot + text column, then the welcome tagline.
/// `t` is the intro clock in ms (0 once settled parks the sweeps
/// off-screen, leaving the static gradient behind).
pub fn header_lines(
    version: &str,
    cols: usize,
    t_ms: f64,
    palette: &Palette,
    strings: &Strings,
) -> Vec<Line> {
    let wordmark = palette.rgb("claude").unwrap_or(BRAND);
    let wordmark_shimmer = palette.rgb("claudeShimmer").unwrap_or(ICE);
    let tagline = palette.rgb("claudeBlue_FOR_SYSTEM_SPINNER").unwrap_or(ICE);
    let show_mascot = cols >= MASCOT_MIN_COLUMNS;

    // The text column.
    let mut text_col: Vec<Line> = Vec::new();
    let mut mark = sweep("✦ CuteDshTui", t_ms, wordmark, wordmark_shimmer, 60.0);
    mark.push(Span::styled(format!("  v{version}"), Style::dim()));
    text_col.push(mark);
    text_col.extend(render_messages_text(MESSAGES_DEEPSEEK, t_ms));
    text_col.extend(render_messages_text(MESSAGES_HARNESS, t_ms));
    // The model/effort and cwd lines were removed — the footer byline
    // under the composer already carries them (user spec).

    let mut out: Vec<Line> = Vec::new();
    if show_mascot {
        let mascot = render_cute_rows(t_ms);
        let rows = mascot.len().max(text_col.len());
        for i in 0..rows {
            let mut line: Line = Vec::new();
            match mascot.get(i) {
                Some(m) => line.extend(m.iter().cloned()),
                None => line.push(Span::plain(" ".repeat(33))),
            }
            line.push(Span::plain("  "));
            if let Some(t) = text_col.get(i) {
                line.extend(t.iter().cloned());
            }
            out.push(line);
        }
    } else {
        out.extend(text_col);
    }

    // Welcome tagline + tips, flush left (user spec).
    out.push(blank_line());
    let mut welcome: Line = Vec::new();
    welcome.extend(sweep(
        &strings.t("logo-tagline"),
        t_ms,
        tagline,
        FLASH,
        60.0,
    ));
    out.push(welcome);
    out.push(vec![
        Span::styled(strings.t("logo-tip-label"), Style::dim()),
        Span::plain("/model".to_string()),
        Span::styled(format!(" {} · ", strings.t("logo-tip-model")), Style::dim()),
        Span::plain("/help".to_string()),
        Span::styled(format!(" {} · ", strings.t("logo-tip-help")), Style::dim()),
        Span::plain("Tab".to_string()),
        Span::styled(format!(" {}", strings.t("logo-tip-tab")), Style::dim()),
    ]);
    out
}

fn blank_line() -> Line {
    Vec::new()
}
