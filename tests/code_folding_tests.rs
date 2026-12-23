use notezero::core::code_fold::{
    detect_fold_regions, project_editable_view, reconcile_projected_edit, FoldKind, FoldState,
};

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

#[test]
fn fold_regression_depth_multiline_string_same_line_crlf_and_reconcile() {
    // 1. Nesting above MAX_FOLD_DEPTH (64) must not prematurely close outer regions.
    let mut deep = String::new();
    for _ in 0..70 {
        deep.push_str("{\n");
    }
    deep.push_str("x\n");
    for _ in 0..70 {
        deep.push_str("}\n");
    }
    let deep_regions = detect_fold_regions(&deep, Some("deep.rs"));
    let outer = deep_regions
        .iter()
        .find(|r| r.start_line == 0)
        .expect("outer region at line 0");
    assert_eq!(outer.end_line, 140);

    // 2. Multi-line double-quoted strings containing braces must not corrupt regions.
    let ml_str = "fn f() {\n    let s = \"line1 {\n    } line2\";\n    let ok = 1;\n}\n";
    let ml_regions = detect_fold_regions(ml_str, Some("ml.rs"));
    assert_eq!(ml_regions.len(), 1);
    assert_eq!((ml_regions[0].start_line, ml_regions[0].end_line), (0, 4));

    // 3. Same-line multiple openers keep the outermost region via finalize_regions dedup.
    let same_line = "fn f() { let a = [\n    1,\n];\n    let b = 2;\n}\n";
    let sl_regions = detect_fold_regions(same_line, Some("same.rs"));
    assert_eq!(sl_regions.len(), 1);
    assert_eq!((sl_regions[0].start_line, sl_regions[0].end_line), (0, 4));

    // 4. CRLF project_visible & render_folded_text strip \r and assert VisibleLine fields,
    //    singular "[1 line]" grammar, and multi-digit "[12 lines]" push_usize formatting.
    let crlf_one = "fn one() {\r\n}\r\n";
    let one_regions = detect_fold_regions(crlf_one, Some("one.rs"));
    let mut st = FoldState::default();
    assert_eq!(st.toggle_at(&one_regions, 5), None); // out-of-range line
    assert_eq!(st.toggle_at(&one_regions, 0), Some(true));
    let vis = st.project_visible(crlf_one, &one_regions);
    assert_eq!(vis.len(), 1);
    assert_eq!(vis[0].source_line, 0);
    assert_eq!(vis[0].folded_hidden, 1);
    let rendered_one = st.render_folded_text(crlf_one, &one_regions);
    assert_eq!(rendered_one, "fn one() { … [1 line]");

    let mut twelve = String::from("fn twelve() {\r\n");
    for _ in 0..11 {
        twelve.push_str("    step();\r\n");
    }
    twelve.push_str("}\r\n");
    let twelve_regions = detect_fold_regions(&twelve, Some("twelve.rs"));
    let mut st12 = FoldState::default();
    st12.fold_all(&twelve_regions);
    let rendered_12 = st12.render_folded_text(&twelve, &twelve_regions);
    assert_eq!(rendered_12, "fn twelve() { … [12 lines]");

    // 5. Partial reconcile_on_edit retention, inside-fold edit survival, and tilde fence.
    let two_fns = "fn a() {\n    x();\n}\nfn b() {\n    y();\n}\n";
    let two_regions = detect_fold_regions(two_fns, Some("two.rs"));
    let mut st2 = FoldState::default();
    st2.fold_all(&two_regions);
    assert_eq!(st2.collapsed_count(), 2);
    // Edit inside fn a() (adds a line) and delete fn b() body: fn a() stays collapsed, fn b() drops.
    let edited_two = "fn a() {\n    x();\n    x2();\n}\nfn b() {}\n";
    let edited_regions = detect_fold_regions(edited_two, Some("two.rs"));
    st2.reconcile_on_edit(&edited_regions);
    assert_eq!(st2.collapsed_count(), 1);
    assert!(st2.is_collapsed(0));
    assert_eq!(st2.hidden_count_at(&edited_regions, 0), Some(3));

    let tilde_md = "# Top\n~~~sh\necho hi\n~~~\n";
    let tilde_regions = detect_fold_regions(tilde_md, Some("doc.md"));
    assert!(tilde_regions
        .iter()
        .any(|r| r.start_line == 1 && r.end_line == 3 && r.kind == FoldKind::Fence));
}

