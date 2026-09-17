//! Modal panels (Pane + Divider + ListItem patterns): approval, ask-user
//! question, generic picker, help, and the loaded-context expansion. All
//! render to styled lines; keyboard routing lives in the app component.

use crate::i18n::Strings;
use crate::spans::{Line, Span, Style};
use crate::theme::Palette;
use iocraft::prelude::Color;

pub const POINTER: &str = "❯";
const CHECKED: &str = "◉";
const UNCHECKED: &str = "○";
const PENCIL: &str = "✎";

/// `─` divider (Divider.tsx): full-width, theme color or dim.
pub fn divider(cols: usize, palette: &Palette, color_key: Option<&str>) -> Line {
    let style = match color_key.and_then(|k| palette.get(k)) {
        Some(c) => Style {
            fg: Some(c),
            ..Style::plain()
        },
        None => Style::dim(),
    };
    vec![Span::styled("─".repeat(cols), style)]
}

/// Pane chrome: blank row + colored divider, then the caller's content
/// indented 2 (Pane's paddingX={2}).
pub fn pane_open(cols: usize, palette: &Palette, color_key: &str) -> Vec<Line> {
    vec![Vec::new(), divider(cols, palette, Some(color_key))]
}

/// `shortcut to action` hint text (KeyboardShortcutHint).
fn hint(shortcut: &str, action: &str, parens: bool, bold: bool) -> Vec<Span> {
    let key = if parens {
        format!("({shortcut} to {action})")
    } else {
        format!("{shortcut} to {action}")
    };
    vec![Span::styled(
        key,
        if bold {
            Style {
                bold: true,
                dim: true,
                ..Style::plain()
            }
        } else {
            Style::dim()
        },
    )]
}

fn byline(parts: Vec<Vec<Span>>) -> Line {
    let mut out: Line = Vec::new();
    for (i, part) in parts.into_iter().enumerate() {
        if i > 0 {
            out.push(Span::styled(" · ".to_string(), Style::dim()));
        }
        out.extend(part);
    }
    out
}

pub fn indent2_pub(mut line: Line) -> Line {
    line.insert(0, Span::plain("  ".to_string()));
    line
}

/// The approval panel (ApprovalPanel.tsx).
pub fn approval_panel(
    tool_name: &str,
    reason: Option<&str>,
    call_id: Option<&str>,
    queued: u32,
    cols: usize,
    palette: &Palette,
    strings: &Strings,
) -> Vec<Line> {
    let warn = Style {
        fg: palette.get("warning").or(Some(Color::Yellow)),
        ..Style::plain()
    };
    let mut rows = pane_open(cols, palette, "warning");
    rows.push(indent2_pub(vec![Span::styled(
        strings.t("approval-title"),
        Style { bold: true, ..warn },
    )]));
    rows.push(indent2_pub(vec![
        Span::plain(format!("{}: ", strings.t("approval-tool"))),
        Span::styled(tool_name.to_string(), Style::bold()),
    ]));
    if let Some(r) = reason.filter(|r| !r.is_empty()) {
        rows.push(indent2_pub(vec![
            Span::plain(format!("{}: ", strings.t("approval-reason"))),
            Span::plain(r.to_string()),
        ]));
    }
    if let Some(c) = call_id {
        rows.push(indent2_pub(vec![Span::styled(
            format!("{}: {c}", strings.t("approval-call")),
            Style::dim(),
        )]));
    }
    if queued > 0 {
        rows.push(indent2_pub(vec![Span::styled(
            strings.tn("approval-queued", &[("count", queued as u64)]),
            Style::dim(),
        )]));
    }
    rows.push(indent2_pub(byline(vec![
        hint("Enter", &strings.t("action-allow-once"), false, true),
        hint("D", &strings.t("action-deny"), false, false),
        hint("Esc", &strings.t("action-cancel"), false, false),
    ])));
    rows
}

