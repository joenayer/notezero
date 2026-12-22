//! TDD regression tests for Issue #98 Slice 3: Typora-style interactive Markdown table editing.

use notezero::core::md_table_edit::{
    format_markdown_table, insert_markdown_table, is_in_markdown_table, table_add_col_right,
    table_add_row_below, table_cycle_col_align, table_smart_enter, table_tab_navigate, TableEdit,
};

fn apply(src: &str, edit: &TableEdit) -> (String, String) {
    let mut out = String::with_capacity(src.len() + edit.replacement.len());
    out.push_str(&src[..edit.replace_start]);
    out.push_str(&edit.replacement);
    out.push_str(&src[edit.replace_end..]);
    let sel = out[edit.select_start..edit.select_end].to_owned();
    (out, sel)
}

#[test]
fn insert_markdown_table_generates_aligned_template_and_selects_first_header() {
    let (md, s, e) = insert_markdown_table(3, 2);
    assert_eq!(&md[s..e], "Header 1");
    let lines: Vec<&str> = md.lines().collect();
    assert_eq!(lines.len(), 4);
    assert!(lines[0].starts_with("| Header 1 | Header 2 | Header 3 |"));
    assert!(lines[1].contains("---"));
    assert!(is_in_markdown_table(&md, s));
}

#[test]
fn tab_navigates_cells_skips_separator_and_appends_row_at_end() {
    let doc = "| Name | Role |\n| --- | --- |\n| Ada | Eng |\n";
    let ada_pos = doc.find("Ada").unwrap_or(0);
    // From header col 0 -> header col 1
    let name_pos = doc.find("Name").unwrap_or(0);
    let e1 = table_tab_navigate(doc, name_pos, false);
    assert!(e1.is_some());
    if let Some(ed) = e1 {
        let (out, sel) = apply(doc, &ed);
        assert_eq!(out, doc);
        assert_eq!(sel, "Role");
    }

    // From header col 1 -> skips separator -> lands on "Ada"
    let role_pos = doc.find("Role").unwrap_or(0);
    let e2 = table_tab_navigate(doc, role_pos, false);
    assert!(e2.is_some());
    if let Some(ed) = e2 {
        let (_, sel) = apply(doc, &ed);
        assert_eq!(sel, "Ada");
    }

    // Shift+Tab from "Ada" -> skips separator backwards -> lands on "Role"
    let e3 = table_tab_navigate(doc, ada_pos, true);
    assert!(e3.is_some());
    if let Some(ed) = e3 {
        let (_, sel) = apply(doc, &ed);
        assert_eq!(sel, "Role");
    }

    // Tab on last cell ("Eng") -> appends a new blank row and lands in its col 0
    let eng_pos = doc.find("Eng").unwrap_or(0);
    let e4 = table_tab_navigate(doc, eng_pos, false);
    assert!(e4.is_some());
    if let Some(ed) = e4 {
        let (out, sel) = apply(doc, &ed);
        assert_eq!(out.lines().count(), 4);
        assert!(sel.is_empty());
        assert!(out[..ed.select_start].ends_with("| "));
    }
}

#[test]
fn tab_and_enter_respect_escaped_pipes_and_inline_code() {
    let doc = "| Expr | Note |\n| --- | --- |\n| `a | b` | x \\| y |\n";
    let expr_pos = doc.find("`a").unwrap_or(0);
    let e1 = table_tab_navigate(doc, expr_pos, false);
    assert!(e1.is_some());
    if let Some(ed) = e1 {
        let (_, sel) = apply(doc, &ed);
        assert_eq!(sel, "x \\| y");
    }
}

#[test]
fn smart_enter_inserts_row_on_populated_body_and_exits_on_empty_row() {
    let doc = "| A | B |\n| --- | --- |\n| 1 | 2 |\n";
    let pos = doc.find('1').unwrap_or(0);
    let e1 = table_smart_enter(doc, pos);
    assert!(e1.is_some());
    let (doc2, new_caret) = match e1 {
        Some(ref ed) => (apply(doc, ed).0, ed.select_start),
        None => (String::new(), 0),
    };
    assert_eq!(doc2.lines().count(), 4);

    // Pressing Enter again inside the newly added empty row exits the table cleanly.
    let e2 = table_smart_enter(&doc2, new_caret);
    assert!(e2.is_some());
    if let Some(ed) = e2 {
        let (doc3, _) = apply(&doc2, &ed);
        assert_eq!(doc3.lines().filter(|l| !l.is_empty()).count(), 3);
        assert!(!is_in_markdown_table(&doc3, ed.select_start));
    }
}

