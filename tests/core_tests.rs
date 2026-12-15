//! Comprehensive test suite for NoteZero's 100% safe Rust core.

use notezero::core::encoding::{
    compute_stats, convert_line_ending, cursor_line_col, decode_bytes, decode_bytes_with,
    detect_line_ending, encode_bytes, is_dot_log, Encoding, LineEnding,
};
use notezero::core::reader::{
    clean_llm_paste, detect_format, export_html, extract_outline, format_cf_html, parse_document,
    parse_markdown, spans_plain_text, toggle_task_line, AlertKind, Align, DiffLineKind, DocBlock,
    DocFormat,
};
use notezero::core::search::{
    find_all, find_next, find_prev, match_summary, replace_all, SearchOptions,
};
use notezero::core::security::{escape_html, is_safe_link};
use notezero::core::settings::{AccentMode, ReaderMode, Settings, ThemeMode};
use notezero::core::undo::UndoStack;

// --- Security (CVE-2026-20841) ---

#[test]
fn security_allows_safe_schemes_and_anchors() {
    assert!(is_safe_link("https://spec.commonmark.org/"));
    assert!(is_safe_link("http://example.com/docs?v=1&mode=fast"));
    assert!(is_safe_link("mailto:dev@example.com"));
    assert!(is_safe_link("#release-checklist"));
    assert!(is_safe_link("docs/guide.md"));
    assert!(is_safe_link("./README.md#install"));
}

#[test]
fn security_blocks_cve_2026_20841_payloads() {
    let malicious = [
        "",
        "   ",
        "file:///C:/Windows/System32/calc.exe",
        "file://attacker.com/share/payload.cmd",
        "smb://attacker.com/share/run.exe",
        "\\\\attacker.com\\share\\payload.exe",
        "//attacker.com/share/payload.exe",
        "javascript:alert(1)",
        "JAVASCRIPT:void(0)",
        "data:text/html,<script>alert(1)</script>",
        "vbscript:msgbox(1)",
        "ms-msdt:/id PCWDiagnostic",
        "search-ms:query=evil",
        "C:\\Windows\\System32\\cmd.exe",
        "C:/Windows/notepad.exe",
        "../secret.md",
        "scripts/run.bat",
        "tools/installer.msi",
        "payload.ps1",
        "evil.lnk",
        "https://example.com\nX-Injected: true",
    ];
    for url in malicious {
        assert!(
            !is_safe_link(url),
            "expected unsafe link to be blocked: {url}"
        );
    }
}

#[test]
fn security_escapes_html_entities() {
    assert_eq!(
        escape_html("<script>alert(\"x\" & 'y')</script>"),
        "&lt;script&gt;alert(&quot;x&quot; &amp; &#39;y&#39;)&lt;/script&gt;"
    );
}

// --- Encoding & Metrics ---

#[test]
fn encoding_utf8_and_utf8_bom_roundtrip() {
    let text = "Hello NoteZero — café 🦀\nLine 2";
    let (utf8_bytes, lossy) = encode_bytes(text, Encoding::Utf8, LineEnding::Lf);
    assert!(!lossy);
    let dec = decode_bytes(&utf8_bytes);
    assert_eq!(dec.encoding, Encoding::Utf8);
    assert_eq!(dec.line_ending, LineEnding::Lf);
    assert_eq!(dec.text, text);

    let (bom_bytes, _) = encode_bytes(text, Encoding::Utf8Bom, LineEnding::Crlf);
    assert!(bom_bytes.starts_with(&[0xEF, 0xBB, 0xBF]));
    let dec_bom = decode_bytes(&bom_bytes);
    assert_eq!(dec_bom.encoding, Encoding::Utf8Bom);
    assert_eq!(dec_bom.line_ending, LineEnding::Crlf);
    assert_eq!(dec_bom.text, text);
}

#[test]
fn encoding_utf16_le_be_with_surrogate_pairs() {
    let text = "Emoji 👩🏽‍💻 and CJK 王秀英\nSecond line";
    for enc in [Encoding::Utf16Le, Encoding::Utf16Be] {
        let (bytes, lossy) = encode_bytes(text, enc, LineEnding::Crlf);
        assert!(!lossy);
        let dec = decode_bytes(&bytes);
        assert_eq!(dec.encoding, enc);
        assert_eq!(dec.line_ending, LineEnding::Crlf);
        assert_eq!(dec.text, text);
    }
}

