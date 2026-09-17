//! Live-region chrome renderers: the working spinner row
//! (SpinnerAnimationRow), the three-row status line (StatusLine.tsx +
//! StatusMetrics.ts), pending-message lines, and the transient notice line.
//! Everything returns styled `Line`s; the app component wraps them.

use crate::assets::{resolve_preset, SPINNER_FRAMES};
use crate::i18n::Strings;
use crate::panels::indent2_pub as indent2;
use crate::spans::{Line, Span, Style};
use crate::theme::Palette;
use iocraft::prelude::Color;
use unicode_segmentation::UnicodeSegmentation;

const SHOW_TOKENS_AFTER_MS: u64 = 30_000;
const THINKING_DELAY_MS: f64 = 3_000.0;
const THINKING_GLOW_PERIOD_S: f64 = 2.0;
const THINKING_INACTIVE: (u8, u8, u8) = (153, 153, 153);
const THINKING_INACTIVE_SHIMMER: (u8, u8, u8) = (185, 185, 185);

fn lerp(a: (u8, u8, u8), b: (u8, u8, u8), t: f64) -> (u8, u8, u8) {
    let t = t.clamp(0.0, 1.0);
    (
        (a.0 as f64 + (b.0 as f64 - a.0 as f64) * t).round() as u8,
        (a.1 as f64 + (b.1 as f64 - a.1 as f64) * t).round() as u8,
        (a.2 as f64 + (b.2 as f64 - a.2 as f64) * t).round() as u8,
    )
}

fn rgb(c: (u8, u8, u8)) -> Color {
    Color::Rgb {
        r: c.0,
        g: c.1,
        b: c.2,
    }
}

/// `988` / `3.4k` / `12k` / `1.0M` (StatusMetrics formatTokens).
pub fn format_tokens(count: u64) -> String {
    if count < 1000 {
        format!("{count}")
    } else if count < 10_000 {
        format!("{:.1}k", count as f64 / 1000.0)
    } else if count < 1_000_000 {
        format!("{}k", (count as f64 / 1000.0).round() as u64)
    } else if count < 10_000_000 {
        format!("{:.1}M", count as f64 / 1_000_000.0)
    } else {
        format!("{}M", (count as f64 / 1_000_000.0).round() as u64)
    }
}

/// `formatDuration` (cc/format): `4s` → `1m 23s`.
pub fn format_duration(ms: u64) -> String {
    if ms < 1000 {
        format!("{}ms", ms)
    } else if ms < 60_000 {
        format!("{}s", (ms as f64 / 1000.0).round() as u64)
    } else {
        format!("{}m {}s", ms / 60_000, (ms % 60_000) / 1000)
    }
}

/// The working spinner's mode — drives the token glyph + glimmer speed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SpinnerMode {
    #[default]
    Responding,
    Requesting,
    Thinking,
    ToolUse,
    ToolInput,
}

