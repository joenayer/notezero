use notezero::core::md_list_edit::{
    block_tab_indent, markdown_list_tab_indent, markdown_ordered_enter_edit,
};
use notezero::core::md_table_edit::{TableEdit, MAX_TABLE_EDIT_BYTES};

fn apply(src: &str, edit: &TableEdit) -> String {
    let mut out = String::new();
    out.push_str(&src[..edit.replace_start]);
    out.push_str(&edit.replacement);
    out.push_str(&src[edit.replace_end..]);
    out
}

#[test]
fn block_tab_indent_and_outdent_code_preserves_selection_and_skips_blank_lines() {
    let src = "fn main() {\nlet a = 1;\n\nlet b = 2;\n}\n";
    let sel_s = src.find("let a").unwrap_or(0);
    let sel_e = src.find("let b = 2;").unwrap_or(0) + "let b = 2;".len();

    // Indent 4 spaces on non-Markdown code; blank line stays blank.
    let ed = block_tab_indent(src, sel_s, sel_e, false, false).expect("indent code");
    let indented = apply(src, &ed);
    assert_eq!(
        indented,
        "fn main() {\n    let a = 1;\n\n    let b = 2;\n}\n"
    );
    assert_eq!(
        &indented[ed.select_start..ed.select_end],
        "    let a = 1;\n\n    let b = 2;"
    );

    // Outdent 4 spaces restores exact original text and selection.
    let ed2 = block_tab_indent(&indented, ed.select_start, ed.select_end, true, false)
        .expect("outdent code");
    let outdented = apply(&indented, &ed2);
    assert_eq!(outdented, src);
    assert_eq!(
        &outdented[ed2.select_start..ed2.select_end],
        "let a = 1;\n\nlet b = 2;"
    );
}

#[test]
fn block_tab_indent_respects_tabs_trailing_newline_and_ignores_single_line() {
    // Tab-indented code uses '\t' instead of 4 spaces.
    let tabbed = "\talpha\n\tbeta\ngamma\n";
    // Selection ends at column 0 of `gamma` -> `gamma` must NOT be indented.
    let sel_e = tabbed.find("gamma").unwrap_or(0);
    let ed = block_tab_indent(tabbed, 0, sel_e, false, false).expect("tab indent");
    let after = apply(tabbed, &ed);
    assert_eq!(after, "\t\talpha\n\t\tbeta\ngamma\n");
    assert_eq!(
        &after[ed.select_start..ed.select_end],
        "\t\talpha\n\t\tbeta\n"
    );

    // Outdent removes one leading tab per line.
    let ed2 =
        block_tab_indent(&after, ed.select_start, ed.select_end, true, false).expect("tab outdent");
    assert_eq!(apply(&after, &ed2), tabbed);

    // Single-line selection (no newline) returns None so native Tab replaces selection.
    assert!(block_tab_indent("hello world", 0, 5, false, false).is_none());
    assert!(block_tab_indent("hello world", 0, 5, false, true).is_none());

    // Oversized buffer returns None.
    let huge = "a\n".repeat((MAX_TABLE_EDIT_BYTES / 2) + 8);
    assert!(block_tab_indent(&huge, 0, 10, false, false).is_none());
}

#[test]
fn md_single_and_multiline_list_indent_outdent_auto_renumbers_ordered_siblings() {
    let src = "1. First\n2. Second\n3. Third\n4. Fourth\n";

    // Single-line Tab on `2. Second` -> becomes `  1. Second`, and 3/4 renumber to 2/3.
    let pos2 = src.find("Second").unwrap_or(0);
    let ed = markdown_list_tab_indent(src, pos2, false).expect("indent item 2");
    let nested = apply(src, &ed);
    assert_eq!(nested, "1. First\n  1. Second\n2. Third\n3. Fourth\n");
    assert_eq!(&nested[ed.select_start..ed.select_start + 6], "Second");

    // Single-line Shift+Tab on `  1. Second` -> restores 1/2/3/4 cleanly.
    let ed_back = markdown_list_tab_indent(&nested, ed.select_start, true).expect("outdent item 2");
    assert_eq!(apply(&nested, &ed_back), src);

    // Multi-line Tab on `2. Second\n3. Third` -> both nest as `  1.` / `  2.`, and `4. Fourth` -> `2. Fourth`.
    let sel_s = src.find("2. Second").unwrap_or(0);
    let sel_e = src.find("3. Third").unwrap_or(0) + "3. Third".len();
    let ed_multi = block_tab_indent(src, sel_s, sel_e, false, true).expect("multi indent md");
    let multi_nested = apply(src, &ed_multi);
    assert_eq!(
        multi_nested,
        "1. First\n  1. Second\n  2. Third\n2. Fourth\n"
    );
    assert_eq!(
        &multi_nested[ed_multi.select_start..ed_multi.select_end],
        "  1. Second\n  2. Third"
    );

    // Multi-line Shift+Tab restores original 1/2/3/4.
    let ed_un = block_tab_indent(
        &multi_nested,
        ed_multi.select_start,
        ed_multi.select_end,
        true,
        true,
    )
    .expect("multi outdent md");
    assert_eq!(apply(&multi_nested, &ed_un), src);
}

