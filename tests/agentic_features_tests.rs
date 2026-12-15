//! Integration tests for NoteZero's agentic-era capabilities:
//! - Interactive Markdown task checkbox toggling (`core::checkbox`)
//! - Crash-proof session journal round-trip & corruption safety (`core::session`)
//! - Live external-change detection & safe auto-reload state machine (`core::file_watch`)

use std::time::{Duration, UNIX_EPOCH};

use notezero::core::checkbox::{find_task_marker, toggle_task_line};
use notezero::core::encoding::{Encoding, LineEnding};
use notezero::core::file_watch::{evaluate_external_change, ExternalChangeAction, FileStamp};
use notezero::core::reader::{parse_markdown, DocBlock};
use notezero::core::session::{
    deserialize_session, serialize_session, SessionError, SessionSnapshot, SessionTab,
    MAX_DRAFT_BYTES,
};

#[test]
fn checkbox_toggles_unordered_ordered_nested_and_blockquote_markers() {
    let md = "\
- [ ] First
* [x] Second
+ [X] Third
  - [ ] Nested
\t1. [ ] Ordered dot
2) [x] Ordered paren
> - [ ] Quoted
> > * [X] Deep quoted";

    let t1 = toggle_task_line(md, 1).expect("line 1");
    assert!(t1.starts_with("- [x] First\n"));

    let t2 = toggle_task_line(md, 2).expect("line 2");
    assert!(t2.contains("* [ ] Second"));

    let t3 = toggle_task_line(md, 3).expect("line 3");
    assert!(t3.contains("+ [ ] Third"));

    let t4 = toggle_task_line(md, 4).expect("line 4");
    assert!(t4.contains("  - [x] Nested"));

    let t5 = toggle_task_line(md, 5).expect("line 5");
    assert!(t5.contains("\t1. [x] Ordered dot"));

    let t6 = toggle_task_line(md, 6).expect("line 6");
    assert!(t6.contains("2) [ ] Ordered paren"));

    let t7 = toggle_task_line(md, 7).expect("line 7");
    assert!(t7.contains("> - [x] Quoted"));

    let t8 = toggle_task_line(md, 8).expect("line 8");
    assert!(t8.contains("> > * [ ] Deep quoted"));
}

#[test]
fn checkbox_never_mutates_inline_brackets_or_non_task_lines() {
    let md = "\
- [x] fix [ ] inline bracket bug
Use `[ ]` syntax in docs
- [ ]no-space-after-bracket
Plain paragraph with [x] inside";

    let toggled = toggle_task_line(md, 1).expect("line 1 is a valid task");
    let first_line = toggled.lines().next().expect("first line");
    assert_eq!(first_line, "- [ ] fix [ ] inline bracket bug");

    assert_eq!(toggle_task_line(md, 2), None);
    assert_eq!(toggle_task_line(md, 3), None);
    assert_eq!(toggle_task_line(md, 4), None);
    assert_eq!(toggle_task_line(md, 0), None);
    assert_eq!(toggle_task_line(md, 99), None);
    assert_eq!(find_task_marker(""), None);
}

#[test]
fn checkbox_preserves_crlf_and_syncs_with_frontmatter_source_lines() {
    let md = "---\r\ntitle: Sprint\r\n---\r\n\r\n# Tasks\r\n- [ ] Ship checkboxes\r\n- [x] Ship journal\r\n";
    let doc = parse_markdown(md);
    let items = doc
        .blocks
        .iter()
        .find_map(|b| match b {
            DocBlock::List { items } => Some(items),
            _ => None,
        })
        .expect("task list block");
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].task, Some(false));
    assert_eq!(items[1].task, Some(true));

    let toggled = toggle_task_line(md, items[0].source_line).expect("toggle first item");
    assert!(toggled.contains("- [x] Ship checkboxes\r\n"));
    assert!(toggled.contains("- [x] Ship journal\r\n"));

    let reparsed = parse_markdown(&toggled);
    let items2 = reparsed
        .blocks
        .iter()
        .find_map(|b| match b {
            DocBlock::List { items } => Some(items),
            _ => None,
        })
        .expect("reparsed task list");
    assert_eq!(items2[0].task, Some(true));
    assert_eq!(items2[1].task, Some(true));
}

#[test]
fn session_journal_roundtrips_tabs_drafts_and_unicode_exact() {
    let snapshot = SessionSnapshot {
        active_index: 1,
        tabs: vec![
            SessionTab {
                path: Some(r"D:\notezero\Q1-Plan.md".to_owned()),
                title: "Q1-Plan.md".to_owned(),
                encoding: Encoding::Utf8,
                line_ending: LineEnding::Crlf,
                dirty: false,
                cursor_byte: 42,
                scroll_y: 310,
                draft_text: None,
            },
            SessionTab {
                path: None,
                title: "Untitled".to_owned(),
                encoding: Encoding::Utf8Bom,
                line_ending: LineEnding::Lf,
                dirty: true,
                cursor_byte: 18,
                scroll_y: 0,
                draft_text: Some(
                    "# Draft 🚀\r\n- [ ] Survive crash\n\"quotes\" = [1, 2]".to_owned(),
                ),
            },
            SessionTab {
                path: Some(r"D:\notezero\notes.txt".to_owned()),
                title: "notes.txt".to_owned(),
                encoding: Encoding::Utf16Le,
                line_ending: LineEnding::Cr,
                dirty: true,
                cursor_byte: 5,
                scroll_y: 120,
                draft_text: Some("unsaved edit".to_owned()),
            },
        ],
    };
    assert!(snapshot.has_unsaved_drafts());

    let bytes = serialize_session(&snapshot);
    let restored = deserialize_session(&bytes).expect("valid round-trip");
    assert_eq!(restored, snapshot);
}