#[test]
fn encoding_windows1252_ansi_and_lossy_detection() {
    // 0x80 = Euro (€), 0x93/0x94 = smart quotes, 0x81 = undefined cp1252 slot
    let valid_cp1252 = [b'P', b'r', b'i', b'c', b'e', b' ', 0x80, b'1', b'0'];
    let dec = decode_bytes(&valid_cp1252);
    assert_eq!(dec.encoding, Encoding::Ansi);
    assert!(!dec.lossy_ansi);
    assert_eq!(dec.text, "Price €10");

    let lossy_cp1252 = [b'A', 0x81, b'B'];
    let dec_lossy = decode_bytes(&lossy_cp1252);
    assert_eq!(dec_lossy.encoding, Encoding::Ansi);
    assert!(dec_lossy.lossy_ansi);

    let (enc_lossy, was_lossy) = encode_bytes("Hello 🦀", Encoding::Ansi, LineEnding::Lf);
    assert!(was_lossy);
    assert_eq!(enc_lossy, b"Hello ?");

    let forced = decode_bytes_with(&valid_cp1252, Encoding::Ansi);
    assert_eq!(forced.text, "Price €10");
}

#[test]
fn encoding_line_endings_and_dot_log() {
    assert_eq!(detect_line_ending("a\r\nb\r\n"), LineEnding::Crlf);
    assert_eq!(detect_line_ending("a\nb\n"), LineEnding::Lf);
    assert_eq!(detect_line_ending("a\rb\r"), LineEnding::Cr);
    assert_eq!(
        convert_line_ending("a\r\nb\rc\n", LineEnding::Lf),
        "a\nb\nc\n"
    );
    assert_eq!(convert_line_ending("a\nb", LineEnding::Crlf), "a\r\nb");
    assert!(is_dot_log(".LOG\nfirst entry"));
    assert!(is_dot_log(".LOG\r\nfirst entry"));
    assert!(!is_dot_log(" .LOG\nnot first"));
}

#[test]
fn encoding_stats_and_cursor_line_col() {
    let text = "Hello world\nCafé 🦀 line";
    let stats = compute_stats(text);
    assert_eq!(stats.lines, 2);
    assert_eq!(stats.words, 5);
    assert_eq!(stats.reading_minutes, 1);
    assert_eq!(cursor_line_col(text, 0), (1, 1));
    assert_eq!(cursor_line_col(text, 6), (1, 7));
    let line2_start = "Hello world\n".len();
    assert_eq!(cursor_line_col(text, line2_start), (2, 1));
    assert_eq!(cursor_line_col(text, text.len()), (2, 12));
}

// --- Search & Replace ---

#[test]
fn search_find_next_prev_wrap_and_whole_word() {
    let hay = "Rust rusting RUST rust";
    let ci = SearchOptions {
        case_sensitive: false,
        wrap_around: true,
        whole_word: true,
    };
    let all = find_all(hay, "rust", ci);
    assert_eq!(all.len(), 3); // skips "rusting"

    let first = find_next(hay, "rust", 0, ci).unwrap();
    assert_eq!(&hay[first.start..first.end], "Rust");
    let wrapped = find_next(hay, "rust", hay.len(), ci).unwrap();
    assert_eq!(wrapped, first);

    let prev = find_prev(hay, "rust", 0, ci).unwrap();
    assert_eq!(&hay[prev.start..prev.end], "rust");

    let (cur, total) = match_summary(hay, "rust", first.start, ci);
    assert_eq!((cur, total), (1, 3));
}

#[test]
fn search_case_sensitive_and_no_wrap() {
    let hay = "alpha Alpha ALPHA";
    let opts = SearchOptions {
        case_sensitive: true,
        wrap_around: false,
        whole_word: false,
    };
    let m = find_next(hay, "Alpha", 0, opts).unwrap();
    assert_eq!(m.start, 6);
    assert!(find_next(hay, "Alpha", 7, opts).is_none());
    assert!(find_prev(hay, "Alpha", 6, opts).is_none());
}

#[test]
fn search_replace_all_never_loops_infinitely() {
    let opts = SearchOptions::default();
    let (out, count) = replace_all("foo bar foo", "foo", "foobarfoo", opts);
    assert_eq!(count, 2);
    assert_eq!(out, "foobarfoo bar foobarfoo");

    let (same, zero) = replace_all("abc", "", "x", opts);
    assert_eq!(zero, 0);
    assert_eq!(same, "abc");
}