/// The assembled working row: `{glyph} {verb}… ({parts})` where parts are
/// suffix · elapsed · ↓tokens · thinking, joined ` · ` and width-gated
/// exactly like SpinnerAnimationRow.
#[allow(clippy::too_many_arguments)]
pub fn spinner_row(
    verb: &str,
    mode: SpinnerMode,
    elapsed_ms: u64,
    response_chars: u64,
    thinking_status: Option<ThinkingStatus>,
    suffix: Option<&str>,
    cols: usize,
    t_ms: f64,
    palette: &Palette,
    strings: &Strings,
) -> Line {
    let frame = (t_ms / 120.0) as usize;
    let glyph = SPINNER_FRAMES[frame % SPINNER_FRAMES.len()];
    let base = palette.rgb("claude").unwrap_or((147, 190, 255));
    let shimmer = palette.rgb("claudeShimmer").unwrap_or((215, 228, 255));

    // Glimmer sweep over the verb (4-cell window).
    let verb_text = format!("{verb}…");
    let msg_width = crate::spans::text_width(&verb_text) as f64;
    let cycle = msg_width + 20.0;
    let speed = if mode == SpinnerMode::Requesting {
        50.0
    } else {
        200.0
    };
    let pos = (t_ms / speed).floor() % cycle;
    let glimmer = if mode == SpinnerMode::Requesting {
        pos - 10.0
    } else {
        msg_width + 10.0 - pos
    };
    let flash = if mode == SpinnerMode::ToolUse {
        ((t_ms / 1000.0) * std::f64::consts::PI)
            .sin()
            .mul_add(0.5, 0.5)
    } else {
        0.0
    };

    let mut line: Line = vec![
        Span::styled(
            glyph.to_string(),
            Style {
                fg: Some(rgb(base)),
                ..Style::plain()
            },
        ),
        Span::plain(" "),
    ];
    // Per-grapheme glimmer highlight.
    let mut col = 0.0f64;
    for g in verb_text.graphemes(true) {
        let w = crate::spans::text_width(g) as f64;
        let highlighted = glimmer >= 0.0 && col >= glimmer && col + w <= glimmer + 4.0;
        let color = if highlighted {
            lerp(base, shimmer, flash.max(0.6))
        } else {
            base
        };
        line.push(Span::styled(
            g.to_string(),
            Style {
                fg: Some(rgb(color)),
                ..Style::plain()
            },
        ));
        col += w;
    }
    line.push(Span::plain(" "));

    // Status parts, ` · `-joined, inside parens — same gating as the Ink row.
    let mut parts: Vec<(String, Style)> = Vec::new();
    if let Some(s) = suffix {
        parts.push((s.to_string(), Style::dim()));
    }
    let timer = format_duration(elapsed_ms);
    let leader_tokens = response_chars / 4;
    let wants_timer_tokens = elapsed_ms > SHOW_TOKENS_AFTER_MS || !parts.is_empty();
    let thinking_text = match thinking_status {
        Some(ThinkingStatus::Thinking) => Some("thinking".to_string()),
        Some(ThinkingStatus::Done(ms)) => Some(format!("thought for {}s", (ms / 1000).max(1))),
        None => None,
    };
    let available = cols.saturating_sub(msg_width as usize + 5);
    let mut used = 0usize;
    if let Some(tt) = &thinking_text {
        let tw = crate::spans::text_width(tt);
        if available > used + tw {
            parts.push((tt.clone(), thinking_style(t_ms)));
            used += tw + 3;
        }
    }
    if wants_timer_tokens && available > used + crate::spans::text_width(&timer) {
        parts.push((timer.clone(), Style::dim()));
        used += crate::spans::text_width(&timer) + 3;
        if leader_tokens > 0 {
            let tokens = format!("↓ {} tokens", leader_tokens);
            if available > used + crate::spans::text_width(&tokens) {
                parts.push((tokens, Style::dim()));
            }
        }
    }
    if !parts.is_empty() {
        line.push(Span::styled("(".to_string(), Style::dim()));
        for (i, (text, style)) in parts.iter().enumerate() {
            if i > 0 {
                line.push(Span::styled(" · ".to_string(), Style::dim()));
            }
            line.push(Span::styled(text.clone(), *style));
        }
        line.push(Span::styled(")".to_string(), Style::dim()));
    }
    let _ = strings;
    line
}

/// `thinking` pulses between the greys; `thought for Ns` stays dim.
fn thinking_style(t_ms: f64) -> Style {
    let elapsed = (t_ms - THINKING_DELAY_MS) / 1000.0;
    let opacity = if t_ms < THINKING_DELAY_MS {
        0.0
    } else {
        ((elapsed * std::f64::consts::PI * 2.0) / THINKING_GLOW_PERIOD_S)
            .sin()
            .mul_add(0.5, 0.5)
    };
    Style {
        fg: Some(rgb(lerp(
            THINKING_INACTIVE,
            THINKING_INACTIVE_SHIMMER,
            opacity,
        ))),
        ..Style::plain()
    }
}

#[derive(Debug, Clone, Copy)]
pub enum ThinkingStatus {
    Thinking,
    Done(u64),
}

