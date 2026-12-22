//! Unit tests for pure-Rust Regex search, capture backreferences, Extended escapes, and ReDoS guard.

use notezero::core::regex::{unescape_extended, CompiledRegex, SearchMode};
use notezero::core::search::{
    find_all_mode, find_next_mode, find_prev_mode, match_summary_mode, replace_all_mode,
    replace_first_mode, SearchOptions,
};

#[test]
fn extended_mode_unescapes_and_replaces_newlines_and_tabs() {
    assert_eq!(unescape_extended(r"a\nb\tc\\d\r"), "a\nb\tc\\d\r");
    let opts = SearchOptions {
        case_sensitive: true,
        wrap_around: true,
        whole_word: false,
    };
    let (out, count) = replace_all_mode("a, b, c", r", ", r"\n", opts, SearchMode::Extended);
    assert_eq!(count, 2);
    assert_eq!(out, "a\nb\nc");

    let hits = find_all_mode("line1\nline2\nline3", r"\n", opts, SearchMode::Extended);
    assert_eq!(hits.len(), 2);
}

#[test]
fn regex_supports_classes_quantifiers_anchors_and_alternation() {
    let opts = SearchOptions {
        case_sensitive: true,
        wrap_around: true,
        whole_word: false,
    };
    let hay = "ERR-104: foo\nINFO-22: bar\nWARN-9: baz";
    let hits = find_all_mode(hay, r"^(ERR|WARN)-\d+", opts, SearchMode::Regex);
    assert_eq!(hits.len(), 2);
    assert_eq!(&hay[hits[0].start..hits[0].end], "ERR-104");
    assert_eq!(&hay[hits[1].start..hits[1].end], "WARN-9");

    let ci_opts = SearchOptions {
        case_sensitive: false,
        wrap_around: true,
        whole_word: false,
    };
    let ci_hits = find_all_mode("Alpha beta GAMMA", r"[a-z]{5}", ci_opts, SearchMode::Regex);
    assert_eq!(ci_hits.len(), 2);
    assert_eq!(
        &"Alpha beta GAMMA"[ci_hits[0].start..ci_hits[0].end],
        "Alpha"
    );
    assert_eq!(
        &"Alpha beta GAMMA"[ci_hits[1].start..ci_hits[1].end],
        "GAMMA"
    );
}

#[test]
fn regex_capture_groups_expand_in_replace_first_and_replace_all() {
    let opts = SearchOptions {
        case_sensitive: true,
        wrap_around: true,
        whole_word: false,
    };
    let hay = "2026-12-16 and 2027-01-05";
    let (all, count) = replace_all_mode(
        hay,
        r"(\d+)-(\d+)-(\d+)",
        r"$2/$3/$1",
        opts,
        SearchMode::Regex,
    );
    assert_eq!(count, 2);
    assert_eq!(all, "12/16/2026 and 01/05/2027");

    let (first, next_pos) = replace_first_mode(
        hay,
        r"(\d+)-(\d+)-(\d+)",
        r"\3.\2.\1",
        0,
        opts,
        SearchMode::Regex,
    )
    .unwrap();
    assert_eq!(first, "16.12.2026 and 2027-01-05");
    assert_eq!(next_pos, 10);
}

#[test]
fn regex_navigation_summary_and_unicode_boundaries() {
    let opts = SearchOptions {
        case_sensitive: true,
        wrap_around: true,
        whole_word: false,
    };
    let hay = "café 12, naïve 34, résumé 56";
    let n = find_next_mode(hay, r"\d+", 0, opts, SearchMode::Regex).unwrap();
    assert_eq!(&hay[n.start..n.end], "12");
    let p = find_prev_mode(hay, r"\d+", n.start, opts, SearchMode::Regex).unwrap();
    assert_eq!(&hay[p.start..p.end], "56");
    let (cur, total) = match_summary_mode(hay, r"\d+", n.start, opts, SearchMode::Regex);
    assert_eq!((cur, total), (1, 3));
}