/// Runtime state of the question panel (focus, checks, custom input).
#[derive(Debug, Clone, Default)]
pub struct QuestionState {
    pub focus: usize,
    pub checked: Vec<bool>,
    pub custom: String,
    pub custom_cursor: usize,
    /// The option label captured by typing while focused on an option row.
    pub attached: Option<String>,
    pub error: Option<String>,
}

/// The ask-user-question panel (AskUserQuestionPanel.tsx): progress header,
/// header chip, question, options with `❯` focus + `◉`/`○` checks, and the
/// trailing `✎` free-text row.
pub fn question_panel(
    question: &cdsh_bridge::proto::QuestionItem,
    position: u32,
    total: u32,
    state: &QuestionState,
    cols: usize,
    palette: &Palette,
    strings: &Strings,
) -> (Vec<Line>, Option<(u16, u16)>) {
    let accent = Style {
        fg: palette.get("permission").or(Some(Color::Cyan)),
        ..Style::plain()
    };
    let mut rows = pane_open(cols, palette, "permission");
    // Header title: ` 📋 Question p/t · n left ` (question-header-progress).
    let answered = position.saturating_sub(1);
    let remaining = total.saturating_sub(answered);
    let remaining_text = if remaining > 1 {
        strings.tn("question-remaining-more", &[("n", remaining as u64)])
    } else {
        String::new()
    };
    let header_title = strings.tp(
        "question-header-progress",
        &[
            ("position", position.to_string()),
            ("total", total.to_string()),
            ("remaining", remaining_text),
        ],
    );
    rows.push(indent2_pub(vec![Span::styled(
        format!(" {header_title} "),
        Style {
            bold: true,
            ..accent
        },
    )]));
    if let Some(h) = &question.header {
        rows.push(indent2_pub(vec![Span::styled(
            format!("[{h}]"),
            Style {
                bold: true,
                ..accent
            },
        )]));
    }
    rows.push(indent2_pub(vec![Span::plain(question.question.clone())]));
    if let Some(d) = &question.detail {
        rows.push(indent2_pub(vec![Span::styled(d.clone(), Style::dim())]));
    }
    rows.push(Vec::new());
    let focus_color = palette.get("suggestion").or(Some(Color::Cyan));
    let claude = palette.get("claude").or(Some(Color::Cyan));
    for (i, opt) in question.options.iter().enumerate() {
        let focused = state.focus == i;
        let mut row: Line = vec![Span::styled(
            if focused {
                format!("{POINTER} ")
            } else {
                "  ".to_string()
            },
            if focused {
                Style {
                    fg: claude,
                    bold: true,
                    ..Style::plain()
                }
            } else {
                Style::plain()
            },
        )];
        if question.multi_select {
            let checked = state.checked.get(i).copied().unwrap_or(false);
            row.push(Span::styled(
                format!("{} ", if checked { CHECKED } else { UNCHECKED }),
                if checked { accent } else { Style::dim() },
            ));
        }
        row.push(Span::styled(
            opt.label.clone(),
            if focused {
                Style::bold()
            } else {
                Style::plain()
            },
        ));
        if let Some(d) = &opt.description {
            row.push(Span::styled(format!("  {d}"), Style::dim()));
        }
        rows.push(indent2_pub(row));
    }
    // The trailing free-text row IS the input: `❯ ✎ 自定义回答：（附加：x）…`
    let input_focused = state.focus == question.options.len();
    let mut input_row: Line = vec![
        Span::styled(
            if input_focused {
                format!("{POINTER} ")
            } else {
                "  ".to_string()
            },
            if input_focused {
                Style {
                    fg: claude,
                    bold: true,
                    ..Style::plain()
                }
            } else {
                Style::plain()
            },
        ),
        Span::styled(
            format!("{PENCIL} "),
            Style {
                fg: if input_focused { claude } else { focus_color },
                ..Style::plain()
            },
        ),
        Span::styled(
            strings.t("question-custom-tab"),
            if input_focused {
                Style {
                    fg: claude,
                    bold: true,
                    ..Style::plain()
                }
            } else {
                Style {
                    fg: focus_color,
                    ..Style::plain()
                }
            },
        ),
    ];
    if let Some(label) = &state.attached {
        input_row.push(Span::styled(
            strings.tp("question-attached-label", &[("label", label.clone())]),
            Style {
                fg: focus_color,
                ..Style::plain()
            },
        ));
    }
    input_row.push(Span::styled("：".to_string(), Style::dim()));
    // Cell column where the custom text starts (2 = indent): needed by the
    // hardware cursor placement.
    let prefix_cells = crate::spans::text_width(
        &input_row
            .iter()
            .map(|s| s.text.as_str())
            .collect::<String>(),
    ) + 2;
    let input_row_idx = rows.len();
    if state.custom.is_empty() && !input_focused {
        input_row.push(Span::styled(
            strings.t("question-direct-input"),
            Style::dim(),
        ));
    } else {
        input_row.push(Span::plain(state.custom.clone()));
        if !input_focused {
            input_row.push(Span::styled(
                "▏".to_string(),
                Style {
                    fg: focus_color,
                    ..Style::plain()
                },
            ));
        }
    }
    rows.push(indent2_pub(input_row));
    if let Some(e) = &state.error {
        rows.push(indent2_pub(vec![Span::styled(
            e.clone(),
            Style {
                fg: palette.get("error").or(Some(Color::Red)),
                ..Style::plain()
            },
        )]));
    }
    // Hint row: select / multi / type · Enter submit · Esc cancel.
    let mut hints: Vec<Vec<Span>> = Vec::new();
    if input_focused {
        hints.push(vec![Span::styled(
            strings.t("question-hint-type"),
            Style::dim(),
        )]);
        hints.push(vec![Span::styled(
            strings.t("question-hint-enter"),
            Style::dim(),
        )]);
        if !question.options.is_empty() {
            hints.push(vec![Span::styled(
                strings.t("question-hint-back"),
                Style::dim(),
            )]);
        }
    } else {
        hints.push(vec![Span::styled(
            strings.t("question-hint-select"),
            Style::dim(),
        )]);
        if question.multi_select {
            hints.push(vec![Span::styled(
                strings.t("question-hint-multi"),
                Style::dim(),
            )]);
        }
        hints.push(vec![Span::styled(
            strings.t("question-hint-attach"),
            Style::dim(),
        )]);
        let n_checked = state.checked.iter().filter(|c| **c).count();
        if n_checked > 0 {
            hints.push(vec![Span::styled(
                strings.tn("question-hint-selected", &[("n", n_checked as u64)]),
                Style::dim(),
            )]);
        }
    }
    hints.push(vec![Span::styled(
        strings.t("question-hint-esc"),
        Style::dim(),
    )]);
    rows.push(indent2_pub(byline(hints)));
    // Hardware cursor lands on the custom-answer row only while it owns
    // the input focus.
    let cursor = if input_focused {
        let col = prefix_cells
            + crate::spans::text_width(
                &state.custom[..state.custom_cursor.min(state.custom.len())],
            );
        Some((col as u16, input_row_idx as u16))
    } else {
        None
    };
    (rows, cursor)
}

