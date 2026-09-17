//! Transcript items → styled lines (MessageList.tsx + the messages/* row
//! components). Each `Item` renders to a `Vec<Line>` — logical rows the
//! caller wraps to the terminal width. Streaming rows carry the same
//! shapes; only the spinner/verbosity flags differ.

use crate::i18n::Strings;
use crate::markdown;
use crate::project::{Accent, Item, ToolStatus};
use crate::spans::{Line, Span, Style};
use crate::theme::Palette;
use iocraft::prelude::Color;
use serde_json::Value;

pub const POINTER: &str = "›";
pub const BLACK_CIRCLE: &str = "●";
pub const GUTTER_FIRST: &str = "  ⎿  ";
pub const GUTTER_REST: &str = "     ";

/// CC's collapsed text-body budget.
const TEXT_BODY_MAX_LINES: usize = 3;
/// Diff bodies cap at 8 (CHAT_DIFF_MAX_LINES).
const DIFF_BODY_MAX_LINES: usize = 8;

/// Tool display names (AssistantToolUseMessage `displayName`).
fn display_name(name: &str) -> String {
    let mapped = match name {
        "bash" => "Bash",
        "powershell" | "pwsh" => "PowerShell",
        "read" => "Read",
        "glob" => "Glob",
        "grep" => "Grep",
        "write" => "Write",
        "edit" => "Edit",
        "todo_write" => "TodoWrite",
        "subagent" => "Task",
        "web_search" => "WebSearch",
        _ => "",
    };
    if !mapped.is_empty() {
        return mapped.to_string();
    }
    let mut c = name.chars();
    match c.next() {
        Some(first) => first.to_uppercase().collect::<String>() + c.as_str(),
        None => name.to_string(),
    }
}

fn fmt_duration(ms: u64) -> String {
    if ms < 1000 {
        format!("{}ms", ms)
    } else if ms < 60_000 {
        format!("{:.1}s", ms as f64 / 1000.0)
    } else {
        format!("{}m {}s", ms / 60_000, (ms % 60_000) / 1000)
    }
}

