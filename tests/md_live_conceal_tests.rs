use notezero::core::md_live::{
    active_lines_byte_range, collect_markdown_live_spans, collect_markdown_live_spans_focused,
    MdLiveKind, MAX_LIVE_MD_BYTES,
};

#[test]
fn active_lines_byte_range_handles_single_line_multiline_selection_crlf_and_bounds() {
    assert_eq!(active_lines_byte_range("", 0, 0), (0, 0));
    let doc = "# Heading\n**bold** text\n*italic*";
    // Caret at start of line 1
    assert_eq!(active_lines_byte_range(doc, 0, 0), (0, 9));
    // Caret inside line 2
    let bold_pos = doc.find("bold").unwrap_or(0);
    assert_eq!(active_lines_byte_range(doc, bold_pos, bold_pos), (10, 23));
    // Reversed multi-line selection spanning lines 1 and 2
    assert_eq!(active_lines_byte_range(doc, bold_pos, 2), (0, 23));
    // Full-document selection (Ctrl+A)
    assert_eq!(active_lines_byte_range(doc, 0, doc.len()), (0, doc.len()));
    // Out-of-bounds clamp + true mid-char multi-byte UTF-8 boundary safety ('é' at 5..7, '😀' at 10..14)
    let utf8 = "# Café\n**😀**";
    assert_eq!(active_lines_byte_range(utf8, 6, 6), (0, 7));
    assert_eq!(active_lines_byte_range(utf8, 12, 12), (8, utf8.len()));
    assert_eq!(active_lines_byte_range(utf8, 999, 999), (8, utf8.len()));
    // Caret on '\r', '\n', and trailing '\n' at EOF
    let crlf = "# A\r\n**B**\r\n";
    let b_pos = crlf.find('B').unwrap_or(0);
    assert_eq!(active_lines_byte_range(crlf, b_pos, b_pos), (5, 11));
    assert_eq!(active_lines_byte_range(crlf, 3, 3), (0, 4));
    assert_eq!(
        active_lines_byte_range(crlf, crlf.len(), crlf.len()),
        (12, 12)
    );
}

#[test]
fn focused_live_spans_conceal_inactive_heading_and_inline_markers_only() {
    let doc = "# Title\n**bold** and *italic* and `code` and ~~del~~\n";
    // Place caret on line 1 ("# Title")
    let spans = collect_markdown_live_spans_focused(doc, Some((0, 0)));

    // Line 1 heading marker "# " must be VISIBLE (Marker), NOT HiddenMarker
    let h_marker = spans.iter().find(|s| &doc[s.start..s.end] == "# ");
    assert_eq!(h_marker.map(|s| s.kind), Some(MdLiveKind::Marker));

    // Line 2 inline markers (**, *, `, ~~) must all be HiddenMarker
    let line2_start = doc.find("**bold**").unwrap_or(0);
    let line2_hidden: Vec<&str> = spans
        .iter()
        .filter(|s| s.start >= line2_start && s.kind == MdLiveKind::HiddenMarker)
        .map(|s| &doc[s.start..s.end])
        .collect();
    assert_eq!(
        line2_hidden,
        vec!["**", "**", "*", "*", "`", "`", "~~", "~~"]
    );

    // Now move caret onto line 2 -> line 1 "# " becomes HiddenMarker, line 2 markers become Marker!
    let spans2 = collect_markdown_live_spans_focused(doc, Some((line2_start + 3, line2_start + 3)));
    let h_marker2 = spans2.iter().find(|s| &doc[s.start..s.end] == "# ");
    assert_eq!(h_marker2.map(|s| s.kind), Some(MdLiveKind::HiddenMarker));
    assert!(spans2
        .iter()
        .filter(|s| s.start >= line2_start)
        .all(|s| s.kind != MdLiveKind::HiddenMarker));
}

