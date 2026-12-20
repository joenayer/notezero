//! Fixture, stress, and end-to-end core integration tests for NoteZero.

use notezero::core::encoding::{
    compute_stats, cursor_line_col, decode_bytes, Encoding, LineEnding,
};
use notezero::core::reader::{
    export_html, extract_outline, format_cf_html, parse_document, parse_markdown, spans_plain_text,
    toggle_task_line, AlertKind, DocBlock, DocFormat,
};
use notezero::core::search::{match_summary, replace_all, SearchOptions};
use notezero::core::settings::{AccentMode, ReaderMode, Settings, ThemeMode};
use notezero::core::undo::UndoStack;

// --- Real Fixture Stress Tests (`demo.md` & `worst_case.md`) ---

#[test]
fn fixture_demo_md_parses_and_exports_safely() {
    let md = std::fs::read_to_string("fixtures/demo.md").expect("fixtures/demo.md must exist");
    let doc = parse_document(&md, Some("demo.md"));
    assert_eq!(doc.format, DocFormat::Markdown);
    let outline = extract_outline(&doc);
    assert!(outline.len() >= 8);

    let html = export_html(&doc, "Demo", true);
    assert!(html.contains("<!DOCTYPE html>"));
    assert!(!html.contains("<script>alert(1)</script>"));
    assert!(html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
    assert!(html.contains("https://spec.commonmark.org/"));
}

#[test]
fn fixture_worst_case_md_blocks_xss_and_handles_200_row_table() {
    let md = std::fs::read_to_string("fixtures/worst_case.md")
        .expect("fixtures/worst_case.md must exist");
    let doc = parse_document(&md, Some("worst_case.md"));

    // Verify 200-row table parsed intact
    let has_200_row_table = doc
        .blocks
        .iter()
        .any(|b| matches!(b, DocBlock::Table { rows, .. } if rows.len() == 200));
    assert!(has_200_row_table);

    // Verify HTML5 export neutralizes every XSS payload in worst_case.md
    let html = export_html(&doc, "Worst Case", false);
    assert!(!html.contains("<script>"));
    assert!(!html.contains("<img src=x"));
    assert!(!html.contains("href=\"javascript:"));
    assert!(!html.contains("href=\"data:"));
    assert!(html.contains("Aleksandra Wiśniewska-Kowalczyk"));
    assert!(html.contains("👩🏽‍💻 Priya"));
}

// --- Additional Edge-Case Unit Tests (30+ total coverage) ---

#[test]
fn encoding_utf8_bom_invalid_falls_back_to_ansi() {
    let bytes = [0xEF, 0xBB, 0xBF, 0x80, 0xFF];
    let dec = decode_bytes(&bytes);
    assert_eq!(dec.encoding, Encoding::Ansi);
    assert!(dec.text.contains('€'));
}

#[test]
fn encoding_empty_and_cr_only_documents() {
    let dec = decode_bytes(b"");
    assert_eq!(dec.encoding, Encoding::Utf8);
    assert_eq!(dec.line_ending, LineEnding::Crlf);
    assert_eq!(compute_stats("").lines, 1);
    assert_eq!(compute_stats("").reading_minutes, 0);

    let cr = decode_bytes(b"one\rtwo\rthree");
    assert_eq!(cr.line_ending, LineEnding::Cr);
    assert_eq!(cr.text, "one\ntwo\nthree");
}

#[test]
fn encoding_cursor_line_col_clamps_mid_multibyte_char() {
    let text = "a🦀b";
    // Byte 2 is inside the 4-byte emoji; must not panic
    let (line, col) = cursor_line_col(text, 2);
    assert_eq!((line, col), (1, 2));
    assert_eq!(cursor_line_col(text, 999), (1, 4));
}

#[test]
fn encoding_config_roundtrip_all_variants() {
    for enc in [
        Encoding::Utf8,
        Encoding::Utf8Bom,
        Encoding::Utf16Le,
        Encoding::Utf16Be,
        Encoding::Ansi,
    ] {
        assert_eq!(Encoding::from_config(enc.to_config()), enc);
        assert!(!enc.display_name().is_empty());
    }
    for eol in [LineEnding::Crlf, LineEnding::Lf, LineEnding::Cr] {
        assert_eq!(LineEnding::from_config(eol.to_config()), eol);
        assert!(!eol.short_name().is_empty());
    }
}

#[test]
fn search_unicode_case_insensitive_and_whole_word_replace() {
    let hay = "Café CAFÉ caféine";
    let opts = SearchOptions {
        case_sensitive: false,
        wrap_around: true,
        whole_word: true,
    };
    let (out, count) = replace_all(hay, "café", "Tea", opts);
    assert_eq!(count, 2);
    assert_eq!(out, "Tea Tea caféine");
}

#[test]
fn search_match_summary_handles_empty_and_past_end() {
    let opts = SearchOptions::default();
    assert_eq!(match_summary("abc", "", 0, opts), (0, 0));
    assert_eq!(match_summary("abc", "zzz", 0, opts), (0, 0));
    assert_eq!(match_summary("a b a", "a", 99, opts), (2, 2));
}

#[test]
fn undo_reset_and_empty_bounds() {
    let mut u = UndoStack::new("init".to_owned());
    assert_eq!(u.undo(), None);
    assert_eq!(u.redo(), None);
    u.push("next".to_owned());
    u.reset("fresh".to_owned());
    assert!(!u.can_undo());
    assert!(!u.can_redo());
    assert_eq!(u.current(), "fresh");
}

#[test]
fn settings_ignores_comments_and_unknown_keys() {
    let ini = "# comment\n; semicolon\n[general]\nunknown=123\nword_wrap=false\nstatus_bar=0\n";
    let s = Settings::parse_ini(ini);
    assert!(!s.word_wrap);
    assert!(!s.status_bar);
    assert_eq!(s.font_name, "Cascadia Mono");
}

#[test]
fn reader_all_five_gfm_alert_kinds() {
    let md = "> [!NOTE]\n> n\n\n> [!TIP]\n> t\n\n> [!IMPORTANT]\n> i\n\n> [!WARNING]\n> w\n\n> [!CAUTION]\n> c\n";
    let doc = parse_markdown(md);
    let kinds: Vec<AlertKind> = doc
        .blocks
        .iter()
        .filter_map(|b| match b {
            DocBlock::Alert { kind, .. } => Some(*kind),
            _ => None,
        })
        .collect();
    assert_eq!(
        kinds,
        vec![
            AlertKind::Note,
            AlertKind::Tip,
            AlertKind::Important,
            AlertKind::Warning,
            AlertKind::Caution
        ]
    );
}

#[test]
fn reader_markdown_autolinks_and_nested_blockquotes() {
    let md = "Visit https://example.com/docs.\n\n> Outer\n>> Inner\n";
    let doc = parse_markdown(md);
    match &doc.blocks[0] {
        DocBlock::Paragraph { spans, .. } => {
            assert!(spans.iter().any(|s| s.style.link.as_deref()
                == Some("https://example.com/docs")
                && s.style.link_safe));
        }
        other => panic!("expected Paragraph, got {other:?}"),
    }
    assert!(matches!(&doc.blocks[1], DocBlock::BlockQuote { .. }));
}

#[test]
fn reader_csv_embedded_newlines_and_empty_input() {
    let csv = "Col1,Col2\n\"Line1\nLine2\",42\n";
    let doc = parse_document(csv, Some("multi.csv"));
    match &doc.blocks[1] {
        DocBlock::Table { rows, .. } => {
            assert_eq!(rows.len(), 1);
            assert_eq!(spans_plain_text(&rows[0][0]), "Line1\nLine2");
        }
        other => panic!("expected Table, got {other:?}"),
    }

    let empty_csv = parse_document("", Some("empty.csv"));
    assert!(matches!(&empty_csv.blocks[0], DocBlock::Badge { detail, .. } if detail == "0 rows"));
}

#[test]
fn reader_json_nested_arrays_escapes_and_empty() {
    let json = r#"{"arr":[1,-2.5e3,true,false,null,"a\"b\u0041"],"empty":{}}"#;
    let doc = parse_document(json, Some("data.json"));
    assert!(matches!(&doc.blocks[0], DocBlock::Badge { ok: true, .. }));

    let empty_json = parse_document("   ", Some("empty.json"));
    assert!(matches!(
        &empty_json.blocks[0],
        DocBlock::Badge { ok: false, .. }
    ));
}

#[test]
fn reader_task_toggle_ignores_non_task_and_zero_line() {
    let md = "# Heading\nJust text\n";
    assert_eq!(toggle_task_line(md, 0), None);
    assert_eq!(toggle_task_line(md, 1), None);
    assert_eq!(toggle_task_line(md, 99), None);
}

#[test]
fn reader_html_export_respects_light_and_dark_themes() {
    let doc = parse_markdown("# Hello\n\n`code`\n");
    let dark = export_html(&doc, "T", true);
    let light = export_html(&doc, "T", false);
    assert!(dark.contains("#1e1e1e"));
    assert!(light.contains("#ffffff"));
    assert!(dark.contains("<h1 id=\"hello\">Hello</h1>"));
}

#[test]
fn large_text_encoding_stats_and_utf16_crlf_are_fast_and_exact() {
    use notezero::core::encoding::{
        compute_stats, convert_line_ending, decode_bytes, to_utf16_crlf_nul, LineEnding,
    };
    use notezero::core::undo::UndoStack;
    use std::time::Instant;

    let line = "2026-12-14 INFO notezero benchmark payload line with words 1234567890\r\n";
    let line_count = 40_000usize;
    let mut raw = Vec::with_capacity(line.len() * line_count);
    for _ in 0..line_count {
        raw.extend_from_slice(line.as_bytes());
    }

    let t0 = Instant::now();
    let decoded = decode_bytes(&raw);
    let stats = compute_stats(&decoded.text);
    let wide = to_utf16_crlf_nul(&decoded.text);
    let elapsed = t0.elapsed();

    assert_eq!(decoded.line_ending, LineEnding::Crlf);
    assert_eq!(stats.lines, line_count + 1);
    assert_eq!(stats.words, line_count * 9);
    assert_eq!(*wide.last().expect("nul terminated"), 0);
    assert_eq!(wide.len(), raw.len() + 1);
    assert!(
        elapsed.as_secs_f64() < 3.0,
        "large-text pipeline took {:?}, expected linear <3s even in debug",
        elapsed
    );

    // Verify Unicode + mixed EOL handling in to_utf16_crlf_nul & convert_line_ending
    let mixed = "héllo 🚀\nworld\r\nend";
    let w = to_utf16_crlf_nul(mixed);
    let back = String::from_utf16(&w[..w.len() - 1]).expect("valid utf16");
    assert_eq!(back, "héllo 🚀\r\nworld\r\nend");
    assert_eq!(
        convert_line_ending(&back, LineEnding::Lf),
        "héllo 🚀\nworld\nend"
    );

    // Empty UndoStack for large-file mode retains zero snapshots
    let empty_undo = UndoStack::new_empty();
    assert!(empty_undo.is_empty());
    assert!(!empty_undo.can_undo());
}

// --- Fluent Light Mica Defaults, Structured Outline, and CF_HTML Copy Rich Text ---

#[test]
fn settings_fluent_light_and_outline_defaults_roundtrip() {
    let def = Settings::default();
    assert_eq!(def.theme, ThemeMode::System);
    assert_eq!(def.accent_mode, AccentMode::System);
    assert_eq!(def.font_name, "Cascadia Mono");
    assert!(def.show_outline);
    assert_eq!(def.reader_mode, ReaderMode::Reader);

    let ini = "[general]\ntheme=paper\naccent_mode=preset\nshow_outline=false\n";
    let parsed = Settings::parse_ini(ini);
    assert_eq!(parsed.theme, ThemeMode::Paper);
    assert_eq!(parsed.accent_mode, AccentMode::Preset);
    assert!(!parsed.show_outline);
    let serialized = parsed.to_ini();
    assert!(serialized.contains("theme=paper"));
    assert!(serialized.contains("accent_mode=preset"));
    assert!(serialized.contains("show_outline=false"));
}

#[test]
fn reader_standalone_html_block_renders_as_escaped_literal_text() {
    let md = "# Heading\n\n<script>alert(1)</script>\n\nAfter.\n";
    let doc = parse_markdown(md);
    let has_literal_script = doc.blocks.iter().any(|b| match b {
        DocBlock::Paragraph { spans, .. } => spans_plain_text(spans) == "<script>alert(1)</script>",
        _ => false,
    });
    assert!(
        has_literal_script,
        "standalone HTML block must be preserved as literal text paragraph, got: {:?}",
        doc.blocks
    );

    let html = export_html(&doc, "XSS Check", false);
    assert!(!html.contains("<script>alert(1)</script>"));
    assert!(html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
}

#[test]
fn outline_extracts_markdown_h1_to_h4_and_structured_formats() {
    let md = "# Top\n\n## Section\n\n### Sub\n\n#### Deep\n";
    let md_doc = parse_markdown(md);
    let md_outline = extract_outline(&md_doc);
    assert_eq!(md_outline.len(), 4);
    assert_eq!(
        md_outline
            .iter()
            .map(|e| (e.level, e.title.as_str()))
            .collect::<Vec<_>>(),
        vec![(1, "Top"), (2, "Section"), (3, "Sub"), (4, "Deep")]
    );

    let json_doc = parse_document("{\"meta\":{\"v\":1},\"items\":[1,2]}", Some("plan.json"));
    let json_outline = extract_outline(&json_doc);
    assert_eq!(
        json_outline
            .iter()
            .map(|e| e.title.as_str())
            .collect::<Vec<_>>(),
        vec!["meta", "items"]
    );

    let toml_doc = parse_document(
        "[package]\nname = \"app\"\n\n[profile.release]\nlto = true\n",
        Some("Cargo.toml"),
    );
    let toml_outline = extract_outline(&toml_doc);
    assert_eq!(
        toml_outline
            .iter()
            .map(|e| (e.level, e.title.as_str()))
            .collect::<Vec<_>>(),
        vec![(1, "package"), (2, "profile.release")]
    );

    let yaml_doc = parse_document(
        "service: api\n  nested: ignored\ndatabase:\n  host: localhost\n",
        Some("cfg.yaml"),
    );
    let yaml_outline = extract_outline(&yaml_doc);
    assert_eq!(
        yaml_outline
            .iter()
            .map(|e| e.title.as_str())
            .collect::<Vec<_>>(),
        vec!["service", "database"]
    );

    let diff_doc = parse_document(
        "diff --git a/src/lib.rs b/src/lib.rs\n@@ -1,2 +1,2 @@\n-old\n+new\n",
        Some("fix.diff"),
    );
    let diff_outline = extract_outline(&diff_doc);
    assert_eq!(diff_outline.len(), 2);
    assert_eq!(diff_outline[0].level, 1);
    assert_eq!(diff_outline[0].title, "src/lib.rs");
    assert_eq!(diff_outline[1].level, 2);
    assert!(diff_outline[1].title.starts_with("@@"));

    let csv_doc = parse_document("Owner,Status,Budget\nJoel,DONE,1200\n", Some("q1.csv"));
    let csv_outline = extract_outline(&csv_doc);
    assert_eq!(csv_outline.len(), 1);
    assert_eq!(csv_outline[0].title, "Columns (3)");
    assert_eq!(csv_outline[0].source_line, 1);
}

#[test]
fn cf_html_offsets_are_byte_exact_and_xss_safe() {
    let md = "# Q1 Plan — Café\n\n> [!NOTE]\n> Fluent callout with **bold** and [Safe](https://example.com) + [Bad](javascript:alert(1)).\n\n| Task | Status |\n|---|---|\n| Ship | DONE |\n";
    let doc = parse_markdown(md);
    let payload = format_cf_html(&doc, false);

    let parse_hdr = |key: &str| -> usize {
        payload
            .lines()
            .find_map(|l| l.strip_prefix(key))
            .expect("header key present")
            .trim()
            .parse::<usize>()
            .expect("valid byte offset")
    };
    let start_html = parse_hdr("StartHTML:");
    let end_html = parse_hdr("EndHTML:");
    let start_frag = parse_hdr("StartFragment:");
    let end_frag = parse_hdr("EndFragment:");

    assert_eq!(end_html, payload.len());
    assert!(payload[start_html..].starts_with("<!DOCTYPE html>"));
    assert!(payload[..start_frag].ends_with("<!--StartFragment-->"));
    assert!(payload[end_frag..].starts_with("<!--EndFragment-->"));

    let fragment = &payload[start_frag..end_frag];
    assert!(fragment.contains("Q1 Plan — Café"));
    assert!(fragment.contains("#0067c0"));
    assert!(fragment.contains("#f0f6fc"));
    assert!(fragment.contains("https://example.com"));
    assert!(!fragment.contains("javascript:alert"));
    assert!(fragment.contains("<table"));
}
