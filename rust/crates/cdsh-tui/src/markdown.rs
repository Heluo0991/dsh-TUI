//! Assistant-message markdown → styled lines. A compact port of the
//! `formatToken` surface in cc/markdown.ts: headings, fenced code,
//! blockquotes, hr, ordered/unordered lists (decimal → letter → roman
//! numbering by depth), pipe tables with `padAligned` alignment, and the
//! inline `code` / **bold** / *italic* / ~~del~~ / [link](url) set.
//! No `marked` dependency — this is a transcript renderer, and streaming
//! tails re-lex every frame, so the parser stays allocation-cheap and
//! tolerant of unterminated constructs.

use crate::i18n::Strings;
use crate::spans::{text_width, Line, Span, Style};
use crate::theme::Palette;

const BLOCKQUOTE_BAR: &str = "│";

/// Parse + style a markdown document into logical lines (callers wrap).
/// `dim` renders everything dimmed (the streaming tail / queued previews).
pub fn render(content: &str, palette: &Palette, strings: &Strings, dim: bool) -> Vec<Line> {
    let mut out: Vec<Line> = Vec::new();
    let lines: Vec<&str> = content.split('\n').collect();
    let mut i = 0usize;
    while i < lines.len() {
        let raw = lines[i];
        let trimmed = raw.trim_end();
        let indent = raw.len() - raw.trim_start().len();
        let body = raw.trim_start();

        // Fenced code block — render verbatim in the code color.
        if body.starts_with("```") || body.starts_with("~~~") {
            let fence = if body.starts_with("```") {
                "```"
            } else {
                "~~~"
            };
            let lang = body[fence.len()..].trim();
            i += 1;
            let mut code_lines: Vec<&str> = Vec::new();
            while i < lines.len() && !lines[i].trim_start().starts_with(fence) {
                code_lines.push(lines[i]);
                i += 1;
            }
            i += 1; // consume closing fence (or EOF)
            if !lang.is_empty() {
                out.push(vec![Span::styled(
                    format!("{} {}", fence_lang_badge(lang), lang),
                    Style::dim(),
                )]);
            }
            for cl in code_lines {
                out.push(vec![Span::styled(cl.to_string(), code_style(palette, dim))]);
            }
            out.push(Vec::new());
            continue;
        }

        // Heading.
        if let Some(depth) = heading_depth(body) {
            let text = body[depth..].trim_start();
            let style = if depth == 1 {
                Style {
                    bold: true,
                    italic: true,
                    dim,
                    ..Style::plain()
                }
            } else {
                Style {
                    bold: true,
                    dim,
                    ..Style::plain()
                }
            };
            let mut line = inline(text, palette, dim);
            for span in &mut line {
                span.style.bold = true;
                if depth == 1 {
                    span.style.italic = true;
                }
            }
            let _ = style;
            out.push(line);
            out.push(Vec::new());
            i += 1;
            continue;
        }

        // Horizontal rule.
        if is_hr(body) {
            out.push(vec![Span::styled("---", Style::dim())]);
            i += 1;
            continue;
        }

        // Blockquote — dim `│` bar + italic content.
        if let Some(rest) = body.strip_prefix('>') {
            let mut line: Line = vec![Span::styled(format!("{BLOCKQUOTE_BAR} "), Style::dim())];
            let mut inner = inline(rest.trim_start(), palette, dim);
            for span in &mut inner {
                span.style.italic = true;
            }
            line.extend(inner);
            out.push(line);
            i += 1;
            continue;
        }

        // Pipe table: header row, `---` separator, data rows.
        if body.starts_with('|') && i + 1 < lines.len() && is_table_separator(lines[i + 1].trim()) {
            let mut rows: Vec<Vec<String>> = Vec::new();
            rows.push(split_table_row(body));
            i += 2; // header + separator
            while i < lines.len() && lines[i].trim_start().starts_with('|') {
                rows.push(split_table_row(lines[i].trim()));
                i += 1;
            }
            out.extend(render_table(&rows, palette, dim));
            out.push(Vec::new());
            continue;
        }

        // List item — unordered or ordered.
        if let Some(item) = list_item(body, indent) {
            let ListItem {
                depth,
                marker,
                text,
            } = item;
            let mut line: Line = vec![
                Span::plain("  ".repeat(depth)),
                Span::plain(format!("{marker} ")),
            ];
            line.extend(inline(text, palette, dim));
            out.push(line);
            i += 1;
            continue;
        }

        // Blank line.
        if trimmed.is_empty() {
            out.push(Vec::new());
            i += 1;
            continue;
        }

        // Paragraph — gather until a blank line or another block start.
        let mut para = String::new();
        while i < lines.len() {
            let l = lines[i];
            let b = l.trim_start();
            let is_block = b.is_empty()
                || heading_depth(b).is_some()
                || is_hr(b)
                || b.starts_with('>')
                || b.starts_with("```")
                || b.starts_with("~~~")
                || list_item(b, l.len() - b.len()).is_some()
                || (b.starts_with('|')
                    && i + 1 < lines.len()
                    && is_table_separator(lines[i + 1].trim()));
            if !para.is_empty() && is_block {
                break;
            }
            if b.is_empty() {
                break;
            }
            if !para.is_empty() {
                para.push(' ');
            }
            para.push_str(l.trim());
            i += 1;
        }
        out.push(inline(&para, palette, dim));
    }
    // Trim trailing blank lines (Markdown.tsx trims the final string).
    while out.last().map(|l| l.is_empty()) == Some(true) {
        out.pop();
    }
    let _ = strings;
    out
}