#[test]
fn regex_invalid_patterns_and_redos_terminate_safely() {
    assert!(CompiledRegex::compile("[unclosed", true).is_none());
    assert!(CompiledRegex::compile("(unclosed", true).is_none());
    assert!(CompiledRegex::compile("", true).is_none());

    // Classic catastrophic backtracking input must finish immediately within step budget.
    let re = CompiledRegex::compile("(a+)+b", true).unwrap();
    let evil = "a".repeat(40);
    assert!(re.find_all(&evil).is_empty());
}

#[test]
fn match_summary_capped_and_badge_formatting_cover_all_modes_and_caps() {
    use notezero::core::search::{format_match_badge, match_summary_capped, LIVE_REGEX_MAX_BYTES};

    let ci = SearchOptions {
        case_sensitive: false,
        wrap_around: true,
        whole_word: false,
    };
    let cs = SearchOptions {
        case_sensitive: true,
        wrap_around: true,
        whole_word: false,
    };

    // Exact & ASCII case-insensitive with cursor tracking
    let text = "Alpha beta alpha GAMMA alpha";
    let (cur, total, capped) = match_summary_capped(text, "alpha", 11, ci, SearchMode::Normal, 50);
    assert_eq!((cur, total, capped), (2, 3, false));
    assert_eq!(format_match_badge(cur, total, capped, true), "2 / 3");
    assert_eq!(format_match_badge(0, 0, false, true), "No matches");
    assert_eq!(format_match_badge(0, 0, false, false), "");

    // Case-sensitive + Extended mode
    let ext = "a\tb\ta\tb";
    let (c2, t2, cap2) = match_summary_capped(ext, r"\t", 3, cs, SearchMode::Extended, 50);
    assert_eq!((c2, t2, cap2), (2, 3, false));

    // Unicode case-insensitive line-by-line path
    let uni = "Café au lait\ncafé crème\nCAFÉ noir";
    let (cu, tu, capu) = match_summary_capped(uni, "café", 14, ci, SearchMode::Normal, 50);
    assert_eq!((cu, tu, capu), (2, 3, false));

    // Cap enforcement (`3 / 10+` when cursor inside cap, `10+` when cursor past cap)
    let many = "foo ".repeat(25);
    let (cc, tc, capc) = match_summary_capped(&many, "foo", 8, cs, SearchMode::Normal, 10);
    assert_eq!((cc, tc, capc), (3, 10, true));
    assert_eq!(format_match_badge(cc, tc, capc, true), "3 / 10+");
    let (cc2, tc2, capc2) = match_summary_capped(&many, "foo", 90, cs, SearchMode::Normal, 10);
    assert_eq!((cc2, tc2, capc2), (0, 10, true));
    assert_eq!(format_match_badge(cc2, tc2, capc2, true), "10+");

    // Regex mode + >1 MiB live regex guard
    let (cr, tr, capr) =
        match_summary_capped("id=1 id=22 id=333", r"\d+", 5, cs, SearchMode::Regex, 50);
    assert_eq!((cr, tr, capr), (2, 3, false));
    let huge = "a".repeat(LIVE_REGEX_MAX_BYTES + 16);
    let (ch, th, caph) = match_summary_capped(&huge, r"a+", 0, cs, SearchMode::Regex, 50);
    assert_eq!((ch, th, caph), (0, 0, true));
    assert_eq!(format_match_badge(ch, th, caph, true), "");
}

#[test]
fn regex_mode_honors_whole_word_in_find_replace_and_badge() {
    use notezero::core::search_badge::match_summary_capped;

    let opts = SearchOptions {
        case_sensitive: false,
        whole_word: true,
        wrap_around: true,
    };
    let hay = "FOO 1234 bar\nfoobar\nmy_foo\nfoo!\n";
    let matches = find_all_mode(hay, "foo", opts, SearchMode::Regex);
    assert_eq!(matches.len(), 2);
    assert_eq!(&hay[matches[0].start..matches[0].end], "FOO");
    assert_eq!(&hay[matches[1].start..matches[1].end], "foo");

    let (replaced, count) = replace_all_mode(hay, "foo", "baz", opts, SearchMode::Regex);
    assert_eq!(count, 2);
    assert_eq!(replaced, "baz 1234 bar\nfoobar\nmy_foo\nbaz!\n");

    let (cur, total, capped) = match_summary_capped(hay, "foo", 0, opts, SearchMode::Regex, 50);
    assert_eq!((cur, total, capped), (1, 2, false));
}

