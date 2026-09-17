use super::*;

fn composer(text: &str) -> Composer {
    let mut c = Composer::new();
    c.insert_str(text);
    c
}

#[test]
fn insert_and_cursor_ascii() {
    let mut c = Composer::new();
    c.insert_str("hello");
    assert_eq!(c.text(), "hello");
    assert_eq!(c.cursor(), (0, 5));
    c.move_left();
    c.insert_str("X");
    assert_eq!(c.text(), "hellXo");
}

#[test]
fn insert_skips_control_chars_but_keeps_newline() {
    let mut c = Composer::new();
    c.insert_str("a\u{7}b\u{0}c\nd");
    assert_eq!(c.text(), "abc\nd");
    assert_eq!(c.line_count(), 2);
}

#[test]
fn grapheme_backspace_combining_mark() {
    // "é" as e + combining acute: one grapheme, two code points.
    let mut c = composer("e\u{301}");
    c.backspace();
    assert_eq!(c.text(), "");
    assert_eq!(c.cursor(), (0, 0));
}

#[test]
fn grapheme_backspace_emoji_zwj() {
    let mut c = composer("ok👩‍💻!");
    c.backspace();
    assert_eq!(c.text(), "ok👩‍💻");
    c.backspace();
    assert_eq!(c.text(), "ok");
}

#[test]
fn cjk_width_moves_by_cells() {
    let mut c = composer("中文ab");
    // Cursor at end; each CJK char is 2 cells.
    assert_eq!(c.cursor_cell_col(), 6);
    c.move_left();
    c.move_left();
    c.move_left(); // before 文
    assert_eq!(c.cursor_cell_col(), 2);
    c.backspace();
    assert_eq!(c.text(), "文ab");
}

#[test]
fn multiline_editing_and_join() {
    let mut c = composer("hello");
    c.newline();
    c.insert_str("world");
    assert_eq!(c.text(), "hello\nworld");
    assert_eq!(c.cursor(), (1, 5));
    c.move_home();
    c.backspace();
    assert_eq!(c.text(), "helloworld");
    assert_eq!(c.cursor(), (0, 5));
}

#[test]
fn delete_forward_joins_next_line() {
    let mut c = composer("ab");
    c.newline();
    c.insert_str("cd");
    c.move_up();
    c.move_end();
    c.delete();
    assert_eq!(c.text(), "abcd");
}

#[test]
fn word_motions() {
    let mut c = composer("foo bar  baz");
    c.move_home();
    c.move_word_right();
    assert_eq!(c.cursor().1, 3);
    c.move_word_right();
    assert_eq!(c.cursor().1, 7); // end of "bar"
    c.move_word_right();
    assert_eq!(c.cursor().1, 12);
    assert!(!c.move_word_right());
    c.move_word_left();
    assert_eq!(c.cursor().1, 9);
    c.move_word_left();
    assert_eq!(c.cursor().1, 4);
    c.move_word_left();
    assert_eq!(c.cursor().1, 0);
    assert!(!c.move_word_left());
}

#[test]
fn kill_and_yank() {
    let mut c = composer("hello world");
    c.move_home();
    c.kill_to_line_end();
    assert_eq!(c.text(), "");
    c.yank();
    assert_eq!(c.text(), "hello world");
    c.kill_word_back();
    assert_eq!(c.text(), "hello ");
    c.yank();
    assert_eq!(c.text(), "hello world");
    c.move_home();
    c.kill_to_line_start();
    c.move_end();
    c.kill_to_line_start();
    assert_eq!(c.text(), "");
}

#[test]
fn history_browse_restores_draft() {
    let mut c = Composer::new();
    c.history_push("first");
    c.history_push("second");
    c.insert_str("draft in progress");
    c.history_prev();
    assert_eq!(c.text(), "second");
    c.history_prev();
    assert_eq!(c.text(), "first");
    assert!(c.history_prev().is_none());
    c.history_next();
    assert_eq!(c.text(), "second");
    c.history_next();
    assert_eq!(c.text(), "draft in progress");
    assert!(!c.browsing_history());
}

