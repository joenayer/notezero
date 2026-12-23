//! Integration tests for per-caret selection spans (`Alt+F3` / `Ctrl+D`), replace-on-type,
//! full-span Backspace/Delete, anchor-span seeding, wrap-around, and status summary.

use notezero::core::multi_cursor::{Caret, CaretSpan, MultiCursorState};

#[test]
fn select_all_occurrences_spans_replace_on_type_and_delete_simultaneously() {
    let text = "foo = 1\nbar = foo\nfoo + foo";
    let mut mc = MultiCursorState::from_caret(Caret { line: 0, col: 0 });
    assert_eq!(mc.select_all_occurrences(text, "foo"), 4);
    assert_eq!(
        mc.spans(),
        &[
            CaretSpan {
                line: 0,
                start_col: 0,
                end_col: 3,
            },
            CaretSpan {
                line: 1,
                start_col: 6,
                end_col: 9,
            },
            CaretSpan {
                line: 2,
                start_col: 0,
                end_col: 3,
            },
            CaretSpan {
                line: 2,
                start_col: 6,
                end_col: 9,
            },
        ]
    );

    // Typing replaces all 4 spans simultaneously, collapses spans, and shifts same-line carets
    let replaced = mc.apply_replace_or_insert(text, "alpha");
    assert_eq!(replaced, "alpha = 1\nbar = alpha\nalpha + alpha");
    assert!(mc.spans().is_empty());
    assert_eq!(
        mc.carets(),
        &[
            Caret { line: 0, col: 5 },
            Caret { line: 1, col: 11 },
            Caret { line: 2, col: 5 },
            Caret { line: 2, col: 13 },
        ]
    );
    let appended = mc.apply_replace_or_insert(&replaced, "_1");
    assert_eq!(appended, "alpha_1 = 1\nbar = alpha_1\nalpha_1 + alpha_1");

    // Backspace and Delete on selected spans remove the full matched text in one step
    let mut mc_bksp = MultiCursorState::from_caret(Caret { line: 0, col: 0 });
    assert_eq!(mc_bksp.select_all_occurrences("foo + foo", "foo"), 2);
    assert_eq!(mc_bksp.apply_backspace_or_rect("foo + foo"), " + ");
    assert!(mc_bksp.spans().is_empty());
    assert_eq!(
        mc_bksp.carets(),
        &[Caret { line: 0, col: 0 }, Caret { line: 0, col: 3 }]
    );

    let mut mc_del = MultiCursorState::from_caret(Caret { line: 0, col: 0 });
    assert_eq!(mc_del.select_all_occurrences("foo + foo", "foo"), 2);
    assert_eq!(mc_del.apply_delete_or_rect("foo + foo"), " + ");
    assert!(mc_del.spans().is_empty());
    assert_eq!(
        mc_del.carets(),
        &[Caret { line: 0, col: 0 }, Caret { line: 0, col: 3 }]
    );

    // Unicode + CRLF span replacement
    let mut mc_uni = MultiCursorState::from_caret(Caret { line: 0, col: 0 });
    assert_eq!(
        mc_uni.select_all_occurrences("café + café\r\ncafé", "café"),
        3
    );
    let uni_out = mc_uni.apply_replace_or_insert("café + café\r\ncafé", "tea");
    assert_eq!(uni_out, "tea + tea\ntea");
    assert_eq!(
        mc_uni.carets(),
        &[
            Caret { line: 0, col: 3 },
            Caret { line: 0, col: 9 },
            Caret { line: 1, col: 3 },
        ]
    );

    // Multi-line query falls back safely to zero-width carets (no cross-line span corruption)
    let mut mc_ml = MultiCursorState::from_caret(Caret { line: 0, col: 0 });
    assert_eq!(mc_ml.select_all_occurrences("a\nb\na\nb", "a\nb"), 2);
    assert!(mc_ml.spans().is_empty());

    // add_next_occurrence (Ctrl+D) also populates spans for replace-on-type (1-to-1 carets & spans)
    let src = "x = 1\nx = 2\nx = 3";
    let mut mc_d = MultiCursorState::from_caret(Caret { line: 0, col: 0 });
    assert!(mc_d.add_next_occurrence(src, "x"));
    assert!(mc_d.add_next_occurrence(src, "x"));
    assert_eq!(mc_d.carets().len(), 2);
    assert_eq!(
        mc_d.spans(),
        &[
            CaretSpan {
                line: 0,
                start_col: 0,
                end_col: 1,
            },
            CaretSpan {
                line: 1,
                start_col: 0,
                end_col: 1,
            },
        ]
    );
    assert_eq!(
        mc_d.apply_replace_or_insert(src, "val"),
        "val = 1\nval = 2\nx = 3"
    );
}

