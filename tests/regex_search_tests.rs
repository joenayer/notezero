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
