//! `cdsh-composer` — a standalone Unicode-aware multi-line prompt editor.
//!
//! This crate is deliberately free of terminal and protocol dependencies so it
//! can be verified in isolation. All cursor positions are byte offsets that
//! always rest on a grapheme-cluster boundary (via `unicode-segmentation`);
//! display widths are terminal cells (via `unicode-width`), never `.len()`.

use std::cell::Cell;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

/// One visual (wrapped) row of the buffer: a byte slice of a logical line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineSpan {
    /// Logical line index in the buffer.
    pub line: usize,
    /// Inclusive start byte inside the logical line.
    pub start: usize,
    /// Exclusive end byte inside the logical line.
    pub end: usize,
}

/// Result of [`Composer::wrapped`]: the buffer laid out for a cell width.
#[derive(Debug)]
pub struct WrappedView {
    /// Visual rows in order; each is `lines[span.line][span.start..span.end]`.
    pub spans: Vec<LineSpan>,
    /// `(visual row, cell column)` of the cursor inside `spans`.
    pub cursor: (usize, usize),
}

/// Byte offset one grapheme to the left of `col` (or `None` at 0).
fn prev_boundary(line: &str, col: usize) -> Option<usize> {
    if col == 0 || col > line.len() {
        return None;
    }
    let mut prev = 0;
    for (idx, _) in line.grapheme_indices(true) {
        if idx >= col {
            break;
        }
        prev = idx;
    }
    Some(prev)
}

/// Byte offset one grapheme to the right of `col` (or `None` at end).
fn next_boundary(line: &str, col: usize) -> Option<usize> {
    if col >= line.len() {
        return None;
    }
    line.grapheme_indices(true)
        .map(|(idx, _)| idx)
        .find(|idx| *idx > col)
        .or(Some(line.len()))
}

/// True when the grapheme at `idx` is a word (non-whitespace) grapheme.
/// `idx` must be a grapheme boundary; callers only pass boundaries.
fn is_word_at(line: &str, idx: usize) -> bool {
    line.get(idx..)
        .and_then(|tail| tail.graphemes(true).next())
        .map(|g| !g.chars().all(char::is_whitespace))
        .unwrap_or(false)
}

/// Byte offset of the nearest grapheme boundary to cell column `cell`.
fn cell_to_byte(line: &str, cell: usize) -> usize {
    let mut col = 0usize;
    for (byte, g) in line.grapheme_indices(true) {
        if col + UnicodeWidthStr::width(g) > cell {
            return byte;
        }
        col += UnicodeWidthStr::width(g);
    }
    line.len()
}

/// The prompt editor: logical lines plus a grapheme-safe cursor, a kill ring,
/// and a bounded submission history.
#[derive(Debug)]
pub struct Composer {
    lines: Vec<String>,
    /// `(line, byte col)` — `col` is always a grapheme boundary of the line.
    cursor: (usize, usize),
    /// Preferred cell column for vertical moves (sticky across short lines).
    preferred_col: Option<usize>,
    /// Single-slot kill ring (Ctrl+K / Ctrl+U / Ctrl+W fill it, Ctrl+Y pastes).
    kill: String,
    /// Wrap width last handed to `wrapped()` — lets vertical key motion
    /// step through visual rows without the renderer plumbing it back in.
    last_wrap_w: Cell<usize>,
    /// Submitted entries, oldest first.
    history: Vec<String>,
    /// Browse position inside `history`; `None` while editing a draft.
    hist_idx: Option<usize>,
    /// In-progress text stashed when the user starts browsing history.
    draft: String,
    max_history: usize,
}

impl Default for Composer {
    fn default() -> Self {
        Self::new()
    }
}

impl Composer {
    pub fn new() -> Self {
        Self {
            lines: vec![String::new()],
            cursor: (0, 0),
            preferred_col: None,
            last_wrap_w: Cell::new(0),
            kill: String::new(),
            history: Vec::new(),
            hist_idx: None,
            draft: String::new(),
            max_history: 500,
        }
    }

    /// The whole buffer joined with `\n`.
    pub fn text(&self) -> String {
        self.lines.join("\n")
    }