/// One picker option (model/preset/theme/session/effort rows).
#[derive(Debug, Clone)]
pub struct PickerItem {
    pub id: String,
    pub label: String,
    pub description: Option<String>,
    /// A small right-side annotation (current marker, date…).
    pub note: Option<String>,
}

/// A generic picker pane: title + `❯`-focused list + hints (ListItem.tsx
/// pattern — `›` reads as the focus pointer, description dimmed).
pub fn picker_panel(
    title: &str,
    items: &[PickerItem],
    focus: usize,
    cols: usize,
    palette: &Palette,
    strings: &Strings,
    color_key: &str,
) -> Vec<Line> {
    let mut rows = pane_open(cols, palette, color_key);
    rows.push(indent2_pub(vec![Span::styled(
        title.to_string(),
        Style {
            bold: true,
            fg: palette.get(color_key),
            ..Style::plain()
        },
    )]));
    rows.push(Vec::new());
    let focus_color = palette.get("suggestion").or(Some(Color::Cyan));
    for (i, item) in items.iter().enumerate() {
        let focused = i == focus;
        let mut row: Line = vec![Span::styled(
            if focused {
                format!("{POINTER} ")
            } else {
                "  ".to_string()
            },
            if focused {
                Style {
                    fg: focus_color,
                    bold: true,
                    ..Style::plain()
                }
            } else {
                Style::plain()
            },
        )];
        row.push(Span::styled(
            item.label.clone(),
            if focused {
                Style::bold()
            } else {
                Style::plain()
            },
        ));
        if let Some(d) = &item.description {
            row.push(Span::styled(format!("  {d}"), Style::dim()));
        }
        if let Some(n) = &item.note {
            row.push(Span::styled(format!("  {n}"), Style::dim()));
        }
        rows.push(indent2_pub(row));
    }
    rows.push(Vec::new());
    rows.push(indent2_pub(byline(vec![
        hint("↑↓", &strings.t("action-select"), false, false),
        hint("Enter", &strings.t("action-confirm"), false, true),
        hint("Esc", &strings.t("action-cancel"), false, false),
    ])));
    rows
}

