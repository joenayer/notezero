use super::*;
use notezero::core::code_fold::FoldState;
use notezero::core::settings::ThemeMode;

const TWO_FN_SRC: &str =
    "fn alpha() {\n    let x = 1;\n    let y = 2;\n}\nfn beta() {\n    let z = 3;\n}\n";

#[test]
fn linux_fold_gutter_lossless_projection_and_reconcile() {
    let src = "fn a() {\n    let x = 1;\n    let y = 2;\n}\nfn b() {\n    let z = 3;\n}\n";
    let regions = tab_fold_regions(src, Some("demo.rs"));
    assert_eq!(regions.len(), 2);
    let mut fold = FoldState::default();
    assert_eq!(fold.toggle_at(&regions, regions[0].start_line), Some(true));
    let proj = project_editable_view(src, &regions, &fold);
    assert!(proj.text.contains("fn a() {"));
    assert!(!proj.text.contains("let x = 1;"));
    let edited = proj.text.replace("let z = 3;", "let z = 99;");
    let merged = reconcile_projected_edit(src, &edited, &mut fold, Some("demo.rs"));
    assert!(merged.contains("let x = 1;"));
    assert!(merged.contains("let y = 2;"));
    assert!(merged.contains("let z = 99;"));
}

#[test]
fn linux_gutter_palette_rgb_stays_in_unit_range() {
    for mode in [ThemeMode::Dark, ThemeMode::Light, ThemeMode::Paper] {
        let pal = SemanticPalette::for_theme(mode, true);
        let (r, g, b) = rgb_to_cairo(pal.accent);
        assert!((0.0..=1.0).contains(&r));
        assert!((0.0..=1.0).contains(&g));
        assert!((0.0..=1.0).contains(&b));
    }
}

#[test]
fn linux_fold_auto_unfold_reprojects_without_data_loss() {
    // Exact #198 repro: commenting out folded `fn alpha() {` auto-unfolds & reprojects.
    let mut full = TWO_FN_SRC.to_owned();
    let mut fold = FoldState::default();
    let regions = tab_fold_regions(&full, Some("fold_test.rs"));
    assert_eq!(fold.toggle_at(&regions, 0), Some(true));
    let mut visible = project_editable_view(&full, &regions, &fold).text;
    assert_eq!(visible, "fn alpha() {\nfn beta() {\n    let z = 3;\n}\n");

    // Type first '/' -> still a valid fold header; no reproject needed.
    visible = format!("/{visible}");
    let r1 = reconcile_fold_projection(&mut full, &mut fold, Some("fold_test.rs"), &visible);
    assert_eq!(r1.reprojected_visible, None);
    assert_eq!(fold.collapsed_lines(), &[0]);

    // Type second '/' -> `//fn alpha() {` auto-unfolds; must request buffer reprojection!
    visible = format!("/{visible}");
    let r2 = reconcile_fold_projection(&mut full, &mut fold, Some("fold_test.rs"), &visible);
    let expected_unfolded =
        "//fn alpha() {\n    let x = 1;\n    let y = 2;\n}\nfn beta() {\n    let z = 3;\n}\n";
    assert_eq!(r2.reprojected_visible.as_deref(), Some(expected_unfolded));
    assert!(fold.collapsed_lines().is_empty());
    assert_eq!(
        map_caret_offset_after_reproject(&visible, expected_unfolded, 2),
        2
    );

    // Next keystrokes (" top") into the reprojected buffer preserve all folded lines.
    let next_visible = format!("// top{}", &expected_unfolded[2..]);
    let r3 = reconcile_fold_projection(&mut full, &mut fold, Some("fold_test.rs"), &next_visible);
    assert_eq!(r3.reprojected_visible, None);
    assert_eq!(
        r3.full_text,
        "// topfn alpha() {\n    let x = 1;\n    let y = 2;\n}\nfn beta() {\n    let z = 3;\n}\n"
    );
}