    /// Replace the buffer (cursor to end, history browse cancelled).
    pub fn set_text(&mut self, text: &str) {
        self.replace_lines(text);
        self.hist_idx = None;
    }

    /// Replace the buffer without touching history state.
    fn replace_lines(&mut self, text: &str) {
        self.lines = if text.is_empty() {
            vec![String::new()]
        } else {
            text.split('\n').map(str::to_string).collect()
        };
        self.cursor = (
            self.lines.len() - 1,
            self.lines.last().map_or(0, String::len),
        );
        self.preferred_col = None;
    }

    pub fn clear(&mut self) {
        self.set_text("");
    }

    pub fn is_empty(&self) -> bool {
        self.lines.len() == 1 && self.lines[0].is_empty()
    }

    /// `(line, byte col)` cursor position.
    pub fn cursor(&self) -> (usize, usize) {
        self.cursor
    }

    /// Logical line count.
    pub fn line_count(&self) -> usize {
        self.lines.len()
    }

    /// Read one logical line.
    pub fn line(&self, idx: usize) -> &str {
        &self.lines[idx]
    }

    /// Current cursor cell column (display width of the line prefix).
    pub fn cursor_cell_col(&self) -> usize {
        UnicodeWidthStr::width(&self.lines[self.cursor.0][..self.cursor.1])
    }

    /// Insert text at the cursor. Control characters are dropped; `\n`
    /// splits the line. `\r\n`/`\r` normalize to `\n`.
    pub fn insert_str(&mut self, text: &str) {
        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        let filtered: String = normalized
            .chars()
            .filter(|c| *c == '\n' || !c.is_control())
            .collect();
        for (i, part) in filtered.split('\n').enumerate() {
            if i > 0 {
                self.split_line();
            }
            if !part.is_empty() {
                let (row, col) = self.cursor;
                self.lines[row].insert_str(col, part);
                self.cursor.1 += part.len();
            }
        }
        self.hist_idx = None;
        self.preferred_col = None;
    }

    /// Split the current line at the cursor.
    pub fn newline(&mut self) {
        self.split_line();
        self.hist_idx = None;
    }

    fn split_line(&mut self) {
        let (row, col) = self.cursor;
        let tail = self.lines[row].split_off(col);
        self.lines.insert(row + 1, tail);
        self.cursor = (row + 1, 0);
        self.preferred_col = None;
    }

    /// Delete the grapheme before the cursor; at a line start, joins with
    /// the previous line.
    pub fn backspace(&mut self) {
        let (row, col) = self.cursor;
        if col > 0 {
            if let Some(start) = prev_boundary(&self.lines[row], col) {
                self.lines[row].replace_range(start..col, "");
                self.cursor.1 = start;
            }
        } else if row > 0 {
            let tail = self.lines.remove(row);
            let prev_len = self.lines[row - 1].len();
            self.lines[row - 1].push_str(&tail);
            self.cursor = (row - 1, prev_len);
        }
        self.hist_idx = None;
        self.preferred_col = None;
    }

    /// Delete the grapheme after the cursor; at a line end, joins the next
    /// line up.
    pub fn delete(&mut self) {
        let (row, col) = self.cursor;
        if col < self.lines[row].len() {
            let end = next_boundary(&self.lines[row], col).unwrap_or(self.lines[row].len());
            self.lines[row].replace_range(col..end, "");
        } else if row + 1 < self.lines.len() {
            let next = self.lines.remove(row + 1);
            self.lines[row].push_str(&next);
        }
        self.hist_idx = None;
        self.preferred_col = None;
    }

    /// Move one grapheme left (crossing to the previous line's end).
    pub fn move_left(&mut self) -> bool {
        let (row, col) = self.cursor;
        if let Some(prev) = prev_boundary(&self.lines[row], col) {
            self.cursor.1 = prev;
        } else if row > 0 {
            self.cursor = (row - 1, self.lines[row - 1].len());
        } else {
            return false;
        }
        self.preferred_col = None;
        true
    }

