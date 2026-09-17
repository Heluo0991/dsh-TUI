//! The styled-line engine: `Span`/`Style`/`Line` plus width-aware
//! `wrap`/`truncate`, ANSI serialization (for `use_output().print()`
//! scrollback rows), and conversion into iocraft elements.
//!
//! iocraft `Text` strips embedded ANSI and has no per-span background, so
//! each visual row becomes a `View(row)` of per-span `Text`s — wrapped in a
//! `View(background_color:)` when the span paints a background. Lines are
//! pre-wrapped by [`wrap`], so taffy never needs to soft-wrap mid-row.

use iocraft::prelude::*;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Style {
    pub fg: Option<Color>,
    pub bg: Option<Color>,
    pub bold: bool,
    /// ANSI dim — rendered as `Weight::Light` (iocraft has no dim flag).
    pub dim: bool,
    pub italic: bool,
    /// Inverse-video caret cell (the Ink `<Text inverse>` caret).
    pub invert: bool,
}

impl Style {
    pub fn plain() -> Self {
        Self::default()
    }
    pub fn dim() -> Self {
        Style {
            dim: true,
            ..Self::default()
        }
    }
    pub fn bold() -> Self {
        Style {
            bold: true,
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Span {
    pub text: String,
    pub style: Style,
}

impl Span {
    pub fn plain(text: impl Into<String>) -> Self {
        Span {
            text: text.into(),
            style: Style::plain(),
        }
    }
    pub fn styled(text: impl Into<String>, style: Style) -> Self {
        Span {
            text: text.into(),
            style,
        }
    }
}

pub type Line = Vec<Span>;

/// Cell width of a span sequence.
pub fn width(line: &[Span]) -> usize {
    line.iter()
        .map(|s| UnicodeWidthStr::width(s.text.as_str()))
        .sum()
}

/// Text width of a bare string.
pub fn text_width(text: &str) -> usize {
    UnicodeWidthStr::width(text)
}

/// Hard-wrap a span line to `cols` cells, preserving styles. Zero-width
/// graphemes ride the previous cluster. Returns at least one row.
pub fn wrap(line: &[Span], cols: usize) -> Vec<Line> {
    if cols == 0 {
        return vec![line.to_vec()];
    }
    let mut rows: Vec<Line> = Vec::new();
    let mut row: Line = Vec::new();
    let mut col = 0usize;
    for span in line {
        let mut piece = String::new();
        for g in span.text.graphemes(true) {
            let w = UnicodeWidthStr::width(g);
            if col + w > cols && col > 0 {
                row.push(Span::styled(std::mem::take(&mut piece), span.style));
                rows.push(std::mem::take(&mut row));
                col = 0;
            }
            piece.push_str(g);
            col += w;
        }
        if !piece.is_empty() {
            row.push(Span::styled(piece, span.style));
        }
    }
    rows.push(row);
    rows
}

/// Wrap every logical line to `cols`, flattening into visual rows.
pub fn wrap_all(lines: &[Line], cols: usize) -> Vec<Line> {
    let mut out = Vec::new();
    for line in lines {
        out.extend(wrap(line, cols));
    }
    out
}

/// Truncate a span line to at most `cols` cells (appending `…` when cut).
pub fn truncate(line: &[Span], cols: usize) -> Line {
    if width(line) <= cols {
        return line.to_vec();
    }
    let mut out: Line = Vec::new();
    let mut col = 0usize;
    'outer: for span in line {
        let mut piece = String::new();
        for g in span.text.graphemes(true) {
            let w = UnicodeWidthStr::width(g);
            if col + w + 1 > cols {
                if !piece.is_empty() {
                    out.push(Span::styled(piece, span.style));
                }
                out.push(Span::styled("…".to_string(), Style::dim()));
                break 'outer;
            }
            piece.push_str(g);
            col += w;
        }
        if !piece.is_empty() {
            out.push(Span::styled(piece, span.style));
        }
    }
    out
}

/// Left-pad every row with `n` spaces.

// ── ANSI serialization (scrollback printing via `use_output().print()`) ──────

fn sgr_color(mode: u8, color: Color) -> String {
    match color {
        Color::Rgb { r, g, b } => format!("\x1b[{mode};2;{r};{g};{b}m"),
        Color::AnsiValue(v) => format!("\x1b[{mode};5;{v}m"),
        other => {
            // Named colors → the 16-color codes (iocraft order).
            let base = if mode == 38 { 30 } else { 40 };
            let bright = if mode == 38 { 90 } else { 100 };
            let code = match other {
                Color::Black => base,
                Color::Red => base + 1,
                Color::Green => base + 2,
                Color::Yellow => base + 3,
                Color::Blue => base + 4,
                Color::Magenta => base + 5,
                Color::Cyan => base + 6,
                Color::Grey => base + 7,
                Color::DarkGrey => bright,
                Color::DarkRed => base + 1,
                Color::DarkGreen => base + 2,
                Color::DarkYellow => base + 3,
                Color::DarkBlue => base + 4,
                Color::DarkMagenta => base + 5,
                Color::DarkCyan => base + 6,
                Color::White => bright + 7,
                _ => return String::new(),
            };
            format!("\x1b[{code}m")
        }
    }
}

/// Serialize one styled line to an ANSI string (scrollback + tests).
pub fn to_ansi(line: &[Span]) -> String {
    let mut out = String::new();
    for span in line {
        let s = &span.style;
        if s.invert {
            out.push_str("\x1b[7m");
        }
        if s.bold {
            out.push_str("\x1b[1m");
        }
        if s.dim {
            out.push_str("\x1b[2m");
        }
        if s.italic {
            out.push_str("\x1b[3m");
        }
        if let Some(fg) = s.fg {
            out.push_str(&sgr_color(38, fg));
        }
        if let Some(bg) = s.bg {
            out.push_str(&sgr_color(48, bg));
        }
        out.push_str(&span.text);
        out.push_str("\x1b[0m");
    }
    out
}

/// Serialize several lines for `StdoutHandle::print` (each ends with `\n`).
pub fn lines_to_ansi(lines: &[Line]) -> String {
    let mut out = String::new();
    for line in lines {
        out.push_str(&to_ansi(line));
        out.push('\n');
    }
    out
}

// ── iocraft conversion ──────────────────────────────────────────────────────

fn text_of(style: Style, content: String) -> AnyElement<'static> {
    element! {
        Text(
            content,
            color: style.fg,
            weight: if style.bold { Weight::Bold } else if style.dim { Weight::Light } else { Weight::Normal },
            italic: style.italic,
            invert: style.invert,
            wrap: TextWrap::NoWrap,
        )
    }
    .into_any()
}

/// One visual row: a horizontal `View` of per-span `Text`s; spans with a
/// background color wrap their `Text` in a colored `View`.
#[derive(Default, Props)]
pub struct SpanLineProps {
    pub line: Line,
}

#[component]
pub fn SpanLine(_hooks: Hooks, props: &SpanLineProps) -> impl Into<AnyElement<'static>> {
    element! {
        View(flex_direction: FlexDirection::Row, flex_wrap: FlexWrap::NoWrap) {
            #(props.line.iter().map(|span| {
                let inner = text_of(span.style, span.text.clone());
                match span.style.bg {
                    Some(bg) => element! { View(background_color: bg) { #([inner]) } }.into_any(),
                    None => inner,
                }
            }))
        }
    }
}

