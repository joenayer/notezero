//! Wave-4 exhaustive stress, boundary, fuzz, and round-trip invariant tests
//! covering every pure-Rust engine in `notezero::core`.

use notezero::core::agent_tools::{clean_ai_output, format_json_pretty};
use notezero::core::command_palette::{fuzzy_score, RecentFiles};
use notezero::core::diff_engine::{compute_unified_diff, diff_document};
use notezero::core::encoding::{
    compute_stats, convert_line_ending, decode_bytes, encode_bytes, Encoding, LineEnding,
};
use notezero::core::reader::{
    clean_llm_paste, detect_format, export_html, extract_outline, parse_document, DocFormat,
};
use notezero::core::reader_math::render_latex_math;
use notezero::core::reader_mermaid::parse_mermaid_card;
use notezero::core::reader_search::find_in_document;
use notezero::core::search::{find_next, find_prev, replace_all, SearchOptions};
use notezero::core::security::is_safe_link;
use notezero::core::session::{
    deserialize_session, serialize_session, SessionSnapshot, SessionTab,
};
use notezero::core::settings::Settings;
use notezero::core::syntax::tokenize_code_line;

#[test]
fn stress_50k_line_document_pipeline() {
    let mut text = String::with_capacity(50_000 * 32);
    for i in 0..50_000 {
        if i % 500 == 0 {
            text.push_str(&format!("# Heading {i}\n"));
        } else {
            text.push_str(&format!("line {i}: alpha beta gamma needle_{i}\n"));
        }
    }
    let stats = compute_stats(&text);
    assert!(stats.lines >= 50_000);
    assert!(stats.words >= 200_000);

    let opts = SearchOptions {
        case_sensitive: false,
        wrap_around: true,
        whole_word: false,
    };
    let hit = find_next(&text, "needle_49999", 0, opts);
    assert!(hit.is_some());
    let prev = find_prev(&text, "needle_1", text.len(), opts);
    assert!(prev.is_some());

    let (replaced, count) = replace_all(&text, "needle_49999", "FOUND_END", opts);
    assert_eq!(count, 1);
    assert!(replaced.contains("FOUND_END"));
}

#[test]
fn stress_pathological_markdown_unicode_rtl_emoji() {
    let nasty = concat!(
        "# 🚀 مرحبا بالعالم — Café naïve résumé\n",
        "```````rust\n",
        "fn main() { let s = \"unterminated;\n",
        "```\n",
        "> > > > > > deeply nested quote\n",
        "| A | B | C |\n",
        "|---|---|---|\n",
        "| 1 | 2 | 3 | 4 | 5 |\n",
        "| only_one_cell\n",
        "- [x] done\n",
        "- [ ] todo with combining e\u{0301} and ZWJ 👨‍👩‍👧‍👦\n",
        "$$\n\\frac{\\alpha + \\beta}{\\sqrt{x^2 + y^2}} \\sum_{i=1}^{n} \\infty\n$$\n",
        "```mermaid\n",
        "graph LR\n",
        "  A[Start] --> B{Decision}\n",
        "  B -->|Yes| C[Done]\n",
        "```\n",
    );
    assert_eq!(detect_format(Some("notes.md"), nasty), DocFormat::Markdown);
    let doc = parse_document(nasty, Some("notes.md"));
    assert!(!doc.blocks.is_empty());
    let outline = extract_outline(&doc);
    assert_eq!(outline.len(), 1);
    let html = export_html(&doc, "Stress <script>alert(1)</script>", false);
    assert!(!html.contains("<script>alert(1)</script>"));
    let hits = find_in_document(&doc, "مرحبا", false);
    assert!(!hits.is_empty());
}

#[test]
fn fuzz_cve_2026_20841_link_guard_adversarial() {
    let malicious = [
        "javascript:alert(1)",
        "JaVaScRiPt:alert(1)",
        "  \t\n javascript:void(0)",
        "vbscript:msgbox(1)",
        "data:text/html,<script>alert(1)</script>",
        "file:///C:/Windows/System32/cmd.exe",
        "ms-msdt:/id PCWDiagnostic",
        "search-ms:query=calc",
        "cmd://calc.exe",
        "\\\\evil-server\\share\\payload.exe",
        "",
        "   ",
    ];
    for url in malicious {
        assert!(!is_safe_link(url), "must reject malicious URL: {url:?}");
    }

    let safe = [
        "https://github.com/joenayer/notezero",
        "http://localhost:8080/health",
        "mailto:hello@example.com",
        "#section-heading",
    ];
    for url in safe {
        assert!(is_safe_link(url), "must allow safe URL: {url:?}");
    }
}