    /// Move one grapheme right (crossing to the next line's start).
    pub fn move_right(&mut self) -> bool {
        let (row, col) = self.cursor;
        if let Some(next) = next_boundary(&self.lines[row], col) {
            self.cursor.1 = next;
        } else if row + 1 < self.lines.len() {
            self.cursor = (row + 1, 0);
        } else {
            return false;
        }
        self.preferred_col = None;
        true
    }

    /// Move to the previous logical line, keeping the preferred cell column.
    pub fn move_up(&mut self) -> bool {
        if self.cursor.0 == 0 {
            return false;
        }
        self.move_vertical(-1)
    }

    /// Move to the next logical line, keeping the preferred cell column.
    pub fn move_down(&mut self) -> bool {
        if self.cursor.0 + 1 >= self.lines.len() {
            return false;
        }
        self.move_vertical(1)
    }

    /// Move one VISUAL (soft-wrapped) row up — textarea semantics like
    /// codex: a long line folded over N screen rows takes N presses.
    /// Returns false on the first visual row (callers fall back to
    /// history there).
    pub fn move_up_vis(&mut self) -> bool {
        self.move_vis(-1)
    }

    /// Move one visual row down; false on the last visual row.
    pub fn move_down_vis(&mut self) -> bool {
        self.move_vis(1)
    }

    fn move_vis(&mut self, delta: isize) -> bool {
        let w = self.wrapped(self.last_wrap_w.get());
        let target = w.cursor.0 as isize + delta;
        if target < 0 || target as usize >= w.spans.len() {
            return false;
        }
        let col = self.preferred_col.unwrap_or(w.cursor.1);
        self.preferred_col = Some(col);
        let sp = &w.spans[target as usize];
        let seg = &self.lines[sp.line][sp.start..sp.end];
        self.cursor = (sp.line, sp.start + cell_to_byte(seg, col));
        true
    }

    fn move_vertical(&mut self, delta: isize) -> bool {
        let col = self.preferred_col.unwrap_or_else(|| self.cursor_cell_col());
        self.preferred_col = Some(col);
        let target = (self.cursor.0 as isize + delta) as usize;
        self.cursor.0 = target;
        self.cursor.1 = cell_to_byte(&self.lines[target], col);
        true
    }

    /// Move to the start of the previous word (readline `backward-word`
    /// semantics: past the word body, then past intervening whitespace).
    pub fn move_word_left(&mut self) -> bool {
        if self.cursor.1 == 0 {
            if self.cursor.0 == 0 {
                return false;
            }
            self.cursor = (self.cursor.0 - 1, self.lines[self.cursor.0 - 1].len());
            self.preferred_col = None;
            return true;
        }
        let (row, col) = self.cursor;
        let line = &self.lines[row];
        let mut idx = col;
        while let Some(prev) = prev_boundary(line, idx) {
            if is_word_at(line, prev) {
                break;
            }
            idx = prev;
        }
        while let Some(prev) = prev_boundary(line, idx) {
            if !is_word_at(line, prev) {
                break;
            }
            idx = prev;
        }
        self.cursor.1 = idx;
        self.preferred_col = None;
        true
    }

    /// Move to the end of the next word (readline `forward-word` semantics).
    pub fn move_word_right(&mut self) -> bool {
        let (row, col) = self.cursor;
        let len = self.lines[row].len();
        if col == len {
            if row + 1 >= self.lines.len() {
                return false;
            }
            self.cursor = (row + 1, 0);
            self.preferred_col = None;
            return true;
        }
        let line = &self.lines[row];
        let mut idx = col;
        if is_word_at(line, idx) {
            // Inside a word: forward-word lands at THIS word's end (readline
            // M-f semantics), not past the next one.
            while idx < len && is_word_at(line, idx) {
                idx = next_boundary(line, idx).unwrap_or(len);
            }
            self.cursor.1 = idx;
            self.preferred_col = None;
            return true;
        }
        while idx < len && !is_word_at(line, idx) {
            idx = next_boundary(line, idx).unwrap_or(len);
        }
        while idx < len && is_word_at(line, idx) {
            idx = next_boundary(line, idx).unwrap_or(len);
        }
        self.cursor.1 = idx;
        self.preferred_col = None;
        true
    }

