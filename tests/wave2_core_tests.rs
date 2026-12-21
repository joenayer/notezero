//! Tests for Wave-2 core engines: syntax tokenizer, AI output cleaner,
//! JSON pretty-printer, fuzzy Command Palette matcher, RecentFiles, and Reader search.

use notezero::core::agent_tools::{clean_ai_output, format_json_pretty};
use notezero::core::command_palette::{fuzzy_score, RecentFiles};
use notezero::core::reader::parse_document;
use notezero::core::reader_search::find_in_document;
use notezero::core::syntax::{tokenize_code_line, SyntaxTokenKind};

fn assert_full_coverage(line: &str, spans: &[notezero::core::syntax::SyntaxSpan]) {
    if line.is_empty() {
        assert!(spans.is_empty());
        return;
    }
    let mut pos = 0usize;
    for sp in spans {
        assert_eq!(sp.start, pos);
        assert!(sp.end > sp.start);
        assert!(line.is_char_boundary(sp.start));
        assert!(line.is_char_boundary(sp.end));
        pos = sp.end;
    }
    assert_eq!(pos, line.len());
}

#[test]
fn syntax_rust_keywords_strings_numbers_macros_and_comments() {
    let line = "pub fn answer() -> usize { println!(\"ok {}\", 42); // note }";
    let spans = tokenize_code_line("rust", line);
    assert_full_coverage(line, &spans);
    assert!(spans.iter().any(|s| s.kind == SyntaxTokenKind::Keyword));
    assert!(spans.iter().any(|s| s.kind == SyntaxTokenKind::TypeName));
    assert!(spans.iter().any(|s| s.kind == SyntaxTokenKind::MacroOrAttr));
    assert!(spans.iter().any(|s| s.kind == SyntaxTokenKind::StringLit));
    assert!(spans.iter().any(|s| s.kind == SyntaxTokenKind::Number));
    assert!(spans.iter().any(|s| s.kind == SyntaxTokenKind::Comment));
}

#[test]
fn syntax_python_sql_shell_and_multibyte_utf8_safe() {
    let py = "@decorator\ndef greet(): return \"héllo 🚀 世界\" # comment";
    for l in py.lines() {
        let spans = tokenize_code_line("python", l);
        assert_full_coverage(l, &spans);
    }

    let sql = "SELECT id, name FROM users WHERE active = true -- filter";
    let sql_spans = tokenize_code_line("sql", sql);
    assert_full_coverage(sql, &sql_spans);
    assert!(sql_spans.iter().any(|s| s.kind == SyntaxTokenKind::Keyword));
    assert!(sql_spans.iter().any(|s| s.kind == SyntaxTokenKind::Comment));

    let sh = "export PATH=\"$HOME/bin\" # shell var";
    let sh_spans = tokenize_code_line("bash", sh);
    assert_full_coverage(sh, &sh_spans);
    assert!(sh_spans.iter().any(|s| s.kind == SyntaxTokenKind::Keyword));
    assert!(sh_spans
        .iter()
        .any(|s| s.kind == SyntaxTokenKind::StringLit));
}

#[test]
fn clean_ai_output_strips_zw_trailing_ws_blank_runs_and_preamble() {
    let raw = "Sure! Here is the cleaned config:\r\n\r\n# Title\u{200B}   \r\n\r\n\r\n\r\nBody\u{FEFF}\t\r\n";
    let report = clean_ai_output(raw);
    assert!(report.removed_preamble);
    assert_eq!(report.removed_zero_width, 2);
    assert!(report.stripped_trailing_ws >= 4);
    assert!(report.text.starts_with("# Title\n"));
    assert!(!report.text.contains("\n\n\n\n"));
    assert!(!report.text.contains('\u{200B}'));
}

