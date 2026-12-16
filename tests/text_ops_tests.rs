//! Tests for Notepad++ / Typora parity line operations, case conversions, and Markdown wrapping.

use notezero::core::text_ops::{
    convert_case, duplicate_line_or_selection, move_lines_down, move_lines_up,
    remove_duplicate_lines, remove_empty_lines, sort_lines, trim_trailing_whitespace,
    wrap_markdown, TextCase,
};

#[test]
fn duplicate_line_and_selection_preserve_cursor_and_content() {
    let text = "alpha\nbeta\ngamma";
    // Cursor at column 2 on "beta" (offset 8)
    let r = duplicate_line_or_selection(text, 8, 8);
    assert!(r.changed);
    assert_eq!(r.text, "alpha\nbeta\nbeta\ngamma");
    assert_eq!(r.sel_start, 13);
    assert_eq!(r.sel_end, 13);

    // Non-empty selection duplicates inline and selects copy.
    let r2 = duplicate_line_or_selection("hello world", 0, 5);
    assert_eq!(r2.text, "hellohello world");
    assert_eq!(r2.sel_start, 5);
    assert_eq!(r2.sel_end, 10);
}

#[test]
fn move_lines_up_and_down_swap_cleanly_and_respect_bounds() {
    let text = "one\ntwo\nthree";
    // Cursor on "two" (offset 5)
    let up = move_lines_up(text, 5, 5);
    assert!(up.changed);
    assert_eq!(up.text, "two\none\nthree");
    assert_eq!(up.sel_start, 1);

    // Moving top line up is a no-op.
    let top = move_lines_up(&up.text, 1, 1);
    assert!(!top.changed);
    assert_eq!(top.text, "two\none\nthree");

    // Move "one" down past "three".
    let down = move_lines_down("one\ntwo\nthree", 5, 5);
    assert!(down.changed);
    assert_eq!(down.text, "one\nthree\ntwo");
    assert_eq!(down.sel_start, 11);

    // Moving last line down is a no-op.
    let bot = move_lines_down(&down.text, 11, 11);
    assert!(!bot.changed);
}

#[test]
fn sort_dedupe_remove_empty_and_trim_whitespace_work_end_to_end() {
    let text = "zebra  \napple\t\n\nmango\napple\t\n";
    let (trimmed, count) = trim_trailing_whitespace(text);
    assert_eq!(count, 3);
    assert_eq!(trimmed, "zebra\napple\n\nmango\napple\n");

    let (no_empty, empty_cnt) = remove_empty_lines(&trimmed, 0, 0);
    assert_eq!(empty_cnt, 1);
    assert_eq!(no_empty.text, "zebra\napple\nmango\napple\n");

    let (deduped, dup_cnt) = remove_duplicate_lines(&no_empty.text, 0, 0);
    assert_eq!(dup_cnt, 1);
    assert_eq!(deduped.text, "zebra\napple\nmango\n");

    let asc = sort_lines(&deduped.text, 0, 0, false);
    assert!(asc.changed);
    assert_eq!(asc.text, "apple\nmango\nzebra\n");

    let desc = sort_lines(&asc.text, 0, 0, true);
    assert_eq!(desc.text, "zebra\nmango\napple\n");
}

#[test]
fn convert_case_handles_upper_lower_title_and_unicode() {
    let r1 = convert_case("hello café world", 6, 11, TextCase::Upper);
    assert_eq!(r1.text, "hello CAFÉ world");
    assert_eq!((r1.sel_start, r1.sel_end), (6, 11));

    let r2 = convert_case("HELLO WORLD", 0, 0, TextCase::Title);
    assert_eq!(r2.text, "Hello World");

    let r3 = convert_case("Mixed CASE", 0, 5, TextCase::Lower);
    assert_eq!(r3.text, "mixed CASE");
}

#[test]
fn wrap_markdown_toggles_bold_italic_and_code() {
    // Wrap selection
    let b1 = wrap_markdown("hello world", 6, 11, "**", "**");
    assert_eq!(b1.text, "hello **world**");
    assert_eq!(&b1.text[b1.sel_start..b1.sel_end], "world");

    // Toggle off when markers sit outside selection
    let b2 = wrap_markdown(&b1.text, b1.sel_start, b1.sel_end, "**", "**");
    assert_eq!(b2.text, "hello world");
    assert_eq!((b2.sel_start, b2.sel_end), (6, 11));

    // Toggle off when markers are included inside selection
    let b3 = wrap_markdown("hello `code`", 6, 12, "`", "`");
    assert_eq!(b3.text, "hello code");
    assert_eq!((b3.sel_start, b3.sel_end), (6, 10));

    // Empty selection places caret between markers
    let b4 = wrap_markdown("say ", 4, 4, "*", "*");
    assert_eq!(b4.text, "say **");
    assert_eq!((b4.sel_start, b4.sel_end), (5, 5));
}