/// The loaded-context summary row + expanded groups
/// (LoadedContextPanel.tsx): `▶ Context loaded · <summary> （Ctrl+T…）`,
/// open paints the group listing under it.
pub fn context_summary(
    context: &cdsh_bridge::proto::LoadedContext,
    expanded: bool,
    palette: &Palette,
    strings: &Strings,
) -> Vec<Line> {
    let mut parts: Vec<String> = Vec::new();
    if !context.sections.is_empty() {
        parts.push(strings.tn(
            "context-panel-sections",
            &[("n", context.sections.len() as u64)],
        ));
    }
    if !context.files.is_empty() {
        parts.push(strings.tn("context-panel-files", &[("n", context.files.len() as u64)]));
    }
    if !context.contexts.is_empty() {
        parts.push(strings.tn(
            "context-panel-runtime",
            &[("n", context.contexts.len() as u64)],
        ));
    }
    if !context.skills.is_empty() {
        parts.push(strings.tn(
            "context-panel-skills",
            &[("n", context.skills.len() as u64)],
        ));
    }
    if !context.tools.is_empty() {
        parts.push(strings.tn("context-panel-tools", &[("n", context.tools.len() as u64)]));
    }
    if parts.is_empty() {
        return Vec::new();
    }
    let glyph = if expanded { "▼" } else { "▶" };
    let toggle = if expanded {
        strings.t("context-panel-collapse")
    } else {
        strings.t("context-panel-expand")
    };
    let mut rows: Vec<Line> = vec![vec![
        Span::plain(" "),
        Span::styled(
            format!(
                "{glyph} {} · {}",
                strings.t("context-loaded"),
                parts.join(" · ")
            ),
            Style {
                bold: expanded,
                fg: if expanded { palette.get("text") } else { None },
                ..Style::plain()
            },
        ),
        Span::styled(format!(" （Ctrl+T{toggle}）"), Style::dim()),
    ]];
    if expanded {
        let group = |title: String| -> Line {
            vec![
                Span::plain(" ".to_string()),
                Span::styled(
                    title,
                    Style {
                        bold: true,
                        dim: true,
                        ..Style::plain()
                    },
                ),
            ]
        };
        let entry =
            |name: &str| -> Line { vec![Span::styled(format!("    {name}"), Style::dim())] };
        if !context.sections.is_empty() {
            rows.push(group(strings.tn(
                "context-panel-sections",
                &[("n", context.sections.len() as u64)],
            )));
            for e in &context.sections {
                rows.push(entry(&e.name));
            }
        }
        if !context.files.is_empty() {
            rows.push(group(
                strings.tn("context-panel-files", &[("n", context.files.len() as u64)]),
            ));
            for f in &context.files {
                rows.push(entry(&f.display_path));
            }
        }
        if !context.contexts.is_empty() {
            rows.push(group(strings.tn(
                "context-panel-runtime",
                &[("n", context.contexts.len() as u64)],
            )));
            for e in &context.contexts {
                rows.push(entry(&e.name));
            }
        }
        if !context.skills.is_empty() {
            rows.push(group(strings.tn(
                "context-panel-skills",
                &[("n", context.skills.len() as u64)],
            )));
            for s in &context.skills {
                rows.push(vec![Span::styled(
                    format!("    {}", s.name),
                    Style {
                        bold: true,
                        dim: true,
                        ..Style::plain()
                    },
                )]);
                rows.push(vec![Span::styled(
                    format!("      {}", s.description),
                    Style::dim(),
                )]);
            }
        }
        if !context.tools.is_empty() {
            rows.push(group(
                strings.tn("context-panel-tools", &[("n", context.tools.len() as u64)]),
            ));
            for t in &context.tools {
                rows.push(vec![Span::styled(
                    format!("    {}", t.name),
                    Style {
                        bold: true,
                        dim: true,
                        ..Style::plain()
                    },
                )]);
                rows.push(vec![Span::styled(
                    format!("      {}", t.description),
                    Style::dim(),
                )]);
            }
        }
    }
    rows
}