    /// Cursor to the start of the logical line.
    pub fn move_home(&mut self) {
        self.cursor.1 = 0;
        self.preferred_col = None;
    }

    /// Cursor to the end of the logical line.
    pub fn move_end(&mut self) {
        self.cursor.1 = self.lines[self.cursor.0].len();
        self.preferred_col = None;
    }

    /// Kill from the cursor to the end of the logical line; at EOL, joins
    /// the next line (kill ring receives "\n").
    pub fn kill_to_line_end(&mut self) {
        let (row, col) = self.cursor;
        if col < self.lines[row].len() {
            self.kill = self.lines[row].split_off(col);
        } else if row + 1 < self.lines.len() {
            let next = self.lines.remove(row + 1);
            self.lines[row].push_str(&next);
            self.kill = "\n".to_string();
        }
        self.hist_idx = None;
    }

    /// Kill from the start of the logical line to the cursor.
    pub fn kill_to_line_start(&mut self) {
        let (row, col) = self.cursor;
        if col > 0 {
            self.kill = self.lines[row][..col].to_string();
            self.lines[row].replace_range(..col, "");
            self.cursor.1 = 0;
        }
        self.hist_idx = None;
    }

    /// Kill the word before the cursor (readline `backward-kill-word`).
    /// At a line start, deletes the line break itself.
    pub fn kill_word_back(&mut self) {
        let (row, col) = self.cursor;
        if col == 0 {
            if row == 0 {
                return;
            }
            self.backspace();
            self.kill = "\n".to_string();
            return;
        }
        let line = &self.lines[row];
        let mut idx = col;
        while let Some(prev) = prev_boundary(line, idx) {
            if is_word_at(line, prev) {
                break;
            }
            idx = prev;
        }
        while let Some(prev) = prev_boundary(line, idx) {
            if !is_word_at(line, prev) {
                break;
            }
            idx = prev;
        }
        self.kill = self.lines[row][idx..col].to_string();
        self.lines[row].replace_range(idx..col, "");
        self.cursor.1 = idx;
        self.hist_idx = None;
    }

    /// Delete the word forward of the cursor (Alt+D). When the cursor sits
    /// at end of line the trailing newline is deleted instead, joining the
    /// next line.
    pub fn kill_word_forward(&mut self) {
        let (row, col) = self.cursor;
        let line_len = self.lines[row].len();
        if col == line_len {
            if row + 1 == self.lines.len() {
                return;
            }
            self.delete();
            self.kill = "\n".to_string();
            return;
        }
        let line = &self.lines[row];
        let mut idx = col;
        while let Some(next) = next_boundary(line, idx) {
            if is_word_at(line, idx) {
                break;
            }
            idx = next;
        }
        while let Some(next) = next_boundary(line, idx) {
            if !is_word_at(line, next) {
                break;
            }
            idx = next;
        }
        if idx == line_len {
            // Ran to EOL: include the newline so the next line joins.
            self.kill = self.lines[row][col..].to_string();
            self.lines[row].truncate(col);
            if row + 1 < self.lines.len() {
                let next_line = self.lines.remove(row + 1);
                self.kill.push('\n');
                self.kill.push_str(&next_line);
                self.lines[row].push_str(&next_line);
            }
        } else {
            self.kill = self.lines[row][col..idx].to_string();
            self.lines[row].replace_range(col..idx, "");
        }
        self.hist_idx = None;
    }

    /// Paste the kill ring at the cursor.
    pub fn yank(&mut self) {
        if !self.kill.is_empty() {
            let text = self.kill.clone();
            self.insert_str(&text);
        }
    }

    /// Record a submitted entry (consecutive duplicates collapse, empty
    /// entries are not stored).
    pub fn history_push(&mut self, text: &str) {
        if text.trim().is_empty() {
            return;
        }
        if self.history.last().map(String::as_str) == Some(text) {
            return;
        }
        self.history.push(text.to_string());
        if self.history.len() > self.max_history {
            let overflow = self.history.len() - self.max_history;
            self.history.drain(..overflow);
        }
        self.hist_idx = None;
    }