#[test]
fn linux_fold_auto_unfold_brace_delete_and_whole_header_delete() {
    // 1. Deleting `{` from a folded header auto-unfolds with exact full_text & caret.
    let mut full = TWO_FN_SRC.to_owned();
    let mut fold = FoldState::default();
    let regions = tab_fold_regions(&full, Some("fold_test.rs"));
    assert_eq!(fold.toggle_at(&regions, 0), Some(true));
    let vis_del = project_editable_view(&full, &regions, &fold).text.replacen(
        "fn alpha() {",
        "fn alpha()",
        1,
    );
    let r_del = reconcile_fold_projection(&mut full, &mut fold, Some("fold_test.rs"), &vis_del);
    let expected =
        "fn alpha()\n    let x = 1;\n    let y = 2;\n}\nfn beta() {\n    let z = 3;\n}\n";
    assert_eq!(r_del.reprojected_visible.as_deref(), Some(expected));
    assert_eq!(r_del.full_text, expected);
    assert!(fold.collapsed_lines().is_empty());
    assert_eq!(map_caret_offset_after_reproject(&vis_del, expected, 10), 10);

    // 2. Deleting the entire folded header line (including its '\n') restores hidden body lines.
    let mut full_hdr = TWO_FN_SRC.to_owned();
    let mut fold_hdr = FoldState::default();
    assert_eq!(fold_hdr.toggle_at(&regions, 0), Some(true));
    let vis_hdr = project_editable_view(&full_hdr, &regions, &fold_hdr)
        .text
        .replacen("fn alpha() {\n", "", 1);
    let r_hdr =
        reconcile_fold_projection(&mut full_hdr, &mut fold_hdr, Some("fold_test.rs"), &vis_hdr);
    let expected_hdr = "    let x = 1;\n    let y = 2;\n}\nfn beta() {\n    let z = 3;\n}\n";
    assert_eq!(r_hdr.reprojected_visible.as_deref(), Some(expected_hdr));
    assert_eq!(r_hdr.full_text, expected_hdr);
    assert!(fold_hdr.collapsed_lines().is_empty());
}

#[test]
fn linux_fold_auto_unfold_dual_folds_newline_shift_and_unfolded_edit() {
    let regions = tab_fold_regions(TWO_FN_SRC, Some("fold_test.rs"));

    // 1. Two folded regions: commenting out alpha unfolds alpha while keeping beta folded at line 4.
    let mut full = TWO_FN_SRC.to_owned();
    let mut fold = FoldState::default();
    assert_eq!(fold.toggle_at(&regions, 0), Some(true));
    assert_eq!(fold.toggle_at(&regions, 4), Some(true));
    let vis = project_editable_view(&full, &regions, &fold).text;
    assert_eq!(vis, "fn alpha() {\nfn beta() {\n");
    let edited = format!("//{vis}");
    let r_dual = reconcile_fold_projection(&mut full, &mut fold, Some("fold_test.rs"), &edited);
    let expected_vis = "//fn alpha() {\n    let x = 1;\n    let y = 2;\n}\nfn beta() {\n";
    let expected_full =
        "//fn alpha() {\n    let x = 1;\n    let y = 2;\n}\nfn beta() {\n    let z = 3;\n}\n";
    assert_eq!(r_dual.reprojected_visible.as_deref(), Some(expected_vis));
    assert_eq!(r_dual.full_text, expected_full);
    assert_eq!(fold.collapsed_lines(), &[4]);

    // 2. Subsequent edit + newline insert above still-folded beta shifts beta to line 5 with no reload.
    let edited_next = format!("// ok\n{}", &expected_vis[2..]);
    let r_shift =
        reconcile_fold_projection(&mut full, &mut fold, Some("fold_test.rs"), &edited_next);
    assert_eq!(r_shift.reprojected_visible, None);
    assert_eq!(fold.collapsed_lines(), &[5]);
    assert_eq!(
        r_shift.full_text,
        "// ok\nfn alpha() {\n    let x = 1;\n    let y = 2;\n}\nfn beta() {\n    let z = 3;\n}\n"
    );

    // 3. Non-breaking edit on an unfolded line while alpha is folded needs no reproject & keeps [0].
    let mut full3 = TWO_FN_SRC.to_owned();
    let mut fold3 = FoldState::default();
    assert_eq!(fold3.toggle_at(&regions, 0), Some(true));
    let vis3 = project_editable_view(&full3, &regions, &fold3)
        .text
        .replace("let z = 3;", "let z = 42;");
    let r_unfolded = reconcile_fold_projection(&mut full3, &mut fold3, Some("fold_test.rs"), &vis3);
    assert_eq!(r_unfolded.reprojected_visible, None);
    assert_eq!(fold3.collapsed_lines(), &[0]);
    assert_eq!(
        r_unfolded.full_text,
        "fn alpha() {\n    let x = 1;\n    let y = 2;\n}\nfn beta() {\n    let z = 42;\n}\n"
    );
}

