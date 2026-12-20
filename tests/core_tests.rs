//! Comprehensive test suite for NoteZero's 100% safe Rust core.

use notezero::core::encoding::{
    compute_stats, convert_line_ending, cursor_line_col, decode_bytes, decode_bytes_with,
    detect_line_ending, encode_bytes, is_dot_log, Encoding, LineEnding,
};
use notezero::core::reader::{
    clean_llm_paste, detect_format, extract_outline, parse_document, parse_markdown,
    spans_plain_text, toggle_task_line, AlertKind, Align, DiffLineKind, DocBlock, DocFormat,
};
use notezero::core::search::{
    find_all, find_next, find_prev, match_summary, replace_all, SearchOptions,
};
use notezero::core::security::{escape_html, is_safe_link};
use notezero::core::settings::{ReaderMode, Settings, ThemeMode};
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
        DocBlock::Badge { label, .. } if label == "DIFF"
    ));
    assert!(matches!(
        &diff.blocks[1],
        DocBlock::DiffLine {
            kind: DiffLineKind::Header,
            ..
        }
    ));
    assert!(matches!(
        &diff.blocks[2],
        DocBlock::DiffLine {
            kind: DiffLineKind::Hunk,
            ..
        }
    ));
    assert!(matches!(
        &diff.blocks[3],
        DocBlock::DiffLine {
            kind: DiffLineKind::Removed,
            ..
        }
    ));
    assert!(matches!(
        &diff.blocks[4],
        DocBlock::DiffLine {
            kind: DiffLineKind::Added,
            ..
        }
    ));

    assert_eq!(detect_format(Some("app.yaml"), "k: v"), DocFormat::Yaml);
    assert_eq!(detect_format(Some("Cargo.toml"), "[pkg]"), DocFormat::Toml);
}

#[test]
fn cve_2026_20841_windows_trailing_dot_ads_and_extensions_blocked() {
    use notezero::core::security::is_safe_link;

    // Windows ShellExecuteW strips trailing dots and spaces from filenames.
    assert!(!is_safe_link("payload.exe."));
    assert!(!is_safe_link("payload.exe..."));
    assert!(!is_safe_link("payload.bat "));
    assert!(!is_safe_link("subdir/run.ps1 ."));
    // NTFS Alternate Data Streams & additional dangerous Windows formats.
    assert!(!is_safe_link("notes.txt:hidden.exe"));
    assert!(!is_safe_link("notes.md::$DATA"));
    assert!(!is_safe_link("help.chm"));
    assert!(!is_safe_link("app.appref-ms"));
    assert!(!is_safe_link("diag.diagcab"));
    // Benign relative links remain allowed.
    assert!(is_safe_link("docs/README.md"));
    assert!(is_safe_link("notes/spec.txt#section-2"));
}

#[test]
fn exported_html_includes_strict_offline_csp() {
    use notezero::core::reader_html::{export_html, export_print_html};

    let doc = parse_document("# Hello\n\nBody text.", Some("doc.md"));
    let static_html = export_html(&doc, "Hello", false);
    assert!(static_html.contains(
        "<meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; style-src 'unsafe-inline';\">"
    ));

    let print_html = export_print_html(&doc, "Hello", "# Hello");
    assert!(print_html.contains(
        "content=\"default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline';\""
    ));
    assert!(print_html.contains("window.print()"));
}

#[test]
fn markdown_line_numbers_accurate_on_large_document() {
    let mut md = String::new();
    for i in 1..=200 {
        md.push_str(&format!("# Heading {i}\n\nParagraph {i}\n\n"));
    }
    let doc = parse_document(&md, Some("big.md"));
    let heading_lines: Vec<usize> = doc
        .blocks
        .iter()
        .filter_map(|b| match b {
            DocBlock::Heading { source_line, .. } => Some(*source_line),
            _ => None,
        })
        .collect();
    assert_eq!(heading_lines.len(), 200);
    assert_eq!(heading_lines[0], 1);
    assert_eq!(heading_lines[1], 5);
    assert_eq!(heading_lines[199], 797);
}

#[test]
fn goto_line_parser_handles_edge_and_worst_case_inputs() {
    use notezero::core::search::parse_goto_line;

    assert_eq!(parse_goto_line("1", 100), Some(1));
    assert_eq!(parse_goto_line("  42 ", 100), Some(42));
    assert_eq!(parse_goto_line("42:15", 100), Some(42));
    assert_eq!(parse_goto_line("9999", 100), Some(100));
    assert_eq!(parse_goto_line("1", 0), Some(1));
    assert_eq!(parse_goto_line("0", 100), None);
    assert_eq!(parse_goto_line("-5", 100), None);
    assert_eq!(parse_goto_line("", 100), None);
    assert_eq!(parse_goto_line("   ", 100), None);
    assert_eq!(parse_goto_line("abc", 100), None);
    assert_eq!(parse_goto_line("999999999999999999999999999999", 100), None);
}