// --- Undo / Redo ---

#[test]
fn undo_stack_deduplicates_and_clamps_to_128() {
    let mut stack = UndoStack::new("v0".to_owned());
    stack.push("v0".to_owned()); // duplicate ignored
    assert!(!stack.can_undo());

    for i in 1..=150 {
        stack.push(format!("v{i}"));
    }
    assert_eq!(stack.len(), 128);
    assert_eq!(stack.current(), "v150");
    assert_eq!(stack.undo(), Some("v149"));
    assert_eq!(stack.redo(), Some("v150"));
    assert_eq!(stack.undo(), Some("v149"));
    stack.push("branch".to_owned());
    assert!(!stack.can_redo());
    assert_eq!(stack.current(), "branch");
}

// --- Settings INI ---

#[test]
fn settings_ini_roundtrip_and_safe_clamping() {
    let mut s = Settings {
        font_name: "Cascadia Code".to_owned(),
        font_size: 14,
        zoom_percent: 125,
        theme: ThemeMode::Dark,
        reader_mode: ReaderMode::Split,
        ..Default::default()
    };
    s.add_recent("C:\\docs\\notes.md");
    s.add_recent("C:\\docs\\README.md");
    s.add_recent("C:\\DOCS\\NOTES.MD"); // deduplicates case-insensitively

    let ini = s.to_ini();
    let parsed = Settings::parse_ini(&ini);
    assert_eq!(parsed.font_name, "Cascadia Code");
    assert_eq!(parsed.font_size, 14);
    assert_eq!(parsed.zoom_percent, 125);
    assert_eq!(parsed.theme, ThemeMode::Dark);
    assert_eq!(parsed.reader_mode, ReaderMode::Split);
    assert_eq!(parsed.recent_files.len(), 2);
    assert_eq!(parsed.recent_files[0], "C:\\DOCS\\NOTES.MD");

    let extreme = "[general]\nfont_size=999\nzoom_percent=5\nwindow_w=50\nwindow_h=99999\n";
    let clamped = Settings::parse_ini(extreme);
    assert_eq!(clamped.font_size, 72);
    assert_eq!(clamped.zoom_percent, 25);
    assert_eq!(clamped.window_w, 320);
    assert_eq!(clamped.window_h, 4320);
}

// --- Markdown, Frontmatter, Alerts, Tasklists, Outline, LLM Paste ---

#[test]
fn reader_frontmatter_and_gfm_alerts() {
    let md = "---\ntitle: Spec\nauthor: Joel\n---\n\n> [!WARNING]\n> Watch out!\n\n> [!TIP]\n> Use shortcuts.\n";
    let doc = parse_markdown(md);
    assert!(matches!(&doc.blocks[0], DocBlock::Frontmatter { entries } if entries.len() == 2));
    assert!(matches!(
        &doc.blocks[1],
        DocBlock::Alert {
            kind: AlertKind::Warning,
            ..
        }
    ));
    assert!(matches!(
        &doc.blocks[2],
        DocBlock::Alert {
            kind: AlertKind::Tip,
            ..
        }
    ));
}

#[test]
fn reader_task_toggle_and_outline() {
    let md = "# Title\n\n## Tasks\n\n- [ ] First\n- [x] Second\n";
    let doc = parse_markdown(md);
    let outline = extract_outline(&doc);
    assert_eq!(outline.len(), 2);
    assert_eq!(outline[0].title, "Title");
    assert_eq!(outline[0].level, 1);
    assert_eq!(outline[1].title, "Tasks");
    assert_eq!(outline[1].source_line, 3);

    let toggled = toggle_task_line(md, 5).unwrap();
    assert!(toggled.contains("- [x] First"));
    let toggled_back = toggle_task_line(&toggled, 5).unwrap();
    assert!(toggled_back.contains("- [ ] First"));
}

#[test]
fn reader_clean_llm_paste_unescapes_json_strings() {
    let pasted = "# Heading\\n\\n- Item 1\\n\\t- Nested \\\"quoted\\\"";
    let cleaned = clean_llm_paste(pasted);
    assert_eq!(cleaned, "# Heading\n\n- Item 1\n\t- Nested \"quoted\"");

    // Normal text with no escaped newlines stays untouched
    let normal = "C:\\Users\\joel\\notes.txt";
    assert_eq!(clean_llm_paste(normal), normal);
}

