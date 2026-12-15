//! Unit and performance-contract tests for NoteZero's large-file fast-path helpers.

#[path = "../src/win32/large_file.rs"]
mod large_file;

use large_file::{
    fast_decode_owned, fast_utf16_crlf_nul, format_file_size, initial_view_mode, is_large_file,
    merge_hydrated_prefix, next_chunk_end, parse_reader_document, slice_reader_prefix,
    utf16_crlf_offset_in_lf, visible_block_range, HYDRATE_CHUNK_BYTES, INITIAL_EDIT_CHUNK_BYTES,
    LARGE_FILE_THRESHOLD, READER_PREVIEW_MAX_BYTES, VIEWPORT_CULL_MARGIN_DP,
};
use notezero::core::encoding::{
    compute_stats, decode_bytes, to_utf16_crlf_nul, Encoding, LineEnding,
};
use notezero::core::reader::{DocBlock, DocFormat};
use notezero::core::settings::ReaderMode;

#[test]
fn large_file_threshold_is_256_kib() {
    assert_eq!(LARGE_FILE_THRESHOLD, 256 * 1024);
    assert!(!is_large_file(LARGE_FILE_THRESHOLD));
    assert!(is_large_file(LARGE_FILE_THRESHOLD + 1));
}

#[test]
fn initial_view_mode_opens_large_files_and_txt_in_source() {
    assert_eq!(
        initial_view_mode(DocFormat::PlainText, 128),
        ReaderMode::Source
    );
    assert_eq!(
        initial_view_mode(DocFormat::Markdown, 1024),
        ReaderMode::Reader
    );
    assert_eq!(
        initial_view_mode(DocFormat::Markdown, LARGE_FILE_THRESHOLD + 1),
        ReaderMode::Source
    );
    assert_eq!(
        initial_view_mode(DocFormat::Log, LARGE_FILE_THRESHOLD + 1),
        ReaderMode::Source
    );
    assert_eq!(
        initial_view_mode(DocFormat::Json, LARGE_FILE_THRESHOLD + 1),
        ReaderMode::Source
    );
    assert_eq!(
        initial_view_mode(DocFormat::Csv, LARGE_FILE_THRESHOLD + 1),
        ReaderMode::Source
    );
}

#[test]
fn fast_decode_matches_core_decode_on_ascii_crlf_lf_cr_and_bom() {
    let samples = [
        b"hello world\r\nsecond line\r\n".to_vec(),
        b"unix\nonly\nlines".to_vec(),
        b"classic\rmac\rlines".to_vec(),
        b"\xEF\xBB\xBFbom header\r\nrow two\r\n".to_vec(),
        b"caf\xC3\xA9 \xF0\x9F\x9A\x80\r\nline 2\r\n".to_vec(),
        Vec::new(),
    ];
    for raw in samples {
        let expected = decode_bytes(&raw);
        let expected_stats = compute_stats(&expected.text);
        let (text, enc, eol, stats) = fast_decode_owned(raw, None);
        assert_eq!(text, expected.text);
        assert_eq!(enc, expected.encoding);
        assert_eq!(eol, expected.line_ending);
        assert_eq!(stats, expected_stats);
    }
}

#[test]
fn fast_decode_handles_forced_encoding() {
    let raw = b"hello\r\nworld".to_vec();
    let (text, enc, eol, stats) = fast_decode_owned(raw, Some(Encoding::Utf8));
    assert_eq!(text, "hello\nworld");
    assert_eq!(enc, Encoding::Utf8);
    assert_eq!(eol, LineEnding::Crlf);
    assert_eq!(stats.lines, 2);
    assert_eq!(stats.words, 2);
}

#[test]
fn fast_utf16_crlf_matches_core_encoder() {
    for s in ["", "plain ascii\nline 2\nline 3", "unicode café\n🚀\nend"] {
        assert_eq!(fast_utf16_crlf_nul(s), to_utf16_crlf_nul(s));
    }
}

#[test]
fn slice_reader_prefix_respects_utf8_and_newline_boundaries() {
    let s = "hello world\n".repeat(100);
    let p = slice_reader_prefix(&s, 200);
    assert!(p.len() <= 200);
    assert!(p.ends_with('\n'));

    let multi = "🚀".repeat(100);
    let pm = slice_reader_prefix(&multi, 10);
    assert_eq!(pm.len(), 8);
}

