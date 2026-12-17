use notezero::core::reader::{extract_outline, parse_document, DocBlock, DocFormat};
use notezero::core::reader_cache::IncrementalReaderCache;

fn make_large_markdown(sections: usize) -> String {
    let mut out = String::with_capacity(sections * 220);
    for i in 1..=sections {
        out.push_str(&format!("## Section {i}\n\n"));
        out.push_str(&format!(
            "Paragraph line A for section {i} with **bold** and `code_{i}` and [docs][ref-docs].\n"
        ));
        out.push_str(&format!(
            "Paragraph line B for section {i} with *italic* and ~~old~~ text.\n\n"
        ));
        out.push_str("- item one\n- [x] item two\n\n");
    }
    out.push_str("[ref-docs]: https://notezero.dev/docs\n");
    out
}

#[test]
fn single_line_edit_in_10k_line_doc_reuses_95_percent_and_matches_full_parse() {
    // 1,250 sections * 8 lines = 10,000+ lines
    let doc_a = make_large_markdown(1250);
    let mut cache = IncrementalReaderCache::new();

    let cold = cache.parse_document(&doc_a, Some("big.md"));
    let full_a = parse_document(&doc_a, Some("big.md"));
    assert_eq!(cold, full_a, "cold incremental parse must match full parse");
    assert!(cache.stats().chunks_total >= 100);
    assert_eq!(cache.stats().chunks_reused, 0);

    // Edit one line near the middle of the 10,000-line document
    let doc_b = doc_a.replacen(
        "Paragraph line A for section 625",
        "Paragraph line A EDITED for section 625",
        1,
    );
    let warm = cache.parse_document(&doc_b, Some("big.md"));
    let full_b = parse_document(&doc_b, Some("big.md"));
    assert_eq!(
        warm, full_b,
        "warm incremental parse must match full parse identically"
    );

    let st = cache.stats();
    assert!(
        st.chunks_reparsed <= 2,
        "expected <= 2 reparsed chunks on single-line edit, got {}",
        st.chunks_reparsed
    );
    let reuse_pct = (st.chunks_reused * 100) / st.chunks_total.max(1);
    assert!(
        reuse_pct >= 95,
        "expected >= 95% chunk reuse, got {reuse_pct}% ({}/{})",
        st.chunks_reused,
        st.chunks_total
    );
}

#[test]
fn line_insertion_shifts_downstream_source_lines_and_outline_accurately() {
    let base = make_large_markdown(60);
    let mut cache = IncrementalReaderCache::new();
    let _ = cache.parse_document(&base, Some("notes.md"));

    // Insert 5 blank lines near the top
    let inserted = base.replacen("## Section 5\n\n", "\n\n\n\n\n## Section 5\n\n", 1);
    let inc = cache.parse_document(&inserted, Some("notes.md"));
    let full = parse_document(&inserted, Some("notes.md"));
    assert_eq!(inc, full);
    assert_eq!(extract_outline(&inc), extract_outline(&full));
    assert!(cache.stats().chunks_reused > 0);
}

#[test]
fn fence_parity_flip_invalidates_downstream_chunks_cleanly() {
    let mut doc = make_large_markdown(40);
    let mut cache = IncrementalReaderCache::new();
    assert_eq!(
        cache.parse_document(&doc, Some("fence.md")),
        parse_document(&doc, Some("fence.md"))
    );

    // Open an unclosed fenced code block mid-document
    doc = doc.replacen("## Section 10\n", "```rust\n## Section 10\n", 1);
    assert_eq!(
        cache.parse_document(&doc, Some("fence.md")),
        parse_document(&doc, Some("fence.md"))
    );

    // Close it two sections later
    doc = doc.replacen("## Section 12\n", "```\n\n## Section 12\n", 1);
    assert_eq!(
        cache.parse_document(&doc, Some("fence.md")),
        parse_document(&doc, Some("fence.md"))
    );
}