/// Render one item. `verbose` is the global Ctrl+O mode; `expanded` the
/// per-row expansion (Enter in selection mode). `now_ms` drives the live
/// elapsed clock on running tools. Returns visual (unwrapped) rows.
pub fn render_item(
    item: &Item,
    palette: &Palette,
    strings: &Strings,
    cols: usize,
    verbose: bool,
    expanded: bool,
    now_ms: u64,
    first_of_turn: bool,
) -> Vec<Line> {
    match item {
        Item::User { text, .. } => {
            let bg_key = if expanded {
                "userMessageBackgroundHover"
            } else {
                "userMessageBackground"
            };
            let bg = palette.get(bg_key);
            let mut rows: Vec<Line> = Vec::new();
            if !first_of_turn {
                // The Ink marginTop paints one background-free blank row.
                rows.push(Vec::new());
            }
            for logical in text.split('\n') {
                let row: Line = vec![
                    Span::styled(
                        format!("{POINTER} "),
                        Style {
                            fg: palette.get("subtle"),
                            bg,
                            ..Style::plain()
                        },
                    ),
                    Span::styled(
                        logical.to_string(),
                        Style {
                            fg: palette.get("text"),
                            bg,
                            ..Style::plain()
                        },
                    ),
                    Span::styled(
                        " ".to_string(),
                        Style {
                            bg,
                            ..Style::plain()
                        },
                    ),
                ];
                rows.push(row);
            }
            rows
        }
        Item::Context { label, text } => {
            let mut rows: Vec<Line> = Vec::new();
            rows.push(vec![Span::styled(format!("⌘ {label}"), Style::dim())]);
            for line in text.lines() {
                rows.push(vec![Span::styled(format!("  {line}"), Style::dim())]);
            }
            rows
        }
        Item::Assistant { text, .. } => {
            let mut rows: Vec<Line> = Vec::new();
            if !first_of_turn {
                rows.push(Vec::new());
            }
            let body = markdown::render(text, palette, strings, false);
            for (i, line) in body.iter().enumerate() {
                let mut row: Line = Vec::new();
                if i == 0 {
                    row.push(Span::styled(
                        format!("{BLACK_CIRCLE} "),
                        Style {
                            fg: palette.get("text"),
                            ..Style::plain()
                        },
                    ));
                } else {
                    row.push(Span::plain("  "));
                }
                row.extend(line.iter().cloned());
                rows.push(row);
            }
            rows
        }
        Item::Reasoning { text, streaming } => {
            let mut rows: Vec<Line> = Vec::new();
            if !first_of_turn {
                rows.push(Vec::new());
            }
            let label = strings.t("thinking-label");
            let hint = format!("(ctrl+o to {})", strings.t("action-expand"));
            if *streaming {
                // `● Thinking (ctrl+o to expand)` with the frame glyph tinted
                // claude; the caller animates `●` through the 4-frame pulse.
                rows.push(vec![
                    Span::styled(
                        format!("● {label}"),
                        Style {
                            fg: palette.get("claude"),
                            ..Style::plain()
                        },
                    ),
                    Span::styled(format!(" {hint}"), Style::dim()),
                ]);
                // A dim 2-line preview of the live reasoning tail.
                let tail: Vec<&str> = text.lines().collect();
                let start = tail.len().saturating_sub(2);
                for line in &tail[start..] {
                    let t: String = line.chars().take(cols.saturating_sub(6)).collect();
                    rows.push(vec![
                        Span::plain("  "),
                        Span::styled(
                            format!("{t}"),
                            Style {
                                dim: true,
                                italic: true,
                                ..Style::plain()
                            },
                        ),
                    ]);
                }
            } else if verbose || expanded {
                rows.push(vec![
                    Span::styled(
                        format!("∴ {label}"),
                        Style {
                            dim: true,
                            italic: true,
                            ..Style::plain()
                        },
                    ),
                    Span::styled(format!(" {hint}"), Style::dim()),
                ]);
                for line in text.lines() {
                    let mut row: Line = vec![Span::plain("  ")];
                    row.extend(markdown::inline(line, palette, true));
                    for span in &mut row {
                        span.style.italic = true;
                    }
                    rows.push(row);
                }
            } else {
                rows.push(vec![
                    Span::styled(
                        format!("∴ {label}"),
                        Style {
                            dim: true,
                            italic: true,
                            ..Style::plain()
                        },
                    ),
                    Span::styled(format!(" {hint}"), Style::dim()),
                ]);
            }
            rows
        }
        Item::Tool {
            name,
            args,
            status,
            result,
            error,
            started_ms,
            duration_ms,
            call_view,
            result_view,
            ..
        } => {
            let mut rows: Vec<Line> = Vec::new();
            if !first_of_turn {
                rows.push(Vec::new());
            }
            let is_running = *status == ToolStatus::Running;
            let is_error = *status == ToolStatus::Error;
            let dname = display_name(name);
            let elapsed = if is_running {
                now_ms.saturating_sub(*started_ms)
            } else {
                duration_ms.unwrap_or(0)
            };
            let elapsed_text = if elapsed >= 400 || !is_running {
                format!(" · {}", fmt_duration(elapsed))
            } else {
                String::new()
            };
            // Status dot: running blinks (the caller's frame), ok green,
            // error red, unresolved dim.
            let dot_style = match status {
                ToolStatus::Running => Style {
                    fg: palette.get("claude").or(Some(Color::Cyan)),
                    ..Style::plain()
                },
                ToolStatus::Ok => Style {
                    fg: palette.get("success").or(Some(Color::Green)),
                    ..Style::plain()
                },
                ToolStatus::Error => Style {
                    fg: palette.get("error").or(Some(Color::Red)),
                    ..Style::plain()
                },
            };
            let view = result_view.as_ref().or(call_view.as_ref());
            let title = view
                .and_then(|v| v.get("title"))
                .and_then(Value::as_str)
                .map(str::to_string);
            let is_terminal =
                view.and_then(|v| v.get("card")).and_then(Value::as_str) == Some("terminal");
            let mut header: Line = vec![
                Span::styled(format!("{BLACK_CIRCLE} "), dot_style),
                Span::styled(dname, Style::bold()),
            ];
            match (title.as_deref(), is_terminal) {
                (Some(t), true) => {
                    header.push(Span::plain("("));
                    header.push(Span::plain(t.to_string()));
                    header.push(Span::plain(")"));
                }
                (Some(t), false) if !t.trim().is_empty() => {
                    // Title's first word bold, rest plain ("Edit /path").
                    let t = t.trim();
                    let space = t.find(' ');
                    let (head, tail) = match space {
                        Some(i) => (&t[..i], &t[i..]),
                        None => (t, ""),
                    };
                    header.pop(); // drop bold name — the title carries it
                    header.push(Span::styled(format!(" {head}"), Style::bold()));
                    header.push(Span::plain(tail.to_string()));
                }
                _ => {
                    let args_preview = truncate_args(args, cols.saturating_sub(8));
                    if !args_preview.is_empty() {
                        header.push(Span::plain(format!("({args_preview})")));
                    }
                }
            }
            header.push(Span::styled(elapsed_text, Style::dim()));
            rows.push(header);

            // Body under the `  ⎿  ` gutter.
            let body = tool_body(view, result, error, is_error, verbose, cols);
            for (i, bl) in body.iter().enumerate() {
                let gutter = if i == 0 { GUTTER_FIRST } else { GUTTER_REST };
                let style = match bl.tone {
                    BodyTone::Add => Style {
                        fg: palette.get("text"),
                        bg: palette.get("diffAdded"),
                        ..Style::plain()
                    },
                    BodyTone::Del => Style {
                        fg: palette.get("text"),
                        bg: palette.get("diffRemoved"),
                        ..Style::plain()
                    },
                    BodyTone::Error => Style {
                        fg: palette.get("error").or(Some(Color::Red)),
                        ..Style::plain()
                    },
                    BodyTone::Dim => Style::dim(),
                    BodyTone::Plain => Style::plain(),
                };
                rows.push(vec![
                    Span::styled(gutter.to_string(), Style::dim()),
                    Span::styled(bl.text.clone(), style),
                ]);
            }
            rows
        }
        Item::Interrupt => vec![
            vec![Span::styled(strings.t("interrupted-label"), Style::dim())],
            vec![Span::styled(
                strings.t("interrupted-question"),
                Style::dim(),
            )],
        ],
        Item::Local {
            title,
            lines,
            accent,
        } => {
            let accent_style = match accent {
                Accent::Warn => Style {
                    fg: palette.get("warning").or(Some(Color::Yellow)),
                    ..Style::plain()
                },
                Accent::Error => Style {
                    fg: palette.get("error").or(Some(Color::Red)),
                    ..Style::plain()
                },
                Accent::Plain => Style::dim(),
            };
            let mut rows: Vec<Line> = Vec::new();
            if !title.is_empty() {
                rows.push(vec![Span::styled(format!("{title}"), accent_style)]);
            }
            for line in lines {
                rows.push(vec![Span::styled(line.clone(), accent_style)]);
            }
            rows
        }
    }
}