/// One activity-preset frame row (ActivityLine): `frame rest` where the
/// preset glyph animates at its own interval.
pub fn activity_row(preset_name: Option<&str>, seed: usize, t_ms: f64, palette: &Palette) -> Line {
    let preset = resolve_preset(preset_name, seed);
    let idx = (t_ms as u64 / preset.interval_ms) as usize % preset.frames.len();
    vec![
        Span::styled(
            preset.frames[idx].to_string(),
            Style {
                fg: palette.get("claude"),
                ..Style::plain()
            },
        ),
        Span::plain(" ".to_string()),
    ]
}

// ── Status line (StatusLine.tsx + StatusMetrics.ts) ──────────────────────────

/// The DeepSeek-blue segment palette (StatusMetrics USED_SEGMENTS).
const USED_SEGMENTS: &[(&str, &str, [&str; 3])] = &[
    ("system", "#22305F", ["system", "sys", "s"]),
    ("prompt", "#2B3D78", ["prompt", "pr", "p"]),
    ("assistant", "#344A92", ["assistant", "ast", "a"]),
    ("thinking", "#4D6BFE", ["think", "th", "t"]),
    ("tools", "#5A7CFF", ["tools", "tl", "x"]),
];
const FREE_FILL: (u8, u8, u8) = (232, 232, 232);
const FREE_TEXT: (u8, u8, u8) = (74, 74, 74);

fn hex_color(hex: &str) -> (u8, u8, u8) {
    let v = u32::from_str_radix(hex.trim_start_matches('#'), 16).unwrap_or(0);
    (
        ((v >> 16) & 0xff) as u8,
        ((v >> 8) & 0xff) as u8,
        (v & 0xff) as u8,
    )
}

fn centered(text: &str, width: usize) -> String {
    let tw = crate::spans::text_width(text);
    if tw > width {
        return " ".repeat(width);
    }
    let left = (width - tw) / 2;
    format!(
        "{}{}{}",
        " ".repeat(left),
        text,
        " ".repeat(width - tw - left)
    )
}

fn allocate(values: &[u64], cols: usize) -> Vec<usize> {
    if cols == 0 {
        return vec![0; values.len()];
    }
    let total: u64 = values.iter().sum();
    if total == 0 {
        return vec![0; values.len()];
    }
    let mut out: Vec<usize> = values
        .iter()
        .map(|v| ((*v as f64 / total as f64) * cols as f64).floor() as usize)
        .collect();
    let mut remaining = cols - out.iter().sum::<usize>();
    let mut remainders: Vec<(usize, f64)> = values
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let raw = (*v as f64 / total as f64) * cols as f64;
            (i, raw - raw.floor())
        })
        .collect();
    remainders.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    for (i, _) in remainders {
        if remaining == 0 {
            break;
        }
        out[i] += 1;
        remaining -= 1;
    }
    out
}

