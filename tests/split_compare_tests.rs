use notezero::core::reader::{DocBlock, DocFormat};
use notezero::core::split_compare::{
    build_clone_document, build_two_doc_compare_document, SecondaryPaneMode, SplitCompareSession,
};

#[test]
fn two_doc_compare_emits_diff_document_summary_and_hunk_navigation() {
    let left = "l1\nl2\nl3\nl4\nl5\nl6\nl7\nl8\nl9\nl10\nl11\nl12\nl13\nl14\n";
    let right = "l1\nL2_MOD\nl3\nl4\nl5\nl6\nl7\nl8\nl9\nl10\nl11\nL12_MOD\nl13\nl14\n";

    let (doc, summary, hunks) = build_two_doc_compare_document("left.rs", left, "right.rs", right);

    assert_eq!(doc.format, DocFormat::Diff);
    assert!(!summary.is_identical);
    assert_eq!(summary.added, 2);
    assert_eq!(summary.removed, 2);
    assert!(
        hunks.len() >= 2,
        "expected >= 2 distinct diff hunks, got {hunks:?}"
    );
    assert!(doc
        .blocks
        .iter()
        .any(|b| matches!(b, DocBlock::Badge { detail, .. } if detail.contains("left.rs") && detail.contains("right.rs"))));

    let mut session = SplitCompareSession::default();
    session.start_compare(1);
    session.set_hunks(hunks.clone());
    assert_eq!(session.mode, SecondaryPaneMode::CompareTab { right_tab: 1 });
    assert!(session.is_active());

    let first = session.next_hunk_line(0).unwrap();
    let second = session.next_hunk_line(first).unwrap();
    assert!(second > first);
    // Wrap around back to first hunk
    let wrapped = session.next_hunk_line(second).unwrap();
    assert_eq!(wrapped, first);
    // Prev hunk wraps back to last
    let prev = session.prev_hunk_line(first).unwrap();
    assert_eq!(prev, second);
}

#[test]
fn two_doc_compare_identical_files_and_clone_mode() {
    let text = "# Heading\n\nBody paragraph.\n";
    let (diff_doc, summary, hunks) = build_two_doc_compare_document("a.md", text, "b.md", text);
    assert!(summary.is_identical);
    assert!(hunks.is_empty());
    assert_eq!(diff_doc.format, DocFormat::Diff);

    let clone_doc = build_clone_document("notes.md", text);
    assert_eq!(clone_doc.format, DocFormat::Markdown);
    assert!(!clone_doc.blocks.is_empty());

    let mut session = SplitCompareSession::default();
    session.start_clone();
    assert_eq!(session.mode, SecondaryPaneMode::CloneActive);
    assert!(session.is_active());
    session.exit();
    assert!(!session.is_active());
}