#[test]
fn multi_cursor_spans_status_summary_anchor_seeding_wrap_and_edge_cases() {
    // 1. status_summary(): "N sels" on 2+ spans, None on 1 span, "N carets" after collapse,
    //    and column_rect takes precedence.
    let text = "alpha + alpha";
    let mut mc = MultiCursorState::from_caret(Caret { line: 0, col: 0 });
    assert_eq!(mc.select_all_occurrences(text, "alpha"), 2);
    assert_eq!(mc.status_summary().as_deref(), Some("2 sels"));
    // Shrinking replacement ("alpha" -> "a") verifies saturating_sub offset math
    let shrunk = mc.apply_replace_or_insert(text, "a");
    assert_eq!(shrunk, "a + a");
    assert_eq!(
        mc.carets(),
        &[Caret { line: 0, col: 1 }, Caret { line: 0, col: 5 }]
    );
    assert_eq!(mc.status_summary().as_deref(), Some("2 carets"));

    let mut mc_one = MultiCursorState::from_caret(Caret { line: 0, col: 0 });
    assert_eq!(mc_one.select_all_occurrences("unique only", "unique"), 1);
    assert!(!mc_one.is_multi());
    assert_eq!(mc_one.status_summary(), None);

    // 2. add_next_occurrence anchor-span seeding (caret starts at end of first occurrence)
    let doc = "foo = 1\nbar = foo\nfoo + 2";
    let mut mc_seed = MultiCursorState::from_caret(Caret { line: 0, col: 3 });
    assert!(mc_seed.add_next_occurrence(doc, "foo"));
    assert_eq!(
        mc_seed.spans(),
        &[
            CaretSpan {
                line: 0,
                start_col: 0,
                end_col: 3,
            },
            CaretSpan {
                line: 1,
                start_col: 6,
                end_col: 9,
            },
        ]
    );
    assert_eq!(
        mc_seed.apply_replace_or_insert(doc, "baz"),
        "baz = 1\nbar = baz\nfoo + 2"
    );

    // 3. True wrap-around (pass == 1) starting from last occurrence -> wraps to line 0
    let mut mc_wrap = MultiCursorState::from_caret(Caret { line: 2, col: 3 });
    assert!(mc_wrap.add_next_occurrence(doc, "foo"));
    assert_eq!(
        mc_wrap.carets(),
        &[Caret { line: 0, col: 3 }, Caret { line: 2, col: 3 }]
    );
    assert_eq!(
        mc_wrap.spans(),
        &[
            CaretSpan {
                line: 0,
                start_col: 0,
                end_col: 3,
            },
            CaretSpan {
                line: 2,
                start_col: 0,
                end_col: 3,
            },
        ]
    );

    // 4. Straddling start_byte wrap-around (caret inside "foo" at col 1)
    let mut mc_straddle = MultiCursorState::from_caret(Caret { line: 0, col: 1 });
    assert!(mc_straddle.add_next_occurrence("foo", "foo"));
    assert_eq!(mc_straddle.carets(), &[Caret { line: 0, col: 3 }]);
    assert_eq!(
        mc_straddle.spans(),
        &[CaretSpan {
            line: 0,
            start_col: 0,
            end_col: 3,
        }]
    );

    // 5. Different/overlapping query resets prior spans cleanly instead of mixing
    let mut mc_mix = MultiCursorState::from_caret(Caret { line: 0, col: 0 });
    assert!(mc_mix.add_next_occurrence("a foobar", "foo"));
    assert!(mc_mix.add_next_occurrence("a foobar", "foobar"));
    assert_eq!(
        mc_mix.spans(),
        &[CaretSpan {
            line: 0,
            start_col: 2,
            end_col: 8,
        }]
    );

    // 6. Multi-line query in add_next_occurrence clears prior single-line spans
    let mut mc_ml = MultiCursorState::from_caret(Caret { line: 0, col: 0 });
    assert_eq!(mc_ml.select_all_occurrences("a\nb\na\nb", "a"), 2);
    assert_eq!(mc_ml.spans().len(), 2);
    assert!(mc_ml.add_next_occurrence("a\nb\na\nb", "a\nb"));
    assert!(mc_ml.spans().is_empty());

    // 7. 4-byte emoji + CRLF EOL + state transitions clear stale spans
    let emoji_doc = "🚀a + 🚀a\r\n🚀a";
    let mut mc_emoji = MultiCursorState::from_caret(Caret { line: 0, col: 0 });
    assert_eq!(mc_emoji.select_all_occurrences(emoji_doc, "🚀a"), 3);
    assert_eq!(
        mc_emoji.apply_replace_or_insert(emoji_doc, "ok"),
        "ok + ok\nok"
    );
    assert_eq!(
        mc_emoji.carets(),
        &[
            Caret { line: 0, col: 2 },
            Caret { line: 0, col: 7 },
            Caret { line: 1, col: 2 },
        ]
    );

    assert_eq!(mc_emoji.select_all_occurrences("a a", "a"), 2);
    mc_emoji.move_carets_horizontal("a a", -1);
    assert!(mc_emoji.spans().is_empty());
    assert_eq!(mc_emoji.select_all_occurrences("a a", "a"), 2);
    mc_emoji.set_column_rect(0, 0, 0, 1);
    assert!(mc_emoji.spans().is_empty());
    assert_eq!(mc_emoji.status_summary().as_deref(), Some("1x1 col"));
}