#[test]
fn parse_reader_document_caps_large_file_with_banner() {
    let section = format!("# Section\n{}\n\n", "Some markdown body text. ".repeat(160));
    let large = section.repeat((READER_PREVIEW_MAX_BYTES / section.len()) + 5);
    assert!(large.len() > READER_PREVIEW_MAX_BYTES);

    let doc = parse_reader_document(&large, Some("huge.md"));
    assert!(!doc.blocks.is_empty());
    match &doc.blocks[0] {
        DocBlock::Badge { label, ok, detail } => {
            assert!(!ok);
            assert!(label.starts_with("Large file ("));
            assert!(detail.contains("showing first 256 KB in Reader View"));
            assert!(detail.contains("switch to Source for full file"));
        }
        other => panic!("expected leading large-file Badge block, got {other:?}"),
    }
}

#[test]
fn format_file_size_formats_kb_and_mb() {
    assert_eq!(format_file_size(300 * 1024), "300 KB");
    assert_eq!(format_file_size(5 * 1024 * 1024), "5.0 MB");
}

#[test]
fn visible_block_range_culls_offscreen_blocks_in_log_time() {
    // 1,000 blocks each 40px tall: [0..40], [40..80], ..., [39960..40000]
    let tops: Vec<i32> = (0..1000).map(|i| i * 40).collect();
    let bottoms: Vec<i32> = (0..1000).map(|i| (i + 1) * 40).collect();

    // Viewport at scroll_y = 20000, view_h = 800, margin = 200 => [19800..21000]
    let r = visible_block_range(&tops, &bottoms, 20_000, 800, VIEWPORT_CULL_MARGIN_DP);
    assert_eq!(r.start, 494); // block 494 ends at 19800 (inclusive boundary)
    assert_eq!(r.end, 526); // block 525 starts at 21000 <= 21000; block 526 starts at 21040
    assert!(r.len() <= 35);

    // Empty input
    assert_eq!(visible_block_range(&[], &[], 0, 600, 200), 0..0);
}

#[test]
fn utf16_crlf_offset_maps_newlines_accurately() {
    let text = "ab\ncd";
    assert_eq!(utf16_crlf_offset_in_lf(text, 0), 0);
    assert_eq!(utf16_crlf_offset_in_lf(text, 2), 2);
    // \r\n takes 2 UTF-16 code units in EDIT control, 1 byte in LF text
    assert_eq!(utf16_crlf_offset_in_lf(text, 4), 3);
    assert_eq!(utf16_crlf_offset_in_lf(text, 6), 5);
}

#[test]
fn next_chunk_end_covers_full_document_cleanly_on_utf8_boundaries() {
    assert_eq!(INITIAL_EDIT_CHUNK_BYTES, 128 * 1024);
    assert_eq!(HYDRATE_CHUNK_BYTES, 512 * 1024);
    let doc = "2026-12-15 INFO line payload 🚀\n".repeat(40);
    let mut pos = 0usize;
    let mut reconstructed = String::new();
    while pos < doc.len() {
        let next = next_chunk_end(&doc, pos, 200);
        assert!(next > pos);
        assert!(doc.is_char_boundary(next));
        reconstructed.push_str(&doc[pos..next]);
        pos = next;
    }
    assert_eq!(reconstructed, doc);
}

#[test]
fn merge_hydrated_prefix_preserves_unhydrated_tail_on_edit_and_save() {
    let full = "header line\nsecond line\n🚀 unhydrated tail line\nfinal line\n";
    let hydrated_end = "header line\nsecond line\n".len();
    // Simulate user editing the hydrated prefix before the tail finishes hydrating.
    let edited_prefix = "EDITED header\nsecond line\n".to_owned();
    let (merged, new_hydrated) = merge_hydrated_prefix(edited_prefix, full, hydrated_end);
    assert_eq!(
        merged,
        "EDITED header\nsecond line\n🚀 unhydrated tail line\nfinal line\n"
    );
    assert_eq!(new_hydrated, "EDITED header\nsecond line\n".len());
    assert_eq!(
        &merged[new_hydrated..],
        "🚀 unhydrated tail line\nfinal line\n"
    );
}