#[test]
fn md_ordered_enter_inserts_next_item_and_renumbers_following_siblings() {
    let src = "1. First\n2. Second\n3. Third\n";
    let end1 = src.find('\n').unwrap_or(0);
    let ed = markdown_ordered_enter_edit(src, end1).expect("enter after item 1");
    let after = apply(src, &ed);
    assert_eq!(after, "1. First\n2. \n3. Second\n4. Third\n");
    assert_eq!(ed.select_start, ed.select_end);
    assert_eq!(&after[..ed.select_start], "1. First\n2. ");

    // Mid-line split with Unicode and digit-width transition (9. -> 10.).
    let nine = "8. Café\n9. Crème brûlée\n10. Fin\n";
    let split_pos = nine.find("brûlée").unwrap_or(0);
    let ed2 = markdown_ordered_enter_edit(nine, split_pos).expect("mid-line enter");
    let after2 = apply(nine, &ed2);
    assert_eq!(after2, "1. Café\n2. Crème \n3. brûlée\n4. Fin\n");
    assert_eq!(ed2.select_start, ed2.select_end);
    assert_eq!(
        &after2[ed2.select_start..ed2.select_start + "brûlée".len()],
        "brûlée"
    );

    // Empty ordered item returns None (falls through to ClearEmptyPrefix).
    assert!(markdown_ordered_enter_edit("1. First\n2. \n3. Third\n", 12).is_none());

    // Inside fenced code block returns None.
    let fenced = "```md\n1. A\n2. B\n```\n";
    let pos_a = fenced.find("1. A").unwrap_or(0) + 4;
    assert!(markdown_ordered_enter_edit(fenced, pos_a).is_none());
}

#[test]
fn md_renumber_respects_nested_sublists_delimiters_and_unordered_breaks() {
    // Unordered parent resets nested ordered lists independently.
    let src = "- Parent A\n  1. A1\n  2. A2\n- Parent B\n  1. B1\n  2. B2\n";
    let end_a1 = src.find("A1").unwrap_or(0) + 2;
    let ed = markdown_ordered_enter_edit(src, end_a1).expect("enter in sublist A");
    let after = apply(src, &ed);
    assert_eq!(
        after,
        "- Parent A\n  1. A1\n  2. \n  3. A2\n- Parent B\n  1. B1\n  2. B2\n"
    );

    // Parenthesis delimiter `1) ` stays `)` and renumbers independently from `.`.
    let parens = "1) One\n2) Two\n";
    let end_one = parens.find("One").unwrap_or(0) + 3;
    let ed_p = markdown_ordered_enter_edit(parens, end_one).expect("enter paren list");
    assert_eq!(apply(parens, &ed_p), "1) One\n2) \n3) Two\n");
}

#[test]
fn block_tab_indent_preserves_crlf_and_normalizes_reversed_selection() {
    let src = "fn f() {\r\nlet x = 1;\r\nlet y = 2;\r\n}\r\n";
    let sel_s = src.find("let x").unwrap_or(0);
    let sel_e = src.find("let y = 2;").unwrap_or(0) + "let y = 2;".len();
    // Pass reversed selection (sel_e, sel_s) and verify CRLF is preserved.
    let ed = block_tab_indent(src, sel_e, sel_s, false, false).expect("crlf indent");
    let indented = apply(src, &ed);
    assert_eq!(
        indented,
        "fn f() {\r\n    let x = 1;\r\n    let y = 2;\r\n}\r\n"
    );
    assert_eq!(
        &indented[ed.select_start..ed.select_end],
        "    let x = 1;\r\n    let y = 2;"
    );
    let ed2 = block_tab_indent(&indented, ed.select_end, ed.select_start, true, false)
        .expect("crlf outdent");
    assert_eq!(apply(&indented, &ed2), src);
}