#[test]
fn replace_caret_spans_tracks_multiline_replacement_lines_and_cols() {
    let text = "foo + foo\nfoo";
    let mut mc = MultiCursorState::from_caret(Caret { line: 0, col: 0 });
    assert_eq!(mc.select_all_occurrences(text, "foo"), 3);

    // Replace every "foo" with a 2-line string "X\nYZ"
    let after = mc.apply_replace_or_insert(text, "X\nYZ");
    assert_eq!(after, "X\nYZ + X\nYZ\nX\nYZ");
    // Resulting lines:
    // 0: "X"
    // 1: "YZ + X"     -> caret 0 at (1, 2)
    // 2: "YZ"         -> caret 1 at (2, 2)
    // 3: "X"
    // 4: "YZ"         -> caret 2 at (4, 2)
    assert_eq!(
        mc.carets(),
        &[
            Caret { line: 1, col: 2 },
            Caret { line: 2, col: 2 },
            Caret { line: 4, col: 2 },
        ]
    );
    let after2 = mc.apply_replace_or_insert(&after, "!");
    assert_eq!(after2, "X\nYZ! + X\nYZ!\nX\nYZ!");
}

#[test]
fn issue_131_multiline_caret_replacements_and_enter_insert() {
    // Issue #131 Case 1: "\n" replacement across two lines
    let mut mc1 = MultiCursorState::from_caret(Caret { line: 0, col: 0 });
    assert_eq!(mc1.select_all_occurrences("foo a\nfoo b", "foo"), 2);
    let out1 = mc1.apply_replace_or_insert("foo a\nfoo b", "\n");
    assert_eq!(out1, "\n a\n\n b");
    assert_eq!(
        mc1.carets(),
        &[Caret { line: 1, col: 0 }, Caret { line: 3, col: 0 }]
    );
    assert_eq!(mc1.apply_replace_or_insert(&out1, "X"), "\nX a\n\nX b");

    // Issue #131 Case 2: "\n" replacement with two spans on the same line
    let mut mc2 = MultiCursorState::from_caret(Caret { line: 0, col: 0 });
    assert_eq!(mc2.select_all_occurrences("foo + foo", "foo"), 2);
    let out2 = mc2.apply_replace_or_insert("foo + foo", "\n");
    assert_eq!(out2, "\n + \n");
    assert_eq!(
        mc2.carets(),
        &[Caret { line: 1, col: 0 }, Caret { line: 2, col: 0 }]
    );
    assert_eq!(mc2.apply_replace_or_insert(&out2, "X"), "\nX + \nX");

    // Issue #131 Case 3: "A\nB" multi-line replacement across two lines
    let mut mc3 = MultiCursorState::from_caret(Caret { line: 0, col: 0 });
    assert_eq!(mc3.select_all_occurrences("foo 1\nfoo 2", "foo"), 2);
    let out3 = mc3.apply_replace_or_insert("foo 1\nfoo 2", "A\nB");
    assert_eq!(out3, "A\nB 1\nA\nB 2");
    assert_eq!(
        mc3.carets(),
        &[Caret { line: 1, col: 1 }, Caret { line: 3, col: 1 }]
    );
    assert_eq!(mc3.apply_replace_or_insert(&out3, "!"), "A\nB! 1\nA\nB! 2");

    // CRLF and bare CR normalization + non-zero start col with trailing newline
    let mut mc_crlf = MultiCursorState::from_caret(Caret { line: 0, col: 0 });
    assert_eq!(
        mc_crlf.select_all_occurrences("ab foo cd\nef foo", "foo"),
        2
    );
    let out_crlf = mc_crlf.apply_replace_or_insert("ab foo cd\nef foo", "P\r\n");
    assert_eq!(out_crlf, "ab P\n cd\nef P\n");
    assert_eq!(
        mc_crlf.carets(),
        &[Caret { line: 1, col: 0 }, Caret { line: 3, col: 0 }]
    );
    assert_eq!(
        mc_crlf.apply_replace_or_insert(&out_crlf, ">"),
        "ab P\n> cd\nef P\n>"
    );

    // Empty replacement "" collapses spans cleanly
    let mut mc_empty = MultiCursorState::from_caret(Caret { line: 0, col: 0 });
    assert_eq!(mc_empty.select_all_occurrences("a foo b foo c", "foo"), 2);
    let out_empty = mc_empty.apply_replace_or_insert("a foo b foo c", "");
    assert_eq!(out_empty, "a  b  c");
    assert_eq!(
        mc_empty.carets(),
        &[Caret { line: 0, col: 2 }, Caret { line: 0, col: 5 }]
    );

    // Multi-caret Enter ("\n") insert WITHOUT active spans (apply_insert_carets)
    let mut mc_enter = MultiCursorState::from_caret(Caret { line: 0, col: 2 });
    mc_enter.toggle_caret(Caret { line: 0, col: 6 });
    mc_enter.toggle_caret(Caret { line: 1, col: 2 });
    let enter_out = mc_enter.apply_replace_or_insert("ab cd ef\ngh ij", "\n");
    assert_eq!(enter_out, "ab\n cd \nef\ngh\n ij");
    assert_eq!(
        mc_enter.carets(),
        &[
            Caret { line: 1, col: 0 },
            Caret { line: 2, col: 0 },
            Caret { line: 4, col: 0 },
        ]
    );
    assert_eq!(
        mc_enter.apply_replace_or_insert(&enter_out, "*"),
        "ab\n* cd \n*ef\ngh\n* ij"
    );

    // paste_column_block with two carets on the same line shifts the later caret
    let mut mc_paste = MultiCursorState::from_caret(Caret { line: 0, col: 1 });
    mc_paste.toggle_caret(Caret { line: 0, col: 4 });
    let pasted = mc_paste.paste_column_block("abcd ef", "XX\nYY");
    assert_eq!(pasted, "aXXbcdYY ef");
    assert_eq!(
        mc_paste.carets(),
        &[Caret { line: 0, col: 3 }, Caret { line: 0, col: 8 }]
    );
}
