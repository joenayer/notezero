use notezero::core::inline_diff::{compute_inline_diff_pair, pair_hunk_lines, InlineDiffSpan};

#[test]
fn inline_diff_highlights_changed_word_tokens_precisely() {
    let old = "let count = 42;";
    let new = "let count = 99;";
    let (old_spans, new_spans) = compute_inline_diff_pair(old, new);

    let old_emph: String = old_spans
        .iter()
        .filter(|s| s.emphasized)
        .map(|s| &old[s.start..s.end])
        .collect();
    let new_emph: String = new_spans
        .iter()
        .filter(|s| s.emphasized)
        .map(|s| &new[s.start..s.end])
        .collect();

    assert_eq!(old_emph, "42");
    assert_eq!(new_emph, "99");
    // Coalesced unchanged prefix must not be emphasized.
    assert!(old_spans
        .iter()
        .any(|s| !s.emphasized && &old[s.start..s.end] == "let count = "));
    assert!(new_spans
        .iter()
        .any(|s| !s.emphasized && &new[s.start..s.end] == "let count = "));
}

#[test]
fn inline_diff_handles_unicode_and_long_lines_without_panic() {
    let old = format!("{}café alpha{}", "a ".repeat(400), " z".repeat(50));
    let new = format!("{}café beta{}", "a ".repeat(400), " z".repeat(50));
    let (old_spans, new_spans) = compute_inline_diff_pair(&old, &new);

    assert!(!old_spans.is_empty());
    assert!(!new_spans.is_empty());
    for InlineDiffSpan { start, end, .. } in &old_spans {
        assert!(old.is_char_boundary(*start) && old.is_char_boundary(*end));
    }
    for InlineDiffSpan { start, end, .. } in &new_spans {
        assert!(new.is_char_boundary(*start) && new.is_char_boundary(*end));
    }
    assert!(old_spans.iter().any(|s| s.emphasized));
    assert!(new_spans.iter().any(|s| s.emphasized));
}

#[test]
fn pair_hunk_lines_pairs_homologous_lines_and_skips_unrelated() {
    let removed = vec!["-fn foo(x: i32) -> i32 {", "-completely_different_xyz_123"];
    let added = vec!["+fn foo(x: u64) -> u64 {", "+brand_new_unrelated_line_999"];
    let pairs = pair_hunk_lines(&removed, &added);

    assert_eq!(pairs.len(), 1);
    assert_eq!(pairs[0].removed_idx, 0);
    assert_eq!(pairs[0].added_idx, 0);
    assert!(pairs[0].removed_spans.iter().any(|s| s.emphasized));
    assert!(pairs[0].added_spans.iter().any(|s| s.emphasized));
}