#[test]
fn history_dedupes_consecutive_and_caps() {
    let mut c = Composer::new();
    c.max_history = 3;
    c.history_push("a");
    c.history_push("a");
    c.history_push("b");
    c.history_push("c");
    c.history_push("d");
    assert_eq!(
        c.history,
        vec!["b".to_string(), "c".to_string(), "d".to_string()]
    );
    c.history_prev();
    assert_eq!(c.text(), "d");
    c.history_prev();
    assert_eq!(c.text(), "c");
    c.history_prev();
    assert_eq!(c.text(), "b");
}

#[test]
fn vertical_moves_stick_to_column() {
    let mut c = composer("abcdef");
    c.newline();
    c.insert_str("xy");
    c.newline();
    c.insert_str("uvwxyz");
    // On line 2, col 6.
    c.move_up();
    assert_eq!(c.cursor(), (1, 2));
    c.move_up();
    assert_eq!(c.cursor(), (0, 6));
    c.move_down();
    assert_eq!(c.cursor(), (1, 2));
}

#[test]
fn wrapped_layout_ascii() {
    let mut c = composer("abcdefghij"); // 10 cells
    c.move_home();
    let view = c.wrapped(4);
    // "abcd" "efgh" "ij"
    assert_eq!(view.spans.len(), 3);
    assert_eq!(view.cursor, (0, 0));
    c.move_end();
    let view = c.wrapped(4);
    assert_eq!(view.cursor, (2, 2));
}

#[test]
fn wrapped_layout_cjk_cells() {
    let c = composer("中文字"); // 6 cells
    let view = c.wrapped(4);
    // "中文" (4 cells) then "字"
    assert_eq!(view.spans.len(), 2);
    let (row, col) = view.cursor;
    assert_eq!((row, col), (1, 2));
}

#[test]
fn wrapped_cursor_on_wrap_boundary() {
    let mut c = composer("abcdefgh");
    // Place cursor at byte 4 — exactly the wrap point at width 4.
    c.move_home();
    for _ in 0..4 {
        c.move_right();
    }
    let view = c.wrapped(4);
    assert_eq!(view.cursor, (1, 0));
}

#[test]
fn wrapped_empty_and_width_zero() {
    let c = Composer::new();
    let view = c.wrapped(0);
    assert_eq!(view.spans.len(), 1);
    assert_eq!(view.cursor, (0, 0));
    let c = composer("a\nb");
    let view = c.wrapped(0);
    assert_eq!(view.spans.len(), 2);
}

#[test]
fn is_empty_and_clear() {
    let mut c = Composer::new();
    assert!(c.is_empty());
    c.insert_str("x");
    assert!(!c.is_empty());
    c.clear();
    assert!(c.is_empty());
    assert_eq!(c.cursor(), (0, 0));
}

#[test]
fn vertical_moves_follow_visual_rows() {
    // "aaaa bbbb" at width 5 wraps to "aaaa " / "bbbb"; cursor at end.
    let mut c = composer("aaaa bbbb");
    c.wrapped(5); // prime the render width like a frame would
    assert_eq!(c.cursor(), (0, 9));
    // Up lands on the previous visual row at the sticky column.
    assert!(c.move_up_vis());
    assert_eq!(c.cursor(), (0, 4));
    // First visual row: Up reports the boundary (history fallback).
    assert!(!c.move_up_vis());
    // Down returns to the end column.
    assert!(c.move_down_vis());
    assert_eq!(c.cursor(), (0, 9));
    assert!(!c.move_down_vis());
}

#[test]
fn visual_vertical_spans_logical_newlines() {
    let mut c = composer("ab");
    c.newline();
    c.insert_str("cdefgh"); // line 1 wraps to "cdef" / "gh" at width 4
    c.wrapped(4);
    // Cursor at end = line1 "gh" tail (visual row 2).
    assert_eq!(c.cursor(), (1, 6));
    assert!(c.move_up_vis()); // visual row 1: line1 "cdef" region, sticky col 2
    assert_eq!(c.cursor(), (1, 2));
    assert!(c.move_up_vis()); // visual row 0: line0 "ab"
    assert_eq!(c.cursor(), (0, 2));
    assert!(!c.move_up_vis());
}
