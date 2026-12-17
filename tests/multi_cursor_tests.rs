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