#[test]
fn linux_fold_auto_unfold_nested_and_eof_without_trailing_newline() {
    // 1. Nested fold: inner folded, outer folded; commenting out outer unfolds outer while
    //    reprojecting and preserving inner folded body cleanly.
    let nested =
        "fn outer() {\n    if true {\n        let inner = 1;\n    }\n    let tail = 2;\n}\n";
    let mut full = nested.to_owned();
    let mut fold = FoldState::default();
    let regions = tab_fold_regions(&full, Some("nested.rs"));
    assert_eq!(fold.toggle_at(&regions, 1), Some(true));
    assert_eq!(fold.toggle_at(&regions, 0), Some(true));
    let vis = project_editable_view(&full, &regions, &fold).text;
    assert_eq!(vis, "fn outer() {\n");
    let edited = format!("//{vis}");
    let r = reconcile_fold_projection(&mut full, &mut fold, Some("nested.rs"), &edited);
    let expected_vis = "//fn outer() {\n    if true {\n    let tail = 2;\n}\n";
    assert_eq!(r.reprojected_visible.as_deref(), Some(expected_vis));
    assert_eq!(fold.collapsed_lines(), &[1]);
    assert_eq!(
        r.full_text,
        "//fn outer() {\n    if true {\n        let inner = 1;\n    }\n    let tail = 2;\n}\n"
    );

    // 2. Folded region at EOF without a trailing '\n'.
    let no_nl = "fn eof_fn() {\n    let a = 1;\n}";
    let mut full_eof = no_nl.to_owned();
    let mut fold_eof = FoldState::default();
    let eof_regions = tab_fold_regions(&full_eof, Some("eof.rs"));
    assert_eq!(fold_eof.toggle_at(&eof_regions, 0), Some(true));
    let vis_eof = project_editable_view(&full_eof, &eof_regions, &fold_eof).text;
    assert_eq!(vis_eof, "fn eof_fn() {");
    let edited_eof = format!("//{vis_eof}");
    let r_eof =
        reconcile_fold_projection(&mut full_eof, &mut fold_eof, Some("eof.rs"), &edited_eof);
    let expected_eof = "//fn eof_fn() {\n    let a = 1;\n}";
    assert_eq!(r_eof.reprojected_visible.as_deref(), Some(expected_eof));
    assert_eq!(r_eof.full_text, expected_eof);
    assert!(fold_eof.collapsed_lines().is_empty());
}

#[test]
fn linux_fold_caret_mapping_edges_utf8_boundary_non_identical_and_shrink() {
    // 1. Identical prefix insertion with UTF-8 multibyte chars + exact post-header boundary (7).
    let before = "café 🚀\nfn beta() {\n";
    let after = "café 🚀\n    let x = 1;\nfn beta() {\n";
    assert_eq!(map_caret_offset_after_reproject(before, after, 6), 6);
    assert_eq!(map_caret_offset_after_reproject(before, after, 7), 7);
    assert_eq!(
        map_caret_offset_after_reproject(before, after, 8),
        8 + "    let x = 1;\n".chars().count()
    );
    assert_eq!(
        map_caret_offset_after_reproject(before, after, before.chars().count()),
        after.chars().count()
    );
    assert_eq!(
        map_caret_offset_after_reproject(before, after, 999),
        after.chars().count()
    );

    // 2. Non-identical prefix (divergence at offset 0) preserves tail distance from EOF.
    assert_eq!(
        map_caret_offset_after_reproject("abc\nend", "xyz\nmid\nend", 5),
        9
    );

    // 3. Shrinking reprojection saturates cleanly without underflow.
    assert_eq!(map_caret_offset_after_reproject("abcdef", "xy", 1), 0);
    assert_eq!(map_caret_offset_after_reproject("abcdef", "xy", 6), 2);

    // 4. Empty strings.
    assert_eq!(map_caret_offset_after_reproject("", "", 0), 0);
}
