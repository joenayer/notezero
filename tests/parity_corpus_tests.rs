//! Clean-room parity and hostile-input corpus sweep (inspired by storytold `*-corpus`).

use std::fs;
use std::path::Path;

use notezero::core::design_tokens::SemanticPalette;
use notezero::core::encoding::{decode_bytes, encode_bytes, LineEnding};
use notezero::core::reader::{extract_outline, parse_document};
use notezero::core::reader_html::{
    document_plain_text, export_html_with_palette, format_cf_html_with_palette,
};
use notezero::core::regex::SearchMode;
use notezero::core::search::{find_all_mode, replace_all_mode, SearchOptions};
use notezero::core::text_ops::{
    remove_duplicate_lines, remove_empty_lines, sort_lines, trim_trailing_whitespace,
};

const CORPUS_DIR: &str = "fixtures/corpus";

#[test]
fn corpus_sweep_zero_panics_and_safe_html() {
    let entries = fs::read_dir(CORPUS_DIR).expect("fixtures/corpus must exist");
    let mut swept = 0usize;

    for entry in entries {
        let path = entry.expect("dir entry").path();
        if path.file_name().and_then(|n| n.to_str()) == Some("PROVENANCE.md") {
            continue;
        }
        let raw = fs::read(&path).expect("read corpus file");
        let decoded = decode_bytes(&raw);
        let _reencoded = encode_bytes(&decoded.text, decoded.encoding, LineEnding::Lf);

        let path_str = path.to_string_lossy();
        let doc = parse_document(&decoded.text, Some(path_str.as_ref()));
        let _outline = extract_outline(&doc);
        let _plain = document_plain_text(&doc);
        let palette = SemanticPalette::light_mica();
        let html = export_html_with_palette(&doc, &path_str, &palette);
        let cf_html = format_cf_html_with_palette(&doc, &palette);

        for output in [&html, &cf_html] {
            assert!(
                !output.contains("<script>alert"),
                "unescaped script tag leaked for {path_str}"
            );
            assert!(
                !output.contains("href=\"javascript:")
                    && !output.contains("href=\"ms-msdt:")
                    && !output.contains("href=\"file://"),
                "CVE-2026-20841 unsafe href leaked for {path_str}"
            );
        }
        swept += 1;
    }

    assert!(
        swept >= 6,
        "expected at least 6 corpus fixtures, got {swept}"
    );
}

#[test]
fn corpus_env_masks_synthetic_secrets_everywhere() {
    let path = Path::new(CORPUS_DIR).join("secrets_sample.env");
    let text = fs::read_to_string(&path).expect("read secrets_sample.env");
    let path_str = path.to_string_lossy();
    let doc = parse_document(&text, Some(path_str.as_ref()));
    let plain = document_plain_text(&doc);
    let palette = SemanticPalette::dark_mica();
    let html = export_html_with_palette(&doc, &path_str, &palette);
    let cf_html = format_cf_html_with_palette(&doc, &palette);

    for leaked in [
        "example_dummy_secret_value_001",
        "example_dummy_db_pass_002",
    ] {
        assert!(
            !plain.contains(leaked),
            "secret leaked in plain text: {leaked}"
        );
        assert!(
            !html.contains(leaked),
            "secret leaked in HTML export: {leaked}"
        );
        assert!(
            !cf_html.contains(leaked),
            "secret leaked in CF_HTML: {leaked}"
        );
    }
    assert!(plain.contains("••••••••") || html.contains("••••••••"));
}

#[test]
fn corpus_redos_adversarial_terminates_within_budget() {
    let path = Path::new(CORPUS_DIR).join("redos_adversarial.txt");
    let text = fs::read_to_string(&path).expect("read redos_adversarial.txt");
    let opts = SearchOptions {
        case_sensitive: true,
        wrap_around: true,
        whole_word: false,
    };
    let matches = find_all_mode(&text, "(a+)+$", opts, SearchMode::Regex);
    assert!(matches.is_empty());
    let (out, count) = replace_all_mode(&text, "(a+)+$", "X", opts, SearchMode::Regex);
    assert_eq!(count, 0);
    assert_eq!(out, text);
}

#[test]
fn corpus_text_ops_invariants_on_mixed_input() {
    let path = Path::new(CORPUS_DIR).join("mixed_line_endings.txt");
    let text = fs::read_to_string(&path).expect("read mixed_line_endings.txt");
    let (trimmed, _) = trim_trailing_whitespace(&text);
    assert!(trimmed.lines().all(|l| !l.ends_with(' ')));
    let (no_empty, _) = remove_empty_lines(&trimmed, 0, trimmed.len());
    assert!(no_empty.text.lines().all(|l| !l.is_empty()));
    let (deduped, _) = remove_duplicate_lines(&no_empty.text, 0, no_empty.text.len());
    assert!(deduped.text.lines().count() < no_empty.text.lines().count());
    let sorted = sort_lines(&deduped.text, 0, deduped.text.len(), false);
    assert_eq!(sorted.text.lines().next(), Some("alpha"));
}
