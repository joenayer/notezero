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

#[test]
fn word_at_caret_extracts_identifier_under_or_adjacent_to_caret() {
    use notezero::core::multi_cursor::word_at_caret;
    let text = "let foo_bar = café_1 + 1;\r\nsecond_line";
    assert_eq!(
        word_at_caret(text, Caret { line: 0, col: 4 }),
        Some("foo_bar")
    );
    assert_eq!(
        word_at_caret(text, Caret { line: 0, col: 7 }),
        Some("foo_bar")
    );
    // Caret immediately after word boundary still resolves the word
    assert_eq!(
        word_at_caret(text, Caret { line: 0, col: 11 }),
        Some("foo_bar")
    );
    // Caret on operator between words returns None; isolated whitespace also returns None
    assert_eq!(word_at_caret(text, Caret { line: 0, col: 12 }), None);
    assert_eq!(word_at_caret("a   b", Caret { line: 0, col: 2 }), None);
    // Unicode identifier (inside and immediately at right boundary after multibyte char)
    assert_eq!(
        word_at_caret(text, Caret { line: 0, col: 16 }),
        Some("café_1")
    );
    assert_eq!(
        word_at_caret(text, Caret { line: 0, col: 20 }),
        Some("café_1")
    );
    // Second line after CRLF (inside and at EOL/EOF right boundary)
    assert_eq!(
        word_at_caret(text, Caret { line: 1, col: 3 }),
        Some("second_line")
    );
    assert_eq!(
        word_at_caret(text, Caret { line: 1, col: 11 }),
        Some("second_line")
    );
    // Out-of-bounds line, out-of-bounds col, and empty buffer return None
    assert_eq!(word_at_caret(text, Caret { line: 9, col: 0 }), None);
    assert_eq!(word_at_caret(text, Caret { line: 0, col: 999 }), None);
    assert_eq!(word_at_caret("", Caret { line: 0, col: 0 }), None);
}

#[test]
fn select_all_occurrences_places_carets_on_every_match_and_edits_simultaneously() {
    let text = "foo = 1\nbar = foo\nfoo + foo";
    let mut mc = MultiCursorState::from_caret(Caret { line: 0, col: 0 });
    mc.set_column_rect(0, 0, 1, 2);

    let count = mc.select_all_occurrences(text, "foo");
    assert_eq!(count, 4);
    assert!(mc.column_rect().is_none());
    assert_eq!(
        mc.carets(),
        &[
            Caret { line: 0, col: 3 },
            Caret { line: 1, col: 9 },
            Caret { line: 2, col: 3 },
            Caret { line: 2, col: 9 },
        ]
    );

    let edited = mc.apply_insert(text, "_v2");
    assert_eq!(edited, "foo_v2 = 1\nbar = foo_v2\nfoo_v2 + foo_v2");

    // Simultaneous Backspace across all carets (including two carets on line 2)
    let after_bksp = mc.apply_backspace(&edited);
    assert_eq!(after_bksp, "foo_v = 1\nbar = foo_v\nfoo_v + foo_v");
    assert_eq!(
        mc.carets(),
        &[
            Caret { line: 0, col: 5 },
            Caret { line: 1, col: 11 },
            Caret { line: 2, col: 5 },
            Caret { line: 2, col: 13 },
        ]
    );

    // Simultaneous Forward Delete across same-line & multi-line carets
    let mut mc_del = MultiCursorState::from_caret(Caret { line: 0, col: 0 });
    assert_eq!(mc_del.select_all_occurrences("ab!x ab!y\nab!z", "ab"), 3);
    let after_del = mc_del.apply_delete("ab!x ab!y\nab!z");
    assert_eq!(after_del, "abx aby\nabz");
    assert_eq!(
        mc_del.carets(),
        &[
            Caret { line: 0, col: 2 },
            Caret { line: 0, col: 6 },
            Caret { line: 1, col: 2 },
        ]
    );

    // Unicode + CRLF + empty text edge cases
    let mut mc_uni = MultiCursorState::from_caret(Caret { line: 0, col: 0 });
    assert_eq!(mc_uni.select_all_occurrences("café 1\r\ncafé 2", "café"), 2);
    assert_eq!(
        mc_uni.carets(),
        &[Caret { line: 0, col: 4 }, Caret { line: 1, col: 4 }]
    );
    assert_eq!(mc_uni.select_all_occurrences("", "café"), 0);

    // Non-overlapping matches
    let mut mc_overlap = MultiCursorState::from_caret(Caret { line: 0, col: 0 });
    assert_eq!(mc_overlap.select_all_occurrences("aaaa", "aa"), 2);
    assert_eq!(
        mc_overlap.carets(),
        &[Caret { line: 0, col: 2 }, Caret { line: 0, col: 4 }]
    );

    // Empty or absent query returns 0 and preserves existing carets
    assert_eq!(mc_overlap.select_all_occurrences("aaaa", ""), 0);
    assert_eq!(mc_overlap.select_all_occurrences("aaaa", "zzz"), 0);
    assert_eq!(mc_overlap.caret_count(), 2);
}