#[test]
fn format_table_aligns_columns_preserves_alignments_and_utf8_widths() {
    let doc = "Intro\n\n| Name|Score|City|\n|---|:---:|---:|\n|Café|99|NYC|\n|Al|7|San Francisco|\n\nTail\n";
    let pos = doc.find("Café").unwrap_or(0);
    let edit = format_markdown_table(doc, pos);
    assert!(edit.is_some());
    if let Some(ed) = edit {
        let (out, sel) = apply(doc, &ed);
        assert_eq!(sel, "Café");
        let table_lines: Vec<&str> = out.lines().skip(2).take(4).collect();
        assert_eq!(table_lines[0], "| Name | Score | City          |");
        assert_eq!(table_lines[1], "| ---- | :---: | ------------: |");
        assert_eq!(table_lines[2], "| Café | 99    | NYC           |");
        assert_eq!(table_lines[3], "| Al   | 7     | San Francisco |");
        assert!(out.starts_with("Intro\n\n"));
        assert!(out.ends_with("\n\nTail\n"));
    }
}

#[test]
fn structural_table_mutations_add_row_add_col_and_cycle_alignment() {
    let doc = "| K | V |\n| --- | --- |\n| a | b |\n";
    let pos = doc.find('a').unwrap_or(0);

    let r_edit = table_add_row_below(doc, pos);
    assert!(r_edit.is_some());
    if let Some(ed) = r_edit {
        let (out, _) = apply(doc, &ed);
        assert_eq!(out.lines().count(), 4);
    }

    let c_edit = table_add_col_right(doc, pos);
    assert!(c_edit.is_some());
    if let Some(ed) = c_edit {
        let (out, _) = apply(doc, &ed);
        assert!(out.lines().next().unwrap_or("").matches('|').count() == 4);
    }

    // Cycle alignment on col 0: Left -> Center -> Right -> Left
    let a1 = table_cycle_col_align(doc, pos);
    assert!(a1.is_some());
    let (d1, p1) = match a1 {
        Some(ed) => (apply(doc, &ed).0, ed.select_start),
        None => (String::new(), 0),
    };
    assert!(d1.contains(":-:"));

    let a2 = table_cycle_col_align(&d1, p1);
    assert!(a2.is_some());
    let (d2, p2) = match a2 {
        Some(ed) => (apply(&d1, &ed).0, ed.select_start),
        None => (String::new(), 0),
    };
    assert!(d2.contains("--:"));

    let a3 = table_cycle_col_align(&d2, p2);
    assert!(a3.is_some());
    let d3 = match a3 {
        Some(ed) => apply(&d2, &ed).0,
        None => String::new(),
    };
    assert!(!d3.contains(':'));
}

#[test]
fn non_table_lines_and_code_fences_return_none() {
    let plain = "Just a paragraph | with a pipe\nNext line\n";
    assert!(!is_in_markdown_table(plain, 5));
    assert!(table_tab_navigate(plain, 5, false).is_none());
    assert!(table_smart_enter(plain, 5).is_none());
    assert!(format_markdown_table(plain, 5).is_none());

    let fenced = "```md\n| A | B |\n| --- | --- |\n| 1 | 2 |\n```\n";
    let inside = fenced.find('1').unwrap_or(0);
    assert!(!is_in_markdown_table(fenced, inside));
    assert!(table_tab_navigate(fenced, inside, false).is_none());
}

#[test]
fn left_aligned_separator_inline_backticks_and_fences_work_accurately() {
    // Left-aligned `:---` separator must be recognized as a valid GFM table.
    let left_doc = "| L | C | R |\n| :--- | :---: | ---: |\n| a | b | c |\n";
    let a_pos = left_doc.find("| a").unwrap_or(0) + 2;
    assert!(is_in_markdown_table(left_doc, a_pos));
    let fmt = format_markdown_table(left_doc, a_pos);
    assert!(fmt.is_some());
    if let Some(ed) = fmt {
        let (_, sel) = apply(left_doc, &ed);
        assert_eq!(sel, "a");
    }

    // Inline `code` or ~~strike~~ on earlier lines must NOT falsely open a code fence.
    let inline_before = "`code` intro\n~~strike~~\n| A | B |\n| --- | --- |\n| 1 | 2 |\n";
    let one_pos = inline_before.find('1').unwrap_or(0);
    assert!(is_in_markdown_table(inline_before, one_pos));

    // Tilde fence (`~~~`) and 3-space indented fence block tables; 4-space indented does not.
    let tilde_fenced = "   ~~~\n| A | B |\n| --- | --- |\n| 1 | 2 |\n   ~~~\n";
    assert!(!is_in_markdown_table(
        tilde_fenced,
        tilde_fenced.find('1').unwrap_or(0)
    ));
    let four_sp = "    ```\n| A | B |\n| --- | --- |\n| 1 | 2 |\n";
    assert!(is_in_markdown_table(
        four_sp,
        four_sp.find('1').unwrap_or(0)
    ));
    // Backtick fence whose info string contains a backtick is NOT a valid fence (CommonMark §4.5).
    let bad_info = "```foo`bar\n| A | B |\n| --- | --- |\n| 1 | 2 |\n";
    assert!(is_in_markdown_table(
        bad_info,
        bad_info.find('1').unwrap_or(0)
    ));
}