#[test]
fn brace_folding_ignores_js_single_quoted_and_backtick_strings_and_preserves_rust_lifetimes() {
    // Exact Issue #121 repro (JS/TS single-quoted string + backtick template literal with `{`).
    let js = r#"function a() {
  const s = 'hello { world';
  const t = `template { here`;
  return s + t;
}
function b() {
  return 42;
}
"#;
    for file in [
        "app.js", "app.mjs", "app.cjs", "app.jsx", "app.ts", "app.mts", "app.cts", "app.tsx",
    ] {
        let regions = detect_fold_regions(js, Some(file));
        assert_eq!(
            regions.len(),
            2,
            "expected 2 regions for {file}: {regions:?}"
        );
        assert_eq!(
            (regions[0].start_line, regions[0].end_line, regions[0].level),
            (0, 4, 0)
        );
        assert_eq!(
            (regions[1].start_line, regions[1].end_line, regions[1].level),
            (5, 7, 0)
        );
    }

    // Escaped quotes, escaped trailing backslash, comments with quotes, URLs with `//`,
    // and multi-line backtick template literals containing `{` / `}`.
    let ts_multi = r#"export function render() {
  // don't open a string or `template` in comments
  const url = 'https://example.com/{id}\'s';
  const dir = 'C:\\dir\\';
  const raw = `path\\`;
  const tpl = `line1 {
    /* not a comment } */
    line2 \` { still inside
  `;
  return url + dir + raw + tpl;
}
"#;
    let ts_regions = detect_fold_regions(ts_multi, Some("view.ts"));
    assert_eq!(ts_regions.len(), 1);
    assert_eq!(
        (
            ts_regions[0].start_line,
            ts_regions[0].end_line,
            ts_regions[0].level
        ),
        (0, 10, 0)
    );

    // JSX/TSX text-node apostrophes must reset at EOL without swallowing subsequent braces.
    let tsx_src = r#"export function Card() {
  return (
    <p>Don't break folding</p>
  );
}
export function Other() {
  return 1;
}
"#;
    let tsx_regions = detect_fold_regions(tsx_src, Some("Card.tsx"));
    assert_eq!(tsx_regions.len(), 2);
    assert_eq!((tsx_regions[0].start_line, tsx_regions[0].end_line), (0, 4));
    assert_eq!((tsx_regions[1].start_line, tsx_regions[1].end_line), (5, 7));

    // PowerShell backtick escapes (`n) and single-quoted trailing backslashes must not desync.
    let ps1_src = r#"function Test-Fold {
    $msg = "line1`nline2"
    $p = 'C:\dir\'
}
"#;
    let ps1_regions = detect_fold_regions(ps1_src, Some("script.ps1"));
    assert_eq!(ps1_regions.len(), 1);
    assert_eq!((ps1_regions[0].start_line, ps1_regions[0].end_line), (0, 3));

    // Go raw backtick strings do NOT interpret backslash escapes (`\` before closing backtick).
    let go_src = r#"func main() {
    p := `C:\dir\`
    x := 1
}
"#;
    let go_regions = detect_fold_regions(go_src, Some("main.go"));
    assert_eq!(go_regions.len(), 1);
    assert_eq!(
        (
            go_regions[0].start_line,
            go_regions[0].end_line,
            go_regions[0].level
        ),
        (0, 3, 0)
    );

    // Rust lifetimes (`'a`, `'b`) and escaped char literals (`'\''`, `'{'`) stay intact.
    let rs_src = r#"fn pair<'a, 'b>(x: &'a str, y: &'b str) -> &'a str {
    let _ = ('{', '\'');
    x
}
"#;
    let rs_regions = detect_fold_regions(rs_src, Some("lib.rs"));
    assert_eq!(rs_regions.len(), 1);
    assert_eq!(
        (
            rs_regions[0].start_line,
            rs_regions[0].end_line,
            rs_regions[0].level
        ),
        (0, 3, 0)
    );
}

#[test]
fn interactive_fold_projection_maps_visible_and_source_lines_without_placeholder_pollution() {
    let src = "\
// header
fn alpha() {
    let a = 1;
    let b = 2;
}
fn beta() {
    let c = 3;
}
";
    let regions = detect_fold_regions(src, Some("demo.rs"));
    let mut fold = FoldState::default();
    assert_eq!(fold.toggle_at(&regions, 1), Some(true));

    let proj = project_editable_view(src, &regions, &fold);
    assert_eq!(
        proj.text,
        "// header\nfn alpha() {\nfn beta() {\n    let c = 3;\n}\n"
    );
    assert!(
        !proj.text.contains("… ["),
        "editable projection must never inject display placeholders"
    );
    assert_eq!(proj.visible_source_lines, vec![0, 1, 5, 6, 7]);
    assert_eq!(proj.source_line_for_visual(0), Some(0));
    assert_eq!(proj.source_line_for_visual(1), Some(1));
    assert_eq!(proj.source_line_for_visual(2), Some(5));
    assert_eq!(proj.source_line_for_visual(99), None);
    // Hidden lines inside alpha (2, 3, 4) map back to alpha's visual header line (1).
    assert_eq!(proj.visual_line_for_source(2), 1);
    assert_eq!(proj.visual_line_for_source(4), 1);
    assert_eq!(proj.visual_line_for_source(5), 2);
}

#[test]
fn live_collapsed_region_editing_preserves_hidden_lines_and_shifts_folds() {
    let canonical = "\
// top
fn alpha() {
    let secret = 42;
    println!(\"{secret}\");
}
fn beta() {
    let y = 7;
}
";
    let regions = detect_fold_regions(canonical, Some("app.rs"));
    let mut fold = FoldState::default();
    assert_eq!(fold.toggle_at(&regions, 1), Some(true));

    // 1. Insert a new line above collapsed fn alpha() and edit beta() below.
    let edited_vis = "\
// top
// added comment
fn alpha() {
fn beta() {
    let y = 99;
}
";
    let merged = reconcile_projected_edit(canonical, edited_vis, &mut fold, Some("app.rs"));
    let expected = "\
// top
// added comment
fn alpha() {
    let secret = 42;
    println!(\"{secret}\");
}
fn beta() {
    let y = 99;
}
";
    assert_eq!(merged, expected);
    assert!(
        fold.is_collapsed(2),
        "collapsed fold must shift from line 1 to line 2"
    );
    assert!(!fold.is_collapsed(1));

    // 2. Rename collapsed header line in place while keeping hidden body intact.
    let edited_header = "\
// top
// added comment
fn alpha_renamed() {
fn beta() {
    let y = 99;
}
";
    let merged2 = reconcile_projected_edit(&merged, edited_header, &mut fold, Some("app.rs"));
    assert!(merged2.contains("fn alpha_renamed() {\n    let secret = 42;\n"));
    assert!(
        fold.is_collapsed(2),
        "in-place header rename keeps region collapsed"
    );

    // 3. Removing the opening brace on a collapsed header preserves hidden lines and auto-unfolds.
    let broken_header = "\
// top
// added comment
fn alpha_renamed()
fn beta() {
    let y = 99;
}
";
    let merged3 = reconcile_projected_edit(&merged2, broken_header, &mut fold, Some("app.rs"));
    assert!(
        merged3.contains("    let secret = 42;\n    println!(\"{secret}\");\n}"),
        "breaking fold header must never lose hidden lines"
    );
    assert!(
        !fold.is_collapsed(2),
        "broken fold header must auto-unfold cleanly"
    );
}

#[test]
fn live_collapsed_region_editing_handles_header_deletion_and_no_trailing_newline() {
    let canonical = "fn a() {\n    hidden();\n}\nfn b() {\n    ok();\n}";
    let regions = detect_fold_regions(canonical, Some("x.rs"));
    let mut fold = FoldState::default();
    assert_eq!(fold.toggle_at(&regions, 0), Some(true));

    // Delete the collapsed header line in the projected editor -> hidden lines spliced back (no silent loss).
    let edited_vis = "fn b() {\n    ok();\n}";
    let merged = reconcile_projected_edit(canonical, edited_vis, &mut fold, Some("x.rs"));
    assert!(
        merged.contains("    hidden();\n}"),
        "deleting collapsed header must splice hidden lines rather than silently dropping them"
    );
    assert!(fold.is_empty(), "deleted header fold must unfold cleanly");
    assert!(
        !merged.ends_with('\n'),
        "no-trailing-newline documents must stay exact"
    );
}

#[test]
fn brace_folding_handles_nested_js_template_literals_issue_124() {
    let ts_src = "\
function render(x) {
  const s = `outer ${x ? `inner {` : 'ok'} end`;
  return s;
}
function after() {
  return 1;
}
";
    let regions = detect_fold_regions(ts_src, Some("tmpl.ts"));
    assert_eq!(regions.len(), 2, "expected 2 regions, got {regions:?}");
    assert_eq!(
        (regions[0].start_line, regions[0].end_line, regions[0].level),
        (0, 3, 0)
    );
    assert_eq!(
        (regions[1].start_line, regions[1].end_line, regions[1].level),
        (4, 6, 0)
    );

    // Nested object literal inside `${...}` + escaped `\${` + inner template literal
    let nested_obj = "\
function f(a) {
  const msg = `\\${literal { ${fnCall({ k: `deep }` })} tail`;
  return msg;
}
";
    let r2 = detect_fold_regions(nested_obj, Some("app.js"));
    assert_eq!(r2.len(), 1, "expected 1 region, got {r2:?}");
    assert_eq!((r2[0].start_line, r2[0].end_line, r2[0].level), (0, 3, 0));

    // Go raw strings do NOT interpolate `${...}`
    let go_src = "func g() {\n    s := `raw ${`\n    _ = s\n}\n";
    let r3 = detect_fold_regions(go_src, Some("main.go"));
    assert_eq!(
        r3.len(),
        1,
        "Go raw backticks must not enter JS interpolation"
    );
    assert_eq!((r3[0].start_line, r3[0].end_line, r3[0].level), (0, 3, 0));
}
