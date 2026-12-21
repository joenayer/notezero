//! TDD integration tests for NoteZero's Macro Record & Playback engine (`src/core/macros.rs`).

use notezero::core::bookmarks::BookmarkSet;
use notezero::core::macros::{
    parse_macro, replay_macro, serialize_macro, Macro, MacroLineOp, MacroRecorder, MacroStep,
    MAX_MACRO_REPEAT,
};
use notezero::core::search::SearchMode;
use notezero::core::text_ops::TextCase;

#[test]
fn macro_recorder_records_and_replays_text_ops_and_regex_replace() {
    let mut rec = MacroRecorder::default();
    assert!(!rec.is_recording());
    rec.start();
    assert!(rec.is_recording());

    rec.record(MacroStep::LineOp(MacroLineOp::TrimTrailing));
    rec.record(MacroStep::LineOp(MacroLineOp::RemoveEmpty));
    rec.record(MacroStep::ReplaceAll {
        query: "foo".to_string(),
        replacement: "bar".to_string(),
        case_sensitive: false,
        whole_word: false,
        mode: SearchMode::Normal,
    });
    rec.record(MacroStep::LineOp(MacroLineOp::SortAsc));
    let saved = rec.stop("cleanup");
    assert!(!rec.is_recording());
    assert_eq!(saved.name, "cleanup");
    assert_eq!(saved.steps.len(), 4);
    assert!(rec.last_macro().is_some());

    let mut bm = BookmarkSet::default();
    let out = replay_macro("zebra  \n\nFoo item\nalpha\t", &saved, 1, &mut bm);
    assert_eq!(out, "alpha\nbar item\nzebra");
}

#[test]
fn macro_replay_n_repeats_safely_and_supports_bookmarks_and_case() {
    let m = Macro {
        name: "repeat_wrap".to_string(),
        steps: vec![
            MacroStep::CaseConvert(TextCase::Upper),
            MacroStep::ReplaceAll {
                query: "A".to_string(),
                replacement: "AA".to_string(),
                case_sensitive: true,
                whole_word: false,
                mode: SearchMode::Normal,
            },
        ],
    };
    let mut bm = BookmarkSet::default();
    let out = replay_macro("a", &m, 3, &mut bm);
    assert_eq!(out, "AAAAAAAA");

    // Zero repeat is a no-op; huge repeat is safely capped without panic.
    let unchanged = replay_macro("hello", &m, 0, &mut bm);
    assert_eq!(unchanged, "hello");
    const { assert!(MAX_MACRO_REPEAT <= 10_000) };

    // Bookmark deletion inside macro (0-based line 1 == "two")
    bm.toggle(1);
    let del_m = Macro {
        name: "del_bm".to_string(),
        steps: vec![MacroStep::DeleteBookmarkedLines],
    };
    let after = replay_macro("one\ntwo\nthree", &del_m, 1, &mut bm);
    assert_eq!(after, "one\nthree");
}

#[test]
fn macro_serialize_and_parse_roundtrips_escaped_characters_and_ignores_comments() {
    let original = Macro {
        name: "escape_test".to_string(),
        steps: vec![
            MacroStep::CleanAi,
            MacroStep::FormatJson,
            MacroStep::ReplaceAll {
                query: "a\\tb\\nc".to_string(),
                replacement: "x|y\\z".to_string(),
                case_sensitive: true,
                whole_word: true,
                mode: SearchMode::Extended,
            },
            MacroStep::LineOp(MacroLineOp::Dedupe),
            MacroStep::CaseConvert(TextCase::Title),
            MacroStep::DeleteUnbookmarkedLines,
        ],
    };
    let text = serialize_macro(&original);
    assert!(text.contains("# NoteZero Macro"));
    let parsed = parse_macro(&text).expect("valid serialized macro should parse");
    assert_eq!(parsed, original);

    // Empty / invalid script returns None
    assert!(parse_macro("# only comments\n\n").is_none());
}

#[test]
fn issue_90_replay_macro_checked_enforces_output_budget_and_preserves_bookmarks() {
    use notezero::core::macros::{replay_macro_checked, MAX_MACRO_OUTPUT_BYTES};
    use notezero::core::search::{replace_all_mode_bounded, SearchOptions};

    const { assert!(MAX_MACRO_OUTPUT_BYTES == 16 * 1024 * 1024) };

    // 1. Exponential doubling macro (repeat=25 -> 32 MiB) must abort cleanly with Err.
    let doubling = Macro {
        name: "double".to_string(),
        steps: vec![MacroStep::ReplaceAll {
            query: "a".to_string(),
            replacement: "aa".to_string(),
            case_sensitive: false,
            whole_word: false,
            mode: SearchMode::Normal,
        }],
    };
    let mut bm = BookmarkSet::default();
    bm.toggle(0);
    let err = replay_macro_checked("a", &doubling, 25, &mut bm, MAX_MACRO_OUTPUT_BYTES)
        .expect_err("repeat=25 doubling must exceed 16 MiB cap");
    assert!(err.contains("safety limit"), "unexpected error: {err}");
    assert!(bm.contains(0), "bookmarks must remain untouched on error");

    // Legacy replay_macro wrapper also refuses to OOM and returns original text on cap breach.
    assert_eq!(replay_macro("a", &doubling, 25, &mut bm), "a");

    // 2. Single-step Normal and Regex ReplaceAll expansion past budget aborts before allocation.
    let opts = SearchOptions {
        case_sensitive: true,
        whole_word: false,
        wrap_around: true,
    };
    let big_rep = "X".repeat(1024);
    let hay = "a".repeat(200);
    let err_norm = replace_all_mode_bounded(&hay, "a", &big_rep, opts, SearchMode::Normal, 4096)
        .expect_err("single-step normal expansion past 4 KiB must error");
    assert!(err_norm.contains("safety limit"));
    let err_re = replace_all_mode_bounded(&hay, "a", &big_rep, opts, SearchMode::Regex, 4096)
        .expect_err("single-step regex expansion past 4 KiB must error");
    assert!(err_re.contains("safety limit"));

    // 3. Regex repeated backreference ($0$0...) expansion must abort inside expand_replacement_bounded.
    let big_line = "z".repeat(2048);
    let backref_tpl = "$0".repeat(32);
    let err_backref =
        replace_all_mode_bounded(&big_line, ".*", &backref_tpl, opts, SearchMode::Regex, 4096)
            .expect_err("repeated $0 backreference past 4 KiB must error");
    assert!(err_backref.contains("safety limit"));

    // 4. Within-budget macro succeeds cleanly.
    let ok = replay_macro_checked("a", &doubling, 10, &mut bm, 2048).expect("1024B <= 2048B");
    assert_eq!(ok.len(), 1024);
}
