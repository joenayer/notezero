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