#[test]
fn reference_link_definition_edit_triggers_global_invalidation() {
    let base = make_large_markdown(40);
    let mut cache = IncrementalReaderCache::new();
    let first = cache.parse_document(&base, Some("refs.md"));
    assert_eq!(first, parse_document(&base, Some("refs.md")));

    let updated = base.replace(
        "[ref-docs]: https://notezero.dev/docs",
        "[ref-docs]: https://example.org/new-docs",
    );
    let second = cache.parse_document(&updated, Some("refs.md"));
    let full = parse_document(&updated, Some("refs.md"));
    assert_eq!(second, full);
    assert_eq!(cache.stats().full_invalidations, 1);

    // Verify the updated URL propagated all the way to Section 1
    let found_new_url = second.blocks.iter().any(|b| match b {
        DocBlock::Paragraph { spans, .. } => spans
            .iter()
            .any(|s| s.style.link.as_deref() == Some("https://example.org/new-docs")),
        _ => false,
    });
    assert!(found_new_url);
}

#[test]
fn frontmatter_toggle_and_edit_preserves_line_bias_and_blocks() {
    let body = make_large_markdown(30);
    let with_fm = format!("---\ntitle: Alpha\nauthor: NoteZero\n---\n\n{body}");
    let mut cache = IncrementalReaderCache::new();

    assert_eq!(
        cache.parse_document(&with_fm, Some("fm.md")),
        parse_document(&with_fm, Some("fm.md"))
    );

    // Edit frontmatter value
    let edited_fm = with_fm.replace("title: Alpha", "title: Beta");
    assert_eq!(
        cache.parse_document(&edited_fm, Some("fm.md")),
        parse_document(&edited_fm, Some("fm.md"))
    );
    assert_eq!(cache.stats().full_invalidations, 1);

    // Remove frontmatter completely
    assert_eq!(
        cache.parse_document(&body, Some("fm.md")),
        parse_document(&body, Some("fm.md"))
    );
    assert_eq!(cache.stats().full_invalidations, 2);
}

#[test]
fn setext_tables_math_alerts_and_loose_lists_match_full_parse() {
    let complex = concat!(
        "Setext Title\n",
        "============\n\n",
        "> [!WARNING]\n",
        "> Important alert body\n\n",
        "| Col A | Col B |\n",
        "| :--- | ---: |\n",
        "| 1 | 2 |\n\n",
        "$$\n",
        "\\alpha + \\beta = \\gamma\n",
        "$$\n\n",
        "- loose item 1\n\n",
        "- loose item 2\n\n",
        "Subheading\n",
        "----------\n\n",
        "Final paragraph with `inline` and https://example.com\n"
    );
    let mut cache = IncrementalReaderCache::new();
    let inc = cache.parse_document(complex, Some("complex.md"));
    let full = parse_document(complex, Some("complex.md"));
    assert_eq!(inc, full);

    let edited = complex.replace("Important alert body", "Updated alert body");
    assert_eq!(
        cache.parse_document(&edited, Some("complex.md")),
        parse_document(&edited, Some("complex.md"))
    );
}

#[test]
fn non_markdown_formats_pass_through_cleanly() {
    let mut cache = IncrementalReaderCache::new();
    let json = r#"{"ok": true, "count": 42}"#;
    let doc = cache.parse_document(json, Some("data.json"));
    assert_eq!(doc.format, DocFormat::Json);
    assert_eq!(doc, parse_document(json, Some("data.json")));
    assert_eq!(cache.stats().chunks_total, 0);
}