#[test]
fn grouped_multi_caret_undo_coalesces_bursts_and_protects_saved_snapshot() {
    use notezero::core::multi_cursor::McEditKind;
    use notezero::core::undo::UndoStack;

    let initial = "foo = 1\nbar = foo\nfoo = 3";
    let mut undo = UndoStack::new(initial.to_owned());
    let mut mc = MultiCursorState::from_caret(Caret { line: 0, col: 0 });
    assert_eq!(mc.select_all_occurrences(initial, "foo"), 3);
    assert_eq!(mc.spans().len(), 3);

    // 3 consecutive character inserts replace all 3 spans ("foo" -> "baz") in ONE undo step
    let mut text = initial.to_owned();
    for ch in ["b", "a", "z"] {
        let coalesce = mc.begin_undo_step(Some(McEditKind::Insert));
        text = mc.apply_replace_or_insert(&text, ch);
        assert!(mc.spans().is_empty());
        assert!(undo.push_coalesced(text.clone(), coalesce));
    }
    assert_eq!(text, "baz = 1\nbar = baz\nbaz = 3");
    assert_eq!(undo.len(), 2);

    // Single Undo reverts the entire multi-caret burst; single Redo restores it
    assert_eq!(undo.undo(), Some(initial));
    assert_eq!(undo.redo(), Some("baz = 1\nbar = baz\nbaz = 3"));

    // Switching edit kind (Insert -> Backspace) starts a fresh undo step, then coalesces
    let c1 = mc.begin_undo_step(Some(McEditKind::Backspace));
    assert!(!c1);
    text = mc.apply_backspace_or_rect(&text);
    assert!(undo.push_coalesced(text.clone(), c1));
    let c2 = mc.begin_undo_step(Some(McEditKind::Backspace));
    assert!(c2);
    text = mc.apply_backspace_or_rect(&text);
    assert!(undo.push_coalesced(text.clone(), c2));
    assert_eq!(text, "b = 1\nbar = b\nb = 3");
    assert_eq!(undo.len(), 3);

    // Moving carets or calling reset_undo_group explicitly breaks the undo group
    mc.move_carets_horizontal(&text, -1);
    assert!(!mc.begin_undo_step(Some(McEditKind::Backspace)));
    assert!(mc.begin_undo_step(Some(McEditKind::Backspace)));
    mc.reset_undo_group();
    assert!(!mc.begin_undo_step(Some(McEditKind::Backspace)));

    // Delete edit kind coalesces separately from Insert and Backspace
    assert!(!mc.begin_undo_step(Some(McEditKind::Delete)));
    assert!(mc.begin_undo_step(Some(McEditKind::Delete)));
    assert!(!mc.begin_undo_step(Some(McEditKind::Insert)));

    // Saved snapshot must NEVER be overwritten by push_coalesced
    undo.mark_saved();
    assert!(undo.is_at_saved());
    assert!(undo.push_coalesced("modified_after_save".to_owned(), true));
    assert!(!undo.is_at_saved());
    assert_eq!(undo.undo(), Some("b = 1\nbar = b\nb = 3"));
    assert!(undo.is_at_saved());

    // Coalescing when a redo tail exists must push (not overwrite)
    assert!(undo.can_redo());
    assert!(undo.push_coalesced("branched_edit".to_owned(), true));
    assert!(!undo.can_redo());
    assert_eq!(undo.current(), "branched_edit");

    // Coalescing back to snapshots[index - 1] collapses cleanly to saved state
    assert!(undo.push_coalesced("b = 1\nbar = b\nb = 3".to_owned(), true));
    assert!(undo.is_at_saved());

    // Coalescing at index == 0 pushes instead of overwriting initial snapshot
    let mut fresh = UndoStack::new("init".to_owned());
    assert!(fresh.push_coalesced("next".to_owned(), true));
    assert_eq!(fresh.len(), 2);
    assert_eq!(fresh.undo(), Some("init"));

    // Byte-budget eviction under push_coalesced shifts saved_index cleanly (6+6+10 = 22 > 20)
    let mut bounded = UndoStack::with_budget("aaaaaa".to_owned(), 16, 20);
    bounded.push("bbbbbb".to_owned());
    bounded.mark_saved();
    bounded.push("cccc".to_owned());
    assert!(bounded.push_coalesced("dddddddddd".to_owned(), true));
    assert_eq!(bounded.len(), 2);
    assert_eq!(bounded.undo(), Some("bbbbbb"));
    assert!(bounded.is_at_saved());
    assert!(!bounded.can_undo());
}
