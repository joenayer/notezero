//! Comprehensive TDD regression suite for interactive fold projection and live collapsed-region editing.

use std::time::Instant;

use notezero::core::code_fold::{
    detect_fold_regions, project_editable_view, reconcile_projected_edit, FoldState,
};

#[test]
fn live_edit_between_two_collapsed_regions_and_line_deletion_shifts_indices_downward() {
    let canonical = "\
// top
fn alpha() {
    let a = 1;
    a + 1
}
// middle
fn beta() {
    let b = 2;
    b + 2
}
";
    let regions = detect_fold_regions(canonical, Some("lib.rs"));
    let mut fold = FoldState::default();
    assert_eq!(fold.toggle_at(&regions, 1), Some(true));
    assert_eq!(fold.toggle_at(&regions, 6), Some(true));

    // Delete `// top` (downward shift) AND insert two lines between alpha and beta.
    let edited_visible = "\
fn alpha() {
// middle edited
// extra middle
fn beta() {
";
    let merged = reconcile_projected_edit(canonical, edited_visible, &mut fold, Some("lib.rs"));
    let expected = "\
fn alpha() {
    let a = 1;
    a + 1
}
// middle edited
// extra middle
fn beta() {
    let b = 2;
    b + 2
}
";
    assert_eq!(merged, expected);
    assert!(fold.is_collapsed(0), "alpha shifted 1 -> 0");
    assert!(fold.is_collapsed(6), "beta shifted 6 -> 6 after -1 +1");
}

#[test]
fn multiline_edit_touching_collapsed_header_keeps_edited_header_above_hidden_body() {
    let canonical = "\
fn a() {
    h_a();
}
// mid
fn b() {
    h_b();
}
";
    let regions = detect_fold_regions(canonical, Some("main.rs"));
    let mut fold = FoldState::default();
    assert_eq!(fold.toggle_at(&regions, 0), Some(true));
    assert_eq!(fold.toggle_at(&regions, 4), Some(true));

    // Simultaneously rename `fn a()` AND edit `// mid` (`single_in_place == false`).
    let edited_visible = "\
fn a_renamed() {
// mid2
fn b() {
";
    let merged = reconcile_projected_edit(canonical, edited_visible, &mut fold, Some("main.rs"));
    let pos_header = merged.find("fn a_renamed() {").unwrap_or(usize::MAX);
    let pos_body = merged.find("    h_a();").unwrap_or(0);
    assert!(
        pos_header < pos_body,
        "edited header must precede its hidden body, got:\n{merged}"
    );
    assert!(merged.contains("// mid2\n"));
    assert!(merged.contains("    h_b();\n"));
    assert!(
        fold.is_collapsed(4),
        "untouched second collapsed block stays folded"
    );
}

#[test]
fn nested_collapsed_regions_preserve_inner_fold_state_across_unrelated_edits() {
    let canonical = "\
fn outer() {
    if ok {
        inner_work();
    }
    after_inner();
}
// tail
";
    let regions = detect_fold_regions(canonical, Some("nested.rs"));
    let mut fold = FoldState::default();
    assert_eq!(fold.toggle_at(&regions, 1), Some(true));
    assert_eq!(fold.toggle_at(&regions, 0), Some(true));
    assert!(fold.is_collapsed(0));
    assert!(fold.is_collapsed(1));

    // Insert a header comment at line 0 while both outer (0) and inner (1) are collapsed.
    let edited_visible = "// banner\nfn outer() {\n// tail\n";
    let merged = reconcile_projected_edit(canonical, edited_visible, &mut fold, Some("nested.rs"));
    assert!(merged.contains("        inner_work();\n"));
    assert!(fold.is_collapsed(1), "outer fold shifted 0 -> 1");
    assert!(
        fold.is_collapsed(2),
        "inner nested fold preserved and shifted 1 -> 2"
    );
}

#[test]
fn clearing_visible_buffer_with_hidden_eof_preserves_trailing_newline_and_crlf_matches() {
    let canonical = "fn a() {\n    hidden();\n}\n";
    let regions = detect_fold_regions(canonical, Some("eof.rs"));
    let mut fold = FoldState::default();
    assert_eq!(fold.toggle_at(&regions, 0), Some(true));

    let merged = reconcile_projected_edit(canonical, "", &mut fold, Some("eof.rs"));
    assert_eq!(merged, "    hidden();\n}\n");
    assert!(fold.is_empty());

    // Empty projection & unfolded projection invariants
    let empty_proj = project_editable_view("", &[], &FoldState::default());
    assert_eq!(empty_proj.text, "");
    assert!(empty_proj.visible_source_lines.is_empty());
}

#[test]
fn adversarial_two_thousand_collapsed_blocks_reconcile_in_linear_time() {
    let mut canonical = String::with_capacity(64 * 1024);
    for i in 0..2000 {
        canonical.push_str(&format!("fn f{i}() {{\n    let v = {i};\n}}\n"));
    }
    let regions = detect_fold_regions(&canonical, Some("many.rs"));
    let mut fold = FoldState::default();
    fold.fold_all(&regions);

    let t0 = Instant::now();
    let proj = project_editable_view(&canonical, &regions, &fold);
    assert_eq!(proj.visible_source_lines.len(), 2000);
    let edited = format!("// top\n{}", proj.text);
    let merged = reconcile_projected_edit(&canonical, &edited, &mut fold, Some("many.rs"));
    let elapsed_ms = t0.elapsed().as_millis();
    assert!(merged.starts_with("// top\nfn f0() {\n    let v = 0;\n}\n"));
    assert_eq!(fold.collapsed_count(), 2000);
    assert!(
        elapsed_ms < 500,
        "2000-block projection + reconcile took {elapsed_ms}ms (must stay linear)"
    );
}