/// A stack of pre-wrapped visual rows.
#[derive(Default, Props)]
pub struct SpanLinesProps {
    pub lines: Vec<Line>,
}

#[component]
pub fn SpanLines(_hooks: Hooks, props: &SpanLinesProps) -> impl Into<AnyElement<'static>> {
    // Empty lines get a blank span: an empty Text lays out as height 0,
    // which would silently swallow the row and desync canvas row counts
    // from `lines.len()` (the hardware-cursor math depends on it).
    element! {
        View(flex_direction: FlexDirection::Column, flex_shrink: 0.0) {
            #(props.lines.iter().enumerate().map(|(i, line)| element! {
                SpanLine(key: i, line: if line.is_empty() { vec![Span::plain(" ".to_string())] } else { line.clone() })
            }.into_any()))
        }
    }
}

/// Concatenate a line's span texts into one plain string (for effects
/// that restyle a whole rendered row, e.g. the ignition sweep).
pub fn line_text(line: &Line) -> String {
    line.iter().map(|s| s.text.as_str()).collect()
}

/// Clip a plain string to a display-cell budget, appending `…` on overflow.
pub fn clip_text(text: &str, budget: usize) -> String {
    let mut out = String::new();
    let mut col = 0usize;
    for g in UnicodeSegmentation::graphemes(text, true) {
        let w = text_width(g);
        if col + w > budget.saturating_sub(1) {
            out.push('…');
            return out;
        }
        out.push_str(g);
        col += w;
    }
    out
}