fn truncate_args(args: &str, budget: usize) -> String {
    let flat: String = args
        .chars()
        .map(|c| if c == '\n' { ' ' } else { c })
        .collect();
    if flat.chars().count() <= budget {
        return flat;
    }
    let take = budget.saturating_sub(1);
    let s: String = flat.chars().take(take).collect();
    format!("{s}…")
}

#[derive(Clone, Copy)]
pub enum BodyTone {
    Add,
    Del,
    Dim,
    Plain,
    Error,
}

pub struct BodyLine {
    pub text: String,
    pub tone: BodyTone,
}

fn content_text_lines(text: &str) -> Vec<String> {
    if text.is_empty() {
        return Vec::new();
    }
    text.strip_suffix('\n')
        .unwrap_or(text)
        .split('\n')
        .map(str::to_string)
        .collect()
}

fn visual_count(lines: &[BodyLine], width: usize) -> usize {
    lines
        .iter()
        .map(|l| l.text.chars().count().div_ceil(width.max(1)).max(1))
        .sum()
}

fn cap_lines(lines: Vec<BodyLine>, max: usize, verbose: bool, cols: usize) -> Vec<BodyLine> {
    if verbose || lines.is_empty() {
        return lines;
    }
    let body_width = (cols.saturating_sub(7)).max(10);
    if visual_count(&lines, body_width) <= max {
        return lines;
    }
    if lines.len() <= max {
        let mut out = lines;
        out.push(BodyLine {
            text: "… (ctrl+o to expand)".to_string(),
            tone: BodyTone::Dim,
        });
        return out;
    }
    let mut shown = 0usize;
    let mut used = 0usize;
    for line in &lines {
        let rows = line.text.chars().count().div_ceil(body_width).max(1);
        if shown > 0 && used + rows > max {
            break;
        }
        shown += 1;
        used += rows;
    }
    let mut out: Vec<BodyLine> = lines[..shown].to_vec_lines();
    out.push(BodyLine {
        text: format!("… +{} lines (ctrl+o to expand)", lines.len() - shown),
        tone: BodyTone::Dim,
    });
    out
}