/// The rewind picker (RewindPicker.tsx): `回退 / Pick a message…` then
/// newest-first user rows; Enter arms a `rewind-picker-confirm` state.
pub fn rewind_panel(
    rows: &[cdsh_bridge::proto::RewindRowInfo],
    focus: usize,
    confirm: Option<usize>,
    cols: usize,
    palette: &Palette,
    strings: &Strings,
) -> Vec<Line> {
    let mut out = pane_open(cols, palette, "permission");
    if let Some(idx) = confirm {
        // Confirmation state: title + the row preview + Enter/Esc hints.
        out.push(indent2_pub(vec![Span::styled(
            strings.t("rewind-picker-confirm"),
            Style {
                bold: true,
                fg: palette.get("remember").or(Some(Color::Yellow)),
                ..Style::plain()
            },
        )]));
        if let Some(row) = rows.get(idx) {
            out.push(indent2_pub(vec![
                Span::styled(format!("{POINTER} "), Style::dim()),
                Span::plain(crate::spans::clip_text(&row.text, cols.saturating_sub(8))),
                Span::styled(
                    format!("  {}", strings.t("rewind-row-description")),
                    Style::dim(),
                ),
            ]));
        }
        out.push(indent2_pub(byline(vec![
            hint("Enter", &strings.t("action-rewind"), false, true),
            hint("Esc", &strings.t("action-back"), false, false),
        ])));
        return out;
    }
    out.push(indent2_pub(vec![
        Span::styled(
            strings.t("rewind-picker-title"),
            Style {
                bold: true,
                fg: palette.get("remember").or(Some(Color::Yellow)),
                ..Style::plain()
            },
        ),
        Span::styled(
            format!("  {}", strings.t("rewind-picker-subtitle")),
            Style::dim(),
        ),
    ]));
    if rows.is_empty() {
        out.push(indent2_pub(vec![Span::styled(
            strings.t("rewind-no-rows"),
            Style::dim(),
        )]));
    } else {
        let visible = 10usize;
        let start = focus
            .saturating_sub(visible - 1)
            .min(rows.len().saturating_sub(visible));
        for (i, row) in rows.iter().enumerate().skip(start).take(visible) {
            let focused = i == focus;
            let mut line: Line = vec![Span::styled(
                if focused {
                    format!("{POINTER} ")
                } else {
                    "  ".to_string()
                },
                if focused {
                    Style {
                        fg: palette.get("claude").or(Some(Color::Cyan)),
                        bold: true,
                        ..Style::plain()
                    }
                } else {
                    Style::plain()
                },
            )];
            line.push(Span::styled(
                crate::spans::clip_text(&row.text, cols.saturating_sub(14)),
                if focused {
                    Style::bold()
                } else {
                    Style::plain()
                },
            ));
            let note = if i == 0 {
                Some(strings.t("rewind-row-last"))
            } else {
                None
            };
            if let Some(n) = note {
                line.push(Span::styled(format!("  {n}"), Style::dim()));
            }
            out.push(indent2_pub(line));
        }
    }
    out.push(indent2_pub(byline(vec![
        hint("Enter", &strings.t("action-confirm"), false, true),
        hint("Esc", &strings.t("action-exit"), false, false),
    ])));
    out
}