fn code_style(palette: &Palette, dim: bool) -> Style {
    Style {
        fg: palette
            .get("permission")
            .or(Some(iocraft::prelude::Color::Yellow)),
        dim,
        ..Style::plain()
    }
}

fn fence_lang_badge(_lang: &str) -> &'static str {
    "```"
}

fn heading_depth(body: &str) -> Option<usize> {
    let depth = body.chars().take_while(|c| *c == '#').count();
    if (1..=6).contains(&depth) && body[depth..].starts_with(' ') {
        Some(depth)
    } else {
        None
    }
}

fn is_hr(body: &str) -> bool {
    let t = body.trim();
    t.len() >= 3
        && (t.chars().all(|c| c == '-')
            || t.chars().all(|c| c == '*')
            || t.chars().all(|c| c == '_'))
}

fn is_table_separator(line: &str) -> bool {
    let t = line.trim().trim_matches('|');
    !t.is_empty()
        && t.split('|')
            .all(|cell| cell.trim().chars().all(|c| c == '-' || c == ':') && cell.trim().len() >= 3)
}

fn split_table_row(line: &str) -> Vec<String> {
    line.trim()
        .trim_matches('|')
        .split('|')
        .map(|cell| cell.trim().to_string())
        .collect()
}

fn render_table(rows: &[Vec<String>], palette: &Palette, dim: bool) -> Vec<Line> {
    if rows.is_empty() {
        return Vec::new();
    }
    let cols = rows.iter().map(|r| r.len()).max().unwrap_or(0);
    let mut widths = vec![3usize; cols];
    for row in rows {
        for (c, cell) in row.iter().enumerate() {
            widths[c] = widths[c].max(text_width(&strip_inline(cell)));
        }
    }
    let mut out: Vec<Line> = Vec::new();
    for (ri, row) in rows.iter().enumerate() {
        let mut line: Line = vec![Span::plain("| ".to_string())];
        for c in 0..cols {
            let cell = row.get(c).map(String::as_str).unwrap_or("");
            let display = strip_inline(cell);
            let pad = widths[c].saturating_sub(text_width(&display));
            line.extend(inline(cell, palette, dim));
            line.push(Span::plain(" ".repeat(pad)));
            line.push(Span::plain(" | ".to_string()));
        }
        out.push(line);
        if ri == 0 {
            let sep: String = std::iter::once('|')
                .chain(widths.iter().flat_map(|w| {
                    std::iter::repeat('-')
                        .take(w + 2)
                        .chain(std::iter::once('|'))
                }))
                .collect();
            out.push(vec![Span::plain(sep)]);
        }
    }
    out
}

struct ListItem<'a> {
    depth: usize,
    marker: String,
    text: &'a str,
}

/// `-`/`*`/`+` or `N.` list items; `indent` counts leading spaces and
/// two spaces per depth level (marked's list nesting).
fn list_item(body: &str, indent: usize) -> Option<ListItem<'_>> {
    let depth = indent / 2;
    for marker in ["- ", "* ", "+ "] {
        if let Some(rest) = body.strip_prefix(marker) {
            return Some(ListItem {
                depth,
                marker: "-".to_string(),
                text: rest,
            });
        }
    }
    let digits: usize = body.chars().take_while(|c| c.is_ascii_digit()).count();
    if digits > 0 && body[digits..].starts_with(". ") {
        let n: usize = body[..digits].parse().unwrap_or(1);
        return Some(ListItem {
            depth,
            marker: format!("{}.", list_number(depth, n)),
            text: &body[digits + 2..],
        });
    }
    None
}

/// marked's ordered-marker sequence: decimal at depth 0–1, letters at 2,
/// roman at 3, decimal again deeper (getListNumber in cc/markdown.ts).
fn list_number(depth: usize, n: usize) -> String {
    match depth {
        0 | 1 => n.to_string(),
        2 => {
            let mut n = n;
            let mut s = String::new();
            while n > 0 {
                n -= 1;
                s.insert(0, (b'a' + (n % 26) as u8) as char);
                n /= 26;
            }
            s
        }
        3 => {
            const ROMAN: &[(usize, &str)] = &[
                (1000, "m"),
                (900, "cm"),
                (500, "d"),
                (400, "cd"),
                (100, "c"),
                (90, "xc"),
                (50, "l"),
                (40, "xl"),
                (10, "x"),
                (9, "ix"),
                (5, "v"),
                (4, "iv"),
                (1, "i"),
            ];
            let mut n = n;
            let mut s = String::new();
            for (v, sym) in ROMAN {
                while n >= *v {
                    s.push_str(sym);
                    n -= v;
                }
            }
            s
        }
        _ => n.to_string(),
    }
}