trait ToVecLines {
    fn to_vec_lines(&self) -> Vec<BodyLine>;
}
impl ToVecLines for [BodyLine] {
    fn to_vec_lines(&self) -> Vec<BodyLine> {
        self.iter()
            .map(|l| BodyLine {
                text: l.text.clone(),
                tone: l.tone,
            })
            .collect()
    }
}

/// Structured view → body lines (`viewLines`): the tool's own presentation
/// wins; the raw result text is the fallback.
fn tool_body(
    view: Option<&Value>,
    result: &str,
    error: &Option<String>,
    is_error: bool,
    verbose: bool,
    cols: usize,
) -> Vec<BodyLine> {
    if is_error {
        return vec![BodyLine {
            text: error.clone().unwrap_or_else(|| "error".to_string()),
            tone: BodyTone::Error,
        }];
    }
    let mut body: Vec<BodyLine> = Vec::new();
    if let Some(v) = view {
        body = view_lines(v);
    }
    if body.is_empty() && !result.is_empty() {
        body = content_text_lines(result)
            .into_iter()
            .map(|t| BodyLine {
                text: t,
                tone: BodyTone::Dim,
            })
            .collect();
    }
    let cap = match view.and_then(|v| v.get("card")).and_then(Value::as_str) {
        Some("diff") => DIFF_BODY_MAX_LINES,
        _ => TEXT_BODY_MAX_LINES,
    };
    cap_lines(body, cap, verbose, cols)
}