/// The `/btw` side-conversation pane (BtwPane.tsx): a `permission`-colored
/// header, then the thread's rows rendered like the main transcript, then
/// the working marker while the child turn runs.
pub fn btw_pane(
    thread: &cdsh_bridge::proto::BtwThreadInfo,
    cols: usize,
    palette: &Palette,
    strings: &Strings,
    verbose: bool,
) -> Vec<Line> {
    let mut out = pane_open(cols, palette, "permission");
    out.push(indent2_pub(vec![
        Span::styled(
            strings.t("btw-pane-title"),
            Style {
                bold: true,
                fg: palette.get("remember").or(Some(Color::Yellow)),
                ..Style::plain()
            },
        ),
        Span::styled(format!("  {}", strings.t("btw-pane-hint")), Style::dim()),
    ]));
    out.push(Vec::new());
    for row in &thread.rows {
        match row.kind.as_str() {
            "user" => {
                for (i, l) in row.text.lines().enumerate() {
                    out.push(vec![
                        Span::styled(
                            if i == 0 {
                                format!("{POINTER} ")
                            } else {
                                "  ".to_string()
                            },
                            Style {
                                fg: palette.get("claude").or(Some(Color::Cyan)),
                                ..Style::plain()
                            },
                        ),
                        Span::plain(l.to_string()),
                    ]);
                }
            }
            "assistant" => {
                let mut lines = crate::markdown::render(&row.text, palette, strings, false);
                // Prefix the first line with the assistant bullet.
                if let Some(first) = lines.first_mut() {
                    first.insert(
                        0,
                        Span::styled(
                            "● ".to_string(),
                            Style {
                                fg: palette.get("claude").or(Some(Color::Cyan)),
                                ..Style::plain()
                            },
                        ),
                    );
                    for rest in lines.iter_mut().skip(1) {
                        rest.insert(0, Span::plain("  ".to_string()));
                    }
                }
                out.extend(lines);
            }
            "tool" => {
                let (glyph, color) = match row.tool_status.as_deref() {
                    Some("ok") => ("✔", palette.get("success").or(Some(Color::Green))),
                    Some("error") => ("✘", palette.get("error").or(Some(Color::Red))),
                    _ => ("●", palette.get("warning").or(Some(Color::Yellow))),
                };
                out.push(vec![
                    Span::styled(
                        format!("{glyph} "),
                        Style {
                            fg: color,
                            ..Style::plain()
                        },
                    ),
                    Span::styled(row.tool_name.clone().unwrap_or_default(), Style::bold()),
                    Span::styled(format!("  {}", row.text), Style::dim()),
                ]);
            }
            _ => {
                for l in row.text.lines() {
                    out.push(vec![Span::styled(format!("  {l}"), Style::dim())]);
                }
            }
        }
    }
    if thread.working {
        out.push(vec![Span::styled(
            format!("  {}", strings.t("btw-working")),
            Style {
                fg: palette.get("remember").or(Some(Color::Yellow)),
                ..Style::plain()
            },
        )]);
    }
    let _ = verbose;
    out
}

