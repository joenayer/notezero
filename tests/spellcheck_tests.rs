use notezero::core::spellcheck::{
    apply_spell_correction, extract_prose_words, should_spellcheck_path, SpellIssue,
};

#[test]
fn spellcheck_tokenizer_skips_code_urls_and_identifiers() {
    let md = "# Helo World\n\nCheck https://example.com/typoo and `inln_code` plus `snake_case_id`.\n\n```rust\nlet mispeled_code = 0xDEADBEEF;\n```\n\nReal prose with a mispeled word and camelCaseIdent.\n";
    let words = extract_prose_words(md);
    let texts: Vec<&str> = words.iter().map(|w| w.word.as_str()).collect();

    assert!(texts.contains(&"Helo"));
    assert!(texts.contains(&"World"));
    assert!(texts.contains(&"mispeled"));
    assert!(!texts.iter().any(|w| w.contains("example")));
    assert!(!texts.iter().any(|w| w.contains("typoo")));
    assert!(!texts.iter().any(|w| w.contains("inln_code")));
    assert!(!texts.iter().any(|w| w.contains("mispeled_code")));
    assert!(!texts.iter().any(|w| w.contains("DEADBEEF")));
    assert!(!texts.iter().any(|w| w.contains("camelCaseIdent")));
}

#[test]
fn spellcheck_eligibility_respects_prose_vs_code_extensions() {
    assert!(should_spellcheck_path(None));
    assert!(should_spellcheck_path(Some("notes.txt")));
    assert!(should_spellcheck_path(Some("README.md")));
    assert!(should_spellcheck_path(Some("docs/spec.markdown")));
    assert!(!should_spellcheck_path(Some("src/main.rs")));
    assert!(!should_spellcheck_path(Some("config.json")));
    assert!(!should_spellcheck_path(Some("server.log")));
}

#[test]
fn apply_spell_correction_replaces_exact_byte_span_safely() {
    let text = "A café has teh best espresso.";
    let start = text.find("teh").unwrap_or(0);
    let issue = SpellIssue {
        byte_start: start,
        byte_end: start + 3,
        line: 1,
        col: 12,
        word: "teh".to_owned(),
        suggestions: vec!["the".to_owned()],
    };
    let fixed = apply_spell_correction(text, &issue, "the");
    assert_eq!(fixed, "A café has the best espresso.");
}