fn view_lines(view: &Value) -> Vec<BodyLine> {
    let mut out: Vec<BodyLine> = Vec::new();
    match view.get("card").and_then(Value::as_str) {
        Some("diff") => {
            let diffs = view
                .get("diffs")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let multi = diffs.len() > 1;
            let mut prev_path: Option<&str> = None;
            for diff in &diffs {
                let path = diff.get("path").and_then(Value::as_str).unwrap_or("");
                if multi {
                    if prev_path != Some(path) {
                        out.push(BodyLine {
                            text: path.to_string(),
                            tone: BodyTone::Plain,
                        });
                    } else {
                        out.push(BodyLine {
                            text: "⋯".to_string(),
                            tone: BodyTone::Dim,
                        });
                    }
                }
                prev_path = Some(path);
                let old_lines = diff
                    .get("oldText")
                    .and_then(Value::as_str)
                    .map(content_text_lines)
                    .unwrap_or_default();
                let new_lines = diff
                    .get("newText")
                    .and_then(Value::as_str)
                    .map(content_text_lines)
                    .unwrap_or_default();
                if !old_lines.is_empty() || !new_lines.is_empty() {
                    let stats = if old_lines.is_empty() {
                        format!("+{}", new_lines.len())
                    } else {
                        format!("+{}/-{}", new_lines.len(), old_lines.len())
                    };
                    out.push(BodyLine {
                        text: stats,
                        tone: BodyTone::Dim,
                    });
                }
                if new_lines.len() > 1 {
                    out.push(BodyLine {
                        text: format!("+{} lines", new_lines.len()),
                        tone: BodyTone::Add,
                    });
                }
                if old_lines.len() > 1 {
                    out.push(BodyLine {
                        text: format!("-{} lines", old_lines.len()),
                        tone: BodyTone::Del,
                    });
                }
                for l in &old_lines {
                    out.push(BodyLine {
                        text: format!("- {l}"),
                        tone: BodyTone::Del,
                    });
                }
                for l in &new_lines {
                    out.push(BodyLine {
                        text: format!("+ {l}"),
                        tone: BodyTone::Add,
                    });
                }
            }
        }
        Some("terminal") => {
            let output = view.get("output").and_then(Value::as_str).unwrap_or("");
            for l in content_text_lines(output) {
                out.push(BodyLine {
                    text: l,
                    tone: BodyTone::Dim,
                });
            }
            if let Some(code) = view.get("exitCode").and_then(Value::as_i64) {
                if code != 0 {
                    out.push(BodyLine {
                        text: format!("Exit code {code}"),
                        tone: BodyTone::Error,
                    });
                }
            }
            if let Some(sig) = view.get("signal").and_then(Value::as_str) {
                out.push(BodyLine {
                    text: format!("Killed by signal {sig}"),
                    tone: BodyTone::Error,
                });
            }
        }
        Some("read") | Some("generic") => {
            let content = view
                .get("content")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let text: String = content
                .iter()
                .filter_map(|b| {
                    if b.get("type").and_then(Value::as_str) == Some("text") {
                        b.get("text").and_then(Value::as_str)
                    } else {
                        None
                    }
                })
                .collect();
            for l in content_text_lines(&text) {
                out.push(BodyLine {
                    text: l,
                    tone: BodyTone::Dim,
                });
            }
        }
        Some("search") => {
            let truncated = view
                .get("truncated")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let total = view.get("total").and_then(Value::as_u64).unwrap_or(0);
            match view.get("shape").and_then(Value::as_str) {
                Some("paths") => {
                    for p in view
                        .get("paths")
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default()
                    {
                        if let Some(s) = p.as_str() {
                            out.push(BodyLine {
                                text: s.to_string(),
                                tone: BodyTone::Plain,
                            });
                        }
                    }
                }
                _ => {
                    for file in view
                        .get("files")
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default()
                    {
                        if let Some(p) = file.get("path").and_then(Value::as_str) {
                            out.push(BodyLine {
                                text: p.to_string(),
                                tone: BodyTone::Plain,
                            });
                        }
                        for m in file
                            .get("matches")
                            .and_then(Value::as_array)
                            .cloned()
                            .unwrap_or_default()
                        {
                            let ln = m.get("lineNumber").and_then(Value::as_u64).unwrap_or(0);
                            let line = m.get("line").and_then(Value::as_str).unwrap_or("");
                            out.push(BodyLine {
                                text: format!("{ln}: {line}"),
                                tone: BodyTone::Dim,
                            });
                        }
                    }
                }
            }
            if truncated {
                out.push(BodyLine {
                    text: format!("… ({total} total)"),
                    tone: BodyTone::Dim,
                });
            }
        }
        _ => {}
    }
    out
}