// --- Multi-Format Auto-Reader ---

#[test]
fn reader_json_and_jsonl_validation() {
    let doc = parse_document("{\"app\":\"NoteZero\",\"fast\":true}", Some("config.json"));
    assert_eq!(doc.format, DocFormat::Json);
    assert!(matches!(&doc.blocks[0], DocBlock::Badge { ok: true, .. }));
    assert!(
        matches!(&doc.blocks[1], DocBlock::CodeBlock { code, .. } if code.contains("  \"app\": \"NoteZero\""))
    );

    let jsonl = "{\"id\":1}\n{\"id\":2}\n";
    let doc_l = parse_document(jsonl, Some("events.jsonl"));
    assert!(
        matches!(&doc_l.blocks[0], DocBlock::Badge { label, ok: true, .. } if label == "Valid JSONL")
    );

    let bad = parse_document("{broken:", Some("bad.json"));
    assert!(matches!(&bad.blocks[0], DocBlock::Badge { ok: false, .. }));
}

#[test]
fn reader_csv_and_tsv_rfc4180_table() {
    let csv = "Name,Role,Score\n\"Doe, Jane\",\"Lead \"\"Eng\"\"\",98.5\nAlex,QA,100\n";
    let doc = parse_document(csv, Some("team.csv"));
    assert_eq!(doc.format, DocFormat::Csv);
    match &doc.blocks[1] {
        DocBlock::Table {
            headers,
            alignments,
            rows,
            ..
        } => {
            assert_eq!(headers.len(), 3);
            assert_eq!(rows.len(), 2);
            assert_eq!(spans_plain_text(&rows[0][0]), "Doe, Jane");
            assert_eq!(spans_plain_text(&rows[0][1]), "Lead \"Eng\"");
            assert_eq!(alignments[2], Align::Right);
        }
        other => panic!("expected Table, got {other:?}"),
    }

    let tsv = parse_document("A\tB\n1\t2\n", Some("data.tsv"));
    assert_eq!(tsv.format, DocFormat::Tsv);
}

#[test]
fn reader_log_diff_yaml_toml() {
    let log = parse_document(
        "2026-12-14 INFO Boot\n2026-12-14 WARN Low mem\n2026-12-14 ERROR Crash\n",
        Some("app.log"),
    );
    assert_eq!(log.format, DocFormat::Log);
    assert!(matches!(
        &log.blocks[0],
        DocBlock::Badge {
            label,
            ok: false,
            detail
        } if label == "LOG"
            && detail.contains("1 ERROR")
            && detail.contains("1 WARN")
            && detail.contains("1 INFO")
    ));
    assert!(matches!(&log.blocks[1], DocBlock::LogLine { level, .. } if level == "INFO"));
    assert!(matches!(&log.blocks[2], DocBlock::LogLine { level, .. } if level == "WARN"));
    assert!(matches!(&log.blocks[3], DocBlock::LogLine { level, .. } if level == "ERROR"));

    let diff = parse_document(
        "diff --git a/x b/x\n@@ -1,2 +1,2 @@\n-old\n+new\n ctx\n",
        Some("fix.patch"),
    );
    assert_eq!(diff.format, DocFormat::Diff);
    assert!(matches!(
        &diff.blocks[0],
        DocBlock::DiffLine {
            kind: DiffLineKind::Header,
            ..
        }
    ));
    assert!(matches!(
        &diff.blocks[1],
        DocBlock::DiffLine {
            kind: DiffLineKind::Hunk,
            ..
        }
    ));
    assert!(matches!(
        &diff.blocks[2],
        DocBlock::DiffLine {
            kind: DiffLineKind::Removed,
            ..
        }
    ));
    assert!(matches!(
        &diff.blocks[3],
        DocBlock::DiffLine {
            kind: DiffLineKind::Added,
            ..
        }
    ));

    assert_eq!(detect_format(Some("app.yaml"), "k: v"), DocFormat::Yaml);
    assert_eq!(detect_format(Some("Cargo.toml"), "[pkg]"), DocFormat::Toml);
}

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
    assert!(dark.contains("<h1>Hello</h1>"));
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
    assert_eq!(
        csv_outline
            .iter()
            .map(|e| e.title.as_str())
            .collect::<Vec<_>>(),
        vec!["Owner", "Status", "Budget"]
    );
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