#[test]
fn issue_82_regex_search_and_replace_scales_past_100kib_and_10k_lines() {
    use notezero::core::find_in_files::{search_directory, FindInFilesOptions};
    use notezero::core::mcp_jail::McpPathJail;
    use notezero::core::mcp_server::handle_jsonrpc_line_with_jail;
    use std::time::Instant;

    // Build a ~300 KiB, 15,000-line file (well past the old ~100 KiB / 50k-step silent cap).
    let mut big = String::with_capacity(320_000);
    for i in 1..=15_000 {
        use std::fmt::Write;
        let _ = writeln!(big, "row_{i:05}: key={i}");
    }
    assert!(big.len() > 250_000);

    let opts = SearchOptions {
        case_sensitive: true,
        whole_word: false,
        wrap_around: true,
    };

    // 1. Literal-prefixed regex near EOF.
    let hits = find_all_mode(&big, r"key=14995$", opts, SearchMode::Regex);
    assert_eq!(hits.len(), 1, "expected regex match at line 14995");
    assert_eq!(&big[hits[0].start..hits[0].end], "key=14995");

    // 2. Non-literal-prefixed regex (char class) near EOF.
    let class_hits = find_all_mode(&big, r"[a-z]+=14995$", opts, SearchMode::Regex);
    assert_eq!(class_hits.len(), 1, "expected class regex match at EOF");

    // 3. Line-anchored regex near EOF.
    let anchor_hits = find_all_mode(&big, r"^row_14995: key=\d+$", opts, SearchMode::Regex);
    assert_eq!(anchor_hits.len(), 1, "expected anchored regex match at EOF");

    // 4. Regex replace_all_mode near EOF.
    let (replaced, count) =
        replace_all_mode(&big, r"key=14995$", "key=REPLACED", opts, SearchMode::Regex);
    assert_eq!(count, 1);
    assert!(replaced.contains("row_14995: key=REPLACED"));

    // 5. Find-in-Files + MCP notezero_replace_in_file on disk (>250 KiB).
    let dir = std::env::temp_dir().join(format!("notezero_issue82_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file_path = dir.join("big15k.txt");
    std::fs::write(&file_path, &big).unwrap();

    let mut fif = FindInFilesOptions::new(dir.clone(), r"key=14995$");
    fif.mode = SearchMode::Regex;
    let summary = search_directory(&fif, &[]);
    assert_eq!(summary.matches.len(), 1);
    assert_eq!(summary.matches[0].line_1based, 14_995);

    let jail = McpPathJail::unrestricted();
    let req = format!(
        r#"{{"jsonrpc":"2.0","id":82,"method":"tools/call","params":{{"name":"notezero_replace_in_file","arguments":{{"path":"{}","query":"key=14995$","replacement":"key=OK","regex":true,"dry_run":true}}}}}}"#,
        file_path.to_string_lossy().replace('\\', "\\\\")
    );
    let resp = handle_jsonrpc_line_with_jail(&req, &jail).unwrap();
    assert!(
        resp.contains("1 replacement(s)"),
        "expected MCP regex replace to find 1 replacement, got: {resp}"
    );
    let _ = std::fs::remove_dir_all(&dir);

    // 6. Catastrophic backtracking ReDoS must still abort rapidly (< 200 ms even in debug).
    let re = CompiledRegex::compile("(a+)+b", true).unwrap();
    let evil = "a".repeat(2_000);
    let t0 = Instant::now();
    assert!(re.find_all(&evil).is_empty());
    assert!(
        t0.elapsed().as_millis() < 200,
        "ReDoS took {} ms",
        t0.elapsed().as_millis()
    );
}

#[test]
fn issue_94_regex_replacement_escapes_literal_dollar_cleanly() {
    use notezero::core::mcp_jail::McpPathJail;
    use notezero::core::mcp_server::handle_jsonrpc_line_with_jail;
    use notezero::core::search::{expand_replacement_bounded, replace_first_mode};

    let opts = SearchOptions {
        case_sensitive: true,
        whole_word: false,
        wrap_around: true,
    };

    // 1. $$ escapes a literal $ before digits ($$9) and before captures ($$$1).
    let (out, count) = replace_all_mode(
        "hello world\nfoo bar\n",
        r"(\w+)\s+(\w+)",
        r"$2-$1 ($$9=$9, $$$1, $$$$, \$5, \\$1, $a, $$)",
        opts,
        SearchMode::Regex,
    );
    assert_eq!(count, 2);
    assert_eq!(
        out,
        "world-hello ($9=, $hello, $$, $5, \\hello, $a, $)\nbar-foo ($9=, $foo, $$, $5, \\foo, $a, $)\n"
    );

    // 2. Trailing $ and trailing $$ preserve literal $.
    let (trailing_single, _) = replace_all_mode("abc", "abc", "cost$", opts, SearchMode::Regex);
    assert_eq!(trailing_single, "cost$");
    let (trailing_double, _) = replace_all_mode("abc", "abc", "cost$$", opts, SearchMode::Regex);
    assert_eq!(trailing_double, "cost$");

    // 3. replace_first_mode shares the same expansion semantics.
    let first = replace_first_mode(
        "item 42",
        r"(\d+)",
        r"$$$1 ($$100 / \$5)",
        0,
        opts,
        SearchMode::Regex,
    )
    .expect("expected regex match");
    assert_eq!(first.0, "item $42 ($100 / $5)");

    // 4. expand_replacement_bounded still enforces max_bytes on literal $ escapes.
    let re = CompiledRegex::compile(r"(\w+)", true).unwrap();
    let m = re.find_all("val").into_iter().next().unwrap();
    assert_eq!(
        expand_replacement_bounded("$$9", "val", &m, 2).unwrap(),
        "$9"
    );
    assert!(expand_replacement_bounded("$$9", "val", &m, 1).is_err());
    assert_eq!(
        expand_replacement_bounded(r"\$5", "val", &m, 2).unwrap(),
        "$5"
    );
    assert!(expand_replacement_bounded(r"\$5", "val", &m, 1).is_err());

    // 5. End-to-end MCP notezero_replace_in_file verifies the issue #94 repro payload.
    let dir = std::env::temp_dir().join(format!("notezero_issue94_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file_path = dir.join("repro94.txt");
    std::fs::write(&file_path, "hello world\nfoo bar\n").unwrap();

    let jail = McpPathJail::unrestricted();
    let req = format!(
        r#"{{"jsonrpc":"2.0","id":94,"method":"tools/call","params":{{"name":"notezero_replace_in_file","arguments":{{"path":"{}","query":"(\\w+)\\s+(\\w+)","replacement":"$2-$1 ($$9=$9, \\$5)","regex":true,"dry_run":false}}}}}}"#,
        file_path.to_string_lossy().replace('\\', "\\\\")
    );
    let resp = handle_jsonrpc_line_with_jail(&req, &jail).unwrap();
    assert!(
        resp.contains("2 replacement(s)"),
        "unexpected MCP response: {resp}"
    );
    let updated = std::fs::read_to_string(&file_path).unwrap();
    assert_eq!(updated, "world-hello ($9=, $5)\nbar-foo ($9=, $5)\n");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn issue_96_regex_lazy_quantifiers_word_boundaries_noncap_and_inline_flags() {
    let opts = SearchOptions {
        case_sensitive: true,
        whole_word: false,
        wrap_around: true,
    };

    // 1. Lazy quantifiers: *?, +?, ??, {m,n}? match minimal spans instead of greedy.
    let re_star = CompiledRegex::compile(r#"".*?""#, true).unwrap();
    let ms: Vec<&str> = re_star
        .find_all(r#""a" and "b" and "c""#)
        .into_iter()
        .map(|m| &r#""a" and "b" and "c""#[m.start..m.end])
        .collect();
    assert_eq!(ms, vec![r#""a""#, r#""b""#, r#""c""#]);

    let re_plus = CompiledRegex::compile(r"<.+?>", true).unwrap();
    let tags: Vec<&str> = re_plus
        .find_all("<b>bold</b><i>ital</i>")
        .into_iter()
        .map(|m| &"<b>bold</b><i>ital</i>"[m.start..m.end])
        .collect();
    assert_eq!(tags, vec!["<b>", "</b>", "<i>", "</i>"]);

    let re_opt = CompiledRegex::compile(r"a??b", true).unwrap();
    let opt_ms: Vec<&str> = re_opt
        .find_all("ab")
        .into_iter()
        .map(|m| &"ab"[m.start..m.end])
        .collect();
    assert_eq!(opt_ms, vec!["ab"]);

    let re_opt2 = CompiledRegex::compile(r"ba??", true).unwrap();
    let opt2_ms: Vec<&str> = re_opt2
        .find_all("ba")
        .into_iter()
        .map(|m| &"ba"[m.start..m.end])
        .collect();
    assert_eq!(opt2_ms, vec!["b"]);

    let re_brace = CompiledRegex::compile(r"a{1,3}?", true).unwrap();
    let brace_ms: Vec<&str> = re_brace
        .find_all("aaa")
        .into_iter()
        .map(|m| &"aaa"[m.start..m.end])
        .collect();
    assert_eq!(brace_ms, vec!["a", "a", "a"]);

    // Lazy quantifier on a non-atomic group (?:ab)+?
    let re_grp_lazy = CompiledRegex::compile(r"(?:ab)+?", true).unwrap();
    let grp_ms: Vec<&str> = re_grp_lazy
        .find_all("ababab")
        .into_iter()
        .map(|m| &"ababab"[m.start..m.end])
        .collect();
    assert_eq!(grp_ms, vec!["ab", "ab", "ab"]);

    // 2. Word boundaries \b and \B (must NOT match literal 'b'/'B').
    let re_wb = CompiledRegex::compile(r"\bfoo\b", true).unwrap();
    assert!(re_wb.find_all("bfoob").is_empty());
    let wb_src = "foo foobar barfoo foo_bar foo!";
    let wb_ms: Vec<(usize, usize)> = re_wb
        .find_all(wb_src)
        .into_iter()
        .map(|m| (m.start, m.end))
        .collect();
    assert_eq!(wb_ms, vec![(0, 3), (26, 29)]);

    let re_nwb = CompiledRegex::compile(r"\Bfoo\B", true).unwrap();
    let nwb_src = "foo xfooy foobar";
    let nwb_ms: Vec<&str> = re_nwb
        .find_all(nwb_src)
        .into_iter()
        .map(|m| &nwb_src[m.start..m.end])
        .collect();
    assert_eq!(nwb_ms, vec!["foo"]);

    // 3. Non-capturing groups (?:...) do not shift capture indices $1..$9.
    let (replaced, count) = replace_all_mode(
        "http://example.com https://notezero.dev",
        r"(?:https?)://([\w.]+)",
        "host=$1",
        opts,
        SearchMode::Regex,
    );
    assert_eq!(count, 2);
    assert_eq!(replaced, "host=example.com host=notezero.dev");

    // 4. Inline flags: (?i), (?-i), (?s), (?-s), and scoped (?i:...) / (?s:...).
    let re_ci = CompiledRegex::compile(r"(?i)hello", true).unwrap();
    assert_eq!(re_ci.find_all("HeLLo world HELLO").len(), 2);

    let re_scoped = CompiledRegex::compile(r"(?i:foo)BAR", true).unwrap();
    assert_eq!(re_scoped.find_all("FooBAR fooBAR fOoBar").len(), 2);

    let re_toggle = CompiledRegex::compile(r"a(?i)b(?-i)c", true).unwrap();
    assert_eq!(re_toggle.find_all("aBc abc aBC").len(), 2);

    let re_dotall = CompiledRegex::compile(r"(?s)start.*?end", true).unwrap();
    let multi = "start\nline2\nend and start\nline3\nend";
    let dot_ms: Vec<&str> = re_dotall
        .find_all(multi)
        .into_iter()
        .map(|m| &multi[m.start..m.end])
        .collect();
    assert_eq!(dot_ms, vec!["start\nline2\nend", "start\nline3\nend"]);

    // Top-level inline flag applies across alternation branches; (?-m) disables multiline ^/$.
    let re_alt_ci = CompiledRegex::compile(r"(?i)cat|dog", true).unwrap();
    assert_eq!(re_alt_ci.find_all("CAT and Dog").len(), 2);

    let re_noml = CompiledRegex::compile(r"(?-m)^second$", true).unwrap();
    assert!(re_noml.find_all("first\nsecond\nthird").is_empty());
    let re_ml = CompiledRegex::compile(r"(?m)^second$", true).unwrap();
    assert_eq!(re_ml.find_all("first\nsecond\nthird").len(), 1);

    // Lazy ReDoS pattern still terminates within the bounded step budget.
    let re_lazy_redos = CompiledRegex::compile(r"(a+?)+b", true).unwrap();
    assert!(re_lazy_redos.find_all(&"a".repeat(2_000)).is_empty());

    // Nested scoped flags and backtracking across flag boundaries.
    let re_nested = CompiledRegex::compile(r"(?i:a(?-i:b)c)", true).unwrap();
    assert_eq!(re_nested.find_all("AbC ABC abc").len(), 2);

    let re_bt_flags = CompiledRegex::compile(r"(?i:a|ab)C", true).unwrap();
    let bt_ms: Vec<&str> = re_bt_flags
        .find_all("ABC")
        .into_iter()
        .map(|m| &"ABC"[m.start..m.end])
        .collect();
    assert_eq!(bt_ms, vec!["ABC"]);

    // Standalone flag scoped strictly inside a non-capturing group.
    let re_grp_flag = CompiledRegex::compile(r"(?:(?i)a)b", true).unwrap();
    assert_eq!(re_grp_flag.find_all("Ab AB ab").len(), 2);

    // Unicode word boundaries and empty-string boundary behavior.
    let re_uni_wb = CompiledRegex::compile(r"\bcafé\b", true).unwrap();
    assert_eq!(re_uni_wb.find_all("café naïve xcafé").len(), 1);
    assert!(CompiledRegex::compile(r"\b", true)
        .unwrap()
        .find_all("")
        .is_empty());
    assert_eq!(
        CompiledRegex::compile(r"\B", true)
            .unwrap()
            .find_all("")
            .len(),
        1
    );

    // Zero-width lazy loops and non-atomic lazy alternation terminate cleanly.
    let re_zw1 = CompiledRegex::compile(r"(?:)*?", true).unwrap();
    assert_eq!(re_zw1.find_all("ab").len(), 3);
    let re_zw2 = CompiledRegex::compile(r"(?:){2,4}?", true).unwrap();
    assert_eq!(re_zw2.find_all("a").len(), 2);
    let re_alt_lazy = CompiledRegex::compile(r"(a|aa)+?", true).unwrap();
    let alt_ms: Vec<&str> = re_alt_lazy
        .find_all("aaa")
        .into_iter()
        .map(|m| &"aaa"[m.start..m.end])
        .collect();
    assert_eq!(alt_ms, vec!["a", "a", "a"]);

    // Deeply nested groups and repeated standalone flags are capped safely (no stack overflow).
    assert!(CompiledRegex::compile(&"(?i)".repeat(2_000), true).is_none());
    let deep_groups = format!("{}a{}", "(?:".repeat(2_000), ")".repeat(2_000));
    assert!(CompiledRegex::compile(&deep_groups, true).is_none());

    // Invalid inline flag syntax fails cleanly without panicking.
    assert!(CompiledRegex::compile(r"(?z)abc", true).is_none());
    assert!(CompiledRegex::compile(r"(?", true).is_none());
    assert!(CompiledRegex::compile(r"(?-)abc", true).is_none());
    assert!(CompiledRegex::compile(r"(?i)*", true).is_none());
}