#[test]
fn fuzz_syntax_highlighter_all_languages_and_edge_cases() {
    let langs = [
        "rust",
        "rs",
        "python",
        "py",
        "javascript",
        "js",
        "ts",
        "tsx",
        "json",
        "sql",
        "bash",
        "sh",
        "ps1",
        "powershell",
        "c",
        "cpp",
        "go",
        "toml",
        "yaml",
        "unknown_lang",
        "",
    ];
    let lines = [
        "",
        "   ",
        "fn main() { let x = 0xDEAD_BEEF; // comment }",
        "\"unterminated string \\\" still going",
        "'unterminated single quote",
        "SELECT * FROM users WHERE id = 42 -- sql comment",
        "$LiteralPath = 'HKCU:\\Software\\*'; # ps comment",
        "🦀🚀✨ // unicode before and after",
    ];
    for lang in langs {
        for line in lines {
            let spans = tokenize_code_line(lang, line);
            let reconstructed: String = spans.iter().map(|s| &line[s.start..s.end]).collect();
            assert_eq!(
                reconstructed, line,
                "syntax highlighter must preserve exact line text for lang={lang:?}"
            );
        }
    }
}

#[test]
fn fuzz_agent_tools_json_and_ai_cleanup() {
    let bad_jsons = [
        "",
        "   ",
        "{",
        "[1, 2,",
        "{\"unterminated\": \"abc",
        "not json at all",
        "12345",
        "\"just a string\"",
    ];
    for bad in bad_jsons {
        assert!(
            format_json_pretty(bad).is_none(),
            "invalid JSON should return None: {bad:?}"
        );
    }

    let nested = r#"{"a":[1,true,null,{"b":"hello\nworld","c":[]}],"d":3.14}"#;
    let pretty = format_json_pretty(nested).expect("valid JSON");
    assert!(pretty.contains("  \"a\": ["));
    assert!(pretty.contains("    \"b\": \"hello\\nworld\""));

    let noisy =
        "Sure! Here's the cleaned text:\n\n# \u{200B}Hello\u{FEFF}   \nLine 2\t\t\n\n\n\nEnd";
    let report = clean_ai_output(&clean_llm_paste(noisy));
    assert!(report.removed_preamble);
    assert!(report.removed_zero_width >= 2);
    assert!(report.stripped_trailing_ws >= 2);
    assert!(!report.text.contains('\u{200B}'));
}

#[test]
fn fuzz_math_mermaid_and_diff_resilience() {
    let math_cases = [
        "",
        "\\frac{}{}",
        "\\sqrt{",
        "\\alpha\\beta\\gamma\\delta\\pi\\theta\\lambda\\infty\\neq\\leq\\geq",
        "x^{2} + y_{i} = z^{n+1}",
    ];
    for expr in math_cases {
        let _ = render_latex_math(expr);
    }

    let mermaid_cases = [
        "",
        "graph TD\nA --> B\nB --> C",
        "sequenceDiagram\nAlice->>Bob: Hi",
        "not valid mermaid {{{{",
    ];
    for src in mermaid_cases {
        let _ = parse_mermaid_card(src, 1);
    }

    let old = "a\nb\nc\nd\n";
    let new = "a\nb2\nc\ne\nf\n";
    let summary = compute_unified_diff(old, new, 2);
    assert!(summary.added > 0 && summary.removed > 0);
    let diff_doc = diff_document("test.txt", old, new);
    assert!(!diff_doc.blocks.is_empty());
}

#[test]
fn property_recent_files_and_fuzzy_score_invariants() {
    let mut rf = RecentFiles::new(3);
    rf.push("D:\\notezero\\a.md");
    rf.push("D:\\notezero\\b.md");
    rf.push("D:\\notezero\\c.md");
    rf.push("D:\\notezero\\A.MD"); // case-insensitive dedup moves to front
    assert_eq!(rf.entries().len(), 3);
    assert_eq!(rf.entries()[0], "D:\\notezero\\A.MD");

    rf.push("D:\\notezero\\d.md");
    assert_eq!(rf.entries().len(), 3);
    let raw = rf.serialize();
    let roundtrip = RecentFiles::deserialize(&raw, 3);
    assert_eq!(roundtrip.entries(), rf.entries());

    let exact = fuzzy_score("save", "Save").unwrap();
    let loose = fuzzy_score("save", "Status Bar View Toggle").unwrap();
    assert!(exact > loose);
    assert_eq!(fuzzy_score("", "Anything"), Some(0));
    assert!(fuzzy_score("zzz", "Save").is_none());
}

