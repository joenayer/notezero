use notezero::core::code_fold::{detect_fold_regions, FoldKind, FoldState};

#[test]
fn brace_folding_detects_nested_regions_and_ignores_strings_and_comments() {
    let src = "\
fn main() {
    let s = \"not a { brace \\\" }\";
    let c = '{';
    // comment {
    /* multi-line
       { block comment }
    */
    if true {
        let arr = [
            1,
            2,
        ];
        println!(\"{:?}\", arr);
    }
    let single = { 42 };
}
";
    let regions = detect_fold_regions(src, Some("main.rs"));
    assert_eq!(
        regions.len(),
        3,
        "expected fn, if, and array regions: {regions:?}"
    );

    assert_eq!(regions[0].start_line, 0);
    assert_eq!(regions[0].end_line, 15);
    assert_eq!(regions[0].level, 0);
    assert_eq!(regions[0].kind, FoldKind::Brace);

    assert_eq!(regions[1].start_line, 7);
    assert_eq!(regions[1].end_line, 13);
    assert_eq!(regions[1].level, 1);
    assert_eq!(regions[1].kind, FoldKind::Brace);

    assert_eq!(regions[2].start_line, 8);
    assert_eq!(regions[2].end_line, 11);
    assert_eq!(regions[2].level, 2);
    assert_eq!(regions[2].kind, FoldKind::Brace);
}

#[test]
fn indent_folding_handles_python_and_yaml_with_blank_and_comment_lines() {
    let py = "\
def greet(name):
    # a comment inside the function
    if name:
        print(name)

        return True
    return False

class Empty:
    pass
";
    let regions = detect_fold_regions(py, Some("app.py"));
    assert!(
        regions
            .iter()
            .any(|r| r.start_line == 0 && r.end_line == 6 && r.kind == FoldKind::Indent),
        "expected def greet(name) fold 0..=6: {regions:?}"
    );
    assert!(
        regions
            .iter()
            .any(|r| r.start_line == 2 && r.end_line == 5 && r.kind == FoldKind::Indent),
        "expected if name fold 2..=5: {regions:?}"
    );
    assert!(
        regions
            .iter()
            .any(|r| r.start_line == 8 && r.end_line == 9 && r.kind == FoldKind::Indent),
        "expected class Empty fold 8..=9: {regions:?}"
    );

    let yml = "\
server:
  host: localhost
  ports:
    - 8080
    - 8443
logging:
  level: info
";
    let yml_regions = detect_fold_regions(yml, Some("config.yaml"));
    assert!(yml_regions
        .iter()
        .any(|r| r.start_line == 0 && r.end_line == 4));
    assert!(yml_regions
        .iter()
        .any(|r| r.start_line == 2 && r.end_line == 4));
    assert!(yml_regions
        .iter()
        .any(|r| r.start_line == 5 && r.end_line == 6));
}

#[test]
fn markdown_folding_detects_headings_and_fences_without_false_heading_inside_fence() {
    let md = "\
# Title
Intro line

## Section A
```python
# Not a markdown heading
def x():
    return 1
```
After code

## Section B
Final line
";
    let regions = detect_fold_regions(md, Some("README.md"));
    assert!(
        regions
            .iter()
            .any(|r| r.start_line == 0 && r.end_line == 12 && r.kind == FoldKind::Heading),
        "expected # Title fold 0..=12: {regions:?}"
    );
    assert!(
        regions
            .iter()
            .any(|r| r.start_line == 3 && r.end_line == 9 && r.kind == FoldKind::Heading),
        "expected ## Section A fold 3..=9: {regions:?}"
    );
    assert!(
        regions
            .iter()
            .any(|r| r.start_line == 4 && r.end_line == 8 && r.kind == FoldKind::Fence),
        "expected fenced code block fold 4..=8: {regions:?}"
    );
    assert!(
        !regions.iter().any(|r| r.start_line == 5),
        "# comment inside code fence must not be treated as a heading: {regions:?}"
    );
    assert!(
        regions
            .iter()
            .any(|r| r.start_line == 11 && r.end_line == 12 && r.kind == FoldKind::Heading),
        "expected ## Section B fold 11..=12: {regions:?}"
    );
}

#[test]
fn fold_state_toggle_enclosing_fold_all_level_projection_and_reconcile() {
    let src = "\
fn outer() {
    if ok {
        work();
    }
    done();
}
";
    let regions = detect_fold_regions(src, Some("lib.rs"));
    let mut state = FoldState::default();

    // Toggling from inside `if ok` body (line 2) collapses innermost enclosing region (line 1)
    assert_eq!(state.toggle_at(&regions, 2), Some(true));
    assert!(state.is_collapsed(1));
    assert!(!state.is_line_hidden(&regions, 1));
    assert!(state.is_line_hidden(&regions, 2));
    assert!(state.is_line_hidden(&regions, 3));
    assert!(!state.is_line_hidden(&regions, 4));
    assert_eq!(state.hidden_count_at(&regions, 1), Some(2));

    let rendered = state.render_folded_text(src, &regions);
    assert!(rendered.contains("if ok { … [2 lines]"), "got:\n{rendered}");
    assert!(!rendered.contains("work();"));
    assert!(rendered.contains("done();"));

    // Toggle again on header expands it
    assert_eq!(state.toggle_at(&regions, 1), Some(false));
    assert!(!state.is_line_hidden(&regions, 2));

    // Fold level 1 only collapses inner `if`
    state.fold_level(&regions, 1);
    assert!(!state.is_collapsed(0));
    assert!(state.is_collapsed(1));

    // Fold all collapses both
    state.fold_all(&regions);
    assert!(state.is_collapsed(0));
    assert!(state.is_collapsed(1));
    assert_eq!(state.project_visible(src, &regions).len(), 1);

    // Unfold all restores everything
    state.unfold_all();
    assert_eq!(state.project_visible(src, &regions).len(), 6);

    // Reconcile drops stale start lines after an edit
    state.fold_all(&regions);
    let edited = "fn outer() {}\n";
    let edited_regions = detect_fold_regions(edited, Some("lib.rs"));
    state.reconcile_on_edit(&edited_regions);
    assert_eq!(state.collapsed_count(), 0);
}

#[test]
fn fold_handles_empty_crlf_unclosed_and_unicode_safely() {
    assert!(detect_fold_regions("", Some("a.rs")).is_empty());

    let crlf = "fn f() {\r\n    let s = \"héllo 🚀\";\r\n}\r\n";
    let regions = detect_fold_regions(crlf, Some("a.rs"));
    assert_eq!(regions.len(), 1);
    assert_eq!((regions[0].start_line, regions[0].end_line), (0, 2));

    let unclosed = "fn broken() {\n    let x = 1;\n";
    assert!(detect_fold_regions(unclosed, Some("a.rs")).is_empty());

    let unclosed_fence = "# H1\n```rs\nfn a() {}\n";
    let md_regions = detect_fold_regions(unclosed_fence, Some("doc.md"));
    assert!(md_regions
        .iter()
        .any(|r| r.start_line == 0 && r.kind == FoldKind::Heading));
}