#[test]
fn indented_fences_unclosed_math_crlf_and_gfm_tables_match_full_parse() {
    let tricky = concat!(
        "   ```rust\r\n",
        "   $$\r\n",
        "   let x = 1;\r\n",
        "   ```\r\n\r\n",
        "Unclosed math block:\r\n",
        "$$\r\n",
        "x + y = z\r\n\r\n",
        "## After Unclosed Math\r\n\r\n",
        "| Expr | Notes |\r\n",
        "| --- | --- |\r\n",
        "| `a | b` | escaped \\| |\r\n\r\n",
        "Setext Heading\r\n",
        "---\r\n\r\n",
        "[multi]:\r\n",
        "  https://example.org/multiline\r\n\r\n",
        "See [multi] link.\r\n",
    );
    let mut cache = IncrementalReaderCache::new();
    let inc = cache.parse_document(tricky, Some("tricky.md"));
    let full = parse_document(tricky, Some("tricky.md"));
    assert_eq!(inc, full);

    // Table must preserve `a | b` inside a single cell and NOT split on the pipe in code span.
    let table = full.blocks.iter().find_map(|b| match b {
        DocBlock::Table { rows, .. } => Some(rows),
        _ => None,
    });
    assert!(table.is_some(), "expected parsed GFM table");
    let rows = table.unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].len(), 2);
    let cell0: String = rows[0][0].iter().map(|s| s.text.as_str()).collect();
    let cell1: String = rows[0][1].iter().map(|s| s.text.as_str()).collect();
    assert_eq!(cell0, "a | b");
    assert!(rows[0][0].iter().any(|s| s.style.code));
    assert!(cell1.contains('|'));

    // Setext `---` without `|` must parse as a Heading, NOT a Table.
    let has_setext = full.blocks.iter().any(|b| {
        matches!(b, DocBlock::Heading { level: 2, spans, .. }
            if spans.iter().any(|s| s.text.contains("Setext Heading")))
    });
    assert!(has_setext, "Setext --- should remain Heading level 2");

    // Multi-line link definition must resolve on [multi].
    let has_multiline_link = full.blocks.iter().any(|b| match b {
        DocBlock::Paragraph { spans, .. } => spans
            .iter()
            .any(|s| s.style.link.as_deref() == Some("https://example.org/multiline")),
        _ => false,
    });
    assert!(
        has_multiline_link,
        "multi-line link definition must resolve"
    );
}

#[test]
fn markdown_footnotes_and_nested_html_lists_equivalence() {
    use notezero::core::reader_html::{export_html, format_cf_html};

    let md = concat!(
        "# Spec[^1]\n\n",
        "1. First item\n",
        "   - Nested bullet\n",
        "2. Second item\n\n",
        "[^1]: Footnote with **bold** and `code`.\n",
        "  Continued line.\n",
    );
    let mut cache = IncrementalReaderCache::new();
    let inc = cache.parse_document(md, Some("spec.md"));
    let full = parse_document(md, Some("spec.md"));
    assert_eq!(
        inc, full,
        "incremental cache must match full parse on footnotes"
    );

    // Inline [^1] becomes a safe #fn-1 link span.
    let has_fn_ref = full.blocks.iter().any(|b| match b {
        DocBlock::Heading { spans, .. } => spans.iter().any(|s| {
            s.text == "[1]" && s.style.link.as_deref() == Some("#fn-1") && s.style.link_safe
        }),
        _ => false,
    });
    assert!(has_fn_ref, "expected parsed [^1] footnote reference span");

    // Footnote definition rendered at bottom after a ThematicBreak.
    assert!(
        full.blocks
            .iter()
            .any(|b| matches!(b, DocBlock::ThematicBreak)),
        "expected ThematicBreak before footnotes section"
    );

    // HTML export & Rich HTML must emit proper <ol> and nested <ul> tags (not flat <ul>).
    let html = export_html(&full, "Spec", false);
    assert!(
        html.contains("<ol>"),
        "HTML export must emit <ol> for ordered lists"
    );
    assert!(html.contains("</ol>"), "HTML export must close </ol>");
    assert!(html.contains("<ul>"), "HTML export must emit nested <ul>");
    assert!(
        html.contains("Continued line."),
        "Footnote continuation line must be preserved"
    );

    let rich = format_cf_html(&full, false);
    assert!(
        rich.contains("<ol "),
        "Rich HTML must emit <ol> for ordered lists"
    );
    assert!(rich.contains("</ol>"), "Rich HTML must close </ol>");
}