#[test]
fn fuzz_session_binary_and_settings_ini_resilience() {
    let snap = SessionSnapshot {
        active_index: 1,
        tabs: vec![
            SessionTab {
                path: Some("D:\\notezero\\README.md".to_owned()),
                title: "README.md".to_owned(),
                draft_text: Some("# Hello\nWorld".to_owned()),
                encoding: Encoding::Utf8,
                line_ending: LineEnding::Lf,
                dirty: false,
                cursor_byte: 5,
                scroll_y: 0,
            },
            SessionTab {
                path: None,
                title: "Untitled".to_owned(),
                draft_text: Some("Scratchpad 🚀".to_owned()),
                encoding: Encoding::Utf8Bom,
                line_ending: LineEnding::Crlf,
                dirty: true,
                cursor_byte: 0,
                scroll_y: 42,
            },
        ],
    };
    let bytes = serialize_session(&snap);
    let decoded = deserialize_session(&bytes).expect("valid session");
    assert_eq!(decoded.active_index, 1);
    assert_eq!(decoded.tabs.len(), 2);
    assert_eq!(decoded.tabs[1].draft_text.as_deref(), Some("Scratchpad 🚀"));

    // Truncated / garbage session payloads must return Err without panicking
    for cut in [0usize, 1, 3, 4, 8, bytes.len().saturating_sub(1)] {
        assert!(deserialize_session(&bytes[..cut]).is_err());
    }
    assert!(deserialize_session(b"BAD!1234567890").is_err());

    // Out-of-range settings values must clamp safely
    let wild_ini = "[general]\nfont_size=9999\nzoom_percent=-50\nauto_save_delay_ms=1\nwindow_w=10\nwindow_h=99999\n";
    let parsed = Settings::parse_ini(wild_ini);
    assert_eq!(parsed.font_size, 72);
    assert_eq!(parsed.zoom_percent, 25);
    assert_eq!(parsed.auto_save_delay_ms, 250);
    assert_eq!(parsed.window_w, 320);
    assert_eq!(parsed.window_h, 4320);

    // Encoding round-trip across all supported encodings
    let sample = "Hello NoteZero — line1\nline2";
    for enc in [
        Encoding::Utf8,
        Encoding::Utf8Bom,
        Encoding::Utf16Le,
        Encoding::Utf16Be,
    ] {
        let (encoded, lossy) = encode_bytes(sample, enc, LineEnding::Crlf);
        assert!(!lossy);
        let dec = decode_bytes(&encoded);
        assert_eq!(dec.text, sample);
        assert_eq!(convert_line_ending(&dec.text, LineEnding::Lf), sample);
    }
}

#[test]
fn adversarial_markdown_redos_depth_and_cve_2026_20841_hardening() {
    use notezero::core::reader::parse_document;
    use notezero::core::security::is_safe_link;
    use std::time::Instant;

    // 1. CVE-2026-20841: HTML-entity-encoded colons must never bypass is_safe_link.
    for evil in [
        "javascript&#58;alert(1)",
        "javascript&#x3A;alert(1)",
        "javascript&#x3a;alert(1)",
        "javascript&colon;alert(1)",
        "vbscript&colon;msgbox(1)",
        "file&#58;///C:/Windows/win.ini",
    ] {
        assert!(!is_safe_link(evil), "expected unsafe link for {evil}");
    }
    assert!(is_safe_link("https://example.com/a?x=1&colon;=2"));
    assert!(is_safe_link("docs/guide.md#sec&#58;1"));

    // 2. Parser ReDoS payloads must finish in linear time (< 250 ms even in debug builds).
    let payloads = [
        "*a ".repeat(20_000),
        "[".repeat(20_000),
        "&".repeat(50_000),
        "`".repeat(10_000),
        format!("{} leaf", "> ".repeat(10_000)),
    ];
    for (idx, payload) in payloads.iter().enumerate() {
        let t0 = Instant::now();
        let doc = parse_document(payload, Some("evil.md"));
        let elapsed_ms = t0.elapsed().as_millis();
        assert!(
            !doc.blocks.is_empty(),
            "payload {idx} should produce blocks"
        );
        assert!(
            elapsed_ms < 250,
            "adversarial payload {idx} took {elapsed_ms} ms (possible ReDoS regression)"
        );
    }
}
