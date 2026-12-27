//! Unit and performance-contract tests for NoteZero's large-file fast-path helpers.

#[path = "../src/win32/large_file.rs"]
mod large_file;

use large_file::{
    fast_decode_owned, fast_utf16_crlf_nul, format_file_size, initial_view_mode, is_large_file,
    merge_hydrated_prefix, next_chunk_end, parse_reader_document_with_options, slice_reader_prefix,
    utf16_crlf_offset_in_lf, visible_block_range, HYDRATE_CHUNK_BYTES, INITIAL_EDIT_CHUNK_BYTES,
    LARGE_FILE_THRESHOLD, READER_PREVIEW_MAX_BYTES, VIEWPORT_CULL_MARGIN_DP,
};
use notezero::core::encoding::{
    compute_stats, decode_bytes, to_utf16_crlf_nul, Encoding, LineEnding,
};
use notezero::core::reader::{DocBlock, DocFormat};
use notezero::core::search::{
    find_all, find_next, find_prev, match_summary, replace_all, SearchOptions,
};
use notezero::core::settings::ReaderMode;
use std::time::Instant;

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

    let doc = parse_reader_document_with_options(&large, Some("huge.md"), true);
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

#[test]
fn case_insensitive_search_on_5mb_ascii_is_fast() {
    // 5 MB ASCII haystack with matches at start, middle, and end.
    let line = "2026-12-16 INFO worker=42 status=ok latency_ms=1.23 payload=abcdefghij\n";
    let mut hay = String::with_capacity(5 * 1024 * 1024 + 256);
    hay.push_str("BEGIN NeedLe_Target here\n");
    let repeats = (5 * 1024 * 1024) / line.len();
    for _ in 0..repeats {
        hay.push_str(line);
    }
    hay.push_str("END NEEDLE_TARGET final\n");

    let opts = SearchOptions {
        case_sensitive: false,
        wrap_around: true,
        whole_word: true,
    };

    let t0 = Instant::now();
    let all = find_all(&hay, "needle_target", opts);
    let next = find_next(&hay, "needle_target", 100, opts);
    let prev = find_prev(&hay, "needle_target", hay.len(), opts);
    let summary = match_summary(&hay, "needle_target", hay.len(), opts);
    let (replaced, count) = replace_all(&hay, "needle_target", "FOUND", opts);
    let elapsed_ms = t0.elapsed().as_millis();

    assert_eq!(all.len(), 2);
    assert_eq!(next, Some(all[1]));
    assert_eq!(prev, Some(all[1]));
    assert_eq!(summary, (2, 2));
    assert_eq!(count, 2);
    assert!(replaced.starts_with("BEGIN FOUND here\n"));
    assert!(replaced.ends_with("END FOUND final\n"));
    assert!(
        elapsed_ms < 250,
        "5 MB case-insensitive search suite took {elapsed_ms} ms (expected < 250 ms)"
    );
}

#[test]
fn case_insensitive_search_handles_unicode_and_whole_word_boundaries() {
    let ci = SearchOptions {
        case_sensitive: false,
        wrap_around: true,
        whole_word: false,
    };
    let ci_word = SearchOptions {
        whole_word: true,
        ..ci
    };

    // Accented Latin & Cyrillic case folding with exact original byte spans.
    let hay = "Café café CAFÉ — Москва москва — Über über";
    let cafe_hits = find_all(hay, "café", ci);
    assert_eq!(cafe_hits.len(), 3);
    assert_eq!(&hay[cafe_hits[0].start..cafe_hits[0].end], "Café");
    assert_eq!(&hay[cafe_hits[2].start..cafe_hits[2].end], "CAFÉ");

    let moscow_hits = find_all(hay, "МОСКВА", ci_word);
    assert_eq!(moscow_hits.len(), 2);
    assert_eq!(&hay[moscow_hits[0].start..moscow_hits[0].end], "Москва");

    let uber_hits = find_all(hay, "ÜBER", ci_word);
    assert_eq!(uber_hits.len(), 2);

    // Whole-word must not match inside a longer Unicode word.
    assert!(find_all("Übermensch", "über", ci_word).is_empty());

    // Non-overlapping left-to-right semantics.
    let overlap = find_all("ababa", "ABA", ci);
    assert_eq!(overlap.len(), 1);
    assert_eq!(overlap[0].start, 0);
    assert_eq!(overlap[0].end, 3);
}

#[test]
fn parse_reader_document_cached_caps_large_files_and_reuses_chunks() {
    let mut big = String::with_capacity(400 * 1024);
    for i in 0..7000 {
        big.push_str(&format!(
            "## Heading {i}\n\nBody paragraph {i} with **bold**.\n\n"
        ));
    }
    let mut cache = notezero::core::reader_cache::IncrementalReaderCache::new();
    let d1 = large_file::parse_reader_document_cached_opts(&mut cache, &big, Some("huge.md"), true);
    let d2 = large_file::parse_reader_document_cached_opts(&mut cache, &big, Some("huge.md"), true);
    assert_eq!(d1, d2);
    assert!(cache.stats().chunks_reused > 0);
    assert!(matches!(
        d1.blocks.first(),
        Some(notezero::core::reader::DocBlock::Badge { .. })
    ));
}

#[test]
fn large_file_caret_byte_tracks_utf8_and_exceeds_256kib() {
    let line = "alpha café 🚀 line\n";
    let mut big = String::with_capacity(300 * 1024);
    for _ in 0..14_000 {
        big.push_str(line);
    }
    assert!(big.len() > 256 * 1024);

    // Exact UTF-8 byte offset at 1-based line 10,001, col 11 (after "alpha café", 10 UTF-16 units)
    let expected = 10_000 * line.len() + "alpha café".len();
    let got = large_file::line_col_to_utf8_byte(&big, 10_001, 11);
    assert_eq!(got, expected);

    // Surrogate pair: 🚀 takes 2 UTF-16 code units; 1-based col 14 lands right after 🚀
    let after_rocket = 10_000 * line.len() + "alpha café 🚀".len();
    assert_eq!(
        large_file::line_col_to_utf8_byte(&big, 10_001, 14),
        after_rocket
    );

    // resolve_caret_byte_mode falls back to line_col_to_utf8_byte when over 256 KiB
    let resolved = large_file::resolve_caret_byte_mode(&big, 0, 10_001, 11, true, 0, false);
    assert_eq!(resolved, expected);
    // When moved == false, returns prev_byte without scanning
    assert_eq!(
        large_file::resolve_caret_byte_mode(&big, 0, 10_001, 11, false, 42, true),
        42
    );
}

#[test]
fn rule_134_parse_reader_document_with_options_honors_mask_secrets_flag() {
    let sample = "key = AKIAIOSFODNN7EXAMPLE\n";
    let masked = parse_reader_document_with_options(sample, Some("notes.md"), true);
    let has_masked = masked.blocks.iter().any(|b| match b {
        DocBlock::Paragraph { spans, .. } => spans.iter().any(|s| s.style.secret_raw.is_some()),
        _ => false,
    });
    assert!(
        has_masked,
        "mask_secrets=true must mask detected secrets in Reader View"
    );

    let unmasked = parse_reader_document_with_options(sample, Some("notes.md"), false);
    let has_unmasked_secret_pill = unmasked.blocks.iter().any(|b| match b {
        DocBlock::Paragraph { spans, .. } => spans.iter().any(|s| s.style.secret_raw.is_some()),
        _ => false,
    });
    assert!(
        !has_unmasked_secret_pill,
        "mask_secrets=false must leave secrets unmasked (reopen_closed_tab parity)"
    );
}