/// The segmented context bar row (renderContextBar): used segments by
/// content type, light free segment right-aligned with the usage readout.
pub fn context_bar(
    segments: &cdsh_bridge::proto::ContextSegments,
    used: u64,
    window: u64,
    width: usize,
) -> Line {
    if width == 0 || window == 0 {
        return Vec::new();
    }
    let free = window.saturating_sub(used);
    let values: Vec<u64> = [
        segments.system,
        segments.prompt,
        segments.assistant,
        segments.thinking,
        segments.tools,
        free,
    ]
    .to_vec();
    // Minimum one column per visible used segment (allocateBarColumns).
    let visible: Vec<usize> = (0..5).filter(|i| values[*i] > 0).collect();
    let mut cols;
    if visible.is_empty() || visible.len() >= width {
        cols = allocate(&values, width);
    } else {
        cols = allocate(&values, width - visible.len());
        for i in visible {
            cols[i] += 1;
        }
    }
    let mut line: Line = Vec::new();
    for (i, (_, hex, labels)) in USED_SEGMENTS.iter().enumerate() {
        let w = cols[i];
        if w == 0 {
            continue;
        }
        let label = labels
            .iter()
            .find(|l| crate::spans::text_width(l) <= w)
            .copied()
            .unwrap_or("");
        let text = if label.is_empty() {
            " ".repeat(w)
        } else {
            centered(label, w)
        };
        line.push(Span::styled(
            text,
            Style {
                fg: Some(Color::White),
                bg: Some(rgb(hex_color(hex))),
                ..Style::plain()
            },
        ));
    }
    let free_w = cols[5];
    if free_w > 0 {
        let percent = format!("{:.1}%", used as f64 / window as f64 * 100.0);
        let total = format!("{}/{}", format_tokens(used), format_tokens(window));
        let free_str = format_tokens(window.saturating_sub(used));
        let options = [
            format!("ctx {total} {percent} {free_str}"),
            format!("{total} {percent} {free_str}"),
            format!("{total} {percent}"),
            percent,
        ];
        let label = ["free", "fr", "f"]
            .iter()
            .find(|l| crate::spans::text_width(l) <= free_w)
            .copied()
            .unwrap_or("");
        let label_end = if label.is_empty() {
            0
        } else {
            (free_w - crate::spans::text_width(label)) / 2 + crate::spans::text_width(label)
        };
        let mut content = vec![' '; free_w];
        let chosen = options
            .iter()
            .find(|o| free_w.saturating_sub(crate::spans::text_width(o)) > label_end);
        if let Some(o) = chosen {
            let start = free_w - crate::spans::text_width(o);
            for (k, ch) in o.chars().enumerate() {
                if start + k < free_w {
                    content[start + k] = ch;
                }
            }
        }
        if !label.is_empty() {
            let start = (free_w - crate::spans::text_width(label)) / 2;
            for (k, ch) in label.chars().enumerate() {
                content[start + k] = ch;
            }
        }
        line.push(Span::styled(
            content.into_iter().collect::<String>(),
            Style {
                fg: Some(rgb(FREE_TEXT)),
                bg: Some(rgb(FREE_FILL)),
                ..Style::plain()
            },
        ));
    }
    line
}

/// Speed color: green ≥ 50, yellow ≥ 20, red below (pi-tps-meter).

/// The live 1/8-cell gauge `▕███████▋···▏`.

/// Min-max normalized 12-sample sparkline `▁▄▇▅▂▁▇█▅▃▆▇`.

/// Row 2 left group: brand · model · preset · permission · tps · cache ·
/// tokens (Byline-joined ` · `).
#[allow(clippy::too_many_arguments)]
/// Codex-lean left group: `model · preset · effort`. Permission, tps,
/// and path were removed from the always-on surface — query them via
/// `/permissions`, `/status`, `/cost`.
pub fn status_left(
    model: &str,
    preset: Option<&str>,
    effort: Option<&str>,
    palette: &Palette,
) -> Line {
    let soft = Style {
        fg: palette.get("inactiveShimmer").or(palette.get("text")),
        ..Style::plain()
    };
    let mut parts: Vec<Line> = vec![vec![Span::styled(model.to_string(), soft)]];
    if let Some(p) = preset {
        parts.push(vec![Span::styled(
            p.to_string(),
            Style {
                fg: palette.get("professionalBlue").or(Some(Color::Blue)),
                ..Style::plain()
            },
        )]);
    }
    if let Some(e) = effort {
        parts.push(vec![Span::styled(e.to_string(), soft)]);
    }
    byline(parts)
}

/// ` · `-join (Byline).
pub fn byline(parts: Vec<Line>) -> Line {
    let mut out: Line = Vec::new();
    for (i, part) in parts.into_iter().enumerate() {
        if i > 0 {
            out.push(Span::styled(" · ".to_string(), Style::dim()));
        }
        out.extend(part);
    }
    out
}

/// `read-only`/`workspace-write`/`danger-full-access` → compact labels.