#[test]
fn crlf_preservation_unclosed_backtick_ragged_empty_unicode_and_limits() {
    // CRLF preservation + accurate selection offsets
    let crlf = "| K | V |\r\n| --- | --- |\r\n| x | y |\r\n";
    let x_pos = crlf.find('x').unwrap_or(0);
    let f = format_markdown_table(crlf, x_pos);
    assert!(f.is_some());
    if let Some(ed) = f {
        let (out, sel) = apply(crlf, &ed);
        assert_eq!(sel, "x");
        assert!(out.contains("\r\n"));
        assert!(!out.replace("\r\n", "").contains('\n'));
    }

    // Unclosed backtick in a cell must not swallow subsequent `|` delimiters.
    let unclosed = "| A | B |\n| --- | --- |\n| `oops | ok |\n";
    let oops_pos = unclosed.find("`oops").unwrap_or(0);
    let nav = table_tab_navigate(unclosed, oops_pos, false);
    assert!(nav.is_some());
    if let Some(ed) = nav {
        let (_, sel) = apply(unclosed, &ed);
        assert_eq!(sel, "ok");
    }

    // Ragged table + header-only table (0 body rows) + BOF/EOF without trailing newline + emoji/CJK
    let header_only = "| 名前 | 😀 |\n| :--- | ---: |";
    let e_ent = table_smart_enter(header_only, 2);
    assert!(e_ent.is_some());
    if let Some(ed) = e_ent {
        let (out, _) = apply(header_only, &ed);
        assert_eq!(out.lines().count(), 3);
    }
    let ragged = "| A | B |\n| --- | --- |\n| 1 | 2 | 3 |";
    let rf = format_markdown_table(ragged, ragged.find('1').unwrap_or(0));
    assert!(rf.is_some());
    if let Some(ed) = rf {
        let (out, sel) = apply(ragged, &ed);
        assert_eq!(sel, "1");
        assert_eq!(out.lines().next().unwrap_or("").matches('|').count(), 4);
    }

    // MAX_TABLE_EDIT_BYTES and MAX_TABLE_COLS caps
    let huge = format!(
        "{}| A | B |\n| --- | --- |\n| 1 | 2 |\n",
        "x\n".repeat(140_000)
    );
    assert!(!is_in_markdown_table(&huge, huge.len() - 4));
    let mut hdr = String::from("|");
    let mut sep = String::from("|");
    for _ in 0..32 {
        hdr.push_str(" H |");
        sep.push_str(" --- |");
    }
    let max_cols_doc = format!("{hdr}\n{sep}\n");
    assert!(table_add_col_right(&max_cols_doc, 2).is_none());
}

#[test]
fn issue_109_format_and_align_table_edits_undo_atomically_in_one_step() {
    use notezero::core::undo::UndoStack;
    let orig = "# Table QA\n\n| a | b |\n|---|---|\n| longer | x |\n";
    let pos = orig.find("longer").unwrap_or(0);

    // Format table (Ctrl+Alt+G) -> single atomic undo restores exact original table
    let mut undo = UndoStack::new(orig.to_string());
    let fmt = format_markdown_table(orig, pos);
    assert!(fmt.is_some());
    if let Some(ed) = fmt {
        assert!(ed.replace_start != ed.replace_end && !ed.replacement.is_empty());
        let (formatted, _) = apply(orig, &ed);
        undo.push(formatted.clone());
        assert_eq!(undo.undo(), Some(orig));
    }

    // Cycle alignment (Ctrl+Alt+A) -> single atomic undo restores exact original table
    let mut undo2 = UndoStack::new(orig.to_string());
    let aligned = table_cycle_col_align(orig, pos);
    assert!(aligned.is_some());
    if let Some(ed) = aligned {
        assert!(ed.replace_start != ed.replace_end && !ed.replacement.is_empty());
        let (next, _) = apply(orig, &ed);
        undo2.push(next);
        assert_eq!(undo2.undo(), Some(orig));
    }
}