/// Strip inline markup for width measurement.
fn strip_inline(text: &str) -> String {
    inline(text, &Palette::default(), false)
        .iter()
        .map(|s| s.text.clone())
        .collect()
}

/// Inline markup for one logical line: `code`, **bold**, *italic*,
/// ~~del~~, [text](href) (rendered as styled text; terminals that want the
/// target get it from scrollback OSC 8 — see `to_ansi`).
pub fn inline(text: &str, palette: &Palette, dim: bool) -> Line {
    let mut out: Line = Vec::new();
    let mut buf = String::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0usize;
    let flush = |out: &mut Line, buf: &mut String, dim: bool| {
        if !buf.is_empty() {
            out.push(Span::styled(
                std::mem::take(buf),
                Style {
                    dim,
                    ..Style::plain()
                },
            ));
        }
    };
    let code_fg = palette
        .get("permission")
        .or(Some(iocraft::prelude::Color::Yellow));
    while i < chars.len() {
        let c = chars[i];
        match c {
            '`' => {
                let start = i + 1;
                let mut j = start;
                while j < chars.len() && chars[j] != '`' {
                    j += 1;
                }
                if j < chars.len() {
                    flush(&mut out, &mut buf, dim);
                    let code: String = chars[start..j].iter().collect();
                    out.push(Span::styled(
                        code,
                        Style {
                            fg: code_fg,
                            dim,
                            ..Style::plain()
                        },
                    ));
                    i = j + 1;
                } else {
                    buf.push(c);
                    i += 1;
                }
            }
            '*' | '_' => {
                let double = chars.get(i + 1) == Some(&c);
                let closer_len = if double { 2 } else { 1 };
                let start = i + closer_len;
                let mut j = start;
                let mut closed = false;
                while j < chars.len() {
                    if chars[j] == c && (!double || chars.get(j + 1) == Some(&c)) {
                        closed = true;
                        break;
                    }
                    j += 1;
                }
                let inner: String = chars[start..j.min(chars.len())].iter().collect();
                if closed && !inner.is_empty() {
                    flush(&mut out, &mut buf, dim);
                    out.extend(inline(&inner, palette, dim).into_iter().map(|mut s| {
                        if double {
                            s.style.bold = true;
                        } else {
                            s.style.italic = true;
                        }
                        s
                    }));
                    i = j + closer_len;
                } else {
                    for _ in 0..closer_len {
                        buf.push(c);
                    }
                    i += closer_len;
                }
            }
            '~' => {
                if chars.get(i + 1) == Some(&'~') {
                    let start = i + 2;
                    let mut j = start;
                    let mut closed = false;
                    while j + 1 < chars.len() {
                        if chars[j] == '~' && chars[j + 1] == '~' {
                            closed = true;
                            break;
                        }
                        j += 1;
                    }
                    let inner: String = chars[start..j.min(chars.len())].iter().collect();
                    if closed && !inner.is_empty() {
                        flush(&mut out, &mut buf, dim);
                        out.push(Span::styled(
                            inner,
                            Style {
                                dim: true,
                                ..Style::plain()
                            },
                        ));
                        i = j + 2;
                    } else {
                        buf.push_str("~~");
                        i += 2;
                    }
                } else {
                    buf.push(c);
                    i += 1;
                }
            }
            '[' => {
                // [text](href) — render `text` in the link accent; keep the
                // href visible only when it differs meaningfully.
                let mut j = i + 1;
                while j < chars.len() && chars[j] != ']' {
                    j += 1;
                }
                if j < chars.len() && chars.get(j + 1) == Some(&'(') {
                    let mut k = j + 2;
                    while k < chars.len() && chars[k] != ')' {
                        k += 1;
                    }
                    if k < chars.len() {
                        let label: String = chars[i + 1..j].iter().collect();
                        let href: String = chars[j + 2..k].iter().collect();
                        flush(&mut out, &mut buf, dim);
                        if href.starts_with("mailto:") {
                            out.push(Span::styled(
                                href.trim_start_matches("mailto:").to_string(),
                                Style {
                                    dim,
                                    ..Style::plain()
                                },
                            ));
                        } else {
                            out.push(Span::styled(
                                label,
                                Style {
                                    fg: palette
                                        .get("claude")
                                        .or(Some(iocraft::prelude::Color::Cyan)),
                                    dim,
                                    ..Style::plain()
                                },
                            ));
                        }
                        i = k + 1;
                    } else {
                        buf.push(c);
                        i += 1;
                    }
                } else {
                    buf.push(c);
                    i += 1;
                }
            }
            '\\' if i + 1 < chars.len()
                && matches!(
                    chars[i + 1],
                    ')' | '(' | '[' | ']' | '*' | '_' | '`' | '~' | '\\'
                ) =>
            {
                buf.push(chars[i + 1]);
                i += 2;
            }
            _ => {
                buf.push(c);
                i += 1;
            }
        }
    }
    flush(&mut out, &mut buf, dim);
    if out.is_empty() {
        out.push(Span::plain(String::new()));
    }
    out
}
