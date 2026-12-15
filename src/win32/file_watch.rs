//! Live external-change detection and safe auto-reload for open NoteZero tabs.
//!
//! Invoked both on window focus (`WM_ACTIVATEAPP`) and on a lightweight 2-second Win32 timer
//! so changes written by external AI agents are reflected live without losing scroll position
//! or clobbering unsaved user edits.

use notezero::core::file_watch::{evaluate_external_change, ExternalChangeAction, FileStamp};
use notezero::core::settings::ReaderMode;
use notezero::core::undo::UndoStack;

use crate::win32::app::{AppState, StatusNotice};
use crate::win32::large_file::{fast_decode_owned, is_large_file};

/// Checks the active tab's backing file on disk and auto-reloads (when unmodified) or
/// posts a non-blocking status bar warning (when the user has unsaved edits).
pub(crate) fn check_active_tab_external_change(state: &mut AppState) {
    let Some(path) = state.tab().path.clone() else {
        return;
    };
    let current = FileStamp::read_from_path(&path);
    let action = {
        let tab = state.tab();
        evaluate_external_change(
            tab.file_stamp,
            current,
            tab.dirty,
            tab.conflict_notified_stamp,
            tab.missing_notified,
        )
    };

    match action {
        ExternalChangeAction::Unchanged => {}
        ExternalChangeAction::AutoReload(new_stamp) => {
            let Ok(bytes) = std::fs::read(&path) else {
                return;
            };
            let (text, encoding, line_ending, _stats) = fast_decode_owned(bytes, None);

            let parse_now = state.settings.reader_mode != ReaderMode::Source;
            let saved_scroll_y = state.tab().reader.scroll_y;
            let tab = state.tab_mut();
            if is_large_file(text.len()) {
                tab.text = text;
                tab.undo = UndoStack::new_empty();
            } else {
                tab.text = text.clone();
                tab.undo.reset(text);
            }
            tab.encoding = encoding;
            tab.line_ending = line_ending;
            tab.file_stamp = Some(new_stamp);
            tab.conflict_notified_stamp = None;
            tab.missing_notified = false;
            tab.cursor_byte = tab.cursor_byte.min(tab.text.len());
            tab.reparse(parse_now);
            tab.reader.scroll_y = saved_scroll_y;

            state.load_active_tab_into_editor();
            if let Some(rr) = state.reader_rect() {
                let vh = (rr.bottom - rr.top).max(1);
                state.tab_mut().reader.clamp_scroll(vh);
            }
            state.status_notice = Some(StatusNotice::info("Reloaded external changes"));
            state.invalidate();
        }
        ExternalChangeAction::NotifyConflict(new_stamp) => {
            let tab = state.tab_mut();
            tab.conflict_notified_stamp = Some(new_stamp);
            tab.missing_notified = false;
            state.status_notice = Some(StatusNotice::warn(
                "File changed on disk — unsaved edits kept (Ctrl+S to overwrite)",
            ));
            state.invalidate();
        }
        ExternalChangeAction::FileMissing => {
            state.tab_mut().missing_notified = true;
            state.status_notice = Some(StatusNotice::warn("File moved or deleted on disk"));
            state.invalidate();
        }
    }
}