#[test]
fn md_multiline_selection_across_blank_line_and_code_fence_stays_isolated() {
    // Two separate ordered lists separated by a blank line must NOT merge into 1..4.
    let two_lists = "1. First A\n2. First B\n\n1. Second A\n2. Second B\n";
    let ed = block_tab_indent(two_lists, 0, two_lists.len(), false, true).expect("indent two");
    assert_eq!(
        apply(two_lists, &ed),
        "  1. First A\n  2. First B\n\n  1. Second A\n  2. Second B\n"
    );

    // Selection ending at col 0 of a blank line / next list must not touch the next list.
    let sel_end_list1 = two_lists.find("\n\n").unwrap_or(0) + 1;
    let ed_first = block_tab_indent(two_lists, 0, sel_end_list1, false, true).expect("indent one");
    assert_eq!(
        apply(two_lists, &ed_first),
        "  1. First A\n  2. First B\n\n1. Second A\n2. Second B\n"
    );

    // Multi-line selection spanning into a fenced code block must NOT renumber lines inside fence.
    let with_fence = "1. Outer\n2. Next\n```txt\n5. KeepFive\n9. KeepNine\n```\n";
    let ed_f =
        block_tab_indent(with_fence, 0, with_fence.len(), false, true).expect("indent fence");
    let after_f = apply(with_fence, &ed_f);
    assert!(after_f.contains("5. KeepFive"), "got: {after_f:?}");
    assert!(after_f.contains("9. KeepNine"), "got: {after_f:?}");
}

#[test]
fn md_blockquoted_ordered_list_and_col0_outdent_and_oversized_enter() {
    // Blockquoted ordered list preserves `> ` prefix on indent/outdent and Enter renumbering.
    let bq = "> 1. Alpha\n> 2. Beta\n> 3. Gamma\n";
    let pos_beta = bq.find("Beta").unwrap_or(0);
    let ed = markdown_list_tab_indent(bq, pos_beta, false).expect("bq indent");
    assert_eq!(apply(bq, &ed), "> 1. Alpha\n>   1. Beta\n> 2. Gamma\n");

    let end_alpha = bq.find("Alpha").unwrap_or(0) + 5;
    let ed_ent = markdown_ordered_enter_edit(bq, end_alpha).expect("bq enter");
    assert_eq!(
        apply(bq, &ed_ent),
        "> 1. Alpha\n> 2. \n> 3. Beta\n> 4. Gamma\n"
    );

    // Outdent at col 0 is a no-op preserving selection; mixed indent outdents only indented lines.
    let col0 = "alpha\nbeta\n";
    let ed_noop = block_tab_indent(col0, 0, col0.len(), true, false).expect("col0 noop");
    assert_eq!(apply(col0, &ed_noop), col0);
    assert_eq!((ed_noop.select_start, ed_noop.select_end), (0, col0.len()));

    let mixed = "alpha\n    beta\n";
    let ed_mix = block_tab_indent(mixed, 0, mixed.len(), true, false).expect("mixed outdent");
    assert_eq!(apply(mixed, &ed_mix), "alpha\nbeta\n");

    // Oversized buffer returns None on markdown_ordered_enter_edit.
    let huge = "1. item\n".repeat((MAX_TABLE_EDIT_BYTES / 8) + 8);
    assert!(markdown_ordered_enter_edit(&huge, 7).is_none());

    // Fenced code block past 64 KiB (between 64 KiB and 256 KiB) still blocks ordered Enter.
    let pad = "a".repeat(70_000);
    let deep_fence = format!("{pad}\n```md\n1. A\n2. B\n```\n");
    let pos_deep = deep_fence.find("1. A").unwrap_or(0) + 4;
    assert!(markdown_ordered_enter_edit(&deep_fence, pos_deep).is_none());
}
