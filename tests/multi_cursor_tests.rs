use notezero::core::multi_cursor::{Caret, MultiCursorState};

#[test]
fn multi_cursor_add_below_above_and_simultaneous_insert_backspace() {
    let text = "alpha = 1\nbeta  = 2\ngamma = 3";
    let mut mc = MultiCursorState::from_caret(Caret { line: 0, col: 0 });
    assert!(mc.add_caret_below(text));
    assert!(mc.add_caret_below(text));
    assert!(!mc.add_caret_below(text)); // already at last line
    assert_eq!(mc.caret_count(), 3);

    // Insert prefix simultaneously on all 3 lines
    let inserted = mc.apply_insert(text, "let ");
    assert_eq!(inserted, "let alpha = 1\nlet beta  = 2\nlet gamma = 3");
    // All carets advanced by 4 columns
    assert!(mc.carets().iter().all(|c| c.col == 4));

    // Backspace deletes one character before every caret simultaneously
    let backspaced = mc.apply_backspace(&inserted);
    assert_eq!(backspaced, "letalpha = 1\nletbeta  = 2\nletgamma = 3");
    assert!(mc.carets().iter().all(|c| c.col == 3));

    // Add caret above from line 2
    let mut mc_up = MultiCursorState::from_caret(Caret { line: 2, col: 2 });
    assert!(mc_up.add_caret_above(text));
    assert_eq!(mc_up.caret_count(), 2);
    assert_eq!(mc_up.carets()[0], Caret { line: 1, col: 2 });
}

#[test]
fn column_block_copy_and_paste_handles_multi_line_and_single_line() {
    let text = "012345\nabcdef\nABCDEF";
    let mut mc = MultiCursorState::from_caret(Caret { line: 0, col: 1 });
    mc.set_column_rect(0, 1, 2, 4);

    let copied = mc.copy_column_block(text);
    assert_eq!(copied, "123\nbcd\nBCD");

    // Multi-line rectangular paste replaces column block row-by-row
    let pasted = mc.paste_column_block(text, "XXX\nYYY\nZZZ");
    assert_eq!(pasted, "0XXX45\naYYYef\nAZZZEF");

    // Single-line paste replicates across all rows in the column block
    let mut mc2 = MultiCursorState::from_caret(Caret { line: 0, col: 0 });
    mc2.set_column_rect(0, 0, 2, 0);
    let prefixed = mc2.paste_column_block("one\ntwo\nthree", "- ");
    assert_eq!(prefixed, "- one\n- two\n- three");
}

#[test]
fn multi_cursor_unicode_and_short_line_clamping_never_panics() {
    let text = "élan\n🚀\nok";
    let mut mc = MultiCursorState::from_caret(Caret { line: 0, col: 4 });
    assert!(mc.add_caret_below(text));
    assert!(mc.add_caret_below(text));
    let out = mc.apply_insert(text, "!");
    assert_eq!(out, "élan!\n🚀!\nok!");

    // Toggle/deduplicate caret via Ctrl+Alt+Click semantics
    mc.toggle_caret(Caret { line: 1, col: 2 });
    assert_eq!(mc.caret_count(), 2);
    mc.clear();
    assert_eq!(mc.caret_count(), 1);
}

#[test]
fn multi_cursor_forward_delete_and_horizontal_movement() {
    let text = "abc\ndef\nghi";
    let mut mc = MultiCursorState::from_caret(Caret { line: 0, col: 1 });
    assert!(mc.add_caret_below(text));
    assert!(mc.add_caret_below(text));

    // Forward delete removes 1 char after each caret simultaneously
    let deleted = mc.apply_delete(text);
    assert_eq!(deleted, "ac\ndf\ngi");
    assert!(mc.carets().iter().all(|c| c.col == 1));

    // Move carets right and left with clamping at line bounds
    mc.move_carets_horizontal(&deleted, 1);
    assert!(mc.carets().iter().all(|c| c.col == 2));
    mc.move_carets_horizontal(&deleted, 1); // clamped at EOL (len 2)
    assert!(mc.carets().iter().all(|c| c.col == 2));
    mc.move_carets_horizontal(&deleted, -1);
    assert!(mc.carets().iter().all(|c| c.col == 1));
    mc.move_carets_horizontal(&deleted, -5); // clamped at 0
    assert!(mc.carets().iter().all(|c| c.col == 0));

    // Forward delete at EOL is a safe no-op
    let mut at_eol = MultiCursorState::from_caret(Caret { line: 0, col: 2 });
    assert!(at_eol.add_caret_below(&deleted));
    assert_eq!(at_eol.apply_delete(&deleted), deleted);
}