/// Pending user messages (queued while working): dim `❯ …` rows.
/// Queued-message preview (PromptInput's pending block): `⚡ steer` and
/// `⏳ followup` groups, `  ↳ text` items, and the `Alt+↑` actions hint.
pub fn pending_lines(
    pending: &[cdsh_bridge::proto::PendingInfo],
    palette: &Palette,
    strings: &Strings,
) -> Vec<Line> {
    if pending.is_empty() {
        return Vec::new();
    }
    let mut out: Vec<Line> = Vec::new();
    for (placement, label_key, glyph) in [
        ("steer", "input-pending-steer-label", "⚡"),
        ("followup", "input-pending-queue-label", "⏳"),
    ] {
        let group: Vec<&cdsh_bridge::proto::PendingInfo> = pending
            .iter()
            .filter(|p| p.placement == placement)
            .collect();
        if group.is_empty() {
            continue;
        }
        out.push(indent2(vec![Span::styled(
            format!("{glyph} {}", strings.t(label_key)),
            Style::dim(),
        )]));
        for item in group {
            out.push(indent2(vec![Span::styled(
                format!("  ↳ {}", item.text.replace('\n', " ")),
                Style::dim(),
            )]));
        }
    }
    out.push(indent2(vec![Span::styled(
        format!("Alt+↑ {}", strings.t("input-pending-actions-hint")),
        Style::dim(),
    )]));
    let _ = palette;
    out
}

/// The live goal + todo panel (GoalTodoPanel.tsx): `🎯 objective · phase
/// badge`, blocked reason on `│ `, todos as a `├─/└─` tree, capped.
pub fn goal_todo_lines(
    goal: Option<&cdsh_bridge::proto::GoalInfo>,
    todos: &[cdsh_bridge::proto::TodoInfo],
    palette: &Palette,
) -> Vec<Line> {
    if goal.is_none() && todos.is_empty() {
        return Vec::new();
    }
    const MAX_TODOS: usize = 6;
    let mut out: Vec<Line> = Vec::new();
    if let Some(g) = goal {
        let (label, color) = match g.phase.as_str() {
            "active" => ("● active", palette.get("success").or(Some(Color::Green))),
            "paused" => ("⏸ paused", palette.get("warning").or(Some(Color::Yellow))),
            "blocked" => ("⛔ blocked", palette.get("error").or(Some(Color::Red))),
            _ => ("✓ complete", None),
        };
        let mut line: Line = vec![
            Span::styled(
                "🎯 ".to_string(),
                Style {
                    fg: palette.get("suggestion").or(Some(Color::Blue)),
                    ..Style::plain()
                },
            ),
            Span::styled(g.objective.clone(), Style::bold()),
        ];
        if g.max_goal_rounds > 0 {
            line.push(Span::styled(
                format!("  {} · {}/{}", label, g.rounds_started, g.max_goal_rounds),
                Style {
                    fg: color,
                    dim: g.phase == "complete",
                    ..Style::plain()
                },
            ));
        } else {
            line.push(Span::styled(
                format!("  {label}"),
                Style {
                    fg: color,
                    dim: g.phase == "complete",
                    ..Style::plain()
                },
            ));
        }
        out.push(indent2(line));
        if g.phase == "blocked" {
            if let Some(reason) = &g.blocked_reason {
                out.push(indent2(vec![
                    Span::styled("│ ".to_string(), Style::dim()),
                    Span::styled(
                        reason.message.clone(),
                        Style {
                            fg: palette.get("error").or(Some(Color::Red)),
                            ..Style::plain()
                        },
                    ),
                ]));
            }
        }
        if !todos.is_empty() {
            out.push(Vec::new());
        }
    }
    let visible: Vec<_> = todos.iter().take(MAX_TODOS).collect();
    let hidden = todos.len() - visible.len();
    for (i, todo) in visible.iter().enumerate() {
        let last = i == visible.len() - 1 && hidden == 0;
        let branch = if last { "└─ " } else { "├─ " };
        let (glyph, color) = match todo.status.as_str() {
            "in_progress" => ("● ", palette.get("suggestion").or(Some(Color::Blue))),
            "completed" => ("✓ ", None),
            _ => ("○ ", None),
        };
        out.push(indent2(vec![
            Span::styled(branch.to_string(), Style::dim()),
            Span::styled(
                glyph.to_string(),
                Style {
                    fg: color,
                    dim: color.is_none(),
                    ..Style::plain()
                },
            ),
            Span::styled(
                todo.content.clone(),
                Style {
                    dim: todo.status == "completed",
                    ..Style::plain()
                },
            ),
        ]));
    }
    if hidden > 0 {
        out.push(indent2(vec![
            Span::styled("└─ ".to_string(), Style::dim()),
            Span::styled(format!("… {hidden} more"), Style::dim()),
        ]));
    }
    out
}
