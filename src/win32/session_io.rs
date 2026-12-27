//! Crash-proof session journal & unsaved draft recovery under `%LOCALAPPDATA%\NoteZero\sessions\`.
//! Uses atomic temp-file + `FlushFileBuffers` + `MoveFileExW` writes via `atomic_write_file`.

use std::path::{Path, PathBuf};

use notezero::core::encoding::compute_stats;
use notezero::core::file_watch::FileStamp;
use notezero::core::reader::{detect_format, extract_outline};
use notezero::core::session::{
    deserialize_session, serialize_session, SessionSnapshot, SessionTab, MAX_DRAFT_BYTES,
};
use notezero::core::settings::ReaderMode;
use notezero::core::undo::UndoStack;

use crate::win32::app::{AppState, TabState};
use crate::win32::dialogs::{atomic_write_file, portable_data_dir};
use crate::win32::large_file::{fast_decode_owned, initial_view_mode, is_large_file};
use crate::win32::reader_view::ReaderViewState;

fn session_file_path() -> Option<PathBuf> {
    let mut dir = if let Some(p) = portable_data_dir() {
        p
    } else {
        let base = std::env::var_os("LOCALAPPDATA").or_else(|| std::env::var_os("APPDATA"))?;
        let mut d = PathBuf::from(base);
        d.push("NoteZero");
        d
    };
    dir.push("sessions");
    let _ = std::fs::create_dir_all(&dir);
    dir.push("session.nzs");
    Some(dir)
}

/// Builds a `SessionSnapshot` from the current tabs and persists it atomically.
pub(crate) fn save_session_journal(state: &AppState) {
    let Some(path) = session_file_path() else {
        return;
    };
    let tabs: Vec<SessionTab> = state
        .tabs
        .iter()
        .map(|t| {
            let dirty = t.is_unsaved();
            let need_draft = (dirty || t.path.is_none()) && t.text.len() <= MAX_DRAFT_BYTES;
            SessionTab {
                path: t.path.clone(),
                title: t.title.clone(),
                encoding: t.encoding,
                line_ending: t.line_ending,
                dirty,
                cursor_byte: t.cursor_byte,
                scroll_y: t.reader.scroll_y,
                draft_text: if need_draft && (!t.text.is_empty() || dirty) {
                    Some(t.text.clone())
                } else {
                    None
                },
            }
        })
        .collect();

    let only_empty_untitled =
        tabs.len() == 1 && tabs[0].path.is_none() && !tabs[0].dirty && tabs[0].draft_text.is_none();
    if only_empty_untitled {
        let _ = std::fs::remove_file(&path);
        return;
    }

    let snapshot = SessionSnapshot {
        active_index: state.active,
        tabs,
    };
    let bytes = serialize_session(&snapshot);
    if let Some(path_str) = path.to_str() {
        let _ = atomic_write_file(path_str, &bytes);
    }
}

/// Attempts to restore tabs and unsaved drafts from `%LOCALAPPDATA%\NoteZero\sessions\session.nzs`.
pub(crate) fn restore_session_tabs(state: &mut AppState) {
    let Some(path) = session_file_path() else {
        return;
    };
    let Ok(bytes) = std::fs::read(&path) else {
        return;
    };
    let Ok(snapshot) = deserialize_session(&bytes) else {
        // Corrupted or truncated journal — ignore safely rather than crashing.
        return;
    };
    if snapshot.tabs.is_empty() {
        return;
    }

    let mut restored = Vec::with_capacity(snapshot.tabs.len());
    let mut recovered_drafts = 0usize;

    for st in snapshot.tabs {
        let (text, encoding, line_ending, stats, file_stamp, dirty) =
            if let Some(draft) = st.draft_text {
                if st.dirty {
                    recovered_drafts += 1;
                }
                let stamp = st.path.as_deref().and_then(FileStamp::read_from_path);
                let stats = compute_stats(&draft);
                (draft, st.encoding, st.line_ending, stats, stamp, st.dirty)
            } else if let Some(ref file_path) = st.path {
                let Ok(disk_bytes) = std::fs::read(file_path) else {
                    continue;
                };
                let (text, encoding, line_ending, stats) = if let Some(Ok(md)) =
                    notezero::core::onenote::try_extract_onenote(Some(file_path), &disk_bytes)
                {
                    let st_md = compute_stats(&md);
                    (
                        md,
                        notezero::core::encoding::Encoding::Utf8,
                        notezero::core::encoding::LineEnding::Lf,
                        st_md,
                    )
                } else {
                    fast_decode_owned(disk_bytes, None)
                };
                let stamp = FileStamp::read_from_path(file_path);
                (text, encoding, line_ending, stats, stamp, false)
            } else {
                continue;
            };

        let title = st.path.as_deref().map_or_else(
            || {
                if st.title.is_empty() {
                    "Untitled".to_owned()
                } else {
                    st.title.clone()
                }
            },
            |p| {
                Path::new(p)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or(p)
                    .to_owned()
            },
        );
        let format = detect_format(st.path.as_deref(), &text);
        let parse_now =
            state.settings.reader_mode != ReaderMode::Source && !is_large_file(text.len());
        let (doc, outline) = if parse_now {
            let parsed = crate::win32::large_file::parse_reader_document_with_options(
                &text,
                st.path.as_deref(),
                state.settings.mask_secrets,
            );
            let ol = extract_outline(&parsed);
            (Some(parsed), ol)
        } else {
            (None, Vec::new())
        };
        let undo = if is_large_file(text.len()) {
            UndoStack::new_empty()
        } else {
            UndoStack::new(text.clone())
        };
        let reader = ReaderViewState {
            scroll_y: st.scroll_y.max(0),
            unmask_secrets: !state.settings.mask_secrets,
            ..Default::default()
        };
        let cursor_byte = st.cursor_byte.min(text.len());

        restored.push(TabState {
            path: st.path,
            title,
            text,
            encoding,
            line_ending,
            dirty,
            meta_dirty: false,
            editor_dirty: false,
            editor_hydrated_bytes: 0,
            undo,
            format,
            doc,
            doc_gen: 1,
            outline,
            stats,
            reader,
            file_stamp,
            conflict_notified_stamp: None,
            missing_notified: false,
            follow_tail: false,
            read_only: format == notezero::core::reader::DocFormat::OneNote,
            bookmarks: notezero::core::bookmarks::BookmarkSet::default(),
            fold: notezero::core::code_fold::FoldState::default(),
            fold_cache: std::cell::RefCell::default(),
            cursor_byte,
            cursor_line: 1,
            cursor_col: 1,
        });
    }

    if restored.is_empty() {
        return;
    }

    let count = restored.len();
    state.tabs = restored;
    state.active = snapshot.active_index.min(count - 1);
    state.settings.reader_mode = initial_view_mode(state.tab().format, state.tab().text.len());
    state.set_notice(
        if recovered_drafts > 0 {
            format!("Recovered {recovered_drafts} unsaved draft(s) from session journal")
        } else {
            format!("Restored {count} tab(s) from previous session")
        },
        false,
    );
    let saved_cb = state.tab().cursor_byte;
    state.load_active_tab_into_editor();
    if saved_cb > 0 {
        state.tab_mut().cursor_byte = saved_cb;
        state.set_editor_selection(saved_cb, saved_cb);
        state.poll_editor_caret();
    }
}