#[test]
fn step_zoom_handles_wheel_notches_touchpad_and_clamps() {
    use notezero::core::settings::step_zoom;

    assert_eq!(step_zoom(100, 120), 110);
    assert_eq!(step_zoom(100, -120), 90);
    assert_eq!(step_zoom(100, 240), 120);
    assert_eq!(step_zoom(100, 60), 110);
    assert_eq!(step_zoom(100, -30), 90);
    assert_eq!(step_zoom(100, 0), 100);
    assert_eq!(step_zoom(495, 120), 500);
    assert_eq!(step_zoom(30, -120), 25);
    assert_eq!(step_zoom(25, -120), 25);
    assert_eq!(step_zoom(500, 120), 500);
}

#[test]
fn format_copy_code_notice_handles_lang_and_pluralization() {
    use notezero::core::agent_tools::format_copy_code_notice;

    assert_eq!(
        format_copy_code_notice("fn main() {}", "rust"),
        "Copied rust code block (1 line)"
    );
    assert_eq!(
        format_copy_code_notice("a\nb\nc\n", ""),
        "Copied code block (3 lines)"
    );
    assert_eq!(
        format_copy_code_notice("", "json"),
        "Copied empty code block"
    );
    assert_eq!(
        format_copy_code_notice("   \n", ""),
        "Copied code block (1 line)"
    );
}

#[test]
fn reader_tooltips_handle_safe_blocked_long_urls_and_code_langs() {
    use notezero::core::agent_tools::{format_copy_code_tooltip, format_reader_link_tooltip};

    assert_eq!(
        format_reader_link_tooltip("https://github.com/joenayer/notezero"),
        "Open link: https://github.com/joenayer/notezero"
    );
    assert_eq!(
        format_reader_link_tooltip("#section-1"),
        "Jump to heading: #section-1"
    );
    assert_eq!(
        format_reader_link_tooltip("file:///C:/Windows/System32/cmd.exe"),
        "Blocked untrusted link (CVE-2026-20841)"
    );
    assert_eq!(
        format_reader_link_tooltip("payload.exe."),
        "Blocked untrusted link (CVE-2026-20841)"
    );
    let long_url = format!("https://example.com/{}", "a".repeat(200));
    let tip = format_reader_link_tooltip(&long_url);
    assert!(tip.starts_with("Open link: https://example.com/"));
    assert!(tip.ends_with('…'));
    assert!(tip.chars().count() <= 132);

    assert_eq!(format_copy_code_tooltip("rust"), "Copy rust code block");
    assert_eq!(format_copy_code_tooltip("  "), "Copy code block");
    let long_lang = "typescript-react-component-example-very-long-tag";
    let lang_tip = format_copy_code_tooltip(long_lang);
    assert!(lang_tip.starts_with("Copy "));
    assert!(lang_tip.ends_with(" code block"));
    assert!(lang_tip.chars().count() <= 52);
}

#[test]
fn undo_stack_byte_budget_evicts_oldest_and_flags_oversized() {
    use notezero::core::undo::{UndoStack, MAX_SINGLE_UNDO_BYTES, MAX_UNDO_BUDGET_BYTES};

    assert_eq!(MAX_UNDO_BUDGET_BYTES, 32 * 1024 * 1024);
    assert_eq!(MAX_SINGLE_UNDO_BYTES, 16 * 1024 * 1024);

    // Byte budget of 30 bytes (max single snapshot 15 bytes): retains <= 30 bytes while keeping >= 2.
    let mut stack = UndoStack::with_budget("aaaaaaaaaa".into(), 128, 30);
    assert!(stack.push("bbbbbbbbbb".into()));
    assert!(stack.push("cccccccccc".into()));
    assert!(stack.push("dddddddddd".into()));
    assert!(stack.total_bytes() <= 30);
    assert_eq!(stack.undo(), Some("cccccccccc"));
    assert_eq!(stack.redo(), Some("dddddddddd"));
    assert!(!stack.is_budget_exceeded());

    // Oversized (> max_bytes / 2) flags budget_exceeded without blowing up memory.
    assert!(!stack.push("x".repeat(16)));
    assert!(stack.is_budget_exceeded());

    // Lazy-seeded empty stack (large file open -> Replace All) records before -> after cleanly.
    let mut lazy = UndoStack::new_empty();
    let before = "## Section 1\n".repeat(1024);
    let after = "## Chapter 1\n".repeat(1024);
    assert!(lazy.record_transition(&before, after.clone()));
    assert_eq!(lazy.undo(), Some(before.as_str()));
    assert_eq!(lazy.redo(), Some(after.as_str()));
}