#[test]
fn focused_live_spans_reveal_all_markers_on_multiline_selection() {
    let doc = "# H1\n**bold**\n*italic*\n";
    let bold_pos = doc.find("bold").unwrap_or(0);
    let spans = collect_markdown_live_spans_focused(doc, Some((1, bold_pos)));
    // Lines 1 and 2 are in selection -> visible; line 3 is outside -> hidden
    let line3_start = doc.find("*italic*").unwrap_or(0);
    assert!(spans
        .iter()
        .filter(|s| s.start < line3_start)
        .all(|s| s.kind != MdLiveKind::HiddenMarker));
    let line3_hidden: Vec<&str> = spans
        .iter()
        .filter(|s| s.start >= line3_start && s.kind == MdLiveKind::HiddenMarker)
        .map(|s| &doc[s.start..s.end])
        .collect();
    assert_eq!(line3_hidden, vec!["*", "*"]);
}

#[test]
fn focused_live_spans_never_hide_structural_list_quote_or_hr_markers() {
    let doc = "Focus line\n---\n> > **quoted**\n- [ ] *task*\n- [x] **done** and `code`\n- *item*\n1. `item`\n";
    // Caret on line 1 ("Focus line") -> all subsequent lines are inactive
    let spans = collect_markdown_live_spans_focused(doc, Some((0, 0)));

    for structural in ["---", "> > ", "- [ ] ", "- [x] ", "- ", "1. "] {
        let sp = spans.iter().find(|s| &doc[s.start..s.end] == structural);
        assert_eq!(
            sp.map(|s| s.kind),
            Some(MdLiveKind::Marker),
            "structural marker {structural:?} must stay visible"
        );
    }
    // Completed task line still gets TaskDone styling AND hides its inline markers!
    assert!(spans.iter().any(|s| s.kind == MdLiveKind::TaskDone));
    // Inline markers INSIDE inactive quote/task/done-task/list/ordered items ARE still hidden!
    let hidden: Vec<&str> = spans
        .iter()
        .filter(|s| s.kind == MdLiveKind::HiddenMarker)
        .map(|s| &doc[s.start..s.end])
        .collect();
    assert_eq!(
        hidden,
        vec!["**", "**", "*", "*", "**", "**", "`", "`", "*", "*", "`", "`"]
    );
}

#[test]
fn focused_live_spans_hide_link_and_image_syntax_outside_active_line() {
    let doc = "Cursor here\nSee [NoteZero](https://example.com) and ![logo](pic.png)\n";
    let spans = collect_markdown_live_spans_focused(doc, Some((0, 0)));
    let hidden: Vec<&str> = spans
        .iter()
        .filter(|s| s.kind == MdLiveKind::HiddenMarker)
        .map(|s| &doc[s.start..s.end])
        .collect();
    assert_eq!(
        hidden,
        vec!["[", "](https://example.com)", "![", "](pic.png)"]
    );
    let links: Vec<&str> = spans
        .iter()
        .filter(|s| s.kind == MdLiveKind::LinkText)
        .map(|s| &doc[s.start..s.end])
        .collect();
    assert_eq!(links, vec!["NoteZero", "logo"]);
}

#[test]
fn focused_live_spans_ignore_fences_respect_size_cap_and_preserve_unfocused_compat() {
    let fenced = "Cursor\n```md\n# NotHeading\n**NotBold**\n```\n~~~rs\n## NotH2\n~~~\n";
    let spans = collect_markdown_live_spans_focused(fenced, Some((0, 0)));
    assert!(spans.iter().all(|s| s.kind == MdLiveKind::CodeFence));

    // ATX headings ##..###### and inline bold inside headings conceal on inactive lines
    let heads = "Cursor\n## Sub **bold**\n###### Deep\n";
    let h_spans = collect_markdown_live_spans_focused(heads, Some((0, 0)));
    let h_hidden: Vec<&str> = h_spans
        .iter()
        .filter(|s| s.kind == MdLiveKind::HiddenMarker)
        .map(|s| &heads[s.start..s.end])
        .collect();
    assert_eq!(h_hidden, vec!["## ", "**", "**", "###### "]);

    let huge = "# H\n".repeat((MAX_LIVE_MD_BYTES / 4) + 10);
    assert!(collect_markdown_live_spans_focused(&huge, Some((0, 0))).is_empty());

    // Unfocused collect_markdown_live_spans never emits HiddenMarker
    let doc = "# Hi\n**bold**\n";
    let plain = collect_markdown_live_spans(doc);
    assert!(plain.iter().all(|s| s.kind != MdLiveKind::HiddenMarker));
    assert!(plain.iter().any(|s| s.kind == MdLiveKind::Marker));
}