#[test]
fn column_rect_horizontal_extension_replace_backspace_delete() {
    let text = "01234\nabcde\nABCDE";
    let mut mc = MultiCursorState::from_caret(Caret { line: 0, col: 1 });
    assert!(mc.add_caret_below(text));
    assert!(mc.add_caret_below(text));

    // Alt+Shift+Right twice selects columns [1..3) across lines 0..=2
    mc.extend_column_horizontal(1);
    mc.extend_column_horizontal(1);
    let rect = mc.column_rect().expect("column rect active");
    assert_eq!(
        (
            rect.top_line,
            rect.bottom_line,
            rect.left_col,
            rect.right_col
        ),
        (0, 2, 1, 3)
    );
    assert_eq!(mc.copy_column_block(text), "12\nbc\nBC");
    assert_eq!(mc.status_summary().as_deref(), Some("3x2 col"));

    // Typing replaces the rectangular column selection and collapses to vertical carets
    let replaced = mc.apply_replace_or_insert(text, "Z");
    assert_eq!(replaced, "0Z34\naZde\nAZDE");
    assert!(mc.column_rect().is_none());
    assert!(mc.carets().iter().all(|c| c.col == 2));

    // Select 1 column to the left and remove it via Backspace
    mc.extend_column_horizontal(-1);
    let rect2 = mc.column_rect().expect("leftward column rect active");
    assert_eq!((rect2.left_col, rect2.right_col), (1, 2));
    let removed = mc.apply_backspace_or_rect(&replaced);
    assert_eq!(removed, "034\nade\nADE");
    assert!(mc.column_rect().is_none());
    assert!(mc.carets().iter().all(|c| c.col == 1));
}

#[test]
fn multi_cursor_add_next_occurrence_wraps_and_dedupes() {
    let text = "foo = 1\nbar = foo\nfoo + 2";
    let mut mc = MultiCursorState::from_caret(Caret { line: 0, col: 3 });
    assert!(mc.add_next_occurrence(text, "foo"));
    assert_eq!(mc.caret_count(), 2);
    assert_eq!(mc.carets()[1], Caret { line: 1, col: 9 });

    assert!(mc.add_next_occurrence(text, "foo"));
    assert_eq!(mc.caret_count(), 3);
    assert_eq!(mc.carets()[2], Caret { line: 2, col: 3 });

    // All occurrences already have carets -> returns false
    assert!(!mc.add_next_occurrence(text, "foo"));
    assert!(!mc.add_next_occurrence(text, ""));
}

#[test]
fn caret_byte_offset_roundtrip_and_status_summary() {
    use notezero::core::multi_cursor::{byte_offset_to_caret, caret_to_byte_offset};
    let text = "héllo\n🚀 world\nend";
    let c = Caret { line: 1, col: 3 }; // after "🚀 w"
    let b = caret_to_byte_offset(text, c);
    assert_eq!(&text[b..b + 4], "orld");
    assert_eq!(byte_offset_to_caret(text, b), c);

    let mut mc = MultiCursorState::from_caret(c);
    assert_eq!(mc.status_summary(), None);
    assert!(mc.add_caret_below(text));
    assert_eq!(mc.status_summary().as_deref(), Some("2 carets"));
}

#[test]
fn caret_byte_offset_crlf_and_oob_column_rect_clamping() {
    use notezero::core::multi_cursor::{byte_offset_to_caret, caret_to_byte_offset};
    let crlf = "ab\r\ncd\r\nef";
    let c2 = Caret { line: 2, col: 1 };
    let b2 = caret_to_byte_offset(crlf, c2);
    assert_eq!(&crlf[b2..], "f");
    assert_eq!(byte_offset_to_caret(crlf, b2), c2);

    // Out-of-bounds ColumnRect clamps bottom line and per-line columns cleanly
    let short_doc = "x\nabcde";
    let mut mc = MultiCursorState::from_caret(Caret { line: 0, col: 0 });
    mc.set_column_rect(0, 2, 99, 4);
    let out = mc.apply_replace_or_insert(short_doc, "Z");
    assert_eq!(out, "xZ\nabZe");
    assert_eq!(
        mc.carets(),
        &[Caret { line: 0, col: 2 }, Caret { line: 1, col: 3 }]
    );
}