#[test]
fn session_journal_rejects_corrupted_truncated_and_tampered_inputs() {
    assert_eq!(deserialize_session(&[]), Err(SessionError::Truncated));
    assert_eq!(deserialize_session(b"SHORT"), Err(SessionError::Truncated));
    assert_eq!(
        deserialize_session(b"BAD!0123456789abcdef"),
        Err(SessionError::BadMagic)
    );

    let snap = SessionSnapshot {
        active_index: 0,
        tabs: vec![SessionTab {
            path: None,
            title: "Untitled".to_owned(),
            encoding: Encoding::Utf8,
            line_ending: LineEnding::Lf,
            dirty: true,
            cursor_byte: 0,
            scroll_y: 0,
            draft_text: Some("important draft".to_owned()),
        }],
    };
    let mut bytes = serialize_session(&snap);

    // Truncated payload fails checksum or bounds check.
    assert!(deserialize_session(&bytes[..bytes.len() - 3]).is_err());

    // Trailing byte fails checksum.
    let mut with_extra = bytes.clone();
    with_extra.push(0xAA);
    assert_eq!(
        deserialize_session(&with_extra),
        Err(SessionError::ChecksumMismatch)
    );

    // Flipping a single bit in payload triggers ChecksumMismatch.
    let last = bytes.len() - 1;
    bytes[last] ^= 0x01;
    assert_eq!(
        deserialize_session(&bytes),
        Err(SessionError::ChecksumMismatch)
    );
}

#[test]
fn session_journal_omits_oversized_drafts_safely() {
    let huge = "a".repeat(MAX_DRAFT_BYTES + 16);
    let snap = SessionSnapshot {
        active_index: 99,
        tabs: vec![SessionTab {
            path: Some(r"D:\notezero\huge.log".to_owned()),
            title: "huge.log".to_owned(),
            encoding: Encoding::Ansi,
            line_ending: LineEnding::Lf,
            dirty: true,
            cursor_byte: 100,
            scroll_y: 50,
            draft_text: Some(huge),
        }],
    };
    let bytes = serialize_session(&snap);
    let restored = deserialize_session(&bytes).expect("oversized draft skipped safely");
    assert_eq!(restored.active_index, 0);
    assert_eq!(restored.tabs.len(), 1);
    assert_eq!(restored.tabs[0].draft_text, None);
    assert!(!restored.has_unsaved_drafts());
}

#[test]
fn file_watch_state_machine_handles_reload_conflict_and_missing() {
    let s1 = FileStamp::from_system_time(UNIX_EPOCH + Duration::from_secs(1_700_000_000), 100);
    let s2_size = FileStamp::from_system_time(UNIX_EPOCH + Duration::from_secs(1_700_000_000), 140);
    let s3_mtime =
        FileStamp::from_system_time(UNIX_EPOCH + Duration::from_secs(1_700_000_005), 140);

    // No known stamp -> unchanged.
    assert_eq!(
        evaluate_external_change(None, Some(s1), false, None, false),
        ExternalChangeAction::Unchanged
    );
    // Identical stamp -> unchanged.
    assert_eq!(
        evaluate_external_change(Some(s1), Some(s1), false, None, false),
        ExternalChangeAction::Unchanged
    );
    // Same mtime, different size, clean -> AutoReload.
    assert_eq!(
        evaluate_external_change(Some(s1), Some(s2_size), false, None, false),
        ExternalChangeAction::AutoReload(s2_size)
    );
    // Changed on disk while dirty -> NotifyConflict once per stamp.
    assert_eq!(
        evaluate_external_change(Some(s1), Some(s2_size), true, None, false),
        ExternalChangeAction::NotifyConflict(s2_size)
    );
    assert_eq!(
        evaluate_external_change(Some(s1), Some(s2_size), true, Some(s2_size), false),
        ExternalChangeAction::Unchanged
    );
    // Subsequent external edit while still dirty -> NotifyConflict again with newer stamp.
    assert_eq!(
        evaluate_external_change(Some(s1), Some(s3_mtime), true, Some(s2_size), false),
        ExternalChangeAction::NotifyConflict(s3_mtime)
    );
    // File missing -> FileMissing once, then Unchanged.
    assert_eq!(
        evaluate_external_change(Some(s1), None, false, None, false),
        ExternalChangeAction::FileMissing
    );
    assert_eq!(
        evaluate_external_change(Some(s1), None, false, None, true),
        ExternalChangeAction::Unchanged
    );
}

#[test]
fn file_stamp_tracks_real_file_updates_and_deletion() {
    let tmp_path =
        std::env::temp_dir().join(format!("notezero_watch_test_{}.md", std::process::id()));
    let path_str = tmp_path.to_str().expect("utf8 temp path");

    std::fs::write(&tmp_path, "# V1\n").expect("write v1");
    let st1 = FileStamp::read_from_path(path_str).expect("stamp v1");
    assert_eq!(st1.size, 5);

    std::fs::write(&tmp_path, "# V2 updated by agent\n").expect("write v2");
    let st2 = FileStamp::read_from_path(path_str).expect("stamp v2");
    assert_ne!(st1, st2);
    assert_eq!(
        evaluate_external_change(Some(st1), Some(st2), false, None, false),
        ExternalChangeAction::AutoReload(st2)
    );

    std::fs::remove_file(&tmp_path).expect("cleanup");
    assert_eq!(FileStamp::read_from_path(path_str), None);
}