#[test]
fn issue_88_clean_ai_preserves_zwj_emoji_and_scripts_while_stripping_stray_zw() {
    let family = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}\u{200D}\u{1F466}";
    let rainbow = "\u{1F3F3}\u{FE0F}\u{200D}\u{1F308}";
    let technologist = "\u{1F469}\u{200D}\u{1F4BB}";
    let facepalm_tone = "\u{1F926}\u{1F3FD}\u{200D}\u{2642}\u{FE0F}";
    let persian = "\u{0645}\u{06CC}\u{200C}\u{062E}\u{0648}\u{0627}\u{0647}\u{0645}";

    let raw = format!(
        "Zero-width\u{200B}space.\n\
         Family: {family} Rainbow: {rainbow} Dev: {technologist} Tone: {facepalm_tone}\n\
         Persian: {persian}\n\
         Ident: foo\u{200D}bar and baz\u{200C}qux and \u{FEFF}bom\u{200D}\n"
    );
    let report = clean_ai_output(&raw);

    // Valid ZWJ emoji sequences and Persian ZWNJ must be preserved verbatim
    assert!(
        report.text.contains(family),
        "family ZWJ emoji must be preserved, got: {:?}",
        report.text
    );
    assert!(
        report.text.contains(rainbow),
        "rainbow flag VS16+ZWJ emoji must be preserved, got: {:?}",
        report.text
    );
    assert!(
        report.text.contains(technologist),
        "technologist ZWJ emoji must be preserved, got: {:?}",
        report.text
    );
    assert!(
        report.text.contains(facepalm_tone),
        "skin-tone+ZWJ+gender emoji must be preserved, got: {:?}",
        report.text
    );
    assert!(
        report.text.contains(persian),
        "Persian ZWNJ must be preserved, got: {:?}",
        report.text
    );

    // Stray/adversarial zero-width chars in prose/identifiers must still be stripped
    assert!(report.text.contains("Zero-widthspace."));
    assert!(report.text.contains("Ident: foobar and bazqux and bom"));
    assert!(!report.text.contains('\u{200B}'));
    assert!(!report.text.contains('\u{FEFF}'));
    // Exactly 5 stray zero-width chars stripped: \u{200B}, foo\u{200D}bar, baz\u{200C}qux, \u{FEFF}, trailing \u{200D}
    assert_eq!(report.removed_zero_width, 5);
}

#[test]
fn format_json_pretty_handles_nested_and_rejects_invalid() {
    let compact = r#"{"a":1,"b":[true,{"c":"x \"y\" z"},[]]}"#;
    let pretty = format_json_pretty(compact).expect("valid JSON should format");
    assert!(pretty.contains("  \"a\": 1,"));
    assert!(pretty.contains("\"x \\\"y\\\" z\""));
    assert!(pretty.contains("[]"));

    assert_eq!(format_json_pretty("not json"), None);
    assert_eq!(format_json_pretty("{\"unclosed\": [1, 2"), None);
    assert_eq!(format_json_pretty("{\"mismatched\": ]}"), None);
}

#[test]
fn fuzzy_score_ranks_exact_prefix_boundary_and_rejects_mismatch() {
    let exact = fuzzy_score("Auto-Save", "Auto-Save").expect("exact");
    let prefix = fuzzy_score("auto", "Auto-Save").expect("prefix");
    let boundary = fuzzy_score("as", "Auto-Save").expect("boundary");
    let subseq = fuzzy_score("av", "Auto-Save").expect("subseq");
    assert!(exact > prefix);
    assert!(prefix > boundary);
    assert!(boundary > subseq);
    assert_eq!(fuzzy_score("", "Anything"), Some(0));
    assert_eq!(fuzzy_score("xyz", "Auto-Save"), None);
}

#[test]
fn recent_files_dedupes_case_insensitively_caps_and_roundtrips() {
    let mut rf = RecentFiles::new(3);
    rf.push("D:\\notezero\\a.md");
    rf.push("D:\\notezero\\b.md");
    rf.push("d:\\notezero\\A.MD");
    assert_eq!(rf.entries().len(), 2);
    assert_eq!(rf.entries()[0], "d:\\notezero\\A.MD");

    rf.push("D:\\notezero\\c.md");
    rf.push("D:\\notezero\\d.md");
    assert_eq!(rf.entries().len(), 3);
    assert_eq!(rf.entries()[0], "D:\\notezero\\d.md");

    let serialized = rf.serialize();
    let restored = RecentFiles::deserialize(&serialized, 3);
    assert_eq!(restored.entries(), rf.entries());
}

#[test]
fn find_in_document_finds_matches_across_headings_code_tables_and_logs() {
    let md = "# Alpha Guide\n\nUse `alpha()` here.\n\n| Col | Val |\n|---|---|\n| k | ALPHA |\n";
    let doc = parse_document(md, Some("guide.md"));
    let ci = find_in_document(&doc, "alpha", false);
    assert_eq!(ci.len(), 3);
    let cs = find_in_document(&doc, "ALPHA", true);
    assert_eq!(cs.len(), 1);
    assert!(find_in_document(&doc, "", false).is_empty());

    let log_doc = parse_document(
        "2026-12-15 INFO ready\n2026-12-15 ERROR timeout\n",
        Some("a.log"),
    );
    let log_hits = find_in_document(&log_doc, "timeout", false);
    assert_eq!(log_hits.len(), 1);
}