    /// Browse one entry older. Call when the cursor cannot move further up
    /// (single-line buffer or already on the first logical line).
    pub fn history_prev(&mut self) -> Option<()> {
        if self.history.is_empty() {
            return None;
        }
        let idx = match self.hist_idx {
            None => {
                self.draft = self.text();
                self.history.len() - 1
            }
            Some(0) => return None,
            Some(i) => i - 1,
        };
        self.hist_idx = Some(idx);
        let entry = self.history[idx].clone();
        self.replace_lines(&entry);
        Some(())
    }

    /// Browse one entry newer; past the newest restores the stashed draft.
    pub fn history_next(&mut self) -> Option<()> {
        let idx = self.hist_idx?;
        if idx + 1 < self.history.len() {
            self.hist_idx = Some(idx + 1);
            let entry = self.history[idx + 1].clone();
            self.replace_lines(&entry);
        } else {
            self.hist_idx = None;
            let draft = std::mem::take(&mut self.draft);
            self.replace_lines(&draft);
        }
        Some(())
    }

    /// True while the user is browsing submitted history.
    pub fn browsing_history(&self) -> bool {
        self.hist_idx.is_some()
    }

    /// Lay the buffer out for `width` cells: soft-wrap each logical line by
    /// grapheme cell width and locate the visual cursor position.
    ///
    /// `width == 0` yields one span per logical line.
    pub fn wrapped(&self, width: usize) -> WrappedView {
        self.last_wrap_w.set(width);
        let mut spans: Vec<LineSpan> = Vec::new();
        let mut cursor_vis = (0usize, 0usize);
        for (line_idx, line) in self.lines.iter().enumerate() {
            if width == 0 || line.is_empty() {
                spans.push(LineSpan {
                    line: line_idx,
                    start: 0,
                    end: line.len(),
                });
                if line_idx == self.cursor.0 {
                    cursor_vis = (
                        spans.len() - 1,
                        UnicodeWidthStr::width(&line[..self.cursor.1]),
                    );
                }
                continue;
            }
            let mut col = 0usize;
            let mut span_start = 0usize;
            let mut pending: Option<(usize, usize)> = None;
            for (byte, g) in line.grapheme_indices(true) {
                let w = UnicodeWidthStr::width(g);
                if col + w > width && byte > span_start {
                    spans.push(LineSpan {
                        line: line_idx,
                        start: span_start,
                        end: byte,
                    });
                    span_start = byte;
                    col = 0;
                }
                if line_idx == self.cursor.0 && self.cursor.1 == byte {
                    // The span under construction lands at index spans.len().
                    pending = Some((spans.len(), col));
                }
                col += w;
            }
            spans.push(LineSpan {
                line: line_idx,
                start: span_start,
                end: line.len(),
            });
            if line_idx == self.cursor.0 {
                cursor_vis = if self.cursor.1 == line.len() {
                    (spans.len() - 1, col)
                } else {
                    pending.unwrap_or((spans.len() - 1, col))
                };
            }
        }
        WrappedView {
            spans,
            cursor: cursor_vis,
        }
    }
}

#[cfg(test)]
mod tests;

impl Composer {
    /// Absolute byte offset of the cursor in `text()` (`\n` joins count as
    /// one byte each). Needed by mention-token logic that works on the
    /// flattened buffer.
    pub fn cursor_offset(&self) -> usize {
        self.lines[..self.cursor.0]
            .iter()
            .map(|l| l.len() + 1)
            .sum::<usize>()
            + self.cursor.1
    }

    /// Set the cursor by absolute byte offset (clamped to boundaries).
    pub fn set_cursor_offset(&mut self, mut offset: usize) {
        offset = offset.min(self.text().len());
        for (row, line) in self.lines.iter().enumerate() {
            if offset <= line.len() {
                self.cursor = (row, offset);
                self.preferred_col = None;
                return;
            }
            offset -= line.len() + 1;
        }
        self.cursor = (
            self.lines.len() - 1,
            self.lines.last().map_or(0, String::len),
        );
        self.preferred_col = None;
    }
}