/// The Ctrl+R history search dialog (HistorySearchDialog.tsx): a
/// `permission`-colored pane with a bold title, the `⌕` search box, matched
/// entries newest-first with relative ages, and the hint line.
pub fn history_panel(
    query: &str,
    cursor: usize,
    matches: &[(String, u64)],
    focus: usize,
    cols: usize,
    palette: &Palette,
    strings: &Strings,
) -> (Vec<Line>, Option<(u16, u16)>) {
    let mut out = pane_open(cols, palette, "permission");
    out.push(indent2_pub(vec![Span::styled(
        strings.t("history-title"),
        Style {
            bold: true,
            fg: palette.get("permission").or(Some(Color::Magenta)),
            ..Style::plain()
        },
    )]));
    // SearchBox: `⌕ ` + query; the hardware cursor sits at `cursor`.
    let mut search: Line = vec![Span::styled(
        "⌕ ".to_string(),
        Style {
            fg: palette.get("permission").or(Some(Color::Magenta)),
            ..Style::plain()
        },
    )];
    if query.is_empty() {
        search.push(Span::styled(strings.t("history-placeholder"), Style::dim()));
    }
    search.push(Span::plain(query.to_string()));
    let search_row = out.len();
    out.push(indent2_pub(search));
    // Hardware cursor: indent(2) + `⌕ `(2) + cell width of text before it.
    let cursor_x = (2 + 2 + crate::spans::text_width(&query[..cursor.min(query.len())])) as u16;
    let cursor_pos = Some((cursor_x, search_row as u16));
    if matches.is_empty() {
        out.push(indent2_pub(vec![Span::styled(
            strings.t("history-no-matches"),
            Style::dim(),
        )]));
    } else {
        let visible = 8usize;
        let start = focus
            .saturating_sub(visible - 1)
            .min(matches.len().saturating_sub(visible));
        for (i, (text, ts)) in matches.iter().enumerate().skip(start).take(visible) {
            let focused = i == focus;
            let mut line: Line = vec![Span::styled(
                if focused {
                    format!("{POINTER} ")
                } else {
                    "  ".to_string()
                },
                Style {
                    fg: palette.get("claude").or(Some(Color::Cyan)),
                    bold: focused,
                    ..Style::plain()
                },
            )];
            line.push(Span::styled(
                crate::spans::clip_text(text, cols.saturating_sub(20)),
                if focused {
                    Style::bold()
                } else {
                    Style::plain()
                },
            ));
            line.push(Span::styled(
                format!("  {}", relative_age(*ts, strings)),
                Style::dim(),
            ));
            out.push(indent2_pub(line));
        }
    }
    out.push(indent2_pub(byline(vec![
        hint("↑/↓", &strings.t("action-navigate"), false, false),
        hint("Enter", &strings.t("action-select"), false, true),
        hint("Esc", &strings.t("action-cancel"), false, false),
    ])));
    (out, cursor_pos)
}

/// `formatRelativeAge` (HistorySearchDialog.tsx): now / Nm / Nh / Nd.
fn relative_age(ts: u64, strings: &Strings) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let elapsed = now.saturating_sub(ts);
    if elapsed < 60_000 {
        strings.t("history-age-now")
    } else if elapsed < 3_600_000 {
        strings.tn("history-age-minutes", &[("n", elapsed / 60_000)])
    } else if elapsed < 86_400_000 {
        strings.tn("history-age-hours", &[("n", elapsed / 3_600_000)])
    } else {
        strings.tn("history-age-days", &[("n", elapsed / 86_400_000)])
    }
}

