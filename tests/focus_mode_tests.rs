use notezero::core::focus_mode::{
    active_paragraph_range, active_reader_block_for_line, reader_typewriter_scroll_y,
    typewriter_scroll_delta, ActiveBlockRange,
};

#[test]
fn active_paragraph_range_detects_prose_headings_fences_and_blockquotes() {
    let doc = "# Title\n\nFirst para line 1\nFirst para line 2\n\n```rust\nfn main() {\n\n    println!(\"hi\");\n}\n```\n\n> quote 1\n> quote 2\n\nTail";

    // Heading (line 0)
    assert_eq!(
        active_paragraph_range(doc, 0),
        ActiveBlockRange {
            start_line: 0,
            end_line: 0
        }
    );
    // Prose paragraph (lines 2..=3)
    assert_eq!(
        active_paragraph_range(doc, 2),
        ActiveBlockRange {
            start_line: 2,
            end_line: 3
        }
    );
    assert_eq!(
        active_paragraph_range(doc, 3),
        ActiveBlockRange {
            start_line: 2,
            end_line: 3
        }
    );
    // Fenced code block (lines 5..=10) stays lit even across internal blank line 7!
    assert_eq!(
        active_paragraph_range(doc, 7),
        ActiveBlockRange {
            start_line: 5,
            end_line: 10
        }
    );
    // Blockquote (lines 12..=13)
    assert_eq!(
        active_paragraph_range(doc, 13),
        ActiveBlockRange {
            start_line: 12,
            end_line: 13
        }
    );
    // Blank line (line 1) stays focused on itself
    assert_eq!(
        active_paragraph_range(doc, 1),
        ActiveBlockRange {
            start_line: 1,
            end_line: 1
        }
    );
}

#[test]
fn typewriter_scroll_delta_centers_caret_and_clamps_bof() {
    // 20 visible lines -> center offset is 10
    assert_eq!(typewriter_scroll_delta(50, 30, 20), 10);
    assert_eq!(typewriter_scroll_delta(50, 40, 20), 0);
    assert_eq!(typewriter_scroll_delta(50, 45, 20), -5);
    // Near BOF: clamps target_first to 0
    assert_eq!(typewriter_scroll_delta(3, 5, 20), -5);
    assert_eq!(typewriter_scroll_delta(3, 0, 20), 0);
}

#[test]
fn reader_typewriter_and_active_block_mapping() {
    assert_eq!(reader_typewriter_scroll_y(500, 400, 1000), 300);
    assert_eq!(reader_typewriter_scroll_y(100, 400, 1000), 0);
    assert_eq!(reader_typewriter_scroll_y(950, 400, 1000), 750);

    let starts = [1, 4, 10, 22];
    assert_eq!(active_reader_block_for_line(&starts, 1), Some(0));
    assert_eq!(active_reader_block_for_line(&starts, 3), Some(0));
    assert_eq!(active_reader_block_for_line(&starts, 10), Some(2));
    assert_eq!(active_reader_block_for_line(&starts, 99), Some(3));
    assert_eq!(active_reader_block_for_line(&[], 1), None);
}