/// The `/` command suggestion overlay (CommandSuggestions.tsx): name
/// column padded to ≤40% width, `[tag]`, truncated description, the
/// selected row on `selectionBg` in `suggestion` color.
pub fn command_suggestions(
    suggestions: &[(String, String, Option<String>)],
    selected: usize,
    query: &str,
    cols: usize,
    palette: &Palette,
    strings: &Strings,
) -> Vec<Line> {
    if suggestions.is_empty() {
        return Vec::new();
    }
    let max_name_width = (cols as f32 * 0.4) as usize;
    let name_width = suggestions
        .iter()
        .map(|(n, _, _)| crate::spans::text_width(n))
        .max()
        .unwrap_or(0)
        .saturating_add(5)
        .min(max_name_width);
    let max_visible = 5usize;
    let start = selected
        .saturating_sub(max_visible / 2)
        .min(suggestions.len().saturating_sub(max_visible));
    let typed = query.trim_start_matches('/').to_lowercase();
    let mut out: Vec<Line> = Vec::new();
    for (i, (name, desc, tag)) in suggestions.iter().enumerate().skip(start).take(max_visible) {
        let focused = i == selected;
        let mut line: Line = Vec::new();
        // Prefix-highlight the typed run (filterCommands guarantees a
        // prefix match).
        let match_len = name
            .to_lowercase()
            .starts_with(&typed)
            .then(|| typed.len().min(name.len()))
            .unwrap_or(0);
        let (m, rest) = name.split_at(match_len.min(name.len()));
        let sel_style = if focused {
            Style {
                fg: palette.get("suggestion").or(Some(Color::Blue)),
                bg: palette.get("selectionBg"),
                bold: true,
                ..Style::plain()
            }
        } else {
            Style {
                dim: true,
                ..Style::plain()
            }
        };
        let pad = name_width.saturating_sub(crate::spans::text_width(name));
        line.push(Span::styled(format!(" {m}"), sel_style));
        line.push(Span::styled(
            format!("{rest}{}", " ".repeat(pad)),
            if focused { sel_style } else { Style::dim() },
        ));
        if let Some(t) = tag {
            line.push(Span::styled(format!("[{t}] "), Style::dim()));
        }
        line.push(Span::styled(
            crate::spans::clip_text(desc, cols.saturating_sub(name_width + 10)),
            if focused { sel_style } else { Style::dim() },
        ));
        out.push(line);
    }
    out.push(vec![Span::styled(
        format!("  {}", strings.t("suggestions-command-hint")),
        Style::dim(),
    )]);
    out
}

/// The `@` file suggestion overlay (FileSuggestions.tsx): `+ name` rows
/// with a `directory|file` description, selected row highlighted.
pub fn file_suggestions(
    files: &[String],
    selected: usize,
    _cols: usize,
    palette: &Palette,
    strings: &Strings,
) -> Vec<Line> {
    if files.is_empty() {
        return Vec::new();
    }
    let max_visible = 6usize;
    let start = selected
        .saturating_sub(max_visible / 2)
        .min(files.len().saturating_sub(max_visible));
    let mut out: Vec<Line> = Vec::new();
    for (i, file) in files.iter().enumerate().skip(start).take(max_visible) {
        let focused = i == selected;
        let is_dir = file.ends_with('/');
        let name = if is_dir {
            &file[..file.len() - 1]
        } else {
            file.as_str()
        };
        let style = if focused {
            Style {
                fg: palette.get("suggestion").or(Some(Color::Blue)),
                bg: palette.get("selectionBg"),
                bold: true,
                ..Style::plain()
            }
        } else {
            Style::dim()
        };
        let desc = if is_dir { "directory" } else { "file" };
        let pad = 20usize
            .saturating_sub(crate::spans::text_width(name))
            .max(1);
        out.push(vec![
            Span::styled(format!(" + {name}"), style),
            Span::styled(format!("{}{}", " ".repeat(pad), desc), Style::dim()),
        ]);
    }
    out.push(vec![Span::styled(
        format!("  {}", strings.t("suggestions-file-hint")),
        Style::dim(),
    )]);
    out
}
